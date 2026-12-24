//! LIF-530: Feature and Milestone context in a briefing.
//!
//! Only what the project actually has: active milestones with the specific
//! outcome or blocker that keeps each open, and the feature or milestone an
//! active issue or plan belongs to. A project using neither gets no section,
//! no heading and no suggestion to start; its briefing reads as before.

use super::*;
use crate::db::queries::{features, milestones};

/// Active milestones described before budgeting.
const MILESTONE_LINES: usize = 3;
/// Unmet required checks named per milestone.
const CHECK_LINES: usize = 3;
/// Blocked in-scope issues named per milestone.
const BLOCKED_LINES: usize = 3;

/// `PRO-PLAN-1 done (3/3 steps)` for each plan work was chosen from.
fn plan_states(milestone: &models::Milestone) -> String {
    milestone
        .plans
        .iter()
        .map(|plan| {
            format!(
                "{} {} ({}/{} steps)",
                plan.identifier, plan.status, plan.done_count, plan.step_count
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn milestone_reference<'a>(
    context: Option<&'a IssueLinkContext>,
    milestone: &'a models::Milestone,
) -> Reference<'a> {
    reference_with_context(
        context,
        ReferenceKind::Milestone(&milestone.identifier, None, &milestone.identifier),
    )
}

/// A check, linked to its Milestone opened at that check.
fn check_reference<'a>(
    context: Option<&'a IssueLinkContext>,
    milestone: &'a models::Milestone,
    check: &'a models::MilestoneCheck,
) -> Reference<'a> {
    reference_with_context(
        context,
        ReferenceKind::Milestone(&milestone.identifier, Some(check.number), &check.identifier),
    )
}

/// The latest result of a check, with its evidence.
fn check_result(check: &models::MilestoneCheck) -> String {
    let mut line = String::new();
    match check.history.first() {
        Some(latest) => {
            let _ = write!(
                line,
                "{}{} at {}",
                latest.result,
                by(latest.verified_by.as_deref()),
                latest.recorded_at.get(..16).unwrap_or(&latest.recorded_at)
            );
            if !latest.note.trim().is_empty() {
                let _ = write!(line, ": {}", title(latest.note.trim()));
            }
            if let Some(url) = &latest.url {
                let _ = write!(line, " | evidence {url}");
            }
            if let Some(file) = &latest.attachment {
                let _ = write!(
                    line,
                    " | evidence {}: get_attachment(attachment_id={})",
                    file.filename, file.id
                );
            }
        }
        None => line.push_str("pending, nothing recorded"),
    }
    line
}

impl LificMcp {
    /// Active milestones, each with what keeps it open: required checks that
    /// have not passed (latest result and evidence) and blocked work.
    pub(super) fn milestones_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
    ) -> Result<Option<Section>, String> {
        let active = self.read(|conn| {
            let headers = milestones::list_milestones(
                conn,
                &models::ListMilestonesQuery {
                    project_id: Some(project_id),
                    status: Some("active".into()),
                    ..Default::default()
                },
            )?;
            let shown = headers
                .iter()
                .take(MILESTONE_LINES)
                .map(|header| milestones::get_milestone(conn, header.id))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((headers.len(), shown))
        })?;
        let (count, shown) = active;
        if count == 0 {
            return Ok(None);
        }
        // A blocker in a project the caller cannot see is counted, never
        // named, as in the blocked section.
        let visible: Option<HashSet<i64>> = visible_project_ids_mcp(&self.db)?;
        let mut lines = Vec::new();
        let mut items = Vec::new();
        for milestone in &shown {
            let figures = &milestone.figures;
            let mut line = format!(
                "work {}/{} done, {} open",
                figures.delivered, figures.scope, figures.open
            );
            if figures.blocked > 0 {
                let _ = write!(line, " ({} blocked)", figures.blocked);
            }
            if figures.removed > 0 || figures.added > 0 {
                let _ = write!(
                    line,
                    " | since activation +{} -{}",
                    figures.added, figures.removed
                );
            }
            if !milestone.plans.is_empty() {
                let _ = write!(line, " | plans {}", plan_states(milestone));
            }
            if let Some(target) = &milestone.target_date {
                let _ = write!(line, " | target {target}");
            }
            let blocking = milestone.check_summary.blocking;
            if blocking > 0 {
                let _ = write!(
                    line,
                    " | open until {blocking} required check{} pass{}",
                    if blocking == 1 { "" } else { "s" },
                    if blocking == 1 { "es" } else { "" }
                );
            } else if milestone.can_complete && figures.open == 0 {
                line.push_str(
                    " | work done and no check blocks; completing is explicit (manage_milestone action='complete')",
                );
            }
            let reference = milestone_reference(context, milestone);
            lines.push(format!("{reference} {} | {line}", title(&milestone.title)));
            items.push(outputs::BriefingItem {
                detail: Some(line),
                ..item(
                    "milestone",
                    Some(reference),
                    &milestone.identifier,
                    Some(&milestone.title),
                    Some(&milestone.status),
                )
            });

            // Failed before pending: the failure is the news.
            let mut unmet: Vec<&models::MilestoneCheck> = milestone
                .checks
                .iter()
                .filter(|check| check.required && check.result != "passed")
                .collect();
            unmet.sort_by_key(|check| (check.result != "failed", check.number));
            for check in unmet.iter().take(CHECK_LINES) {
                let reference = check_reference(context, milestone, check);
                let result = check_result(check);
                lines.push(format!("{reference} {}: {result}", title(&check.title)));
                items.push(outputs::BriefingItem {
                    detail: Some(result),
                    ..item(
                        "check",
                        Some(reference),
                        &check.identifier,
                        Some(&check.title),
                        Some(&check.result),
                    )
                });
            }

            for issue in milestone
                .issues
                .iter()
                .filter(|issue| !issue.blocked_by.is_empty() && !is_closed(&issue.status))
                .take(BLOCKED_LINES)
            {
                let mut named = Vec::new();
                let mut hidden = 0;
                for blocker in &issue.blocked_by {
                    if visible
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&blocker.project_id))
                    {
                        named.push(format!(
                            "{} ({})",
                            issue_reference(context, &blocker.identifier),
                            blocker.status
                        ));
                    } else {
                        hidden += 1;
                    }
                }
                if hidden > 0 {
                    named.push(format!("{hidden} in a project you cannot view"));
                }
                let reference = issue_reference(context, &issue.identifier);
                lines.push(format!(
                    "{} in {} blocked by {}",
                    reference,
                    milestone.identifier,
                    named.join(", ")
                ));
                items.push(outputs::BriefingItem {
                    blocked_by: named,
                    detail: Some(format!("in {}", milestone.identifier)),
                    ..item(
                        "issue",
                        Some(reference),
                        &issue.identifier,
                        Some(&issue.title),
                        Some(&issue.status),
                    )
                });
            }
        }
        let more = match shown.as_slice() {
            [only] if count == 1 => format!("get_milestone(identifier='{}')", only.identifier),
            _ => format!(
                "list_resources(resource_type='milestone', project='{ident}', status='active')"
            ),
        };
        let total = lines.len() + count.saturating_sub(shown.len());
        Ok(Some(Section {
            key: "milestones",
            heading: format!("Active milestones ({count})"),
            summary: None,
            lines,
            items,
            total,
            total_is_floor: false,
            more,
        }))
    }

    /// ` | feature PRO-FEAT-1 Refunds | milestone PRO-MS-1` for an issue
    /// that belongs to either, empty for every other issue.
    pub(super) fn issue_tracking_suffix(&self, issue_id: i64) -> Result<String, String> {
        self.read(|conn| {
            let mut suffix = String::new();
            for feature in features::list_features(
                conn,
                &models::ListFeaturesQuery {
                    issue_id: Some(issue_id),
                    status: Some("active".into()),
                    ..Default::default()
                },
            )? {
                let _ = write!(
                    suffix,
                    " | feature {} {}",
                    feature.identifier,
                    title(&feature.title)
                );
            }
            for milestone in milestones::list_milestones(
                conn,
                &models::ListMilestonesQuery {
                    issue_id: Some(issue_id),
                    ..Default::default()
                },
            )? {
                if matches!(milestone.status.as_str(), "planned" | "active") {
                    let _ = write!(
                        suffix,
                        " | milestone {} ({})",
                        milestone.identifier, milestone.status
                    );
                }
            }
            Ok(suffix)
        })
    }

    /// ` | feature PRO-FEAT-1 Refunds` for a plan linked to a feature.
    pub(super) fn plan_feature_suffix(&self, plan_id: i64) -> Result<String, String> {
        self.read(|conn| {
            let linked = features::list_features(
                conn,
                &models::ListFeaturesQuery {
                    plan_id: Some(plan_id),
                    status: Some("active".into()),
                    ..Default::default()
                },
            )?;
            let mut suffix = String::new();
            for feature in &linked {
                let _ = write!(
                    suffix,
                    " | feature {} {}",
                    feature.identifier,
                    title(&feature.title)
                );
            }
            Ok(suffix)
        })
    }
}
