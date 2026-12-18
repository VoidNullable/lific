// The issue scope shared by List, Board and Graph: All, Recent, Open or
// Closed. A scope narrows the result of the filter and search pipeline; it
// never rewrites the persisted filters themselves (LIF-308). Every issue
// view applies it through `scopeIssues`, so switching between /issues,
// /board and /graph shows the same set.

import { TERMINAL_STATUSES } from "./grouping";
import type { IssueRow } from "../sync/types";

export type IssueScope = "all" | "recent" | "open" | "closed";
export const ISSUE_SCOPES = ["all", "recent", "open", "closed"] as const;

/** Recent is the newest slice by last update, after filters and search. */
export const RECENT_LIMIT = 20;

export function isIssueScope(id: unknown): id is IssueScope {
  return typeof id === "string" && (ISSUE_SCOPES as readonly string[]).includes(id);
}

export function isClosedStatus(status: string): boolean {
  return TERMINAL_STATUSES.includes(status);
}

/** Whether issues in `status` belong to the scope. Recent and All admit
 *  every status. */
export function scopeAdmitsStatus(scope: IssueScope, status: string): boolean {
  if (scope === "open") return !isClosedStatus(status);
  if (scope === "closed") return isClosedStatus(status);
  return true;
}

/** Most recently updated first. Equal timestamps fall back to the higher
 *  numeric id, so every view picks the same Recent slice whatever order its
 *  input arrived in. */
export function compareRecent(
  a: { id: number; updated_at: string },
  b: { id: number; updated_at: string },
): number {
  return b.updated_at.localeCompare(a.updated_at) || b.id - a.id;
}

/** Narrow an already filtered, searched and sorted list to a scope. Recent
 *  reorders by most recent update; every other scope keeps the input order. */
export function scopeIssues<T extends { id: number; status: string; updated_at: string }>(
  issues: readonly T[],
  scope: IssueScope,
): T[] {
  switch (scope) {
    case "recent":
      return [...issues].sort(compareRecent).slice(0, RECENT_LIMIT);
    case "open":
    case "closed":
      return issues.filter((issue) => scopeAdmitsStatus(scope, issue.status));
    default:
      return [...issues];
  }
}

export type ScopeCounts = { all: number; open: number; closed: number };

/** Project-wide tallies for the scope tabs, independent of filters. */
export function scopeCounts(statuses: readonly { status: string; count: number }[]): ScopeCounts {
  let open = 0, closed = 0;
  for (const { status, count } of statuses) {
    if (isClosedStatus(status)) closed += count;
    else open += count;
  }
  return { all: open + closed, open, closed };
}

// ── Graph refresh: did anything the view depends on change? ──
//
// The graph keeps its pan and zoom across a focus or realtime refresh when
// nothing changed. "Nothing" has to cover every field filters, search,
// scope and the cards read, not only what a card draws: a label, module,
// assignee, wait, preview or update stamp changes which issues are shown.

/** Every field of an index row except its delivery sequence number. */
export function issueRowSignature(row: IssueRow): string {
  return JSON.stringify([
    row.id, row.identifier, row.title, row.status, row.priority,
    row.module_id, row.sort_order, row.start_date, row.target_date,
    row.created_at, row.updated_at, row.preview, row.labels,
    row.waits ?? [], row.needs_human ?? false, row.assignees ?? [],
  ]);
}

export function sameIssueRows(a: readonly IssueRow[], b: readonly IssueRow[]): boolean {
  return a.length === b.length && a.every((row, n) => issueRowSignature(row) === issueRowSignature(b[n]));
}

/** What a graph card draws. A change here needs a fresh canvas; any other
 *  change only re-derives the visible set. */
export function issueCardSignature(row: Pick<IssueRow, "id" | "identifier" | "title" | "status" | "priority">): string {
  return JSON.stringify([row.id, row.identifier, row.title, row.status, row.priority]);
}

// ── Carrying an implicit scope between views ──
//
// A saved scope (an explicit tab choice) is read from storage. Without one,
// List and Board show All while a Graph opened directly shows Open. Once one
// of the views has resolved a scope in this tab, the others reuse it, so
// switching views never changes the set just because nothing was saved.
// Keyed by account and project: another account or project never inherits it.

const carried = new Map<string, IssueScope>();

function carryKey(account: string | number | null | undefined, projectId: string): string {
  return `${account ?? "anon"}:${projectId}`;
}

export function carriedScope(
  account: string | number | null | undefined,
  projectId: string,
): IssueScope | null {
  return carried.get(carryKey(account, projectId)) ?? null;
}

export function carryScope(
  account: string | number | null | undefined,
  projectId: string,
  scope: IssueScope,
): void {
  carried.set(carryKey(account, projectId), scope);
}

/** Tests only. */
export function resetCarriedScopes(): void {
  carried.clear();
}

/** Saved choice first, then the scope another view resolved in this tab,
 *  then the view's own default. */
export function resolveScope(
  saved: string | null,
  carriedValue: IssueScope | null,
  fallback: IssueScope,
): IssueScope {
  if (isIssueScope(saved)) return saved;
  return carriedValue ?? fallback;
}
