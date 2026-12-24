// The project overview's activity digest. The raw audit feed has one row
// per changed field, so a single edit session reads as a wall of
// changes. This folds a run of changes by one person to one thing into a
// single line, in the words of activityWords.ts.

import type { Activity } from "../api";
import { activityWords, failedCheck, isCheckResult, type ActivityWords } from "../activityWords";
import { ownedName } from "../agentName";

/** One row's words, for a feed that lists rows without folding them. */
export { activityWords as describe } from "../activityWords";

export interface ActivityLine extends ActivityWords {
  /** The newest folded row's id. */
  id: number;
  actor: string;
  isBot: boolean;
  /** A comment's opening words, when the line is a comment. */
  quote: string | null;
  /** Rows folded into this line, itself included. */
  count: number;
  /** Newest row's timestamp. */
  ts: string;
  entityType: string;
  /** The row the line is built from, for links. */
  source: Activity;
}

/** Rows further apart than this start a new line even for the same thing. */
export const FOLD_GAP_MS = 30 * 60 * 1000;

function time(ts: string): number {
  return new Date(ts.replace(" ", "T") + (ts.endsWith("Z") ? "" : "Z")).getTime();
}

function actorName(a: Activity): string {
  return ownedName(
    a.actor_display_name || a.actor_username || (a.actor_is_bot ? "An agent" : "Lific"),
    a.actor_owner_username,
  );
}

/** What a row is about, so rows about the same thing can fold. Comments,
 *  labels and relations belong to their issue or page. A failed check is a
 *  subject of its own: folded, it would hide behind the change beside it. */
export function subjectKey(a: Activity): string {
  const failed = failedCheck(a);
  if (failed) return `failed:${a.entity_id}:${failed}`;
  // Scope changes and links carry the issue's id, but edit the record.
  if (a.entity_type === "milestone" || a.entity_type === "feature") return `${a.entity_type}:${a.entity_id}`;
  // A step that mirrors an issue carries that issue's id, but it is still
  // an edit to the plan.
  if ((a.entity_type === "plan_step" || a.entity_type === "plan") && a.entity_label) {
    return `plan:${a.entity_label}`;
  }
  if (a.issue_id !== null) return `issue:${a.issue_id}`;
  if (a.page_id !== null) return `page:${a.page_id}`;
  return `${a.entity_type}:${a.entity_id}`;
}

/** A short quote of what a comment said, or null. */
export function excerpt(a: Activity, max = 140): string | null {
  if (a.entity_type !== "comment" || a.action !== "create" || !a.new_value) return null;
  const flat = a.new_value.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1).trimEnd()}…` : flat;
}

/** How much a row says about what happened, so a folded line leads with
 *  the closing rather than the label that came with it. */
function weight(a: Activity): number {
  if (a.action === "create" && a.entity_type !== "comment" && a.entity_type !== "plan_step") return 6;
  if (a.action === "delete") return 5;
  if (a.field === "status" || isCheckResult(a)) return 4;
  if (a.entity_type === "comment") return 3;
  if (a.action === "assign" || a.action === "unassign" || a.action === "wait") return 2;
  return 1;
}

/** Sentences for a newest-first feed, folding runs by one actor on one
 *  subject that sit within [`FOLD_GAP_MS`] of each other. */
export function digest(items: Activity[]): ActivityLine[] {
  const out: ActivityLine[] = [];
  let run: Activity[] = [];

  const flush = () => {
    if (run.length === 0) return;
    const lead = run.reduce((best, a) => (weight(a) > weight(best) ? a : best), run[0]);
    const newest = run[0];
    out.push({
      id: newest.id,
      actor: actorName(newest),
      isBot: newest.actor_is_bot,
      ...activityWords(lead),
      quote: excerpt(lead),
      count: run.length,
      ts: newest.ts,
      entityType: lead.entity_type,
      source: lead,
    });
    run = [];
  };

  for (const a of items) {
    const prev = run[run.length - 1];
    const same =
      prev &&
      prev.actor_user_id === a.actor_user_id &&
      subjectKey(prev) === subjectKey(a) &&
      Math.abs(time(prev.ts) - time(a.ts)) <= FOLD_GAP_MS;
    if (!same) flush();
    run.push(a);
  }
  flush();
  return out;
}

/** Local calendar day label for grouping: "Today", "Yesterday", "Mon, Nov 23". */
export function dayLabel(ts: string, now = new Date()): string {
  const d = new Date(time(ts));
  if (d.toDateString() === now.toDateString()) return "Today";
  const yesterday = new Date(now.getTime() - 86_400_000);
  if (d.toDateString() === yesterday.toDateString()) return "Yesterday";
  return d.toLocaleDateString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
    ...(d.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}),
  });
}

/** Lines grouped by day, newest first. Keyed by position as well as label:
 *  a feed ordered by id can revisit a day when timestamps were imported. */
export function byDay(lines: ActivityLine[], now = new Date()): { key: string; label: string; lines: ActivityLine[] }[] {
  const groups: { key: string; label: string; lines: ActivityLine[] }[] = [];
  for (const line of lines) {
    const label = dayLabel(line.ts, now);
    const last = groups[groups.length - 1];
    if (last && last.label === label) last.lines.push(line);
    else groups.push({ key: `${groups.length}:${label}`, label, lines: [line] });
  }
  return groups;
}
