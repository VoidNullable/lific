//! MCP Features and Milestones (LIF-506, LIF-507, LIF-527, LIF-528, LIF-530).
//!
//! Each test walks one issue's proof through the tools an agent calls, and
//! checks the standalone path stays as it was: an issue is filed and closed
//! with no feature, milestone or check anywhere in sight.

use rmcp::handler::server::wrapper::Parameters;

use super::super::tests::{mcp, seed_project, setup_membership_mcp};
use super::*;

fn ok(text: String) -> String {
    assert!(!text.starts_with("Error"), "unexpected failure: {text}");
    text
}

fn err(text: String) -> String {
    assert!(text.starts_with("Error"), "expected a failure: {text}");
    text
}

/// File an issue and return its identifier.
fn issue(m: &LificMcp, project: &str, title: &str, module: Option<&str>) -> String {
    let created = ok(m.create_issue(Parameters(CreateIssueInput {
        project: Some(project.into()),
        title: title.into(),
        module: module.map(Into::into),
        ..Default::default()
    })));
    created
        .strip_prefix("Created ")
        .and_then(|rest| rest.split(':').next())
        .unwrap_or_else(|| panic!("no identifier in {created}"))
        .to_string()
}

fn set_status(m: &LificMcp, identifier: &str, status: &str) {
    ok(m.update_issue(Parameters(UpdateIssueInput {
        identifier: identifier.into(),
        status: Some(status.into()),
        ..Default::default()
    })));
}

fn module(m: &LificMcp, project: &str, name: &str) {
    ok(m.manage_resource(Parameters(ManageResourceInput {
        resource_type: "module".into(),
        action: "create".into(),
        project: Some(project.into()),
        name: Some(name.into()),
        ..Default::default()
    })));
}

fn step(title: &str, issue: Option<&str>, steps: Vec<PlanStepInput>) -> PlanStepInput {
    PlanStepInput {
        title: title.into(),
        issue: issue.map(Into::into),
        steps: (!steps.is_empty()).then_some(steps),
        ..Default::default()
    }
}

fn plan(m: &LificMcp, project: &str, title: &str, steps: Vec<PlanStepInput>) {
    ok(m.create_plan(Parameters(CreatePlanInput {
        project: Some(project.into()),
        title: title.into(),
        steps: Some(steps),
        ..Default::default()
    })));
}

fn set_plan_status(m: &LificMcp, plan: &str, status: &str) {
    ok(m.update_plan_step(Parameters(UpdatePlanStepInput {
        plan: plan.into(),
        status: Some(status.into()),
        ..Default::default()
    })));
}

fn feature(m: &LificMcp, input: ManageFeatureInput) -> String {
    m.manage_feature(Parameters(input))
}

fn milestone(m: &LificMcp, action: &str, identifier: &str, edit: ManageMilestoneInput) -> String {
    m.manage_milestone(Parameters(ManageMilestoneInput {
        action: action.into(),
        identifier: (!identifier.is_empty()).then(|| identifier.into()),
        ..edit
    }))
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn get_feature(m: &LificMcp, identifier: &str) -> String {
    m.get_feature(Parameters(GetFeatureInput {
        identifier: identifier.into(),
    }))
}

fn get_milestone(m: &LificMcp, identifier: &str) -> String {
    m.get_milestone(Parameters(GetMilestoneInput {
        identifier: identifier.into(),
        plan: None,
    }))
}

fn get_issue(m: &LificMcp, identifier: &str) -> String {
    ok(m.get_issue(Parameters(GetIssueInput {
        identifier: identifier.into(),
        include_comments: Some("none".into()),
        ..Default::default()
    })))
}

fn briefing(m: &LificMcp, project: &str) -> outputs::StructuredReply {
    m.get_briefing(Parameters(GetBriefingInput {
        project: Some(project.into()),
        ..Default::default()
    }))
}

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

/// The line of `text` that starts with `prefix`.
fn line<'a>(text: &'a str, prefix: &str) -> &'a str {
    text.lines()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starting {prefix:?} in:\n{text}"))
}

// ── LIF-506 ──────────────────────────────────────────────────

#[test]
fn feature_edits_keep_only_the_callers_current_attachments() {
    let (m, _admin, _lead, maintainer, viewer, _outsider, project, _guard) = setup_membership_mcp();
    let upload = |user| {
        queries::attachments::create_attachment(
            &m.db.write().unwrap(),
            &"ef".repeat(32),
            "notes.txt",
            "text/plain",
            17,
            Some(user),
        )
        .unwrap()
        .id
    };
    let first = upload(maintainer.id);
    let second = upload(maintainer.id);
    let other = upload(viewer.id);
    let linked = |id| queries::attachments::feature_project_ids(&m.db.read().unwrap(), id).unwrap();
    as_user(&maintainer, || {
        ok(feature(
            &m,
            ManageFeatureInput {
                action: "create".into(),
                project: Some("MEM".into()),
                title: Some("Refunds".into()),
                description: Some(format!("[notes](/api/attachments/{first})")),
                ..Default::default()
            },
        ))
    });
    assert_eq!(linked(first), [project]);
    as_user(&maintainer, || {
        ok(feature(
            &m,
            ManageFeatureInput {
                action: "update".into(),
                identifier: Some("MEM-FEAT-1".into()),
                description: Some(format!(
                    "[new](/api/attachments/{second}) [unowned](/api/attachments/{other})"
                )),
                ..Default::default()
            },
        ))
    });
    assert!(linked(first).is_empty());
    assert_eq!(linked(second), [project]);
    assert!(linked(other).is_empty());
}

#[test]
fn a_feature_keeps_its_plans_and_linked_work_across_plans_without_moving_issues() {
    let (m, _guard) = mcp();
    seed_project(&m, "Shop", "SHOP");
    module(&m, "SHOP", "Billing");
    module(&m, "SHOP", "Email");

    // A standalone issue is filed and closed with neither record in sight.
    let spelling = issue(&m, "SHOP", "Fix the spelling of Refund", Some("Billing"));
    set_status(&m, &spelling, "done");
    let read = get_issue(&m, &spelling);
    assert!(
        !read.contains("Features:") && !read.contains("Milestones:"),
        "{read}"
    );

    let retry = issue(
        &m,
        "SHOP",
        "Retrying a refund after a timeout can pay twice",
        Some("Billing"),
    );
    let email = issue(&m, "SHOP", "Refund email repeats the amount", Some("Email"));
    plan(
        &m,
        "SHOP",
        "Make refund retries safe",
        vec![
            step(
                "Service",
                None,
                vec![step("Save request ID", Some(&retry), vec![])],
            ),
            step("Verify the ledger", None, vec![]),
        ],
    );

    let refunds = ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("SHOP".into()),
            title: Some("Refunds".into()),
            emoji: Some("🪙".into()),
            description: Some("Customers return all or part of a payment.".into()),
            module: Some("Billing".into()),
            ..Default::default()
        },
    ));
    assert!(refunds.starts_with("Created SHOP-FEAT-1"), "{refunds}");
    assert!(
        refunds.contains("Icon: 🪙 | Home module: Billing"),
        "{refunds}"
    );
    assert!(!refunds.contains("Customers return"), "{refunds}");
    assert!(get_feature(&m, "SHOP-FEAT-1").contains("Icon: 🪙"));
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "update".into(),
            identifier: Some("SHOP-FEAT-1".into()),
            emoji: Some(String::new()),
            ..Default::default()
        },
    ));
    assert!(!get_feature(&m, "SHOP-FEAT-1").contains("Icon:"));
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("SHOP".into()),
            title: Some("Receipts".into()),
            module: Some("Billing".into()),
            plans: Some(strings(&["SHOP-PLAN-1"])),
            ..Default::default()
        },
    ));
    let linked = ok(feature(
        &m,
        ManageFeatureInput {
            action: "link".into(),
            identifier: Some("shop-feat-1".into()),
            issues: Some(vec![retry.clone()]),
            plans: Some(strings(&["SHOP-PLAN-1"])),
            ..Default::default()
        },
    ));
    assert!(
        linked.starts_with(&format!("Linked {retry}, SHOP-PLAN-1 to SHOP-FEAT-1")),
        "{linked}"
    );
    assert!(linked.contains("1 issues (1 open) | 1 plans"), "{linked}");
    assert!(
        !linked.contains("Issues:") && !linked.contains("Plans:"),
        "{linked}"
    );

    // Finish the plan, then a second plan and an email issue join Refunds.
    set_status(&m, &retry, "done");
    set_plan_status(&m, "SHOP-PLAN-1", "done");
    plan(
        &m,
        "SHOP",
        "Refund receipts",
        vec![step("Draft", None, vec![])],
    );
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "link".into(),
            identifier: Some("SHOP-FEAT-1".into()),
            issues: Some(vec![email.clone()]),
            plans: Some(strings(&["SHOP-PLAN-2"])),
            ..Default::default()
        },
    ));

    let read = ok(get_feature(&m, "SHOP-FEAT-1"));
    assert!(
        read.contains("Customers return all or part of a payment."),
        "{read}"
    );
    assert!(read.starts_with("SHOP-FEAT-1 — Refunds"), "{read}");
    assert!(read.contains("Home module: Billing"), "{read}");
    assert!(read.contains("SHOP-PLAN-1 | done"), "{read}");
    assert!(read.contains("SHOP-PLAN-2 | active"), "{read}");
    assert!(read.contains(&format!("{retry} | done")), "{read}");
    assert!(
        line(&read, &format!("- {email}")).ends_with("module Email"),
        "{read}"
    );
    assert!(
        !read.contains("Milestones:"),
        "no milestone is needed: {read}"
    );

    let receipts = ok(get_feature(&m, "SHOP-FEAT-2"));
    assert!(receipts.contains("SHOP-PLAN-1"), "{receipts}");
    assert!(!receipts.contains("SHOP-PLAN-2"), "{receipts}");
    assert!(!receipts.contains("Issues:"), "{receipts}");

    // The email issue keeps its module and names the feature.
    let read = get_issue(&m, &email);
    assert!(read.contains("Module: Email"), "{read}");
    assert!(read.contains("Features: SHOP-FEAT-1 Refunds"), "{read}");

    // Repeats are harmless and unlinks name what the agent passed.
    let again = ok(feature(
        &m,
        ManageFeatureInput {
            action: "link".into(),
            identifier: Some("SHOP-FEAT-1".into()),
            issues: Some(vec![retry.clone()]),
            ..Default::default()
        },
    ));
    assert!(
        again.starts_with(&format!("Nothing changed; already linked: {retry}")),
        "{again}"
    );
    let missing = err(feature(
        &m,
        ManageFeatureInput {
            action: "unlink".into(),
            identifier: Some("SHOP-FEAT-2".into()),
            issues: Some(vec![email.clone()]),
            ..Default::default()
        },
    ));
    assert!(
        missing.contains(&format!("{email} is not linked to SHOP-FEAT-2")),
        "{missing}"
    );

    let listed = m.list_resources(Parameters(ListResourcesInput {
        resource_type: "feature".into(),
        project: Some("SHOP".into()),
        ..Default::default()
    }));
    assert!(listed.text.starts_with("2 features:"), "{}", listed.text);
    assert!(
        listed
            .text
            .contains("SHOP-FEAT-1 | active | Refunds | 2 issues (1 open), 2 plans"),
        "{}",
        listed.text
    );

    // Linking leaves a readable trail on the issue.
    let activity = ok(m.get_activity(Parameters(GetActivityInput {
        identifier: email.clone(),
        ..Default::default()
    })));
    assert!(
        activity.contains(&format!("SHOP-FEAT-1 +issue {email}")),
        "{activity}"
    );
}

#[test]
fn a_feature_refuses_work_from_another_project_and_can_be_deleted() {
    let (m, _guard) = mcp();
    seed_project(&m, "Shop", "SHOP");
    seed_project(&m, "Other", "OTH");
    let foreign = issue(&m, "OTH", "Elsewhere", None);
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("SHOP".into()),
            title: Some("Refunds".into()),
            ..Default::default()
        },
    ));
    let refused = err(feature(
        &m,
        ManageFeatureInput {
            action: "link".into(),
            identifier: Some("SHOP-FEAT-1".into()),
            issues: Some(vec![foreign]),
            ..Default::default()
        },
    ));
    assert!(refused.contains("another project"), "{refused}");
    let deleted = ok(m.delete(Parameters(DeleteInput {
        resource_type: "feature".into(),
        identifier: "SHOP-FEAT-1".into(),
        ..Default::default()
    })));
    assert!(
        deleted.starts_with("Deleted feature SHOP-FEAT-1"),
        "{deleted}"
    );
    assert!(get_feature(&m, "SHOP-FEAT-1").contains("not found"));
}

// ── LIF-507 ──────────────────────────────────────────────────

#[test]
fn a_milestone_takes_its_baseline_once_and_counts_shared_work_once() {
    let (m, _guard) = mcp();
    seed_project(&m, "Pilot", "PIL");
    let started = issue(&m, "PIL", "Save the request ID", None);
    let leaving = issue(&m, "PIL", "Old retry banner", None);
    let shared = issue(&m, "PIL", "Reuse the ID after a timeout", None);
    // Work starts before the milestone is activated.
    set_status(&m, &started, "active");

    let created = ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("PIL".into()),
            title: Some("Refunds pilot".into()),
            goal: Some("Ten pilot stores refund safely".into()),
            issues: Some(vec![started.clone(), leaving.clone(), shared.clone()]),
            ..Default::default()
        },
    ));
    assert!(
        created.starts_with("Created PIL-MS-1 (planned)"),
        "{created}"
    );
    assert!(
        created.contains(&format!(
            "Added to PIL-MS-1: {started}, {leaving}, {shared}"
        )),
        "{created}"
    );
    let planned = ok(get_milestone(&m, "PIL-MS-1"));
    assert!(planned.contains("no baseline until activated"), "{planned}");
    assert!(!planned.contains("Baseline"), "{planned}");

    let activated = ok(milestone(&m, "activate", "PIL-MS-1", Default::default()));
    assert!(activated.starts_with("Activated PIL-MS-1"), "{activated}");
    let again = err(milestone(&m, "activate", "PIL-MS-1", Default::default()));
    assert!(
        again.contains("Conflict"),
        "a second baseline is refused: {again}"
    );

    let extra = issue(&m, "PIL", "Pilot store list", None);
    ok(milestone(
        &m,
        "add",
        "PIL-MS-1",
        ManageMilestoneInput {
            issues: Some(vec![extra.clone()]),
            ..Default::default()
        },
    ));
    set_status(&m, &leaving, "done");
    let removed = ok(milestone(
        &m,
        "remove",
        "PIL-MS-1",
        ManageMilestoneInput {
            issues: Some(vec![leaving.clone()]),
            ..Default::default()
        },
    ));
    assert!(
        removed.contains(&format!("Removed from PIL-MS-1: {leaving}")),
        "{removed}"
    );
    let read = ok(get_milestone(&m, "PIL-MS-1"));
    assert_eq!(
        line(&read, "Work:"),
        "Work: 3 in scope: 0 done, 3 open (0 blocked), 0 cancelled. Baseline 3: +1 added, -1 removed (not delivered), 0 delivered.",
    );
    assert!(
        read.contains(&format!(
            "- {leaving} Old retry banner (was backlog, now done)"
        )),
        "{read}"
    );
    assert!(
        line(&read, &format!("- {extra}")).contains("| added"),
        "{read}"
    );

    // A shared plan reaches an issue already picked: counted once.
    let new_step = issue(&m, "PIL", "Simulate a lost reply", None);
    plan(
        &m,
        "PIL",
        "Make refund retries safe",
        vec![
            step("Reuse", Some(&shared), vec![]),
            step("Simulate", Some(&new_step), vec![]),
        ],
    );
    let added = ok(milestone(
        &m,
        "add",
        "PIL-MS-1",
        ManageMilestoneInput {
            plans: Some(strings(&["PIL-PLAN-1"])),
            ..Default::default()
        },
    ));
    assert!(
        added.contains(&format!("Added to PIL-MS-1: {new_step}")),
        "{added}"
    );
    let read = ok(get_milestone(&m, "PIL-MS-1"));
    assert!(
        line(&read, "Work:").starts_with("Work: 4 in scope"),
        "{read}"
    );
    assert!(
        line(&read, &format!("- {shared}")).ends_with("| baseline | via direct, PIL-PLAN-1"),
        "{read}"
    );

    // An exploratory step added later stays out of the commitment.
    let exploratory = issue(&m, "PIL", "Try a different provider", None);
    ok(m.update_plan_step(Parameters(UpdatePlanStepInput {
        plan: "PIL-PLAN-1".into(),
        add_child_title: Some("Explore".into()),
        add_child_issue: Some(exploratory.clone()),
        ..Default::default()
    })));
    let repeated = ok(milestone(
        &m,
        "add",
        "PIL-MS-1",
        ManageMilestoneInput {
            plans: Some(strings(&["PIL-PLAN-1"])),
            ..Default::default()
        },
    ));
    assert!(repeated.contains("already linked"), "{repeated}");
    assert!(
        repeated.contains("Scope of PIL-MS-1 unchanged"),
        "{repeated}"
    );
    let read = ok(get_milestone(&m, "PIL-MS-1"));
    assert!(!read.contains(&format!("- {exploratory} ")), "{read}");

    // The preview shows what the plan offers and what is already in.
    let read = ok(m.get_milestone(Parameters(GetMilestoneInput {
        identifier: "PIL-MS-1".into(),
        plan: Some("PIL-PLAN-1".into()),
    })));
    let preview = &read[read.find("\nPIL-PLAN-1 ").expect("a preview") + 1..];
    assert!(
        preview.contains("PIL-PLAN-1 Make refund retries safe (active), already linked:"),
        "{preview}"
    );
    assert!(
        line(preview, &format!("- {shared} ")).ends_with("already in scope"),
        "{preview}"
    );
    assert!(
        !line(preview, &format!("- {exploratory} ")).contains("in scope"),
        "{preview}"
    );

    // A project can keep using plans alone.
    let listed = m.list_resources(Parameters(ListResourcesInput {
        resource_type: "milestone".into(),
        project: Some("PIL".into()),
        ..Default::default()
    }));
    assert!(
        listed
            .text
            .contains("PIL-MS-1 | active | Refunds pilot | 0/4 done, 4 open")
    );
}

#[test]
fn choosing_from_a_plan_or_feature_takes_only_the_named_issues() {
    let (m, _guard) = mcp();
    seed_project(&m, "Pick", "PCK");
    let first = issue(&m, "PCK", "First", None);
    let second = issue(&m, "PCK", "Second", None);
    plan(
        &m,
        "PCK",
        "Both",
        vec![
            step("One", Some(&first), vec![]),
            step("Two", Some(&second), vec![]),
        ],
    );
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("PCK".into()),
            title: Some("Capability".into()),
            issues: Some(vec![first.clone(), second.clone()]),
            ..Default::default()
        },
    ));
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("PCK".into()),
            title: Some("Goal".into()),
            ..Default::default()
        },
    ));
    let feature_only = ok(milestone(
        &m,
        "add",
        "PCK-MS-1",
        ManageMilestoneInput {
            features: Some(strings(&["PCK-FEAT-1"])),
            ..Default::default()
        },
    ));
    assert!(
        feature_only.contains("none of its issues were added"),
        "{feature_only}"
    );
    assert!(feature_only.contains("Work: 0 in scope"), "{feature_only}");
    let picked = ok(milestone(
        &m,
        "add",
        "PCK-MS-1",
        ManageMilestoneInput {
            plans: Some(strings(&["PCK-PLAN-1"])),
            choose: Some(vec![second.clone()]),
            ..Default::default()
        },
    ));
    assert!(
        picked.contains(&format!("Added to PCK-MS-1: {second}")),
        "{picked}"
    );
    assert!(picked.contains("Work: 1 in scope"), "{picked}");
    let ambiguous = err(milestone(
        &m,
        "add",
        "PCK-MS-1",
        ManageMilestoneInput {
            plans: Some(strings(&["PCK-PLAN-1"])),
            features: Some(strings(&["PCK-FEAT-1"])),
            choose: Some(vec![first]),
            ..Default::default()
        },
    ));
    assert!(
        ambiguous.contains("exactly one plan or feature"),
        "{ambiguous}"
    );
}

#[test]
fn transitions_replay_with_an_op_key_instead_of_conflicting() {
    let (m, _guard) = mcp();
    seed_project(&m, "Keys", "KEY");
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("KEY".into()),
            title: Some("Goal".into()),
            op_key: Some("create-1".into()),
            ..Default::default()
        },
    ));
    let replayed = ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("KEY".into()),
            title: Some("Goal".into()),
            op_key: Some("create-1".into()),
            ..Default::default()
        },
    ));
    assert!(replayed.starts_with("Replayed op_key"), "{replayed}");
    let activate = || {
        milestone(
            &m,
            "activate",
            "KEY-MS-1",
            ManageMilestoneInput {
                op_key: Some("activate-1".into()),
                ..Default::default()
            },
        )
    };
    let first = ok(activate());
    let second = ok(activate());
    assert!(second.starts_with("Replayed op_key"), "{second}");
    assert!(
        second.ends_with(&first),
        "the first answer comes back: {second}"
    );
    assert!(get_milestone(&m, "KEY-MS-2").contains("not found"));
}

fn check_count(m: &LificMcp) -> i64 {
    m.read(|conn| {
        Ok(
            conn.query_row("SELECT COUNT(*) FROM milestone_checks", [], |row| {
                row.get(0)
            })?,
        )
    })
    .unwrap()
}

fn add_check(m: &LificMcp, identifier: &str, title: &str, op_key: &str) -> String {
    milestone(
        m,
        "add_check",
        identifier,
        ManageMilestoneInput {
            title: Some(title.into()),
            op_key: Some(op_key.into()),
            ..Default::default()
        },
    )
}

/// The remote proxy keys every `manage_milestone` call and retries one whose
/// reply was lost, so a check added twice under one key must be written once.
#[test]
fn a_retried_add_check_replays_and_a_changed_one_under_the_same_key_is_refused() {
    let (m, _guard) = mcp();
    seed_project(&m, "Keys", "KEY");
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("KEY".into()),
            title: Some("Goal".into()),
            ..Default::default()
        },
    ));

    let first = ok(add_check(&m, "KEY-MS-1", "Replay works", "check-1"));
    assert!(first.starts_with("Added check KEY-MS-1-C1"), "{first}");
    let second = ok(add_check(&m, "KEY-MS-1", "Replay works", "check-1"));
    assert!(second.starts_with("Replayed op_key"), "{second}");
    assert!(
        second.ends_with(&first),
        "the first answer comes back: {second}"
    );
    assert_eq!(check_count(&m), 1);

    let refused = err(add_check(&m, "KEY-MS-1", "Something else", "check-1"));
    assert!(refused.contains("different request"), "{refused}");
    assert_eq!(check_count(&m), 1, "a refused key writes nothing");

    // A key belongs to one operation: reusing it to activate is refused too.
    let reused = err(milestone(
        &m,
        "activate",
        "KEY-MS-1",
        ManageMilestoneInput {
            op_key: Some("check-1".into()),
            ..Default::default()
        },
    ));
    assert!(reused.contains("different request"), "{reused}");

    let next = ok(add_check(&m, "KEY-MS-1", "Something else", "check-2"));
    assert!(next.starts_with("Added check KEY-MS-1-C2"), "{next}");
    assert_eq!(check_count(&m), 2);
}

/// A replay needs the role a fresh add_check would. A maintainer removed
/// since the first call gets the refusal, and nobody else's key replays.
#[test]
fn a_retried_add_check_rechecks_the_role_before_replaying() {
    let (m, admin, _lead, maintainer, viewer, _outsider, project, _guard) = setup_membership_mcp();
    as_user(&admin, || {
        ok(milestone(
            &m,
            "create",
            "",
            ManageMilestoneInput {
                project: Some("MEM".into()),
                title: Some("Pilot".into()),
                ..Default::default()
            },
        ))
    });
    let first = as_user(&maintainer, || {
        ok(add_check(&m, "MEM-MS-1", "Secret check", "check"))
    });
    assert!(first.starts_with("Added check MEM-MS-1-C1"), "{first}");

    let viewer_try = as_user(&viewer, || {
        err(add_check(&m, "MEM-MS-1", "Secret check", "check"))
    });
    assert!(viewer_try.contains("Forbidden"), "{viewer_try}");

    queries::members::remove_member(&m.db.write().unwrap(), project, maintainer.id).unwrap();
    let retried = as_user(&maintainer, || {
        err(add_check(&m, "MEM-MS-1", "Secret check", "check"))
    });
    assert!(!retried.contains("Replayed op_key"), "{retried}");
    assert!(!retried.contains("Secret check"), "{retried}");
    assert_eq!(check_count(&m), 1);
}

// ── LIF-527 ──────────────────────────────────────────────────

#[test]
fn a_failed_check_keeps_the_milestone_open_until_it_passes_and_someone_completes_it() {
    let (m, _guard) = mcp();
    seed_project(&m, "Accept", "ACC");
    let save = issue(&m, "ACC", "Save the request ID", None);
    let reuse = issue(&m, "ACC", "Reuse it after a timeout", None);
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("ACC".into()),
            title: Some("Refunds pilot".into()),
            issues: Some(vec![save.clone(), reuse.clone()]),
            ..Default::default()
        },
    ));
    let check = ok(milestone(
        &m,
        "add_check",
        "ACC-MS-1",
        ManageMilestoneInput {
            title: Some("Replay 100 retries per store".into()),
            description: Some("One credit per original request".into()),
            ..Default::default()
        },
    ));
    assert!(check.starts_with("Added check ACC-MS-1-C1"), "{check}");
    ok(milestone(&m, "activate", "ACC-MS-1", Default::default()));
    set_status(&m, &save, "done");
    set_status(&m, &reuse, "done");

    let failed = ok(milestone(
        &m,
        "record",
        "ACC-MS-1",
        ManageMilestoneInput {
            check: Some("C1".into()),
            result: Some("failed".into()),
            note: Some("Store 7 got two credits".into()),
            url: Some("https://ci.example/report/7".into()),
            ..Default::default()
        },
    ));
    assert!(
        failed.starts_with("Recorded failed for ACC-MS-1-C1"),
        "{failed}"
    );
    assert!(
        failed.contains("Work: 2 in scope: 2 done, 0 open"),
        "work progress is shown apart from acceptance: {failed}"
    );
    assert!(
        failed.contains("1 required not passed, so it stays open"),
        "{failed}"
    );

    let refused = err(milestone(&m, "complete", "ACC-MS-1", Default::default()));
    assert!(refused.contains("ACC-MS-1-C1"), "{refused}");

    // A fresh session reads the failure and its evidence back.
    let fresh = LificMcp::new((*m.db).clone());
    let read = ok(get_milestone(&fresh, "acc-ms-1-c1"));
    assert!(
        read.starts_with("ACC-MS-1-C1 — Replay 100 retries per store"),
        "{read}"
    );
    assert!(read.contains("current: failed"), "{read}");
    assert!(
        read.contains("- failed by @admin at 20")
            && read.contains(
                ": Store 7 got two credits | evidence https://ci.example/report/7 (via mcp)"
            ),
        "{read}"
    );

    let passed = ok(milestone(
        &m,
        "record",
        "ACC-MS-1",
        ManageMilestoneInput {
            check: Some("ACC-MS-1-C1".into()),
            result: Some("passed".into()),
            note: Some("All ten stores: one credit each".into()),
            ..Default::default()
        },
    ));
    assert!(
        passed.contains("Status: active"),
        "passing never completes it: {passed}"
    );
    assert!(passed.contains("Completing is explicit"), "{passed}");
    let completed = ok(milestone(&m, "complete", "ACC-MS-1", Default::default()));
    assert!(completed.starts_with("Completed ACC-MS-1"), "{completed}");
    assert!(completed.contains("figures final"), "{completed}");
    let history = ok(get_milestone(&m, "ACC-MS-1-C1"));
    assert!(history.contains("- passed by @admin"), "{history}");
    assert!(history.contains("Store 7 got two credits"), "{history}");

    // Closing a standalone issue still needs no milestone or check.
    let standalone = issue(&m, "ACC", "Fix the receipt typo", None);
    set_status(&m, &standalone, "done");
}

// ── LIF-530 ──────────────────────────────────────────────────

/// The refund pilot: a finished plan, its issues done, and a failed check.
fn refund_pilot(m: &LificMcp) {
    seed_project(m, "Refunds", "REF");
    let save = issue(m, "REF", "Save the request ID", None);
    let reuse = issue(m, "REF", "Reuse it after a timeout", None);
    plan(
        m,
        "REF",
        "Make refund retries safe",
        vec![
            step("Save", Some(&save), vec![]),
            step("Reuse", Some(&reuse), vec![]),
        ],
    );
    ok(milestone(
        m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("REF".into()),
            title: Some("Refunds pilot".into()),
            plans: Some(strings(&["REF-PLAN-1"])),
            ..Default::default()
        },
    ));
    ok(milestone(
        m,
        "add_check",
        "REF-MS-1",
        ManageMilestoneInput {
            title: Some("Replay each accepted refund".into()),
            ..Default::default()
        },
    ));
    ok(milestone(m, "activate", "REF-MS-1", Default::default()));
    set_status(m, &save, "done");
    set_status(m, &reuse, "done");
    set_plan_status(m, "REF-PLAN-1", "done");
    ok(milestone(
        m,
        "record",
        "REF-MS-1",
        ManageMilestoneInput {
            check: Some("C1".into()),
            result: Some("failed".into()),
            note: Some("Store 7 got two credits".into()),
            url: Some("https://ci.example/report/7".into()),
            ..Default::default()
        },
    ));
}

#[test]
fn the_briefing_explains_a_finished_plan_with_a_failed_check_and_its_evidence() {
    let (m, _guard) = mcp();
    refund_pilot(&m);
    let active = issue(&m, "REF", "Partial refunds", None);
    set_status(&m, &active, "active");
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("REF".into()),
            title: Some("Refunds".into()),
            issues: Some(vec![active.clone()]),
            ..Default::default()
        },
    ));

    let reply = briefing(&m, "REF");
    let text = &reply.text;
    assert!(
        text.chars().count() <= super::super::briefing::BUDGET_CHARS,
        "{text}"
    );
    assert!(text.contains("\n## Active milestones (1)\n"), "{text}");
    assert!(
        text.contains(
            "- REF-MS-1 Refunds pilot | work 2/2 done, 0 open | plans REF-PLAN-1 done (2/2 steps) | open until 1 required check passes"
        ),
        "{text}"
    );
    assert!(
        text.contains("- REF-MS-1-C1 Replay each accepted refund: failed by @admin at ")
            && text.contains(": Store 7 got two credits | evidence https://ci.example/report/7"),
        "{text}"
    );
    assert!(
        line(text, &format!("- {active} | active")).ends_with(" | feature REF-FEAT-1 Refunds"),
        "{text}"
    );

    let structured = reply.structured.expect("structured briefing");
    let section = structured["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|section| section["section"] == "milestones")
        .expect("a milestones section");
    assert_eq!(section["items"][0]["kind"], "milestone");
    assert_eq!(section["items"][0]["identifier"], "REF-MS-1");
    assert_eq!(section["items"][1]["kind"], "check");
    assert_eq!(section["items"][1]["status"], "failed");
    let schema = m.tool_output_schema("get_briefing").unwrap();
    outputs::validate(&schema, &structured, "briefing");
}

#[tokio::test]
async fn features_milestones_and_checks_link_to_their_web_pages() {
    let (m, _guard) = mcp();
    refund_pilot(&m);
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("REF".into()),
            title: Some("Refunds".into()),
            ..Default::default()
        },
    ));
    let context = crate::links::IssueLinkContext::parse("https://tracker.example").unwrap();
    let (feature_text, milestone_text, check_text, reply) =
        crate::mcp::with_request_context(None, Some(context), || async {
            (
                get_feature(&m, "REF-FEAT-1"),
                get_milestone(&m, "REF-MS-1"),
                get_milestone(&m, "REF-MS-1-C1"),
                briefing(&m, "REF"),
            )
        })
        .await;

    assert!(
        feature_text
            .starts_with("[REF-FEAT-1](https://tracker.example/REF/features/REF-FEAT-1) — Refunds"),
        "{feature_text}"
    );
    assert!(
        milestone_text.starts_with(
            "[REF-MS-1](https://tracker.example/REF/milestones/REF-MS-1) — Refunds pilot"
        ),
        "{milestone_text}"
    );
    let c1 = "[REF-MS-1-C1](https://tracker.example/REF/milestones/REF-MS-1?check=1)";
    assert!(
        milestone_text.contains(&format!("- {c1} Replay each accepted refund: failed")),
        "{milestone_text}"
    );
    assert!(
        check_text.starts_with(&format!("{c1} — Replay each accepted refund")),
        "{check_text}"
    );
    assert!(
        reply
            .text
            .contains(&format!("- {c1} Replay each accepted refund: failed")),
        "{}",
        reply.text
    );
    let structured = reply.structured.expect("structured briefing");
    let section = structured["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|section| section["section"] == "milestones")
        .expect("a milestones section");
    assert_eq!(
        section["items"][0]["url"],
        "https://tracker.example/REF/milestones/REF-MS-1"
    );
    assert_eq!(
        section["items"][1]["url"],
        "https://tracker.example/REF/milestones/REF-MS-1?check=1"
    );
}

#[test]
fn a_project_with_only_issues_and_plans_gets_no_planning_text() {
    let (m, _guard) = mcp();
    // Another project using both records must not leak into this one.
    refund_pilot(&m);
    seed_project(&m, "Plain", "PLN");
    let first = issue(&m, "PLN", "Fix the refund button", None);
    let second = issue(&m, "PLN", "Add the receipt footer", None);
    set_status(&m, &first, "active");
    plan(
        &m,
        "PLN",
        "Ship receipts",
        vec![step("Footer", Some(&second), vec![])],
    );
    // A planned milestone is not a commitment yet: still nothing to report.
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("PLN".into()),
            title: Some("Maybe later".into()),
            ..Default::default()
        },
    ));

    let reply = briefing(&m, "PLN");
    let lowered = reply.text.to_lowercase();
    assert!(!lowered.contains("milestone"), "{}", reply.text);
    assert!(!lowered.contains("feature"), "{}", reply.text);
    let structured = reply.structured.unwrap();
    let keys: Vec<&str> = structured["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| section["section"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["plans", "workable", "active"], "{}", reply.text);
    let read = get_issue(&m, &first);
    assert!(
        !read.contains("Features:") && !read.contains("Milestones:"),
        "{read}"
    );
}

// ── Access ───────────────────────────────────────────────────

#[test]
fn reads_follow_project_access_and_writes_need_maintainer() {
    let (m, admin, _lead, maintainer, viewer, outsider, _project, _guard) = setup_membership_mcp();
    let mem_issue = as_user(&admin, || {
        seed_project(&m, "Secret", "SEC");
        let hidden = issue(&m, "SEC", "Hidden blocker", None);
        let mine = issue(&m, "MEM", "Pilot work", None);
        ok(m.link_issues(Parameters(LinkIssuesInput {
            source: hidden,
            target: mine.clone(),
            relation_type: "blocks".into(),
            ..Default::default()
        })));
        ok(milestone(
            &m,
            "create",
            "",
            ManageMilestoneInput {
                project: Some("MEM".into()),
                title: Some("Pilot".into()),
                issues: Some(vec![mine.clone()]),
                ..Default::default()
            },
        ));
        ok(milestone(&m, "activate", "MEM-MS-1", Default::default()));
        ok(feature(
            &m,
            ManageFeatureInput {
                action: "create".into(),
                project: Some("MEM".into()),
                title: Some("Refunds".into()),
                ..Default::default()
            },
        ));
        mine
    });

    let read = as_user(&viewer, || ok(get_milestone(&m, "MEM-MS-1")));
    assert!(
        read.contains("Work: 1 in scope: 0 done, 1 open (1 blocked)"),
        "{read}"
    );
    assert!(
        !read.contains("SEC-1"),
        "a hidden blocker is never named: {read}"
    );
    let text = as_user(&viewer, || briefing(&m, "MEM").text);
    assert!(text.contains("## Active milestones (1)"), "{text}");
    assert!(
        text.contains(&format!(
            "{mem_issue} in MEM-MS-1 blocked by 1 in a project you cannot view"
        )),
        "{text}"
    );
    assert!(!text.contains("SEC-1"), "{text}");

    let denied = as_user(&viewer, || {
        err(milestone(&m, "complete", "MEM-MS-1", Default::default()))
    });
    assert!(denied.contains("Forbidden"), "{denied}");
    let denied = as_user(&viewer, || {
        err(feature(
            &m,
            ManageFeatureInput {
                action: "update".into(),
                identifier: Some("MEM-FEAT-1".into()),
                title: Some("Renamed".into()),
                ..Default::default()
            },
        ))
    });
    assert!(denied.contains("Forbidden"), "{denied}");

    for read in [
        as_user(&outsider, || get_feature(&m, "MEM-FEAT-1")),
        as_user(&outsider, || get_milestone(&m, "MEM-MS-1")),
        as_user(&outsider, || {
            m.list_resources(Parameters(ListResourcesInput {
                resource_type: "milestone".into(),
                project: Some("MEM".into()),
                ..Default::default()
            }))
            .text
        }),
    ] {
        assert!(read.contains("Forbidden"), "{read}");
    }

    let renamed = as_user(&maintainer, || {
        ok(feature(
            &m,
            ManageFeatureInput {
                action: "update".into(),
                identifier: Some("MEM-FEAT-1".into()),
                title: Some("Refunds today".into()),
                ..Default::default()
            },
        ))
    });
    assert!(renamed.contains("MEM-FEAT-1 — Refunds today"), "{renamed}");
}

#[test]
fn moving_an_issue_says_which_features_and_milestones_it_left() {
    let (m, _guard) = mcp();
    seed_project(&m, "Shop", "SHOP");
    seed_project(&m, "Other", "OTH");
    let wandering = issue(&m, "SHOP", "Wandering", None);
    ok(feature(
        &m,
        ManageFeatureInput {
            action: "create".into(),
            project: Some("SHOP".into()),
            title: Some("Refunds".into()),
            issues: Some(vec![wandering.clone()]),
            ..Default::default()
        },
    ));
    ok(milestone(
        &m,
        "create",
        "",
        ManageMilestoneInput {
            project: Some("SHOP".into()),
            title: Some("Pilot".into()),
            issues: Some(vec![wandering.clone()]),
            ..Default::default()
        },
    ));
    let moved = ok(m.move_issue(Parameters(MoveIssueInput {
        identifier: wandering,
        project: "OTH".into(),
        ..Default::default()
    })));
    assert!(
        moved.contains("\nUnlinked from features of the old project: SHOP-FEAT-1"),
        "{moved}"
    );
    assert!(
        moved.contains("\nRemoved from milestones of the old project: SHOP-MS-1"),
        "{moved}"
    );
}

// ── LIF-528 ──────────────────────────────────────────────────

/// The draft in "When an Issue is enough", measured with o200k_base: 157
/// tokens against the 183 it replaces. A tokenizer is not a dependency, so
/// this holds the character count the measurement was taken at.
#[test]
fn instructions_teach_the_four_records_once_within_the_old_cost() {
    let instructions = crate::mcp::SERVER_INSTRUCTIONS;
    assert!(instructions.len() <= 760, "{} chars", instructions.len());
    for clue in [
        "One issue per change (prevent duplicate refunds).",
        "Plans organize steps across sessions",
        "Optional: features track lasting capabilities (refunds)",
        "milestones track agreed outcomes (pilot: 100 retries, one refund)",
        "Reuse existing records.",
    ] {
        assert_eq!(instructions.matches(clue).count(), 1, "{clue}");
    }
    // The example lives only here: tools and briefings never repeat it.
    let (m, _guard) = mcp();
    refund_pilot(&m);
    let mut surface: Vec<String> = m
        .tool_router
        .list_all()
        .into_iter()
        .map(|tool| serde_json::to_string(&tool).unwrap())
        .collect();
    surface.push(briefing(&m, "REF").text);
    for text in surface {
        assert!(!text.contains("100 retries"), "{text}");
        assert!(!text.contains("prevent duplicate refunds"), "{text}");
    }
}

mod initialize {
    use rmcp::ServiceExt;
    use rmcp::transport::async_rw::AsyncRwTransport;
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn stdio_instructions(server: crate::mcp::LificMcp) -> String {
        let (client, server_end) = tokio::io::duplex(1 << 16);
        let (reader, writer) = tokio::io::split(server_end);
        tokio::spawn(async move {
            if let Ok(running) = server
                .serve(AsyncRwTransport::new_server(reader, writer))
                .await
            {
                let _ = running.waiting().await;
            }
        });
        let (reader, mut input) = tokio::io::split(client);
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "planning", "version": "1"}
            }
        });
        input
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let line = BufReader::new(reader)
            .lines()
            .next_line()
            .await
            .unwrap()
            .unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        response["result"]["instructions"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn stdio_sessions_get_the_example_and_a_bound_one_its_project_note() {
        let unbound = stdio_instructions(crate::mcp::LificMcp::for_stdio(
            crate::db::open_memory().unwrap(),
            None,
        ))
        .await;
        assert_eq!(unbound, crate::mcp::SERVER_INSTRUCTIONS);
        let bound = stdio_instructions(
            crate::mcp::LificMcp::for_stdio(crate::db::open_memory().unwrap(), None)
                .with_bound_project(Some("REF".into())),
        )
        .await;
        assert_eq!(
            bound,
            format!(
                "{}{}",
                crate::mcp::SERVER_INSTRUCTIONS,
                crate::mcp::bound_project_note("REF")
            )
        );
        assert!(bound.contains("milestones track agreed outcomes"));
    }

    #[tokio::test]
    async fn http_sessions_get_the_same_instructions() {
        use axum::body::Body;
        use axum::http::{Method, Request, header};
        use http_body_util::BodyExt;
        use tower::ServiceExt as _;

        let pool = crate::db::open_memory().unwrap();
        let key = crate::auth::create_api_key(&pool, "planning-http", None).unwrap();
        let mut config = crate::config::Config::default();
        config.auth.required = true;
        let app = crate::server::build_app(
            &config,
            pool,
            crate::realtime::RealtimeHub::new(),
            std::sync::Arc::from([]),
        );
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "planning", "version": "1"}
            }
        });
        let request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "localhost")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value["result"]["instructions"],
            crate::mcp::SERVER_INSTRUCTIONS,
            "{value}"
        );
    }
}
