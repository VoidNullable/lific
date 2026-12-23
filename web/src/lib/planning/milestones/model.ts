// What the Milestone index and page say about scope, in words. Pure, so the
// rules (each Issue once, removed work never counted, a target is a draft
// until the Milestone starts) are unit-tested without a DOM. The line, the
// gate and the verdict live in ../shared/milestoneModel so the Overview band
// can never disagree with this page.

import type {
  Milestone,
  MilestoneCheckSummary,
  MilestoneIssue,
  MilestoneRemovedIssue,
} from "../../api";
import { shortDay, targetIsDraft } from "../shared/milestoneModel";

function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

function listJoin(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

// ── Scope rows ──────────────────────────────────────────────

export type ScopeSideTone = "added" | "faint";

export interface ScopeIssueRow {
  issue: MilestoneIssue;
  /** Second line: how the Issue is reached, what holds it. Null when there
   *  is nothing to add to the title. */
  note: string | null;
  /** Right column: `Added Dec 9` (accent) or the Issue's Module. */
  side: { text: string; tone: ScopeSideTone } | null;
  /** On the line: false only for cancelled work. */
  counted: boolean;
}

const STATUS_ORDER: Record<string, number> = {
  active: 0,
  todo: 1,
  backlog: 2,
  done: 3,
  cancelled: 4,
};

/** How an Issue is reached, once each: `Through PAY-PLAN-2`, or `Also in
 *  PAY-PLAN-2, counted once` when it is picked directly too. */
export function reachNote(issue: Pick<MilestoneIssue, "sources">): string | null {
  const direct = issue.sources.some((s) => s.kind === "direct");
  const via = [...new Set(issue.sources.filter((s) => s.kind !== "direct").map((s) => s.identifier))];
  if (via.length === 0) return null;
  if (direct) return `Also in ${listJoin(via)}, counted once`;
  return via.length === 1 ? `Through ${via[0]}` : `Through ${listJoin(via)}, counted once`;
}

/** Whether the Milestone has a starting scope to compare against. */
export function isStarted(m: Pick<Milestone, "activated_at" | "figures">): boolean {
  return m.activated_at !== null || m.figures.baseline !== null;
}

/** The Issues in scope now. A blocker outside them holds the Milestone
 *  without appearing in its scope list. */
export function scopeIds(m: Pick<Milestone, "issues">): Set<number> {
  return new Set(m.issues.map((issue) => issue.id));
}

/**
 * Scope rows in the order someone deciding "what is left?" reads them:
 * work in progress, then open, then delivered, then cancelled. Server order
 * (project issue order) inside each group.
 */
export function scopeRows(m: Milestone, now: Date = new Date()): ScopeIssueRow[] {
  const started = isStarted(m);
  const scope = scopeIds(m);
  return m.issues
    .map((issue, index) => ({ issue, index }))
    .sort(
      (a, b) =>
        (STATUS_ORDER[a.issue.status] ?? 1) - (STATUS_ORDER[b.issue.status] ?? 1) || a.index - b.index,
    )
    .map(({ issue }) => {
      const notes: string[] = [];
      if (issue.status === "cancelled") notes.push("Cancelled, not counted");
      const open = issue.status !== "done" && issue.status !== "cancelled";
      if (open) {
        const inside = issue.blocked_by.filter((b) => scope.has(b.id)).map((b) => b.identifier);
        const outside = issue.blocked_by.filter((b) => !scope.has(b.id)).map((b) => b.identifier);
        if (inside.length > 0) notes.push(`Blocked by ${listJoin(inside)}`);
        if (outside.length > 0) notes.push(`Blocked by ${listJoin(outside)}, not in this milestone`);
      }
      const reach = reachNote(issue);
      if (reach) notes.push(reach);
      const added = started && !issue.in_baseline;
      const side = added
        ? { text: `Added ${shortDay(issue.added_at, now)}`, tone: "added" as const }
        : issue.module_name
          ? { text: issue.module_name, tone: "faint" as const }
          : null;
      return {
        issue,
        note: notes.length ? notes.join(" · ") : null,
        side,
        counted: issue.status !== "cancelled",
      };
    });
}

/** Faint line under a linked Plan. Steps the Plan gains later never join
 *  the commitment, so the row speaks only of the Issues chosen from it. */
export function planNote(p: { chosen_count: number; step_count: number; done_count: number }): string {
  const chosen = p.chosen_count === 0 ? "No Issues chosen" : `${plural(p.chosen_count, "Issue")} chosen`;
  return `${chosen} · ${p.done_count} of ${plural(p.step_count, "step")} done`;
}

export function featureNote(f: { chosen_count: number }): string {
  return f.chosen_count === 0
    ? "Linked for context, none of its Issues chosen"
    : `${plural(f.chosen_count, "Issue")} chosen`;
}

/** Why a removed Issue reads the way it does. A null status means the
 *  Issue is gone from this project: deleted for good, or moved to another
 *  project. The server does not say which, so neither does this. */
export function removedNote(r: MilestoneRemovedIssue): string {
  if (r.status === null) return "No longer in this project, not counted";
  return "Not counted";
}

// ── The starting scope ──────────────────────────────────────

export interface BaselineRow {
  id: number;
  identifier: string;
  title: string;
  /** Status when the Milestone was activated. */
  status: string;
  /** Still in scope today. */
  inScope: boolean;
}

/** The Issues recorded at activation, read-only: those still in scope and
 *  those removed since, in identifier order. */
export function baselineRows(m: Milestone): BaselineRow[] {
  const rows: BaselineRow[] = [
    ...m.issues
      .filter((i) => i.in_baseline)
      .map((i) => ({
        id: i.id,
        identifier: i.identifier,
        title: i.title,
        status: i.baseline_status ?? i.status,
        inScope: true,
      })),
    ...m.removed.map((r) => ({
      id: r.id,
      identifier: r.identifier,
      title: r.title,
      status: r.baseline_status,
      inScope: false,
    })),
  ];
  const seq = (identifier: string) => Number(identifier.match(/(\d+)$/)?.[1] ?? 0);
  return rows.sort((a, b) => seq(a.identifier) - seq(b.identifier));
}

// ── Header meta ─────────────────────────────────────────────

export interface MetaPart {
  /** Muted words around the value. */
  before: string;
  /** The fact itself, in --text. */
  value: string;
  after?: string;
  /** Draws the dashed draft underline. */
  draft?: boolean;
}

/** `Started Dec 3 with 4 Issues · Target Dec 31`. Absent parts are left out. */
export function headerMeta(m: Milestone, now: Date = new Date()): MetaPart[] {
  const parts: MetaPart[] = [];
  if (m.activated_at) {
    parts.push({
      before: "Started ",
      value: shortDay(m.activated_at, now),
      after: m.figures.baseline !== null ? ` with ${plural(m.figures.baseline, "Issue")}` : undefined,
    });
  } else if (m.start_date) {
    parts.push({ before: "Planned to start ", value: shortDay(m.start_date, now) });
  }
  if (m.target_date) {
    const draft = targetIsDraft(m);
    parts.push({ before: "Target ", value: shortDay(m.target_date, now), after: draft ? ", draft" : undefined, draft });
  }
  return parts;
}

// ── Index rows ──────────────────────────────────────────────

export type GroupKey = "active" | "planned" | "closed";

export interface MilestoneGroup {
  key: GroupKey;
  title: string;
  rows: Milestone[];
}

/** Active first (what is committed now), then planned, then closed, most
 *  recently closed first. Each group by target date, undated last. */
export function groupMilestones(rows: Milestone[]): MilestoneGroup[] {
  const byTarget = (a: Milestone, b: Milestone) =>
    (a.target_date ?? "9999").localeCompare(b.target_date ?? "9999") || a.sequence - b.sequence;
  const groups: MilestoneGroup[] = [
    { key: "active", title: "Active", rows: rows.filter((m) => m.status === "active").sort(byTarget) },
    { key: "planned", title: "Planned", rows: rows.filter((m) => m.status === "planned").sort(byTarget) },
    {
      key: "closed",
      title: "Closed",
      rows: rows
        .filter((m) => m.status === "completed" || m.status === "cancelled")
        .sort((a, b) => (b.closed_at ?? "").localeCompare(a.closed_at ?? "") || b.sequence - a.sequence),
    },
  ];
  return groups.filter((g) => g.rows.length > 0);
}

export type AcceptanceTone = "failed" | "pending" | "passed" | "none";

/** The acceptance column of an index row, from the list payload's summary.
 *  Counts, never a percentage. */
export function acceptanceSummary(s: MilestoneCheckSummary): { tone: AcceptanceTone; text: string } {
  if (s.total === 0) return { tone: "none", text: "No checks" };
  if (s.failed > 0) return { tone: "failed", text: `${plural(s.failed, "check")} failed` };
  const pendingRequired = s.blocking;
  if (pendingRequired > 0) return { tone: "pending", text: `${pendingRequired} awaiting a result` };
  if (s.required === 0) return { tone: "passed", text: `${plural(s.total, "optional check")}` };
  return { tone: "passed", text: s.passed === s.total ? "All checks passed" : "Required checks passed" };
}

/** The date column of an index row. */
export function rowDate(m: Milestone, now: Date = new Date()): { text: string; draft: boolean } | null {
  if (m.status === "completed" && m.closed_at) return { text: `Done ${shortDay(m.closed_at, now)}`, draft: false };
  if (m.status === "cancelled" && m.closed_at) return { text: `Cancelled ${shortDay(m.closed_at, now)}`, draft: false };
  if (m.target_date) {
    const draft = targetIsDraft(m);
    return { text: `${shortDay(m.target_date, now)}${draft ? ", draft" : ""}`, draft };
  }
  return null;
}

/** `4 of 4` counted Issues delivered, from figures (lists carry no rows). */
export function workCount(m: Milestone): { delivered: number; counted: number } {
  return { delivered: m.figures.delivered, counted: Math.max(0, m.figures.scope - m.figures.cancelled) };
}
