// Picking a Feature, Milestone or Plan: what is offered and in what order.
// Pure, so RecordPicker's behavior is tested without a DOM.

import type { Feature, Milestone, Plan } from "../../api";
import { fuzzyMatch } from "../../fuzzy";

export type PickerKind = "feature" | "milestone" | "plan";

export interface PickerRecord {
  id: number;
  identifier: string;
  title: string;
  status: string;
  /** Already linked to the thing being edited: shown, not offered. */
  linked: boolean;
}

/** Records that can be picked, in the order shown with an empty query. */
export function pickerRecords(
  kind: PickerKind,
  rows: Feature[] | Milestone[] | Plan[],
  linkedIds: Iterable<number> = [],
): PickerRecord[] {
  const linked = new Set(linkedIds);
  const records = (rows as { id: number; identifier: string; title: string; status: string }[])
    // A closed Milestone takes no new scope, so it is never offered.
    .filter((r) => kind !== "milestone" || r.status === "planned" || r.status === "active")
    .map((r) => ({ id: r.id, identifier: r.identifier, title: r.title, status: r.status, linked: linked.has(r.id) }));
  return records.sort((a, b) => rank(kind, a.status) - rank(kind, b.status) || a.title.localeCompare(b.title, undefined, { sensitivity: "base" }));
}

function rank(kind: PickerKind, status: string): number {
  if (kind === "milestone") return status === "active" ? 0 : 1;
  if (kind === "feature") return status === "archived" ? 1 : 0;
  // Plans: current work first, finished next, archived last.
  return status === "active" ? 0 : status === "archived" ? 2 : 1;
}

/** Filter and order for a typed query. An identifier or its number
 *  (`PAY-FEAT-3`, `feat-3`, `3`) puts that record first. */
export function filterRecords(records: PickerRecord[], query: string): PickerRecord[] {
  const q = query.trim();
  if (!q) return records;
  const lower = q.toLowerCase();
  const number = lower.match(/(?:^|-)\s*(\d+)$/)?.[1];
  const scored: { r: PickerRecord; score: number; index: number }[] = [];
  records.forEach((r, index) => {
    const id = r.identifier.toLowerCase();
    let score = 0;
    if (id === lower) score = 3;
    else if (number && id.endsWith(`-${number}`) && (/^\d+$/.test(lower) || id.endsWith(lower))) score = 2.5;
    else {
      const title = fuzzyMatch(q, r.title)?.score ?? 0;
      const ident = id.includes(lower) ? 0.9 : 0;
      score = Math.max(title >= 0.3 ? title : 0, ident);
    }
    if (score > 0) scored.push({ r, score, index });
  });
  // Equal matches: the closer (shorter) name first, then the listed order.
  return scored
    .sort((a, b) => b.score - a.score || a.r.title.length - b.r.title.length || a.index - b.index)
    .map((s) => s.r);
}

/** Milestones in the order an aside lists them: active, planned, then
 *  closed ones, each by title. */
export function orderMilestones<T extends { status: string; title: string }>(rows: T[]): T[] {
  const order: Record<string, number> = { active: 0, planned: 1, completed: 2, cancelled: 3 };
  return [...rows].sort(
    (a, b) => (order[a.status] ?? 4) - (order[b.status] ?? 4) || a.title.localeCompare(b.title, undefined, { sensitivity: "base" }),
  );
}

/** Offer "Create …" for a typed name that no record already has. */
export function canOfferCreate(records: PickerRecord[], query: string): boolean {
  const name = query.trim().toLowerCase();
  if (name.length === 0) return false;
  return !records.some((r) => r.title.trim().toLowerCase() === name || r.identifier.toLowerCase() === name);
}
