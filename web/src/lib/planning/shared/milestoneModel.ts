// What a Milestone's numbers mean on screen, in one place, so the Milestone
// page and the Overview band can never disagree. Pure functions over the
// server payload; no Svelte, so they are unit-tested directly.
//
// Work and acceptance are different questions (LIF-527): the line counts
// Issues, the gate shows checks, and nothing here turns either into a
// percentage or completes anything.

import type { Milestone, MilestoneBlocker, MilestoneCheck, MilestoneIssue } from "../../api";
import { checkLabel, milestoneRoute } from "./routes";

// ── Dates ───────────────────────────────────────────────────

/** Server timestamps are UTC `YYYY-MM-DD HH:MM:SS`; plain dates are
 *  calendar days and must not shift with the time zone. */
export function parseServerTime(value: string): Date {
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) {
    const [y, m, d] = value.split("-").map(Number);
    return new Date(y, m - 1, d);
  }
  const iso = value.includes("T") ? value : value.replace(" ", "T");
  return new Date(/[zZ]|[+-]\d{2}:?\d{2}$/.test(iso) ? iso : `${iso}Z`);
}

/** `Dec 16`, or `Dec 16, 2025` outside the current year. */
export function shortDay(value: string, now: Date = new Date()): string {
  const date = parseServerTime(value);
  return date.toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
    ...(date.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}),
  });
}

function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

function listJoin(items: string[]): string {
  if (items.length <= 1) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]}`;
}

// ── The line (work) ─────────────────────────────────────────

export type SegmentState = "delivered" | "progress" | "open";

export interface Segment {
  /** Issue id, or a synthetic negative key when drawn from figures only. */
  key: number;
  identifier: string | null;
  title: string | null;
  state: SegmentState;
  /** In scope now but not in the starting scope. */
  added: boolean;
}

export interface DeliveryModel {
  /** Delivered first, then in progress, then open. Cancelled and removed
   *  work is never on the line. */
  segments: Segment[];
  counted: number;
  delivered: number;
  inProgress: number;
  added: number;
  removed: number;
  /** Activated, so a starting scope exists. */
  started: boolean;
  /** Draw one continuous meter instead of segments (over 40 items). */
  merged: boolean;
  /** Bold lead of the caption: `4 of 4`. */
  lead: string;
  /** The rest: ` delivered · 1 added and 1 removed since the start`. */
  rest: string;
  /** The whole caption as one sentence, for `aria-label`. */
  label: string;
}

export const MERGE_ABOVE = 40;

const ORDER: Record<SegmentState, number> = { delivered: 0, progress: 1, open: 2 };

function segmentState(status: string): SegmentState {
  if (status === "done") return "delivered";
  if (status === "active") return "progress";
  return "open";
}

/**
 * The line for a Milestone. Uses the scope rows of a single read; a list
 * payload (rows empty, figures filled) still draws delivered and open from
 * the figures, without the added marks or in-progress split.
 */
export function deliveryModel(m: Milestone, opts: { changes?: boolean } = {}): DeliveryModel {
  const changes = opts.changes ?? true;
  const started = m.activated_at !== null || m.figures.baseline !== null;
  let segments: Segment[];
  // A closed Milestone's figures are frozen; the Issues' statuses today may
  // have moved since (one reopened later must not change the line).
  if (!m.figures_final && (m.issues.length > 0 || m.figures.scope === 0)) {
    segments = m.issues
      .filter((issue: MilestoneIssue) => issue.status !== "cancelled")
      .map((issue) => ({
        key: issue.id,
        identifier: issue.identifier,
        title: issue.title,
        state: segmentState(issue.status),
        added: started && !issue.in_baseline,
      }))
      .sort((a, b) => ORDER[a.state] - ORDER[b.state]);
  } else {
    const delivered = m.figures.delivered;
    const open = m.figures.open;
    segments = [
      ...Array.from({ length: delivered }, (_, i) => ({
        key: -1 - i, identifier: null, title: null, state: "delivered" as const, added: false,
      })),
      ...Array.from({ length: open }, (_, i) => ({
        key: -1 - delivered - i, identifier: null, title: null, state: "open" as const, added: false,
      })),
    ];
  }
  const delivered = segments.filter((s) => s.state === "delivered").length;
  const inProgress = segments.filter((s) => s.state === "progress").length;
  const counted = segments.length;
  const added = started ? m.figures.added : 0;
  const removed = started ? m.figures.removed : 0;

  const parts: string[] = [];
  if (inProgress > 0) parts.push(`${inProgress} in progress`);
  if (changes && started && (added > 0 || removed > 0)) {
    const moved = [added > 0 ? `${added} added` : "", removed > 0 ? `${removed} removed` : ""]
      .filter(Boolean)
      .join(" and ");
    parts.push(`${moved} since the start`);
  }
  const lead = `${delivered} of ${counted}`;
  const rest = ` delivered${parts.length ? ` · ${parts.join(" · ")}` : ""}`;
  return {
    segments,
    counted,
    delivered,
    inProgress,
    added,
    removed,
    started,
    merged: counted > MERGE_ABOVE,
    lead,
    rest,
    label: counted === 0 ? "No Issues in scope" : `${lead}${rest}`.split(" · ").join(", "),
  };
}

// ── The gate (acceptance) ───────────────────────────────────

export interface Stamp {
  checkId: number;
  number: number;
  /** `C1` */
  label: string;
  result: MilestoneCheck["result"];
  required: boolean;
  /** `C1 failed`, `C2 passed (optional)`: the stamp's accessible name. */
  name: string;
  /** Route that opens the check inside its Milestone. */
  href: string;
}

export function gateModel(m: Milestone, project: string): Stamp[] {
  return [...m.checks]
    .sort((a, b) => a.number - b.number)
    .map((check) => ({
      checkId: check.id,
      number: check.number,
      label: checkLabel(check),
      result: check.result,
      required: check.required,
      name: `${checkLabel(check)} ${check.result}${check.required ? "" : " (optional)"}`,
      href: milestoneRoute(project, m.identifier, check.number),
    }));
}

// ── The verdict ─────────────────────────────────────────────

export type VerdictTone = "not-started" | "blocked" | "open" | "ready" | "completed" | "cancelled";

export interface Verdict {
  tone: VerdictTone;
  title: string;
  detail: string;
}

/** When the check's current result was recorded, if ever. */
export function resultDate(check: MilestoneCheck): string | null {
  return check.history[0]?.recorded_at ?? null;
}

function workSentence(m: Milestone): string {
  const { scope, open, cancelled } = m.figures;
  if (scope === 0) return "No Issues in scope.";
  if (open === 0) {
    const closed = scope - cancelled;
    return closed === scope
      ? `All ${plural(scope, "Issue")} ${scope === 1 ? "is" : "are"} closed.`
      : `All ${plural(scope, "Issue")} are closed, ${cancelled} cancelled.`;
  }
  return `${plural(open, "Issue")} ${open === 1 ? "is" : "are"} still open.`;
}

/** `C1 and C2`, `C2 to C9`, or `C1, C3, C5 and 4 more`: checks in number
 *  order, consecutive ones as a range, so a long list stays one line. */
export function checkList(checks: MilestoneCheck[]): string {
  const runs: MilestoneCheck[][] = [];
  for (const check of checks) {
    const run = runs[runs.length - 1];
    if (run && run[run.length - 1].number + 1 === check.number) run.push(check);
    else runs.push([check]);
  }
  const parts = runs.flatMap((run) =>
    run.length < 3
      ? run.map((c) => ({ text: checkLabel(c), count: 1 }))
      : [{ text: `${checkLabel(run[0])} to ${checkLabel(run[run.length - 1])}`, count: run.length }],
  );
  if (parts.length <= 4) return listJoin(parts.map((p) => p.text));
  const rest = parts.slice(3).reduce((sum, p) => sum + p.count, 0);
  return listJoin([...parts.slice(0, 3).map((p) => p.text), `${rest} more`]);
}

function checkSentence(m: Milestone, now: Date): string {
  const required = m.checks.filter((c) => c.required).sort((a, b) => a.number - b.number);
  const failed = required.filter((c) => c.result === "failed");
  const pending = required.filter((c) => c.result === "pending");
  const blocking: string[] = [];
  if (failed.length === 1) {
    const at = resultDate(failed[0]);
    blocking.push(`Check ${checkLabel(failed[0])} failed${at ? ` on ${shortDay(at, now)}` : ""}.`);
  } else if (failed.length > 1) {
    blocking.push(`Checks ${checkList(failed)} failed.`);
  }
  if (pending.length === 1) blocking.push(`Check ${checkLabel(pending[0])} has no result yet.`);
  else if (pending.length > 1) blocking.push(`Checks ${checkList(pending)} have no result yet.`);
  if (blocking.length > 0) return blocking.join(" ");
  if (m.check_summary.blocking > 0) {
    // Checks not loaded (a list payload): fall back to the summary.
    return `${plural(m.check_summary.blocking, "required check")} not passed.`;
  }
  return m.check_summary.required > 0 ? "Every required check passed." : "No required checks.";
}

/** One sentence answering "can we call it done?" */
export function milestoneVerdict(m: Milestone, now: Date = new Date()): Verdict {
  if (m.status === "planned") {
    return { tone: "not-started", title: "Not started", detail: "No starting scope yet. Activate to record it." };
  }
  if (m.status === "cancelled") {
    return {
      tone: "cancelled",
      title: m.closed_at ? `Cancelled on ${shortDay(m.closed_at, now)}` : "Cancelled",
      detail: `${m.figures.delivered} of ${m.figures.scope - m.figures.cancelled} delivered when it was cancelled.`,
    };
  }
  if (m.status === "completed") {
    return {
      tone: "completed",
      title: m.closed_at ? `Completed on ${shortDay(m.closed_at, now)}` : "Completed",
      detail: `${m.figures.delivered} of ${m.figures.scope - m.figures.cancelled} delivered.`,
    };
  }
  const blocked = m.check_summary.blocking > 0;
  // Nothing blocks completion, but work is still open: completing is
  // allowed (the open Issues are recorded as not delivered), yet calling it
  // "ready" would claim delivery the line does not show.
  const open = !blocked && m.figures.open > 0;
  return {
    tone: blocked ? "blocked" : open ? "open" : "ready",
    title: blocked ? "Not ready to complete" : open ? "Work still open" : "Ready to complete",
    detail: `${workSentence(m)} ${checkSentence(m, now)}`,
  };
}

/** The required checks keeping completion locked, worst first: `C1 failed`. */
export function blockingChecks(m: Milestone): MilestoneCheck[] {
  return m.checks
    .filter((c) => c.required && c.result !== "passed")
    .sort((a, b) => (a.result === b.result ? a.number - b.number : a.result === "failed" ? -1 : 1));
}

/** `C1 failed, C2 pending`: the reason a locked Complete gives. */
export function blockingReason(m: Milestone): string {
  const checks = blockingChecks(m);
  if (checks.length === 0) {
    return m.check_summary.blocking > 0 ? `${plural(m.check_summary.blocking, "required check")} not passed` : "";
  }
  return checks.map((c) => `${checkLabel(c)} ${c.result}`).join(", ");
}

// ── What is outstanding ─────────────────────────────────────

export type OutstandingItem =
  | { kind: "check"; check: MilestoneCheck; at: string | null; href: string }
  | { kind: "blocker"; issue: MilestoneIssue; blocker: MilestoneBlocker };

/** Failed required checks, then pending ones, then each open scope Issue
 *  held by an unresolved Issue blocker. Empty means nothing outstanding. */
export function outstanding(m: Milestone, project: string): OutstandingItem[] {
  const checks: OutstandingItem[] = blockingChecks(m).map((check) => ({
    kind: "check",
    check,
    at: resultDate(check),
    href: milestoneRoute(project, m.identifier, check.number),
  }));
  const blockers: OutstandingItem[] = m.issues
    .filter((issue) => issue.status !== "done" && issue.status !== "cancelled")
    .flatMap((issue) => issue.blocked_by.map((blocker) => ({ kind: "blocker" as const, issue, blocker })));
  return [...checks, ...blockers];
}

// ── Targets ─────────────────────────────────────────────────

/** A target date is a commitment once the Milestone is active, and a draft
 *  while it is only planned. Neither starts nor finishes anything. */
export function targetIsDraft(m: Pick<Milestone, "status" | "target_date">): boolean {
  return m.target_date !== null && m.status === "planned";
}
