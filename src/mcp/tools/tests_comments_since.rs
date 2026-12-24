//! LIF-695: `list_comments` reads forward from a time, and over a whole
//! project.

use super::tests::setup_membership_mcp;
use super::*;
use rmcp::handler::server::wrapper::Parameters;

fn as_user(user: &models::AuthUser, f: impl FnOnce() -> String) -> String {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(crate::mcp::with_request_user(
            Some(user.clone()),
            || async { f() },
        ))
}

/// Comment as `user`, and date it `at`. Comments have one-second timestamps,
/// so a test sets them instead of sleeping.
fn say(m: &LificMcp, user: &models::AuthUser, on: &str, at: &str, content: &str) {
    let out = as_user(user, || {
        m.add_comment(Parameters(AddCommentInput {
            kind: Default::default(),
            identifier: on.into(),
            content: content.into(),
            op_key: None,
        }))
    });
    assert!(!out.starts_with("Error"), "{out}");
    m.write(|conn| {
        conn.execute(
            "UPDATE comments SET created_at = ?1 WHERE id = (SELECT MAX(id) FROM comments)",
            [at],
        )?;
        Ok(())
    })
    .unwrap();
}

fn list(m: &LificMcp, user: &models::AuthUser, input: ListCommentsInput) -> String {
    as_user(user, || m.list_comments(Parameters(input)))
}

fn since(identifier: &str, since: &str) -> ListCommentsInput {
    ListCommentsInput {
        identifier: identifier.into(),
        since: Some(since.into()),
        ..Default::default()
    }
}

fn issue(m: &LificMcp, user: &models::AuthUser, project: &str, title: &str) {
    let out = as_user(user, || {
        m.create_issue(Parameters(CreateIssueInput {
            project: Some(project.into()),
            title: title.into(),
            ..Default::default()
        }))
    });
    assert!(out.contains(title), "{out}");
}

#[track_caller]
fn assert_in_order(text: &str, needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        from += text[from..]
            .find(needle)
            .unwrap_or_else(|| panic!("expected {needle:?} after byte {from} in: {text}"));
    }
}

#[test]
fn since_reads_a_thread_forward_and_includes_its_own_second() {
    let (m, _admin, lead, _maintainer, viewer, _non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Refund twice");
    say(&m, &lead, "MEM-1", "2026-01-01 10:00:00", "Long ago");
    say(
        &m,
        &lead,
        "MEM-1",
        "2026-01-01 12:00:00",
        "The last one read",
    );
    say(&m, &viewer, "MEM-1", "2026-01-01 12:00:00", "Same second");
    say(
        &m,
        &lead,
        "MEM-1",
        "2026-01-01 12:00:05",
        "Later\nwith more",
    );

    // The time of the last comment an agent read: another written in that
    // second comes back too.
    let out = list(&m, &viewer, since("MEM-1", "2026-01-01 12:00:00"));
    assert!(
        out.starts_with("3 comment(s) on MEM-1 since 2026-01-01 12:00:00 UTC:\n"),
        "{out}"
    );
    assert_in_order(
        &out,
        &["The last one read", "Same second", "Later\nwith more"],
    );
    assert!(!out.contains("Long ago"), "{out}");

    let newest = list(
        &m,
        &viewer,
        ListCommentsInput {
            order: Some("desc".into()),
            ..since("MEM-1", "2026-01-01")
        },
    );
    assert_in_order(&newest, &["Later", "Same second", "Long ago"]);

    // An offset is converted: 14:00:03 in +02:00 is 12:00:03 UTC.
    let out = list(&m, &viewer, since("MEM-1", "2026-01-01T14:00:03+02:00"));
    assert!(out.starts_with("1 comment(s) on MEM-1 since"), "{out}");
    assert_eq!(
        list(&m, &viewer, since("MEM-1", "2026-01-02")),
        "No comments on MEM-1 since 2026-01-02 00:00:00 UTC."
    );
}

#[test]
fn a_project_lists_the_comments_on_all_its_issues_and_pages() {
    let (m, admin, lead, _maintainer, viewer, _non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Refund twice");
    issue(&m, &lead, "MEM", "Ledger export");
    as_user(&lead, || {
        m.create_page(Parameters(CreatePageInput {
            project: Some("MEM".into()),
            title: "Runbook".into(),
            ..Default::default()
        }))
    });
    as_user(&admin, || {
        m.manage_resource(Parameters(ManageResourceInput {
            action: "create".into(),
            resource_type: "project".into(),
            name: Some("Other".into()),
            identifier: Some("OTH".into()),
            ..Default::default()
        }))
    });
    issue(&m, &admin, "OTH", "Elsewhere");
    say(&m, &lead, "MEM-2", "2026-01-01 09:00:00", "Before");
    say(&m, &lead, "MEM-2", "2026-01-01 12:00:01", "On the export");
    say(&m, &admin, "OTH-1", "2026-01-01 12:00:02", "Not ours");
    say(
        &m,
        &viewer,
        "MEM-DOC-1",
        "2026-01-01 12:00:03",
        "On the page",
    );
    say(&m, &lead, "MEM-1", "2026-01-01 12:00:04", "On the refund");

    let out = list(&m, &viewer, since("mem", "2026-01-01T12:00:00Z"));
    assert!(
        out.starts_with("3 comment(s) in MEM since 2026-01-01 12:00:00 UTC:\n"),
        "{out}"
    );
    assert_in_order(
        &out,
        &[
            " on MEM-2 (Ledger export) (seq: ",
            "On the export",
            " on MEM-DOC-1 (Runbook) (seq: ",
            "On the page",
            " on MEM-1 (Refund twice) (seq: ",
            "On the refund",
        ],
    );
    assert!(!out.contains("Not ours"), "{out}");

    // Without a time it is a list like any other: newest first.
    let all = list(
        &m,
        &viewer,
        ListCommentsInput {
            identifier: "MEM".into(),
            ..Default::default()
        },
    );
    assert!(all.starts_with("4 comment(s) in MEM:\n"), "{all}");
    assert_in_order(&all, &["On the refund", "On the page", "Before"]);

    let by_viewer = list(
        &m,
        &viewer,
        ListCommentsInput {
            author: Some(viewer.username.clone()),
            ..since("MEM", "2026-01-01")
        },
    );
    assert!(by_viewer.starts_with("1 comment(s) in MEM"), "{by_viewer}");
    assert!(by_viewer.contains("On the page"), "{by_viewer}");
}

#[test]
fn a_project_leaves_out_deleted_comments_and_those_on_deleted_issues() {
    let (m, _admin, lead, _maintainer, viewer, _non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Stays");
    issue(&m, &lead, "MEM", "Goes");
    say(&m, &lead, "MEM-1", "2026-01-01 12:00:00", "Kept");
    say(&m, &lead, "MEM-1", "2026-01-01 12:00:01", "Taken back");
    m.write(|conn| {
        let id = conn.query_row("SELECT MAX(id) FROM comments", [], |row| row.get(0))?;
        queries::comments::delete_comment(conn, id)
    })
    .unwrap();
    say(&m, &lead, "MEM-2", "2026-01-01 12:00:02", "On what goes");
    m.write(|conn| {
        let id = queries::resolve_identifier(conn, "MEM-2")?;
        queries::delete_issue(conn, id)
    })
    .unwrap();

    let out = list(&m, &viewer, since("MEM", "2026-01-01"));
    assert!(out.starts_with("1 comment(s) in MEM since"), "{out}");
    assert!(out.contains("Kept"), "{out}");
}

#[test]
fn a_long_catch_up_continues_where_the_page_ended() {
    let (m, _admin, lead, _maintainer, viewer, _non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Busy");
    for second in 1..=3 {
        say(
            &m,
            &lead,
            "MEM-1",
            &format!("2026-01-01 12:00:0{second}"),
            &format!("number {second}"),
        );
    }

    let page = |offset| ListCommentsInput {
        limit: Some(2),
        offset: Some(offset),
        ..since("MEM", "2026-01-01")
    };
    let first = list(&m, &viewer, page(0));
    assert!(
        first.starts_with(
            "Showing 2 oldest of 3 comment(s) in MEM since 2026-01-01 00:00:00 UTC:\n"
        ),
        "{first}"
    );
    assert!(
        first.contains(
            "... 1 more comment(s): call again with the same since/kind/author/order/limit and offset=2"
        ),
        "{first}"
    );
    let second = list(&m, &viewer, page(2));
    assert!(
        second.starts_with(
            "Showing comments 3-3 of 3 in MEM since 2026-01-01 00:00:00 UTC (oldest first):\n"
        ),
        "{second}"
    );
    assert_in_order(&second, &["number 3"]);
    assert!(!second.contains("more comment(s)"), "{second}");
}

#[test]
fn a_project_needs_read_access_like_its_issues() {
    let (m, _admin, lead, _maintainer, _viewer, non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Private");
    say(&m, &lead, "MEM-1", "2026-01-01 12:00:00", "Not for you");

    for identifier in ["MEM", "MEM-1"] {
        let out = list(&m, &non_member, since(identifier, "2026-01-01"));
        assert!(out.starts_with("Error"), "{identifier}: {out}");
        assert!(!out.contains("Not for you"), "{identifier}: {out}");
        assert!(!out.contains("Private"), "{identifier}: {out}");
    }
}

#[test]
fn a_bad_time_or_identifier_says_what_is_wrong() {
    let (m, _admin, lead, _maintainer, viewer, _non_member, _project, _guard) =
        setup_membership_mcp();
    issue(&m, &lead, "MEM", "Here");

    let out = list(&m, &viewer, since("MEM", "last tuesday"));
    assert!(out.contains("invalid since 'last tuesday'"), "{out}");
    let out = list(&m, &viewer, since("NOPE", "2026-01-01"));
    assert!(
        out.contains("'NOPE' is not a known issue, page, or project identifier"),
        "{out}"
    );
    let out = list(&m, &viewer, since("MEM-99", "2026-01-01"));
    assert!(out.contains("MEM-99"), "{out}");
    assert!(!out.contains("or project identifier"), "{out}");
}
