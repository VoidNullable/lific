// The Overview's delivery band (LIF-515): which active Milestone it shows,
// how its dates read, and what to say when nothing is outstanding. Pure
// functions plus a remembered choice per project, so they are unit-tested
// directly. What a Milestone's numbers mean lives in
// `../planning/shared/milestoneModel.ts`; this file only decides what the
// band picks and says.

import type { Milestone } from "../api";
import { parseServerTime, shortDay, targetIsDraft } from "../planning/shared/milestoneModel";

// ── Which Milestone the band shows ──────────────────────────

const KEY = "lific:overview-milestone:";

/** The Milestone this reader last chose on this project's Overview. */
export function loadDeliveryChoice(projectId: number): number | null {
  try {
    const raw = localStorage.getItem(KEY + projectId);
    const id = raw === null ? NaN : Number(raw);
    return Number.isInteger(id) && id > 0 ? id : null;
  } catch {
    return null;
  }
}

export function saveDeliveryChoice(projectId: number, milestoneId: number): void {
  try {
    localStorage.setItem(KEY + projectId, String(milestoneId));
  } catch {
    // Private mode or a full quota: the choice lasts for this visit only.
  }
}

/** The remembered Milestone while it is still active, else the first one
 *  the server lists (soonest target first). Null when none is active. */
export function pickMilestone<T extends Pick<Milestone, "id" | "status">>(
  list: T[],
  preferred: number | null,
): T | null {
  const active = list.filter((m) => m.status === "active");
  if (active.length === 0) return null;
  return active.find((m) => m.id === preferred) ?? active[0];
}

// ── Dates ───────────────────────────────────────────────────

export interface TargetLine {
  /** `Dec 31`, or null when the Milestone has no target date. */
  date: string | null;
  /** A planned Milestone's date is a draft, never a commitment. */
  draft: boolean;
  /** `14 days left`, `Due today`, `3 days past`; null without a date or
   *  for a draft. Plain calendar arithmetic, never a forecast. */
  remaining: string | null;
  /** When the starting scope was recorded: `Dec 3`. */
  started: string | null;
}

const DAY_MS = 86_400_000;

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

export function targetLine(
  m: Pick<Milestone, "status" | "target_date" | "activated_at" | "start_date">,
  now: Date = new Date(),
): TargetLine {
  const draft = targetIsDraft(m);
  let remaining: string | null = null;
  if (m.target_date && !draft) {
    const days = Math.round((startOfDay(parseServerTime(m.target_date)) - startOfDay(now)) / DAY_MS);
    if (days === 0) remaining = "Due today";
    else if (days > 0) remaining = `${days} ${days === 1 ? "day" : "days"} left`;
    else remaining = `${-days} ${days === -1 ? "day" : "days"} past`;
  }
  const startedAt = m.activated_at ?? m.start_date;
  return {
    date: m.target_date ? shortDay(m.target_date, now) : null,
    draft,
    remaining,
    started: startedAt ? shortDay(startedAt, now) : null,
  };
}

// ── Blockers the reader cannot open ─────────────────────────

/**
 * Open scope Issues the server counts as blocked (`figures.blocked`) whose
 * blockers were all left out of the read because they live in projects
 * this reader cannot open. The count is already in the figures; only the
 * blockers' names are private, so the band says how many without naming
 * any. Zero for a list payload, which carries no scope rows to compare.
 */
export function unseenBlocked(m: Pick<Milestone, "figures" | "issues">): number {
  if (m.issues.length === 0) return 0;
  const seen = m.issues.filter(
    (i) => i.status !== "done" && i.status !== "cancelled" && i.blocked_by.length > 0,
  ).length;
  return Math.max(0, m.figures.blocked - seen);
}

/** The aside's row for blockers the reader cannot open. */
export function unseenBlockedRow(count: number): { title: string; detail: string } {
  return count === 1
    ? { title: "1 Issue is blocked", detail: "Its blocker is in a project you can’t open." }
    : { title: `${count} Issues are blocked`, detail: "Their blockers are in projects you can’t open." };
}

/**
 * The aside's line when no required check is failed or pending and no
 * open Issue is blocked. Completing stays an explicit act on the Milestone
 * page, so this never says more than the record does: open work is named
 * rather than glossed over as "ready".
 */
export function quietLine(m: Pick<Milestone, "figures" | "check_summary">): string {
  const open = m.figures.open;
  if (m.figures.scope === 0) return "Nothing is in scope yet.";
  const blocked = m.figures.blocked;
  if (blocked > 0) {
    // The record says something is blocked even when no blocker row could
    // be shown: never claim otherwise.
    return `No check is holding it. ${blocked} of ${open} open ${open === 1 ? "Issue" : "Issues"} ${blocked === 1 ? "is" : "are"} blocked.`;
  }
  if (open > 0) {
    return `No check or blocker is holding it. ${open} ${open === 1 ? "Issue is" : "Issues are"} still open.`;
  }
  return m.check_summary.required > 0
    ? "Nothing outstanding. Every required check passed."
    : "Nothing outstanding. Every Issue is closed.";
}

/** The first paragraph of a check result's note, flattened to one line of
 *  plain text, for a two-line preview. */
export function noteExcerpt(note: string, max = 180): string {
  const first = note.trim().split(/\n\s*\n/)[0] ?? "";
  const plain = first
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    // Markdown marks only: an underscore or star inside a word (rf_7c1e,
    // 2*3) is part of the text and stays.
    .replace(/^\s*(?:#{1,6}\s+|>\s*|[-*+]\s+)/gm, "")
    .replace(/`+/g, "")
    .replace(/(^|[^\p{L}\p{N}])(\*{1,3}|_{1,3})(?=\S)/gu, "$1")
    .replace(/(\S)(\*{1,3}|_{1,3})(?=[^\p{L}\p{N}]|$)/gu, "$1")
    .replace(/\s+/g, " ")
    .trim();
  return plain.length > max ? `${plain.slice(0, max - 1).trimEnd()}…` : plain;
}

/** How many outstanding rows the aside lists before pointing at the
 *  Milestone for the rest. */
export const OUTSTANDING_CAP = 4;
