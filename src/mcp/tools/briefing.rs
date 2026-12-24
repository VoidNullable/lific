//! LIF-483: `get_briefing`, one call to resume work on a project.
//!
//! Agents were rebuilding "where are we" from four or five reads at the start
//! of every session (search, a canon page, list_issues, modules, plans, the
//! board). The briefing assembles the same answer from live records in one
//! bounded response. Nothing is stored and nothing is summarized by a model:
//! every line is a row that exists right now.
//!
//! Each section is capped on its own, omitted when empty, and says what it
//! left out and which call shows the rest. A final pass trims the longest
//! sections until the whole response fits [`BUDGET_CHARS`].

use std::collections::HashSet;

use super::*;

mod human_queue;
mod planning;

/// The whole response stays under this many characters, notes included.
pub(super) const BUDGET_CHARS: usize = 6_000;
/// Lines per issue section before budgeting.
const ISSUE_LINES: usize = 8;
const PLAN_LINES: usize = 5;
/// Lines per kind of change (closed, created, moved, pages).
const CHANGE_LINES_PER_KIND: usize = 5;
const RECENT_PAGES: i64 = 3;
/// LIF-524: the conventions page prints up to this many characters, on top
/// of [`BUDGET_CHARS`]; a longer page ends with a `get_page` pointer.
pub(super) const CONVENTIONS_CHARS: usize = 4_000;
const MAX_NAMED_PAGES: usize = 10;
const TITLE_CHARS: usize = 80;
/// How many rows a section reads to count what it does not show.
const SCAN_LIMIT: i64 = 100;
/// LIF-495: lines per kind in the triage section (idle plans, empty modules).
const TRIAGE_LINES_PER_KIND: usize = 3;
/// A plan with no activity for this many days is listed for triage.
const IDLE_PLAN_DAYS: i64 = 30;

/// One bounded block of the briefing.
struct Section {
    /// The section's stable name in the structured result (LIF-563).
    key: &'static str,
    heading: String,
    summary: Option<String>,
    lines: Vec<String>,
    /// What each line names, in line order: the structured form of `lines`.
    items: Vec<outputs::BriefingItem>,
    /// Items that exist, shown or not. Budgeting pops lines, never this.
    total: usize,
    /// `total` is a floor: the scan stopped at [`SCAN_LIMIT`].
    total_is_floor: bool,
    /// The call that shows everything this section trimmed.
    more: String,
}

impl Section {
    fn render(&self, output: &mut String) -> fmt::Result {
        writeln!(output, "\n## {}", self.heading)?;
        if let Some(summary) = &self.summary {
            writeln!(output, "{summary}")?;
        }
        for line in &self.lines {
            writeln!(output, "- {line}")?;
        }
        self.omitted()
            .map_or(Ok(()), |omitted| writeln!(output, "({omitted})"))
    }

    /// What was left out and the call that shows it, `None` when nothing was.
    fn omitted(&self) -> Option<String> {
        let omitted = self.total.saturating_sub(self.lines.len());
        match (omitted, self.total_is_floor) {
            (0, false) => None,
            (omitted, false) => Some(format!("+{omitted} more: {}", self.more)),
            (omitted, true) => Some(format!("+{omitted} or more: {}", self.more)),
        }
    }

    /// The structured form (LIF-563): the items of the lines that were kept,
    /// and what the text says around them. The heading is left out where the
    /// section's key and total say the same.
    fn structured(&self) -> outputs::BriefingSection {
        let heading =
            matches!(self.key, "changes" | "milestones" | "pages").then_some(self.heading.as_str());
        let note = heading
            .into_iter()
            .chain(self.summary.as_deref())
            .collect::<Vec<_>>()
            .join(". ");
        outputs::BriefingSection {
            section: self.key.to_string(),
            total: i64::try_from(self.total).unwrap_or(i64::MAX),
            note: some_text(note),
            items: self.items.iter().take(self.lines.len()).cloned().collect(),
            more: self.omitted(),
        }
    }
}

/// `None` for an empty string, so its field is left out.
fn some_text(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// Render the header, the conventions page and the sections, then pop lines
/// from the longest section (the later one on a tie) until the response fits
/// the budget. The conventions page is never trimmed by this pass and does
/// not count against [`BUDGET_CHARS`]: it carries its own cap.
fn fit_to_budget(
    header: &str,
    conventions: &str,
    sections: &mut [Section],
) -> Result<String, String> {
    let budget = BUDGET_CHARS + conventions.chars().count();
    loop {
        let output = try_render(|output| {
            output.push_str(header);
            output.push_str(conventions);
            sections
                .iter()
                .try_for_each(|section| section.render(output))
        })
        .map_err(|error| format!("failed to format briefing: {error}"))?;
        if output.chars().count() <= budget {
            return Ok(output);
        }
        let Some(longest) = sections
            .iter_mut()
            .filter(|section| !section.lines.is_empty())
            .max_by_key(|section| section.lines.len())
        else {
            return Ok(output);
        };
        longest.lines.pop();
        longest.items.truncate(longest.lines.len());
    }
}

/// LIF-524: the conventions page as the briefing prints it, `None` when the
/// project has none or it is turned off or empty: those cost nothing.
struct ConventionsBlock {
    heading: String,
    /// The page's own text, cut to [`CONVENTIONS_CHARS`].
    rules: String,
    /// How to read the rest of a page that was cut.
    cut: Option<String>,
    item: outputs::BriefingItem,
}

/// What the conventions page is for, said before its text.
const CONVENTIONS_NOTE: &str = "The rules for working with this project's issues, pages and plans. Follow them in this tracker.";

impl ConventionsBlock {
    fn text(&self) -> String {
        let mut text = format!(
            "\n## {}\n{CONVENTIONS_NOTE}\n\n{}\n",
            self.heading, self.rules
        );
        if let Some(cut) = &self.cut {
            let _ = writeln!(text, "({cut})");
        }
        text
    }

    /// The first structured section. The page's text is on its item, apart
    /// from the note, so an agent can tell which words are the project's.
    fn structured(&self) -> outputs::BriefingSection {
        outputs::BriefingSection {
            section: "conventions".into(),
            total: 1,
            note: Some(CONVENTIONS_NOTE.into()),
            items: vec![outputs::BriefingItem {
                text: Some(self.rules.clone()),
                ..self.item.clone()
            }],
            more: self.cut.clone(),
        }
    }
}

fn conventions_block(
    context: Option<&IssueLinkContext>,
    ident: &str,
    page: &models::Page,
) -> Option<ConventionsBlock> {
    let content = page.content.trim();
    if !page.conventions_enabled || content.is_empty() {
        return None;
    }
    let reference = page_reference(context, page);
    let total = content.chars().count();
    let shown = if total > CONVENTIONS_CHARS {
        // Cut at the last line break inside the cap, so a rule is never
        // printed half-way through.
        let cap = content
            .char_indices()
            .nth(CONVENTIONS_CHARS)
            .map_or(content.len(), |(index, _)| index);
        let cut = content[..cap].rfind('\n').unwrap_or(cap);
        content[..cut].trim_end()
    } else {
        content
    };
    let heading = format!("Conventions for {ident} ({reference})");
    let mut rules = String::new();
    // The page's own headings sit one level below this one.
    let mut fenced = false;
    for line in shown.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with('#') {
            rules.push('#');
        }
        rules.push_str(line);
        rules.push('\n');
    }
    let cut = (shown.len() < content.len()).then(|| {
        format!(
            "Showing {} of {total} characters. Read the rest with get_page(identifier='{}').",
            shown.chars().count(),
            page.identifier
        )
    });
    rules.truncate(rules.trim_end().len());
    Some(ConventionsBlock {
        heading,
        rules,
        cut,
        item: item(
            "page",
            Some(reference),
            &page.identifier,
            Some(&page.title),
            None,
        ),
    })
}

/// A briefing item naming `identifier`, linked as its line links it. An item
/// about an issue has no URL of its own: the briefing gives the pattern once.
fn item(
    kind: &str,
    reference: Option<Reference<'_>>,
    identifier: &str,
    title: Option<&str>,
    status: Option<&str>,
) -> outputs::BriefingItem {
    outputs::BriefingItem {
        kind: (kind != "issue").then(|| kind.to_string()),
        identifier: Some(identifier.to_string()),
        title: title.map(str::to_string),
        status: status.map(str::to_string),
        url: reference
            .filter(|reference| !matches!(reference.kind, ReferenceKind::Issue(_)))
            .and_then(|reference| reference.url()),
        ..Default::default()
    }
}

/// LIF-534: the `list_issues` call that selects exactly the available
/// section's issues, in its order.
fn available_query(ident: &str) -> String {
    format!(
        "list_issues(project='{ident}', status='todo', assignee='none', workable=true, order_by='priority')"
    )
}

fn issue_items(
    context: Option<&IssueLinkContext>,
    issues: &[models::Issue],
) -> Vec<outputs::BriefingItem> {
    issues
        .iter()
        .map(|issue| issue_item(context, issue))
        .collect()
}

/// An issue's item, with its assignment in the form `update_issue` takes
/// (LIF-534): `["human"]` for any person, or usernames.
fn issue_item(context: Option<&IssueLinkContext>, issue: &models::Issue) -> outputs::BriefingItem {
    outputs::BriefingItem {
        priority: Some(issue.priority.to_string()),
        assignees: assignee_names(issue),
        claimed_by: issue.claim.as_ref().map(models::IssueClaim::describe),
        ..item(
            "issue",
            Some(issue_reference(context, &issue.identifier)),
            &issue.identifier,
            Some(&issue.title),
            Some(&issue.status.to_string()),
        )
    }
}

fn title(value: &str) -> TruncatedValue<'_> {
    truncate_value(value, TITLE_CHARS)
}

fn issue_line(context: Option<&IssueLinkContext>, issue: &models::Issue) -> String {
    issue_line_for(context, issue, None)
}

/// [`issue_line`] with who the issue is for after its title (LIF-534).
fn issue_line_for(
    context: Option<&IssueLinkContext>,
    issue: &models::Issue,
    assignment: Option<&str>,
) -> String {
    let mut line = format!(
        "{} | {} | {} | {}",
        issue_reference(context, &issue.identifier),
        issue.status,
        issue.priority,
        title(&issue.title)
    );
    if let Some(assignment) = assignment {
        let _ = write!(line, " | {assignment}");
    }
    // LIF-525: who is on it right now.
    if let Some(claim) = &issue.claim {
        let _ = write!(line, " | claimed by {}", claim.describe());
    }
    line
}

/// An issue's line and item with how long it has gone untouched (LIF-492),
/// then `suffix`.
fn idle_entry(
    context: Option<&IssueLinkContext>,
    issue: &models::Issue,
    now: DateTime<Utc>,
    suffix: &str,
) -> (String, outputs::BriefingItem) {
    let mut detail = queries::stale::idle_for(&issue.updated_at, now)
        .map(|idle| format!(" | idle {}", queries::stale::short_age(idle)))
        .unwrap_or_default();
    detail.push_str(suffix);
    (
        issue_line(context, issue) + &detail,
        outputs::BriefingItem {
            detail: detail_text(&detail),
            ..issue_item(context, issue)
        },
    )
}

/// The end of a line as an item's `detail`, without the separator before it.
fn detail_text(tail: &str) -> Option<String> {
    some_text(tail.trim_start_matches([' ', ',', '|', ':']).to_string())
}

/// The first open step in tree order, descending into its first open child,
/// so the answer is the concrete thing to do next rather than its parent.
fn next_open_step(steps: &[models::PlanStepNode]) -> Option<&models::PlanStepNode> {
    let step = steps.iter().find(|step| !step.done)?;
    Some(next_open_step(&step.children).unwrap_or(step))
}

/// A heading count: `100+` when the scan stopped before the end.
fn count(total: usize, total_is_floor: bool) -> String {
    if total_is_floor {
        format!("{total}+")
    } else {
        total.to_string()
    }
}

fn is_closed(status: &str) -> bool {
    matches!(status, "done" | "cancelled")
}

/// What a change section is measured from, for its heading and the
/// `get_activity` call that lists everything.
#[derive(Clone, Copy)]
enum ChangeSpan<'a> {
    /// An explicit `since`, stored UTC form.
    Timestamp(&'a str),
    /// `since='last'`: the caller's previous briefing, taken at this time.
    LastBriefing(&'a str),
}

impl<'a> ChangeSpan<'a> {
    fn describe(self) -> String {
        match self {
            Self::Timestamp(since) => format!("{since} UTC"),
            Self::LastBriefing(at) => format!("your last briefing ({at} UTC)"),
        }
    }

    fn timestamp(self) -> &'a str {
        match self {
            Self::Timestamp(at) | Self::LastBriefing(at) => at,
        }
    }
}

/// ` by @name` for a change with a known author, empty for system writes.
fn by(actor: Option<&str>) -> String {
    actor.map(|name| format!(" by @{name}")).unwrap_or_default()
}

impl LificMcp {
    pub(super) fn get_briefing_inner(
        &self,
        input: GetBriefingInput,
        log: &mut ReadLog,
    ) -> Result<(String, outputs::Briefing), String> {
        self.get_briefing_at(input, Utc::now(), log)
    }

    /// [`Self::get_briefing_inner`] with the clock passed in, so a test can
    /// pin the moment the briefing is taken.
    fn get_briefing_at(
        &self,
        input: GetBriefingInput,
        now: DateTime<Utc>,
        log: &mut ReadLog,
    ) -> Result<(String, outputs::Briefing), String> {
        if let Some(nudge) = self.no_projects_nudge() {
            let structured = outputs::Briefing {
                note: Some(nudge.clone()),
                ..Default::default()
            };
            return Ok((nudge, structured));
        }
        let resume = input
            .since
            .as_deref()
            .is_some_and(|since| since.trim().eq_ignore_ascii_case("last"));
        let since = input
            .since
            .as_deref()
            .filter(|_| !resume)
            .map(queries::activity::normalize_since)
            .transpose()
            .map_err(|error| error.to_string())?;
        let project = {
            let pid = resolve_project(
                &*self.read_conn()?,
                self.project_or_bound(input.project.as_deref())?,
            )?;
            require_role_mcp(&self.db, pid, models::Role::Viewer)?;
            queries::get_project(&*self.read_conn()?, pid).map_err(|error| error.to_string())?
        };
        log.scope(Some(project.id));
        let context = current_issue_link_context().map(|links| links.for_issue_rows());
        let context = context.as_ref();
        let ident = project.identifier.as_str();

        // LIF-490: the caller's cursor is their own (a bot key's is separate
        // from its owner's), read before this briefing replaces it. Changes
        // are reported up to `upto`, the position stored for next time, so
        // nothing is reported twice or skipped between two briefings.
        let caller = crate::mcp::current_identity(&self.db).map(|identity| identity.user.id);
        let (upto, previous) = self.read(|conn| {
            let upto = queries::briefing::latest_audit_id(conn)?;
            let previous = match (resume, caller) {
                (true, Some(user)) => queries::briefing::get_cursor(conn, user, project.id)?,
                _ => None,
            };
            Ok((upto, previous))
        })?;
        let at = now.format("%Y-%m-%d %H:%M:%S").to_string();
        // One line each, printed under the header.
        let mut notes: Vec<String> = Vec::new();
        // LIF-524: the project's conventions page leads the briefing. A
        // project that never had one gets a one-line nudge instead.
        let (conventions_page, conventions_hint) = self.read(|conn| {
            Ok((
                queries::conventions_page(conn, project.id)?,
                queries::conventions_hint_due(conn, project.id)?,
            ))
        })?;
        let conventions = conventions_page
            .as_ref()
            .and_then(|page| conventions_block(context, ident, page));
        if conventions_hint {
            notes.push("No conventions page yet. Ask the user how agents should work here, then add one with manage_resource, or set conventions='none' to stop this reminder.".into());
        }

        let window = match (&since, &previous) {
            (Some(since), _) => Some((
                ChangeSpan::Timestamp(since),
                self.read(|conn| queries::briefing::window_since_timestamp(conn, since, upto))?,
            )),
            (None, Some(cursor)) => Some((
                ChangeSpan::LastBriefing(&cursor.briefed_at),
                queries::briefing::ChangeWindow {
                    after: cursor.audit_id,
                    upto,
                },
            )),
            (None, None) => {
                if resume {
                    notes.push(format!(
                        "No earlier briefing of {ident} for you to resume from; the next since='last' starts here."
                    ));
                }
                None
            }
        };
        let changes = match window {
            Some((span, window)) => {
                let section = self.changes_section(context, project.id, ident, span, window)?;
                if section.is_none() {
                    notes.push(format!("No changes since {}.", span.describe()));
                }
                section
            }
            None => None,
        };
        // Pages say whether they changed since the cursor, read by timestamp.
        let since = since.or_else(|| previous.map(|cursor| cursor.briefed_at));
        let plans = self.plans_section(context, project.id, ident)?;
        // LIF-530: only when the project has an active milestone.
        let milestones = self.milestones_section(context, project.id, ident)?;
        let blocked = self.blocked_section(context, project.id, ident)?;
        // LIF-484: waits that still hold are named in `blocked`. A date wait
        // whose window has arrived no longer blocks, so without this section
        // the follow-up it asks for would hide among workable issues.
        let due = self.due_section(context, project.id, ident)?;
        // LIF-534: what an agent may take unasked, then the rest of the
        // workable issues with who each is for.
        let available = self.available_section(context, project.id, ident)?;
        let workable = self.workable_section(context, project.id, ident, available.is_none())?;
        let pages = self.pages_section(
            context,
            project.id,
            ident,
            since.as_deref(),
            input.pages.as_deref().unwrap_or_default(),
        )?;
        // LIF-492: active issues split at the stale cutoff, so a claim nobody
        // has touched in days reads as abandoned rather than in progress.
        let stale_days = self.read(queries::settings::get)?.stale_active_days;
        let cutoff = queries::stale::cutoff(now, stale_days);
        let active = self.active_section(context, project.id, ident, now, &cutoff)?;
        let stale = self.stale_section(context, project.id, ident, now, &cutoff, stale_days)?;

        // LIF-491: what only a person can do leads, from every visible project.
        let human_queue = self.human_queue_section(context)?;

        // LIF-495: last, so the judgment calls follow the work itself.
        let triage = self.triage_section(context, project.id, ident, now)?;

        let mut sections: Vec<Section> = [
            changes, plans, milestones, due, blocked, available, workable, pages, active, stale,
            triage,
        ]
        .into_iter()
        .flatten()
        .collect();
        if sections.is_empty() {
            notes.push("Nothing is planned, active, blocked or workable.".into());
        }
        if let Some(queue) = human_queue {
            sections.insert(0, queue);
        }
        let mut header = format!(
            "{} briefing at {at} UTC. Resume later with since='last'.\n",
            project_reference(context, ident),
        );
        if let Some(links) = context {
            header.push_str(&links.issue_links_note([format!("{ident}-1").as_str()]));
        }
        for note in &notes {
            let _ = writeln!(header, "{note}");
        }
        let output = fit_to_budget(
            &header,
            &conventions
                .as_ref()
                .map_or_else(String::new, ConventionsBlock::text),
            &mut sections,
        )?;
        let structured = outputs::Briefing {
            project: Some(ident.to_string()),
            at: Some(at),
            note: some_text(notes.join(" ")),
            links: context.map(|links| links.row_patterns(["issue"])),
            sections: conventions
                .as_ref()
                .map(ConventionsBlock::structured)
                .into_iter()
                .chain(sections.iter().map(Section::structured))
                .collect(),
        };
        // Saved only once the briefing is built, so a failed one leaves the
        // previous cursor and its changes are reported next time.
        if let Some(user) = caller {
            self.write(|conn| queries::briefing::save_cursor(conn, user, project.id, upto))?;
        }
        Ok((output, structured))
    }

    fn changes_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        span: ChangeSpan<'_>,
        window: queries::briefing::ChangeWindow,
    ) -> Result<Option<Section>, String> {
        let (created, moves, pages, comments) = self.read(|conn| {
            Ok((
                queries::briefing::issues_created_in(conn, project_id, window)?,
                queries::briefing::status_moves_in(conn, project_id, window)?,
                queries::briefing::pages_edited_in(conn, project_id, window)?,
                queries::briefing::comments_added_in(conn, project_id, window)?,
            ))
        })?;
        let (closed, moved): (Vec<_>, Vec<_>) =
            moves.into_iter().partition(|change| is_closed(&change.to));
        let total = created.len() + closed.len() + moved.len() + pages.len() + comments.len();
        if total == 0 {
            return Ok(None);
        }

        let mut entries = Vec::new();
        entries.extend(closed.iter().take(CHANGE_LINES_PER_KIND).map(|change| {
            let reference = issue_reference(context, &change.identifier);
            let by = by(change.actor.as_deref());
            (
                format!(
                    "closed {reference} ({}){by} | {}",
                    change.to,
                    title(&change.title)
                ),
                outputs::BriefingItem {
                    detail: Some(format!("closed{by}")),
                    ..item(
                        "issue",
                        Some(reference),
                        &change.identifier,
                        Some(&change.title),
                        Some(&change.to),
                    )
                },
            )
        }));
        entries.extend(created.iter().take(CHANGE_LINES_PER_KIND).map(|issue| {
            let reference = issue_reference(context, &issue.identifier);
            let by = by(issue.actor.as_deref());
            (
                format!(
                    "new {reference} | {} | {} | {}{by}",
                    issue.status,
                    issue.priority,
                    title(&issue.title),
                ),
                outputs::BriefingItem {
                    priority: Some(issue.priority.to_string()),
                    detail: Some(format!("new{by}")),
                    ..item(
                        "issue",
                        Some(reference),
                        &issue.identifier,
                        Some(&issue.title),
                        Some(&issue.status.to_string()),
                    )
                },
            )
        }));
        entries.extend(moved.iter().take(CHANGE_LINES_PER_KIND).map(|change| {
            let reference = issue_reference(context, &change.identifier);
            let step = format!(
                "{} -> {}{}",
                change.from,
                change.to,
                by(change.actor.as_deref())
            );
            (
                format!("moved {reference} {step} | {}", title(&change.title)),
                outputs::BriefingItem {
                    detail: Some(format!("moved {step}")),
                    ..item(
                        "issue",
                        Some(reference),
                        &change.identifier,
                        Some(&change.title),
                        Some(&change.to),
                    )
                },
            )
        }));
        entries.extend(pages.iter().take(CHANGE_LINES_PER_KIND).map(|page| {
            let reference =
                reference_with_context(context, ReferenceKind::Page(&page.identifier, page.id));
            let tail = format!(
                "{}{}",
                if page.new { " (new)" } else { "" },
                by(page.actor.as_deref())
            );
            (
                format!("page {reference} {}{tail}", title(&page.title)),
                outputs::BriefingItem {
                    detail: detail_text(&tail),
                    ..item(
                        "page",
                        Some(reference),
                        &page.identifier,
                        Some(&page.title),
                        None,
                    )
                },
            )
        }));
        entries.extend(comments.iter().take(CHANGE_LINES_PER_KIND).map(|comment| {
            let reference = match comment.page_id {
                Some(page_id) => {
                    reference_with_context(context, ReferenceKind::Page(&comment.parent, page_id))
                }
                None => issue_reference(context, &comment.parent),
            };
            let tail = format!(
                "{}: {}",
                by(comment.actor.as_deref()),
                title(&comment.preview)
            );
            (
                format!("comment on {reference}{tail}"),
                outputs::BriefingItem {
                    detail: detail_text(&tail),
                    ..item("comment", Some(reference), &comment.parent, None, None)
                },
            )
        }));
        let (lines, items) = entries.into_iter().unzip();

        let since = format!("{}Z", span.timestamp().replace(' ', "T"));
        // The lines below show how each comment begins. Nothing else in a
        // briefing says how to read the rest of all of them.
        let read_comments = if comments.is_empty() {
            String::new()
        } else {
            format!(", in full: list_comments(identifier='{ident}', since='{since}')")
        };
        Ok(Some(Section {
            key: "changes",
            items,
            heading: format!("Since {}", span.describe()),
            summary: Some(format!(
                "Issues created {}, closed {}, otherwise moved {}. Pages edited {}. Comments {}{read_comments}.",
                created.len(),
                closed.len(),
                moved.len(),
                pages.len(),
                comments.len()
            )),
            lines,
            total,
            total_is_floor: false,
            more: format!("get_activity(identifier='{ident}', since='{since}')"),
        }))
    }

    fn plans_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
    ) -> Result<Option<Section>, String> {
        let (plans, shown) = self.read(|conn| {
            let plans = queries::plans::list_plans(
                conn,
                &models::ListPlansQuery {
                    project_id: Some(project_id),
                    status: Some("active".into()),
                    limit: Some(SCAN_LIMIT),
                    ..Default::default()
                },
            )?;
            // Each plan with the project of its next step's linked issue: a
            // step can mirror an issue in another project, and that project
            // decides whether the identifier may be shown.
            let shown = plans
                .iter()
                .take(PLAN_LINES)
                .map(|plan| {
                    let plan = queries::plans::get_plan(conn, plan.id)?;
                    // A deleted issue has no identifier to hide; it is not an
                    // error for the briefing.
                    let linked_project = next_open_step(&plan.steps)
                        .filter(|step| step.issue_identifier.is_some())
                        .and_then(|step| step.issue_id)
                        .and_then(|issue_id| queries::get_issue(conn, issue_id).ok())
                        .map(|issue| issue.project_id);
                    Ok((plan, linked_project))
                })
                .collect::<Result<Vec<_>, crate::error::LificError>>()?;
            Ok((plans, shown))
        })?;
        if plans.is_empty() {
            return Ok(None);
        }
        let visible: Option<HashSet<i64>> = visible_project_ids_mcp(&self.db)?;
        // LIF-530: the feature a plan changes, when it is linked to one.
        let feature_suffixes = shown
            .iter()
            .map(|(plan, _)| self.plan_feature_suffix(plan.id))
            .collect::<Result<Vec<_>, _>>()?;
        let (lines, items) = shown
            .iter()
            .enumerate()
            .map(|(index, (plan, linked_project))| {
                let reference = plan_reference(context, plan);
                let progress = format!("{}/{} done", plan.done_count, plan.step_count);
                let mut tail = String::new();
                match next_open_step(&plan.steps) {
                    Some(step) => {
                        let _ = write!(tail, ", next: #{} {}", step.id, title(&step.title));
                        if let Some(issue) = &step.issue_identifier {
                            // Named only when its project is visible, like a
                            // blocker in `blocked_section`.
                            let shown = linked_project.is_some_and(|project| {
                                visible.as_ref().is_none_or(|ids| ids.contains(&project))
                            });
                            if shown {
                                let _ = write!(tail, " [{}]", issue_reference(context, issue));
                            } else {
                                tail.push_str(" [an issue in a project you cannot view]");
                            }
                        }
                    }
                    None if plan.step_count > 0 => tail.push_str(", all steps done"),
                    None => tail.push_str(", no steps yet"),
                }
                tail.push_str(&feature_suffixes[index]);
                (
                    format!("{reference} {} ({progress}){tail}", title(&plan.title)),
                    outputs::BriefingItem {
                        detail: Some(progress + &tail),
                        ..item(
                            "plan",
                            Some(reference),
                            &plan.identifier,
                            Some(&plan.title),
                            None,
                        )
                    },
                )
            })
            .unzip();
        Ok(Some(Section {
            key: "plans",
            items,
            heading: format!(
                "Active plans ({})",
                count(plans.len(), plans.len() as i64 >= SCAN_LIMIT)
            ),
            summary: None,
            lines,
            total: plans.len(),
            total_is_floor: plans.len() as i64 >= SCAN_LIMIT,
            more: format!("list_resources(resource_type='plan', project='{ident}')"),
        }))
    }

    /// Issues in `project_id` matching `query`, priority first, as
    /// `(shown, total, total_is_floor)`. Every exclusion belongs in `query`
    /// (`exclude_statuses` included) so it applies before the scan limit:
    /// filtering after the read let excluded rows crowd out eligible ones.
    fn briefing_issues(
        &self,
        project_id: i64,
        query: models::ListIssuesQuery,
    ) -> Result<(Vec<models::Issue>, usize, bool), String> {
        let page = self.read(|conn| {
            queries::list_issues_page(
                conn,
                &models::ListIssuesQuery {
                    project_id: Some(project_id),
                    order_by: Some("priority".into()),
                    limit: Some(SCAN_LIMIT),
                    without_description: true,
                    ..query
                },
            )
        })?;
        let total = page.items.len();
        Ok((
            page.items.into_iter().take(ISSUE_LINES).collect(),
            total,
            page.has_more,
        ))
    }

    fn blocked_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
    ) -> Result<Option<Section>, String> {
        let (issues, total, total_is_floor) = self.briefing_issues(
            project_id,
            models::ListIssuesQuery {
                blocked: Some(true),
                exclude_statuses: vec![models::Status::Done, models::Status::Cancelled],
                ..Default::default()
            },
        )?;
        if issues.is_empty() {
            return Ok(None);
        }
        let ids: Vec<i64> = issues.iter().map(|issue| issue.id).collect();
        let blockers = self.read(|conn| queries::briefing::open_blockers(conn, &ids))?;
        // A blocker in a project the caller cannot see is counted, never named.
        let visible: Option<HashSet<i64>> = visible_project_ids_mcp(&self.db)?;
        let (lines, items) = issues
            .iter()
            .map(|issue| {
                let mut named = Vec::new();
                let mut hidden = 0;
                for blocker in blockers.iter().filter(|b| b.target_id == issue.id) {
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
                let mut line = issue_line(context, issue);
                if !named.is_empty() {
                    let _ = write!(line, "; blocked by {}", named.join(", "));
                }
                // LIF-484: a person or a not-yet-started date window blocks
                // like an issue does, so it is named here too.
                let waits = crate::mcp::waits::sentences(&issue.waits, |wait| {
                    wait.state == models::WaitState::Holding
                });
                for text in &waits {
                    let mut chars = text.chars();
                    let lowered: String = chars
                        .next()
                        .map(|first| first.to_lowercase().chain(chars).collect())
                        .unwrap_or_default();
                    let _ = write!(line, "; {lowered}");
                }
                (
                    line,
                    outputs::BriefingItem {
                        blocked_by: named,
                        waits,
                        ..issue_item(context, issue)
                    },
                )
            })
            .unzip();
        Ok(Some(Section {
            key: "blocked",
            items,
            heading: format!("Blocked ({})", count(total, total_is_floor)),
            summary: None,
            lines,
            total,
            total_is_floor,
            more: format!("list_issues(project='{ident}', blocked=true)"),
        }))
    }

    fn due_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
    ) -> Result<Option<Section>, String> {
        let today = queries::waits::today_text();
        let ids =
            self.read(|conn| queries::briefing::issues_with_due_waits(conn, project_id, &today))?;
        if ids.is_empty() {
            return Ok(None);
        }
        let issues = self.read(|conn| {
            ids.iter()
                .take(ISSUE_LINES)
                .map(|&id| queries::get_issue(conn, id))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let (lines, items) = issues
            .iter()
            .map(|issue| {
                let mut line = issue_line(context, issue);
                let waits = crate::mcp::waits::sentences(&issue.waits, |wait| {
                    wait.state != models::WaitState::Holding
                });
                for wait in &waits {
                    let _ = write!(line, "; {wait}");
                }
                (
                    line,
                    outputs::BriefingItem {
                        waits,
                        ..issue_item(context, issue)
                    },
                )
            })
            .unzip();
        Ok(Some(Section {
            key: "due",
            items,
            heading: format!("Due to check ({})", ids.len()),
            summary: Some(
                "Date waits whose window has arrived. Follow up, then clear the wait with unlink_issues.".into(),
            ),
            lines,
            total: ids.len(),
            total_is_floor: false,
            more: format!("list_issues(project='{ident}'), rows tagged due_since or overdue_since"),
        }))
    }

    /// LIF-534: what an agent may pick up unasked, the committed To Do work
    /// nobody is assigned, with no blocker, holding wait or another worker's
    /// claim. Its own query, so assigned or backlog issues of higher
    /// priority never crowd it out of the briefing.
    fn available_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
    ) -> Result<Option<Section>, String> {
        let (issues, total, total_is_floor) = self.briefing_issues(
            project_id,
            models::ListIssuesQuery {
                workable: Some(true),
                status: Some(models::Status::Todo),
                assignee: Some("none".into()),
                claimant: self.claimant(None),
                ..Default::default()
            },
        )?;
        if issues.is_empty() {
            return Ok(None);
        }
        Ok(Some(Section {
            key: "available",
            items: issue_items(context, &issues),
            heading: format!(
                "Available to pick up ({}), by priority",
                count(total, total_is_floor)
            ),
            summary: Some(format!(
                "To Do, unassigned, unblocked and not claimed by another worker: {}.",
                available_query(ident)
            )),
            lines: issues
                .iter()
                .map(|issue| issue_line(context, issue))
                .collect(),
            total,
            total_is_floor,
            more: "the query above".into(),
        }))
    }

    /// Workable issues that are not [available](Self::available_section):
    /// backlog, or To Do assigned to a person. Together the two sections
    /// hold every workable issue that is not active, each once. Read as two
    /// queries merged by priority, so neither can crowd out the other.
    fn workable_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        nothing_available: bool,
    ) -> Result<Option<Section>, String> {
        // LIF-525: an issue another worker holds is not workable for you.
        let workable = |query: models::ListIssuesQuery| {
            self.briefing_issues(
                project_id,
                models::ListIssuesQuery {
                    workable: Some(true),
                    claimant: self.claimant(None),
                    ..query
                },
            )
        };
        let (backlog, backlog_total, backlog_floor) = workable(models::ListIssuesQuery {
            status: Some(models::Status::Backlog),
            ..Default::default()
        })?;
        let (assigned, assigned_total, assigned_floor) = workable(models::ListIssuesQuery {
            status: Some(models::Status::Todo),
            assignee: Some(queries::assignees::HUMAN.into()),
            ..Default::default()
        })?;
        // The order `briefing_issues` reads in: priority, then sequence.
        let mut issues: Vec<models::Issue> = backlog.into_iter().chain(assigned).collect();
        issues.sort_by_key(|issue| (issue.priority as u8, issue.sequence));
        issues.truncate(ISSUE_LINES);
        if issues.is_empty() {
            return Ok(None);
        }
        let total = backlog_total + assigned_total;
        let total_is_floor = backlog_floor || assigned_floor;
        let mut summary = String::from(
            "Backlog, or To Do assigned to a person: not for an agent to take unasked.",
        );
        if nothing_available {
            summary.push_str(" Nothing is available to pick up.");
        }
        Ok(Some(Section {
            key: "workable",
            items: issue_items(context, &issues),
            heading: format!(
                "Other workable, not yet active ({}), by priority",
                count(total, total_is_floor)
            ),
            summary: Some(summary),
            lines: issues
                .iter()
                .map(|issue| {
                    let assignment =
                        queries::assignees::describe(issue.needs_human, &issue.assignees)
                            .map_or_else(|| "unassigned".to_string(), |who| format!("for {who}"));
                    issue_line_for(context, issue, Some(&assignment))
                })
                .collect(),
            total,
            total_is_floor,
            more: format!("list_issues(project='{ident}', workable=true, order_by='priority')"),
        }))
    }

    fn active_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        now: DateTime<Utc>,
        cutoff: &str,
    ) -> Result<Option<Section>, String> {
        let (issues, total, total_is_floor) = self.briefing_issues(
            project_id,
            models::ListIssuesQuery {
                status: Some(models::Status::Active),
                touched_since: Some(cutoff.to_string()),
                ..Default::default()
            },
        )?;
        if issues.is_empty() {
            return Ok(None);
        }
        // LIF-530: the feature or milestone the work in progress belongs to.
        let (lines, items) = issues
            .iter()
            .map(|issue| {
                let suffix = self.issue_tracking_suffix(issue.id)?;
                Ok(idle_entry(context, issue, now, &suffix))
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .unzip();
        Ok(Some(Section {
            key: "active",
            items,
            heading: format!("Active ({})", count(total, total_is_floor)),
            summary: None,
            lines,
            total,
            total_is_floor,
            more: format!("list_issues(project='{ident}', status='active')"),
        }))
    }

    /// Active issues nobody has touched since `cutoff` (LIF-492).
    fn stale_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        now: DateTime<Utc>,
        cutoff: &str,
        days: i64,
    ) -> Result<Option<Section>, String> {
        let (issues, total, total_is_floor) = self.briefing_issues(
            project_id,
            models::ListIssuesQuery {
                status: Some(models::Status::Active),
                idle_before: Some(cutoff.to_string()),
                ..Default::default()
            },
        )?;
        if issues.is_empty() {
            return Ok(None);
        }
        let (lines, items) = issues
            .iter()
            .map(|issue| idle_entry(context, issue, now, ""))
            .unzip();
        Ok(Some(Section {
            key: "stale",
            items,
            heading: format!("Stale active ({})", count(total, total_is_floor)),
            summary: Some(format!(
                "Active but untouched for {days}+ days. Resume one, or move it back to todo if nobody is on it."
            )),
            lines,
            total,
            total_is_floor,
            more: format!("list_issues(project='{ident}', stale=true)"),
        }))
    }

    /// LIF-495: active plans idle [`IDLE_PLAN_DAYS`] or more and active
    /// modules with no open issue. Neither is broken; each wants a person to
    /// decide whether to finish, archive or close it, so the section lists
    /// them and leaves the call to the reader.
    fn triage_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<Section>, String> {
        let cutoff = (now - chrono::Duration::days(IDLE_PLAN_DAYS))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        let (plans, modules) = self.read(|conn| {
            Ok((
                queries::briefing::idle_plans(conn, project_id, &cutoff)?,
                queries::briefing::modules_without_open_work(conn, project_id)?,
            ))
        })?;
        if plans.is_empty() && modules.is_empty() {
            return Ok(None);
        }

        let mut entries = Vec::new();
        entries.extend(plans.iter().take(TRIAGE_LINES_PER_KIND).map(|plan| {
            let idle_since = plan.last_activity.get(..10).unwrap_or(&plan.last_activity);
            let reference =
                reference_with_context(context, ReferenceKind::Plan(&plan.identifier, plan.id));
            let progress = format!("{}/{} done", plan.done_count, plan.step_count);
            (
                format!(
                    "plan {reference} {} ({progress}), idle since {idle_since}",
                    title(&plan.title),
                ),
                outputs::BriefingItem {
                    detail: Some(format!("{progress}, idle since {idle_since}")),
                    ..item(
                        "plan",
                        Some(reference),
                        &plan.identifier,
                        Some(&plan.title),
                        None,
                    )
                },
            )
        }));
        entries.extend(modules.iter().take(TRIAGE_LINES_PER_KIND).map(|module| {
            let closed = match module.closed_count {
                0 => "no issues".to_string(),
                1 => "1 closed issue".to_string(),
                n => format!("{n} closed issues"),
            };
            let reference = reference_with_context(
                context,
                ReferenceKind::Module(ident, module.id, &module.name),
            );
            (
                format!("module {reference}, {closed}"),
                outputs::BriefingItem {
                    kind: Some("module".into()),
                    title: Some(module.name.clone()),
                    detail: Some(closed),
                    url: reference.url(),
                    ..Default::default()
                },
            )
        }));
        let (lines, items) = entries.into_iter().unzip();

        Ok(Some(Section {
            key: "triage",
            items,
            heading: format!("Needs triage ({})", plans.len() + modules.len()),
            summary: Some(format!(
                "Active plans idle {IDLE_PLAN_DAYS}+ days: {}. Active modules with no open issues: {}. Finish, archive or close each.",
                plans.len(),
                modules.len()
            )),
            lines,
            total: plans.len() + modules.len(),
            total_is_floor: false,
            more: format!(
                "list_resources(resource_type='plan', project='{ident}') and list_resources(resource_type='module', project='{ident}')"
            ),
        }))
    }

    /// Named pages when the caller lists them (each gated like `get_page`),
    /// otherwise the project's most recently updated pages. Metadata only:
    /// bodies stay behind `get_page`.
    fn pages_section(
        &self,
        context: Option<&IssueLinkContext>,
        project_id: i64,
        ident: &str,
        since: Option<&str>,
        named: &[String],
    ) -> Result<Option<Section>, String> {
        let describe = |page: &models::Page| {
            let mut detail = format!("seq {} | {} chars", page.seq, page.content.chars().count());
            match since {
                Some(since) if page.updated_at.as_str() > since => {
                    detail.push_str(" | changed since cursor");
                }
                Some(_) => detail.push_str(" | unchanged since cursor"),
                None => {
                    let _ = write!(detail, " | updated {} UTC", page.updated_at);
                }
            }
            let reference = page_reference(context, page);
            (
                format!("{reference} {} | {detail}", title(&page.title)),
                outputs::BriefingItem {
                    detail: Some(detail),
                    ..item(
                        "page",
                        Some(reference),
                        &page.identifier,
                        Some(&page.title),
                        None,
                    )
                },
            )
        };

        if named.is_empty() {
            let pages = self.read(|conn| {
                queries::list_pages_page(
                    conn,
                    Some(project_id),
                    None,
                    None,
                    None,
                    Some("updated"),
                    Some("desc"),
                    Some(RECENT_PAGES + 1),
                    None,
                )
            })?;
            // The conventions page is either printed above or turned off.
            let pages: Vec<_> = pages
                .items
                .into_iter()
                .filter(|page| !page.conventions)
                .take(RECENT_PAGES as usize)
                .collect();
            if pages.is_empty() {
                return Ok(None);
            }
            let (lines, items) = pages.iter().map(describe).unzip();
            return Ok(Some(Section {
                key: "pages",
                items,
                heading: "Recently updated pages".into(),
                summary: None,
                lines,
                total: pages.len(),
                total_is_floor: false,
                more: format!("list_resources(resource_type='page', project='{ident}')"),
            }));
        }

        let mut seen = HashSet::new();
        let requested: Vec<&str> = named
            .iter()
            .map(|identifier| identifier.trim())
            .filter(|identifier| !identifier.is_empty() && seen.insert(identifier.to_uppercase()))
            .collect();
        let (lines, items) = requested
            .iter()
            .take(MAX_NAMED_PAGES)
            .map(|identifier| {
                // Missing and not visible read the same, so a briefing cannot
                // be used to probe for pages in other projects.
                let page = self
                    .read(|conn| {
                        let id = queries::resolve_page_identifier(conn, identifier)?;
                        queries::get_page(conn, id)
                    })
                    .ok()
                    .filter(|page| {
                        require_page_role_mcp(&self.db, page.project_id, models::Role::Viewer)
                            .is_ok()
                    });
                match page {
                    Some(page) => describe(&page),
                    None => (
                        format!("{identifier}: not found"),
                        outputs::BriefingItem {
                            detail: Some("not found".into()),
                            ..item("page", None, identifier, None, None)
                        },
                    ),
                }
            })
            .unzip();
        Ok(Some(Section {
            key: "pages",
            items,
            heading: "Key pages".into(),
            summary: None,
            lines,
            total: requested.len(),
            total_is_floor: false,
            more: format!("at most {MAX_NAMED_PAGES} named pages per briefing"),
        }))
    }
}

#[cfg(test)]
mod tests;
