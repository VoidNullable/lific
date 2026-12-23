//! LIF-590: `list_resources(resource_type="page")` without `project` lists
//! every page the caller may read, filtered before it is ordered and paged.

use super::tests::setup_membership_mcp;
use super::*;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

struct Fixture {
    m: LificMcp,
    admin: models::AuthUser,
    member: models::AuthUser,
    bot: models::AuthUser,
    outsider: models::AuthUser,
    member_project: i64,
    published: i64,
    private: i64,
    _guard: McpTestGuard,
}

const ROUNDS: usize = 3;

/// `MEM` (one member), `PUB` (published) and `PRV` (private, nobody's), three
/// pages each beside three workspace pages. They are created in turn, so in
/// the default order hidden pages sit between the visible ones.
fn fixture() -> Fixture {
    let (m, admin, _, _, member, outsider, member_project, guard) = setup_membership_mcp();
    let project = |identifier: &str| {
        m.write(|conn| {
            Ok(queries::create_project(
                conn,
                &models::CreateProject {
                    name: identifier.into(),
                    identifier: identifier.into(),
                    ..Default::default()
                },
            )?
            .id)
        })
        .unwrap()
    };
    let published = project("PUB");
    let private = project("PRV");
    let bot = m
        .write(|conn| {
            conn.execute(
                "UPDATE projects SET is_public = 1 WHERE id = ?1",
                [published],
            )?;
            queries::users::create_bot_user(conn, member.id, "helper-bot", "Helper", None)
        })
        .unwrap();
    // New projects start with a conventions page; only the pages below count.
    m.write(|conn| Ok(conn.execute("DELETE FROM pages", [])?))
        .unwrap();
    for _ in 0..ROUNDS {
        for project_id in [None, Some(private), Some(member_project), Some(published)] {
            add_page(&m, project_id, "Page", &[]);
        }
    }
    Fixture {
        bot: models::AuthUser {
            id: bot.id,
            username: bot.username,
            display_name: bot.display_name,
            is_admin: bot.is_admin,
        },
        m,
        admin,
        member,
        outsider,
        member_project,
        published,
        private,
        _guard: guard,
    }
}

fn add_page(m: &LificMcp, project_id: Option<i64>, title: &str, labels: &[&str]) -> models::Page {
    m.write(|conn| {
        queries::create_page(
            conn,
            &models::CreatePage {
                project_id,
                folder_id: None,
                title: title.into(),
                content: String::new(),
                status: "draft".into(),
                labels: labels.iter().map(ToString::to_string).collect(),
                conventions: false,
                attachments: Default::default(),
            },
        )
    })
    .unwrap()
}

fn add_label(m: &LificMcp, project_id: i64, name: &str) {
    m.write(|conn| {
        queries::create_label(
            conn,
            &models::CreateLabel {
                project_id,
                name: name.into(),
                color: "#111111".into(),
            },
        )
    })
    .unwrap();
}

/// `list_resources(resource_type="page", ..arguments)` as `user` (`None`: the
/// operator's own session).
fn list(m: &LificMcp, user: Option<&models::AuthUser>, mut arguments: Value) -> StructuredReply {
    arguments["resource_type"] = json!("page");
    let input = serde_json::from_value(arguments).expect("valid tool arguments");
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(crate::mcp::with_request_user(user.cloned(), || async {
            m.list_resources(Parameters(input))
        }))
}

/// Follow `next_offset` from the start, `limit` rows at a time, checking that
/// every page before the last is full and that text and structure agree.
#[track_caller]
fn walk(
    m: &LificMcp,
    user: Option<&models::AuthUser>,
    limit: usize,
    arguments: Value,
) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let mut call = arguments.clone();
        call["limit"] = json!(limit);
        call["offset"] = json!(seen.len());
        let reply = list(m, user, call);
        let structured = reply.structured.as_ref().expect("structured result");
        let ids: Vec<String> = structured["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["identifier"].as_str().unwrap().to_owned())
            .collect();
        let in_text: Vec<&str> = reply
            .text
            .lines()
            .filter_map(|line| line.strip_prefix("- ")?.split(' ').next())
            .collect();
        assert_eq!(in_text, ids, "{}", reply.text);
        let returned = ids.len();
        seen.extend(ids);
        match structured.get("next_offset") {
            Some(next) => {
                assert_eq!(
                    returned, limit,
                    "a short page promised more: {}",
                    reply.text
                );
                assert_eq!(next, &json!(seen.len()));
                assert!(reply.text.contains("call again"), "{}", reply.text);
            }
            None => {
                assert!(!reply.text.contains("call again"), "{}", reply.text);
                return seen;
            }
        }
    }
}

/// What a caller who sees these prefixes should be listed, in order.
fn expected(prefixes: &[&str]) -> Vec<String> {
    (1..=ROUNDS)
        .flat_map(|n| {
            prefixes
                .iter()
                .map(move |prefix| format!("{prefix}DOC-{n}"))
        })
        .collect()
}

#[test]
fn each_caller_pages_through_exactly_the_pages_they_may_read() {
    let f = fixture();
    let everything = expected(&["", "PRV-", "MEM-", "PUB-"]);
    let bound = f.m.clone().with_bound_project(Some("MEM".into()));
    for session in [&f.m, &bound] {
        for limit in [1, 2, 5, 100] {
            for (caller, user, pages) in [
                ("operator", None, &everything),
                ("admin", Some(&f.admin), &everything),
                ("member", Some(&f.member), &expected(&["MEM-", "PUB-"])),
                ("member's bot", Some(&f.bot), &expected(&["MEM-", "PUB-"])),
                ("outsider", Some(&f.outsider), &expected(&["PUB-"])),
            ] {
                assert_eq!(
                    &walk(session, user, limit, json!({})),
                    pages,
                    "{caller}, {limit} at a time"
                );
            }
        }
    }
    let one = walk(&f.m, Some(&f.member), 2, json!({"project": "MEM"}));
    assert_eq!(
        one,
        expected(&["MEM-"]),
        "an explicit project still narrows"
    );
}

#[test]
fn a_caller_with_no_projects_gets_an_empty_list() {
    let f = fixture();
    f.m.write(|conn| Ok(conn.execute("UPDATE projects SET is_public = 0", [])?))
        .unwrap();
    let reply = list(&f.m, Some(&f.outsider), json!({"limit": 1}));
    assert_eq!(reply, "No pages found.");
    assert_eq!(
        reply.structured,
        Some(json!({"resource_type": "page", "items": [], "note": "No pages found."}))
    );
    assert_eq!(
        walk(&f.m, Some(&f.member), 2, json!({})),
        expected(&["MEM-"])
    );
}

#[test]
fn order_and_status_apply_across_projects() {
    let f = fixture();
    for (project_id, title) in [
        (Some(f.published), "Alpha"),
        (Some(f.private), "Beta"),
        (None, "Gamma"),
        (Some(f.member_project), "Delta"),
    ] {
        let page = add_page(&f.m, project_id, title, &[]);
        f.m.write(|conn| {
            Ok(conn.execute(
                "UPDATE pages SET status = 'active' WHERE id = ?1",
                [page.id],
            )?)
        })
        .unwrap();
    }
    let filter = json!({"status": "active", "order_by": "title", "order": "desc"});
    assert_eq!(
        walk(&f.m, Some(&f.member), 1, filter.clone()),
        ["MEM-DOC-4", "PUB-DOC-4"]
    );
    assert_eq!(
        walk(&f.m, Some(&f.admin), 3, filter),
        ["DOC-4", "MEM-DOC-4", "PRV-DOC-4", "PUB-DOC-4"]
    );
}

#[test]
fn a_label_matches_in_every_readable_project_as_that_project_spells_it() {
    let f = fixture();
    for (project_id, name) in [
        (f.member_project, "R&D"),
        (f.published, "r&d"),
        (f.private, "R&D"),
        (f.private, "secret"),
    ] {
        add_label(&f.m, project_id, name);
        add_page(&f.m, Some(project_id), "Labeled", &[name]);
    }
    for spelling in ["R&D", "r&d", "R&amp;D"] {
        let filter = json!({"label": spelling});
        assert_eq!(
            walk(&f.m, Some(&f.member), 1, filter.clone()),
            ["MEM-DOC-4", "PUB-DOC-4"],
            "{spelling}"
        );
        assert_eq!(
            walk(&f.m, Some(&f.admin), 2, filter),
            ["MEM-DOC-4", "PUB-DOC-4", "PRV-DOC-4"],
            "{spelling}"
        );
    }
    // A label only a hidden project has reads like one that does not exist.
    let hidden = list(&f.m, Some(&f.member), json!({"label": "secret"}));
    let missing = list(&f.m, Some(&f.member), json!({"label": "nowhere"}));
    assert_eq!(hidden.text, missing.text);
    assert_eq!(hidden.structured, missing.structured);
    assert_eq!(
        walk(&f.m, Some(&f.admin), 1, json!({"label": "secret"})),
        ["PRV-DOC-5"]
    );
}

#[test]
fn trashed_pages_and_deleted_projects_stay_out() {
    let f = fixture();
    f.m.write(|conn| {
        let page = queries::resolve_page_identifier(conn, "MEM-DOC-2")?;
        queries::delete_page(conn, page)?;
        queries::delete_project(conn, f.published)
    })
    .unwrap();
    assert_eq!(
        walk(&f.m, Some(&f.member), 1, json!({})),
        ["MEM-DOC-1", "MEM-DOC-3"]
    );
}

#[test]
fn rows_name_their_folder_in_every_project() {
    let f = fixture();
    f.m.write(|conn| {
        for (project_id, name) in [(f.member_project, "Specs"), (f.published, "Guides")] {
            let folder = queries::create_folder(
                conn,
                &models::CreateFolder {
                    project_id,
                    parent_id: None,
                    name: name.into(),
                },
            )?;
            conn.execute(
                "UPDATE pages SET folder_id = ?1 WHERE project_id = ?2 AND sequence = 1",
                [folder.id, project_id],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let listing = list(&f.m, Some(&f.member), json!({}));
    for (identifier, folder) in [("MEM-DOC-1", "Specs"), ("PUB-DOC-1", "Guides")] {
        let row = listing
            .lines()
            .find(|line| line.starts_with(&format!("- {identifier} ")))
            .unwrap();
        assert!(row.contains(&format!("(folder: {folder})")), "{row}");
    }
}

/// REST, the web app and the CLI read "no project" as "workspace pages".
#[test]
fn the_shared_page_listing_still_means_workspace_pages_without_a_project() {
    let f = fixture();
    let pages =
        f.m.read(|conn| {
            queries::list_pages_page(conn, None, None, None, None, None, None, Some(2), None)
        })
        .unwrap();
    let ids: Vec<&str> = pages.items.iter().map(|p| p.identifier.as_str()).collect();
    assert_eq!(ids, ["DOC-1", "DOC-2"]);
    assert!(pages.has_more);
}
