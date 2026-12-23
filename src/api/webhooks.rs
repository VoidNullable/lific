//! A webhook grants ongoing access to a project's contents. As with granting
//! membership, require recent human authentication and check roles again in
//! the transaction that grants access. Even reading a URL requires a browser
//! session: receiver URLs may themselves contain a credential.

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::HeaderMap,
};
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    actor::Transport,
    auth, authz,
    db::{DbPool, models::Role, queries},
    error::LificError,
    resolve_caller::ResolvedIdentity,
    webhooks,
};

#[derive(serde::Deserialize)]
pub(super) struct Scope {
    id: Option<i64>,
}

impl Scope {
    fn authorize(
        &self,
        conn: &Connection,
        identity: &Option<ResolvedIdentity>,
    ) -> Result<(), LificError> {
        if let Some(id) = self.id {
            authz::require_role_conn(conn, identity, id, Role::Lead)?;
            queries::get_project(conn, id)?;
        } else {
            super::require_admin(identity)?;
        }
        Ok(())
    }

    fn change(
        self,
        db: &DbPool,
        identity: &Option<ResolvedIdentity>,
        headers: &HeaderMap,
        operation: impl FnOnce(&Connection, Option<i64>) -> Result<(), LificError>,
    ) -> Result<Json<Value>, LificError> {
        let user = super::require_user(identity)?;
        let token = auth::recent_session_token(headers)?;
        super::with_read(db, |conn| self.authorize(conn, identity))?;
        db.transaction(|tx| {
            let caller = auth::revalidate_recent_session(tx, &token, user.id)?;
            self.authorize(tx, &Some(auth::fresh_identity(&caller, Transport::Web)))?;
            operation(tx, self.id)?;
            webhooks::describe(tx, self.id).map(Json)
        })
    }
}

pub(super) async fn get(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<ResolvedIdentity>>,
    Path(scope): Path<Scope>,
    headers: HeaderMap,
) -> Result<Json<Value>, LificError> {
    let token = auth::session_bearer_token(&headers)?;
    let conn = db.read()?;
    let tx = conn.unchecked_transaction()?;
    let caller = queries::users::validate_session(&tx, &token)?;
    if caller.id != super::require_user(&identity)?.id {
        return Err(LificError::Forbidden("invalid session".into()));
    }
    scope.authorize(&tx, &Some(auth::fresh_identity(&caller, Transport::Web)))?;
    webhooks::describe(&tx, scope.id).map(Json)
}

pub(super) async fn put(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<ResolvedIdentity>>,
    Path(scope): Path<Scope>,
    Extension(config): Extension<webhooks::Policy>,
    headers: HeaderMap,
    Json(input): Json<webhooks::Settings>,
) -> Result<Json<Value>, LificError> {
    let saved = scope.change(&db, &identity, &headers, |conn, project| {
        webhooks::save(conn, project, input, config.allow_private_targets)
    })?;
    webhooks::wake();
    Ok(saved)
}

pub(super) async fn test(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<ResolvedIdentity>>,
    Path(scope): Path<Scope>,
    headers: HeaderMap,
) -> Result<Json<Value>, LificError> {
    scope.change(&db, &identity, &headers, webhooks::send_test)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::test_helpers::*;
    use axum::http::StatusCode;
    use serde_json::json;

    const INSTANCE: &str = "/api/instance/webhook";
    const SECRET: &str = "test-signing-secret-minimum-32-bytes";

    fn receiver(url: &str) -> Value {
        json!({"mode":"custom", "url":url, "secret":SECRET, "events":["issue.created"]})
    }

    #[tokio::test]
    async fn only_admins_manage_the_instance_and_leads_can_override_just_their_project() {
        let (db, admin, lead, member, _, _, project) = setup_membership_test();
        let path = format!("/api/projects/{project}/webhook");
        let as_user = |user| {
            app_as_user(db.clone(), user).layer(Extension(webhooks::Policy::from_config(
                &crate::config::Config::default(),
            )))
        };
        let admin = as_user(&admin);
        let lead = as_user(&lead);
        let member = as_user(&member);
        let global = receiver("https://example.org/private-token");
        for (denied, uri) in [(&lead, INSTANCE), (&member, &path)] {
            assert_eq!(json_get(denied, uri).await.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                json_put(denied, uri, global.clone()).await.status(),
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                json_post(denied, &format!("{uri}/test"), json!({}))
                    .await
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        let response = json_put(&admin, INSTANCE, global).await;
        assert_eq!(response.status(), StatusCode::OK);
        let settings = parse_json(response).await;
        assert_eq!(settings["has_secret"], true);
        assert!(!settings.to_string().contains(SECRET));
        let inherited = parse_json(json_get(&lead, &path).await).await;
        assert_eq!(inherited["mode"], "inherit");
        assert_eq!(inherited["enabled"], true);
        assert!(!inherited.to_string().contains("private-token"));
        let test = json_post(&admin, &format!("{INSTANCE}/test"), json!({})).await;
        assert_eq!(test.status(), StatusCode::OK);
        assert_eq!(
            parse_json(test).await["deliveries"][0]["event"],
            "webhook.test"
        );
        assert_eq!(
            json_post(&admin, &format!("{INSTANCE}/test"), json!({}))
                .await
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        let local = receiver("https://example.net/project");
        assert_eq!(json_put(&lead, &path, local).await.status(), StatusCode::OK);
        let test = json_post(&lead, &format!("{path}/test"), json!({})).await;
        assert_eq!(test.status(), StatusCode::OK);
        assert_eq!(
            parse_json(test).await["deliveries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let log = parse_json(json_get(&admin, INSTANCE).await).await;
        assert_eq!(log["deliveries"].as_array().unwrap().len(), 1);
        let response = json_put(&admin, &path, json!({"mode":"off"})).await;
        assert_eq!(
            parse_json(response).await["deliveries"][0]["status"],
            "cancelled"
        );
        assert_eq!(
            json_post(&lead, &format!("{path}/test"), json!({}))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn a_changed_url_needs_its_own_key_and_writes_need_a_recent_session() {
        let (db, admin, _, _, _) = setup_lead_test();
        let app = app_as_user(db.clone(), &admin).layer(Extension(webhooks::Policy {
            allow_private_targets: false,
        }));
        let valid = receiver("https://example.org/hooks");
        assert_eq!(
            json_put(&app, INSTANCE, valid.clone()).await.status(),
            StatusCode::OK
        );
        for invalid in [
            json!({"mode":"inherit"}),
            json!({"mode":"custom","url":"https://example.org/new"}),
            json!({"mode":"custom","url":valid["url"],"events":["bogus"]}),
            json!({"mode":"custom","url":valid["url"],"secret":"short"}),
            receiver("http://127.0.0.1/"),
        ] {
            assert_eq!(
                json_put(&app, INSTANCE, invalid).await.status(),
                StatusCode::BAD_REQUEST
            );
        }
        let same = json!({"mode":"custom", "url":valid["url"]});
        assert_eq!(
            json_put(&app, INSTANCE, same).await.status(),
            StatusCode::OK
        );
        db.write()
            .unwrap()
            .execute(
                "UPDATE sessions SET created_at=datetime('now','-16 minutes')",
                [],
            )
            .unwrap();
        assert_eq!(json_get(&app, INSTANCE).await.status(), StatusCode::OK);
        assert_eq!(
            json_put(&app, INSTANCE, valid).await.status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            json_post(&app, &format!("{INSTANCE}/test"), json!({}))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
    }
}
