import type { InsightWeek, InsightsReport, IssueOutcome } from "../api";
import type { IssueRow, PageRow } from "../sync/types";
import { isUnresolved, PRIORITIES, priorityLabel, STATUSES, statusLabel } from "../issues/grouping";
import { ageLabel, daysSince } from "../issues/importance";
import { describeAssignment } from "../issues/assignees";
import { parseServerTime } from "../planning/shared/milestoneModel";

export const WINDOWS = [4, 12, 26, 52] as const;
export const changes = {
  issue_changes: "Issues",
  page_changes: "Pages",
  comment_changes: "Comments",
  planning_changes: "Planning",
  other_changes: "Other",
};
export type ChangeType = keyof typeof changes;
export const changeTypes = Object.keys(changes) as ChangeType[];
export type Flow = "opened" | "done" | "cancelled";
export const flows: Flow[] = ["opened", "done", "cancelled"];
export type Week = InsightWeek & { opened: number; changes: number };

export function count(n: number, one: string, many = `${one}s`) {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

export function validReport(report: InsightsReport, weeks: number): boolean {
  const d = report?.details;
  return report?.weeks === weeks && !!d && typeof d.through === "string" &&
    Array.isArray(d.weeks) && d.weeks.length === weeks &&
    Array.isArray(d.issues) && d.issues.length === report.status_counts?.total && !!d.work &&
    Array.isArray(report.module_counts) && Array.isArray(report.top_actors) &&
    report.created_per_week?.length === weeks && report.closed_per_week?.length === weeks &&
    Array.isArray(d.outcomes) && Array.isArray(d.pages) && Array.isArray(d.relations) &&
    d.issues.every(i => !isUnresolved(i.status) || !!d.work[i.id]) &&
    d.weeks.every((w, i) => w.week_start === report.created_per_week[i]?.week_start &&
      w.week_start === report.closed_per_week[i]?.week_start &&
      changeTypes.every(key => Number.isFinite(w[key])) &&
      w.done + w.cancelled === report.closed_per_week[i].count);
}

export function timeline(data: InsightsReport): Week[] {
  return data.details.weeks.map((w, i) => ({
    ...w,
    opened: data.created_per_week[i].count,
    changes: changeTypes.reduce((n, key) => n + w[key], 0),
  }));
}

/** Counts of closures and creations are not a reconstruction of historical
 *  open inventory: reopens, removals and project moves affect that too. */
export function flowHeadline(opened: number, done: number, cancelled: number) {
  const closed = done + cancelled;
  if (!opened && !closed) return "No issues opened or closed";
  if (opened === closed) return `${count(opened, "issue")} opened and ${closed.toLocaleString()} closed`;
  if (!closed) return `${count(opened, "issue")} opened, none closed`;
  if (!opened) return `${count(closed, "issue")} closed, none opened`;
  const n = Math.abs(opened - closed);
  const difference = `${n.toLocaleString()} more ${n === 1 ? "issue" : "issues"}`;
  return opened > closed ? `${difference} opened than closed` : `${difference} closed than opened`;
}

// Week boundaries and labels use the server's UTC calendar even when the
// reader's local time is still Sunday.
export function utcDay(iso: string, year = false) {
  const date = new Date(`${iso.slice(0, 10)}T00:00:00Z`);
  return date.toLocaleDateString("en-US", {
    timeZone: "UTC", month: "short", day: "numeric", year: year ? "numeric" : undefined,
  });
}

/** The reader's day for a server timestamp, as the record's own page shows
 *  it. Near a week boundary it can fall outside the UTC week that counts it. */
export function stampDay(ts: string, year = false) {
  return parseServerTime(ts).toLocaleDateString("en-US", {
    month: "short", day: "numeric", year: year ? "numeric" : undefined,
  });
}

/** Whole calendar days from a server timestamp to `now`, in local time. */
function daysAgo(ts: string, now: Date) {
  const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  return Math.max(0, Math.round((midnight(now) - midnight(parseServerTime(ts))) / 86_400_000));
}

export function weekEnd(start: string, through: string) {
  const date = new Date(`${start}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + 6);
  const end = date.toISOString().slice(0, 10);
  return end < through ? end : through;
}

export function period(start: string, end: string) {
  if (start === end) return utcDay(start);
  return `${utcDay(start, start.slice(0, 4) !== end.slice(0, 4))} to ${utcDay(end)}`;
}

/** A record list always carries its own title and context. Missing links
 *  (e.g. an issue removed from scope and moved away) remain plain text. */
export interface RecordRow {
  id: string;
  title: string;
  path?: string;
  status?: string;
  note?: string;
}
export interface Selection {
  title: string;
  note?: string;
  rows: RecordRow[];
}
export type Inspect = (selection: Selection) => void;

export function issueRow(i: Pick<IssueRow, "title" | "identifier" | "status">, note?: string): RecordRow {
  return {
    id: i.identifier, title: i.title, status: i.status, note,
    path: `/${i.identifier.split("-")[0]}/issues/${i.identifier}`,
  };
}

export function pageRow(project: string, page: PageRow): RecordRow {
  return {
    id: page.identifier, title: page.title, path: `/${project}/pages/${page.id}`,
    note: `${statusLabel(page.status)} · Edited ${stampDay(page.updated_at, true)}`,
  };
}

export interface TimedIssue {
  issue: IssueRow;
  seconds: number;
}

export function timeLabel(seconds: number): string {
  if (seconds < 60) return "<1 min";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)}h${minutes % 60 ? ` ${minutes % 60}m` : ""}`;
  return `${(minutes / 1440).toLocaleString(undefined, { maximumFractionDigits: 1 })}d`;
}

/** Linear quartiles, nearest-rank P90. Only the adjusted average uses
 *  the 1.5 IQR fences. Sparse groups still show their actual sample size. */
export function durations(samples: readonly { seconds: number }[]) {
  if (!samples.length) return null;
  const sorted = samples.map(s => s.seconds).sort((a, b) => a - b);
  const quantile = (p: number) => {
    const x = (sorted.length - 1) * p;
    const lo = Math.floor(x);
    return sorted[lo] + (x - lo) * (sorted[Math.ceil(x)] - sorted[lo]);
  };
  const q1 = quantile(0.25), q3 = quantile(0.75);
  const fence = 1.5 * (q3 - q1);
  const middle = sorted.filter(n => n >= q1 - fence && n <= q3 + fence);
  return {
    median: quantile(0.5),
    p90: sorted[Math.ceil(sorted.length * 0.9) - 1],
    average: middle.reduce((sum, n) => sum + n, 0) / middle.length,
    outliers: sorted.length - middle.length,
    count: sorted.length,
  };
}

export function timedIssues(issues: IssueRow[], outcomes: IssueOutcome[]): TimedIssue[] {
  const byId = new Map(issues.map(i => [i.id, i]));
  return outcomes.flatMap(o => {
    const issue = byId.get(o.issue_id);
    return issue?.status === "done" && o.elapsed_seconds != null && o.elapsed_seconds >= 0
      ? [{ issue, seconds: o.elapsed_seconds }] : [];
  }).sort((a, b) => b.seconds - a.seconds);
}

export function flowRecords(data: InsightsReport, kind: Flow, week?: Week): Selection {
  const { issues, outcomes, through } = data.details;
  const start = week?.week_start ?? data.details.weeks[0].week_start;
  const end = week ? weekEnd(start, through) : through;
  const closes = new Map(outcomes.map(o => [o.issue_id, o.closed_at]));
  const matches = issues.flatMap(issue => {
    const stamp = kind === "opened" ? issue.created_at : issue.status === kind ? closes.get(issue.id) : null;
    if (!stamp) return [];
    const date = parseServerTime(stamp);
    if (!Number.isFinite(date.getTime())) return [];
    const day = date.toISOString().slice(0, 10);
    return day >= start && day <= end ? [{ issue, day, stamp }] : [];
  }).sort((a, b) => b.day.localeCompare(a.day) || b.issue.id - a.issue.id);
  const expected = week ? week[kind] : timeline(data).reduce((n, w) => n + w[kind], 0);
  const missing = expected - matches.length;
  const unavailable = missing > 0 ? ` · ${missing} no longer available in this project` : "";
  return {
    title: { opened: "Issues opened", done: "Issues completed", cancelled: "Issues cancelled" }[kind],
    note: `${period(start, end)} UTC · Current status shown${unavailable}`,
    rows: matches.map(({ issue, stamp }) => issueRow(issue, stampDay(stamp, true))),
  };
}

export const groupings = {
  module: "Module", priority: "Priority", status: "Status", label: "Label", age: "Age",
};
export type Grouping = keyof typeof groupings;
export interface WorkGroup {
  key: string;
  title: string;
  all: IssueRow[];
  open: IssueRow[];
  blocked: IssueRow[];
  done: IssueRow[];
}

export function workGroups(data: InsightsReport, by: Grouping): WorkGroup[] {
  const { issues, work, through } = data.details;
  const modules = new Map(data.module_counts.map(m => [m.module_id, m.name]));
  const results = new Map<string, WorkGroup>();
  const add = (i: IssueRow, key: string, title: string) => {
    let group = results.get(key);
    if (!group) {
      group = { key, title, all: [], open: [], blocked: [], done: [] };
      results.set(key, group);
    }
    group.all.push(i);
    if (isUnresolved(i.status)) group.open.push(i);
    if (work[i.id]?.blocked) group.blocked.push(i);
    if (i.status === "done") group.done.push(i);
  };
  const day = Date.parse(through);
  const ages = ["Under a week", "7 to 29 days", "30 to 89 days", "90 days or more"];
  for (const issue of issues) {
    switch (by) {
      case "status": add(issue, issue.status, statusLabel(issue.status)); break;
      case "priority": add(issue, issue.priority, priorityLabel(issue.priority)); break;
      case "label":
        if (!issue.labels.length) add(issue, "none", "No label");
        for (const label of issue.labels) add(issue, `l:${label}`, label);
        break;
      case "age": {
        const n = daysSince(issue.created_at.slice(0, 10), day);
        const age = ages[n < 7 ? 0 : n < 30 ? 1 : n < 90 ? 2 : 3];
        add(issue, age, age);
        break;
      }
      case "module": add(issue, String(issue.module_id), modules.get(issue.module_id) ?? "No module"); break;
    }
  }
  const order = by === "status" ? STATUSES : by === "priority" ? PRIORITIES : by === "age" ? ages : null;
  return [...results.values()].sort((a, b) => order
    ? order.indexOf(a.key) - order.indexOf(b.key)
    : b.open.length - a.open.length || b.all.length - a.all.length || a.title.localeCompare(b.title));
}

/** Preserve the server's workability rules even where we can't name a
 *  prerequisite. In particular, cancelling a blocker does not clear it. */
export function currentWork(data: InsightsReport, now = new Date()) {
  const { issues, work, relations, through } = data.details;
  const lookup = new Map(issues.map(i => [i.id, i]));
  const open = issues.filter(i => isUnresolved(i.status)).sort((a, b) => work[b.id].score - work[a.id].score || a.id - b.id);
  const blocks = new Map<IssueRow, IssueRow[]>();
  const heldBy = new Map<number, string[]>();
  for (const link of relations) {
    if (link.relation_type !== "blocks" || !work[link.target_id]?.blocked) continue;
    const source = lookup.get(link.source_id), target = lookup.get(link.target_id);
    if (!source || !target || source.status === "done") continue;
    const held = blocks.get(source) ?? [];
    held.push(target);
    blocks.set(source, held);
    const reasons = heldBy.get(target.id) ?? [];
    reasons.push(source.identifier);
    heldBy.set(target.id, reasons);
  }
  const note = (i: IssueRow) => {
    const blockers = heldBy.get(i.id);
    const hints: string[] = [];
    if (blockers?.length) hints.push(`Blocked by ${blockers.join(", ")}`);
    else if (work[i.id]?.blocked && !work[i.id].waiting) hints.push("Blocked");
    if (work[i.id]?.waiting) hints.push("Waiting");
    if (i.needs_human) hints.push(describeAssignment({ needs_human: true, assignees: i.assignees }));
    if (i.target_date && isUnresolved(i.status)) hints.push(`Due ${utcDay(i.target_date, true)}`);
    if (!hints.length) {
      const age = daysAgo(i.updated_at, now);
      hints.push(age ? `Updated ${ageLabel(age)} ago` : "Updated today");
    }
    return hints.join(" · ");
  };
  return {
    open, note,
    blockers: [...blocks].sort((a, b) => b[1].length - a[1].length || a[0].id - b[0].id),
    blocked: open.filter(i => work[i.id].blocked),
    waiting: open.filter(i => work[i.id].waiting),
    ready: open.filter(i => work[i.id].ready),
    people: open.filter(i => i.needs_human),
    overdue: open.filter(i => i.target_date && i.target_date < through),
    idle: open.filter(i => daysSince(i.updated_at.slice(0, 10), Date.parse(through)) >= 30)
      .sort((a, b) => a.updated_at.localeCompare(b.updated_at)),
  };
}
