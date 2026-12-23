import type { InsightsReport, Milestone, MilestoneIssue } from "../api";
import { isUnresolved } from "../issues/grouping";
import { baselineRows, scopeRows } from "../planning/milestones/model";
import { deliveryModel, outstanding } from "../planning/shared/milestoneModel";
import { featureRoute } from "../planning/shared/routes";
import { count, durations, issueRow, stampDay, timeLabel, weekEnd, type RecordRow } from "./report";

export type ScopeHistory = Pick<InsightsReport["details"], "weeks" | "through" | "outcomes"> & {
  detached: Map<number, string>;
};

export const states = ["open", "done", "cancelled"] as const;
type State = typeof states[number];
type Rows = Record<State, RecordRow[]>;
const empty = (): Rows => ({ open: [], done: [], cancelled: [] });
const state = (status: string): State => status === "done" || status === "cancelled" ? status : "open";

export interface Snapshot {
  total: number;
  counts: Record<State, number>;
  /** Only the closing totals are preserved. Live rows would tell a different story. */
  rows: Rows | null;
}

interface Source {
  title: string;
  path?: string;
  kind: string;
  rows: Rows;
  added: RecordRow[];
}

/** Each selected issue counts once in the comparison. A Feature or Plan
 *  gets just the selections through that path, never its whole backlog. */
export function comparison(m: Milestone, project: string) {
  const model = deliveryModel(m);
  const starting = empty();
  const detached = new Map(m.removed.map(i => [i.id, i]));
  const removed: RecordRow[] = [];
  for (const i of baselineRows(m)) {
    const row = issueRow(i, i.inScope ? undefined : "Left the starting scope");
    if (!i.inScope) {
      if (detached.get(i.id)?.status == null) row.path = undefined;
      removed.push(row);
    }
    starting[state(i.status)].push(row);
  }
  const start: Snapshot | null = m.figures.baseline === null ? null : {
    total: m.figures.baseline,
    counts: { open: starting.open.length, done: starting.done.length, cancelled: starting.cancelled.length },
    rows: starting,
  };
  const current: Snapshot = {
    total: m.figures.scope,
    counts: { open: m.figures.open, done: model.delivered, cancelled: m.figures.cancelled },
    rows: m.figures_final ? null : empty(),
  };
  const added: RecordRow[] = [];
  const groups = new Map<string, Source>();
  const paths = new Map<string, Pick<Source, "title" | "path">>();
  for (const f of m.features) paths.set(f.identifier, { title: f.title, path: featureRoute(project, f.identifier) });
  for (const p of m.plans) paths.set(p.identifier, { title: p.title, path: `/${project}/plans/${p.id}` });
  if (current.rows) {
    for (const { issue, note } of scopeRows(m)) {
      const extra = model.started && !issue.in_baseline;
      const hint = [extra && `Added ${stampDay(issue.added_at)}`, note].filter(Boolean).join(" · ");
      const row = issueRow(issue, hint);
      current.rows[state(issue.status)].push(row);
      if (extra) added.push(row);
      const sources = issue.sources.filter(s => s.kind !== "direct");
      const add = (key: string, kind: string) => {
        const group: Source = groups.get(key) ?? {
          kind, title: key, ...paths.get(key), rows: empty(), added: [],
        };
        group.rows[state(issue.status)].push(row);
        if (extra) group.added.push(row);
        groups.set(key, group);
      };
      for (const s of sources) add(s.identifier, s.kind === "plan" ? "Plan" : "Feature");
      if (!sources.length) add("Direct only", "");
    }
  }
  const sources = [...groups.values()].sort((a, b) => b.rows.open.length - a.rows.open.length || a.title.localeCompare(b.title));
  const difference = start ? current.counts.open - start.counts.open : 0;
  return { start, current, difference, added, removed, sources: sources.some(g => g.kind) ? sources : [] };
}

/** A prerequisite holding several issues should appear once, with all
 *  of its dependents behind the count. Hidden prerequisites have no row. */
export function impediments(m: Milestone, project: string) {
  const checks = [];
  const blocked = new Map<number, { source: RecordRow; held: RecordRow[] }>();
  for (const item of outstanding(m, project)) {
    if (item.kind === "check") {
      checks.push(item);
      continue;
    }
    const { blocker, issue } = item;
    const group = blocked.get(blocker.id) ?? { source: issueRow(blocker), held: [] as RecordRow[] };
    group.held.push(issueRow(issue));
    blocked.set(blocker.id, group);
  }
  return { checks, blockers: [...blocked.values()].sort((a, b) => b.held.length - a.held.length) };
}

export const movements = ["added", "removed", "done", "cancelled"] as const;
export type Movement = typeof movements[number];
interface Week {
  start: string;
  end: string;
  rows: Record<Movement, RecordRow[]>;
}

/** Date the differences we can substantiate for the *current* scope.
 *  The timeline is not a reconstruction of each week's open inventory.
 *  A completion before an issue joined still counts in the delivery total,
 *  but cannot be evidence of the team's pace on this milestone. */
export function scopeHistory(m: Milestone, history: ScopeHistory) {
  const activation = m.activated_at;
  if (m.figures_final || !activation) return null;
  const { through, detached, outcomes } = history;
  const weeks: Week[] = history.weeks.map(({ week_start }) => ({
    start: week_start, end: weekEnd(week_start, through),
    rows: { added: [], removed: [], done: [], cancelled: [] },
  }));
  const first = weeks[0].start;
  const record = (at: string, kind: Movement, row: RecordRow) => {
    const day = at.slice(0, 10);
    if (at < activation || day < first || day > through) return false;
    const week = weeks.find(w => w.start <= day && w.end >= day);
    if (!week) return false;
    week.rows[kind].push(row);
    return true;
  };
  const closed = new Map(outcomes.map(o => [o.issue_id, o]));
  const samples: { seconds: number; issue: MilestoneIssue }[] = [];
  let undated = 0;
  for (const i of m.issues) {
    if (!i.in_baseline) record(i.added_at, "added", issueRow(i, `Added ${stampDay(i.added_at, true)}`));
    if (isUnresolved(i.status)) continue;
    const outcome = closed.get(i.id);
    if (!outcome) {
      if (i.baseline_status !== i.status) undated++;
      continue;
    }
    const at = outcome.closed_at;
    // An issue already closed at activation or attachment isn't a new
    // completion. Tied timestamps need a known starting state.
    if (at < activation || at < i.added_at || (at === activation && i.baseline_status === i.status)
      || (at === i.added_at && !i.in_baseline)) continue;
    const kind = i.status === "done" ? "done" : "cancelled";
    if (record(at, kind, issueRow(i, stampDay(at, true))) && kind === "done" && outcome.elapsed_seconds != null) {
      samples.push({ issue: i, seconds: outcome.elapsed_seconds });
    }
  }
  for (const i of m.removed) {
    const at = detached.get(i.id);
    if (!at) { undated++; continue; }
    const row = issueRow({ ...i, status: i.baseline_status }, `Removed ${stampDay(at, true)} · Status at start`);
    if (i.status === null) row.path = undefined;
    record(at, "removed", row);
  }
  const active = weeks.filter(w => movements.some(key => w.rows[key].length));
  const done = active.reduce((n, w) => n + w.rows.done.length, 0);
  const timing = durations(samples);
  const timed = samples.sort((a, b) => b.seconds - a.seconds).map(s => issueRow(s.issue, timeLabel(s.seconds)));

  // Exclude both partial weeks. Require multiple weeks with completions
  // so one burst, imports or a fresh activation cannot imply a finish date.
  const full = weeks.slice(-5, -1).filter(w => `${w.start} 00:00:00` >= activation);
  const recent = full.reduce((n, w) => n + w.rows.done.length, 0);
  const enough = full.length === 4 && recent >= 8 && full.filter(w => w.rows.done.length).length >= 3;
  const daysAtPace = recent ? 28 * m.figures.open / recent : 0;
  const pace = enough && m.figures.open > 0 ? {
    recent, weeks: Math.ceil(daysAtPace / 7),
    beyondTarget: m.target_date !== null && Date.parse(through) + daysAtPace * 86400000 > Date.parse(m.target_date),
  } : null;
  return { first: first > activation.slice(0, 10) ? first : activation.slice(0, 10), through, active, done, timed, timing, pace, undated };
}

export function remainingTitle(n: number, final: boolean) {
  return `${count(n, "issue")} ${final ? "open at close" : "remaining"}`;
}
