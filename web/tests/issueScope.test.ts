import { beforeEach, describe, expect, test } from "bun:test";
import {
  RECENT_LIMIT,
  carriedScope,
  carryScope,
  issueCardSignature,
  sameIssueRows,
  resetCarriedScopes,
  resolveScope,
  scopeAdmitsStatus,
  scopeCounts,
  scopeIssues,
} from "../src/lib/issues/scope";
import type { IssueRow } from "../src/lib/sync/types";

const STATUSES = ["backlog", "todo", "active", "done", "cancelled"];
// Twelve issues, ten open: the reported case where the board showed twelve.
const rows = Array.from({ length: 12 }, (_, n) => ({
  id: n + 1,
  status: n === 4 ? "done" : n === 9 ? "cancelled" : STATUSES[n % 3],
  updated_at: `2026-12-${String(n + 1).padStart(2, "0")}T00:00:00Z`,
}));

describe("scopeIssues", () => {
  test("Open keeps the ten open issues in input order", () => {
    const open = scopeIssues(rows, "open");
    expect(open.map((r) => r.id)).toEqual([1, 2, 3, 4, 6, 7, 8, 9, 11, 12]);
  });

  test("Closed keeps done and cancelled", () => {
    expect(scopeIssues(rows, "closed").map((r) => r.id)).toEqual([5, 10]);
  });

  test("All returns every status, as a copy", () => {
    const all = scopeIssues(rows, "all");
    expect(all).toEqual(rows);
    expect(all).not.toBe(rows);
  });

  test("Recent is the newest slice by update, capped", () => {
    const many = Array.from({ length: RECENT_LIMIT + 5 }, (_, n) => ({
      id: n,
      status: "done",
      updated_at: new Date(Date.UTC(2026, 0, 1 + n)).toISOString(),
    }));
    const recent = scopeIssues(many, "recent");
    expect(recent).toHaveLength(RECENT_LIMIT);
    expect(recent[0].id).toBe(RECENT_LIMIT + 4);
  });

  test("Recent breaks timestamp ties by numeric id, whatever the input order", () => {
    const stamp = "2026-12-18T00:00:00Z";
    const tied = Array.from({ length: RECENT_LIMIT + 10 }, (_, n) => ({ id: n + 1, status: "todo", updated_at: stamp }));
    const expected = Array.from({ length: RECENT_LIMIT }, (_, n) => RECENT_LIMIT + 10 - n);
    const shuffled = [...tied].sort((a, b) => ((a.id * 7919) % 31) - ((b.id * 7919) % 31));
    expect(scopeIssues(tied, "recent").map((r) => r.id)).toEqual(expected);
    expect(scopeIssues([...tied].reverse(), "recent").map((r) => r.id)).toEqual(expected);
    expect(scopeIssues(shuffled, "recent").map((r) => r.id)).toEqual(expected);
    // Ids compare as numbers, not strings: 10 is newer than 9.
    expect(scopeIssues([{ id: 9, status: "todo", updated_at: stamp }, { id: 10, status: "todo", updated_at: stamp }], "recent")[0].id).toBe(10);
  });

  test("board columns outside the scope are excluded", () => {
    expect(STATUSES.filter((s) => scopeAdmitsStatus("open", s))).toEqual(["backlog", "todo", "active"]);
    expect(STATUSES.filter((s) => scopeAdmitsStatus("closed", s))).toEqual(["done", "cancelled"]);
    expect(STATUSES.every((s) => scopeAdmitsStatus("recent", s))).toBe(true);
  });

  test("counts tally the whole set", () => {
    expect(scopeCounts([
      { status: "backlog", count: 1 }, { status: "todo", count: 7 }, { status: "active", count: 2 },
      { status: "done", count: 1 }, { status: "cancelled", count: 1 },
    ])).toEqual({ all: 12, open: 10, closed: 2 });
  });
});

describe("graph refresh change detection", () => {
  const row = (over: Partial<IssueRow> = {}): IssueRow => ({
    kind: "issue", seq: 1, deleted: false, id: 1, identifier: "T-1", title: "One",
    status: "todo", priority: "none", module_id: null, sort_order: 1,
    start_date: null, target_date: null, created_at: "2026-12-01T00:00:00Z",
    updated_at: "2026-12-01T00:00:00Z", preview: "", labels: [], ...over,
  });

  test("a new delivery sequence alone is not a change", () => {
    expect(sameIssueRows([row()], [row({ seq: 9 })])).toBe(true);
  });

  test("every field filters, search and scope read counts as a change", () => {
    const changes: Partial<IssueRow>[] = [
      { module_id: 4 },
      { labels: ["bug"] },
      { assignees: [{ kind: "user", username: "ada" } as never] },
      { needs_human: true },
      { waits: [{ kind: "date" } as never] },
      { updated_at: "2026-12-02T00:00:00Z" },
      { preview: "now with words" },
      { status: "done" },
      { priority: "high" },
      { title: "Renamed" },
    ];
    for (const change of changes) expect(sameIssueRows([row()], [row(change)])).toBe(false);
    expect(sameIssueRows([row()], [row(), row({ id: 2 })])).toBe(false);
  });

  test("only drawn fields need a fresh canvas", () => {
    expect(issueCardSignature(row({ labels: ["bug"], module_id: 3 }))).toBe(issueCardSignature(row()));
    expect(issueCardSignature(row({ status: "active" }))).not.toBe(issueCardSignature(row()));
  });
});

describe("resolveScope and carrying", () => {
  beforeEach(() => resetCarriedScopes());

  test("a saved choice wins, including an explicit All on the graph", () => {
    expect(resolveScope("all", "open", "open")).toBe("all");
    expect(resolveScope("closed", null, "all")).toBe("closed");
  });

  test("a graph opened directly defaults to Open, the list to All", () => {
    expect(resolveScope(null, null, "open")).toBe("open");
    expect(resolveScope(null, null, "all")).toBe("all");
  });

  test("an unknown stored value falls through", () => {
    expect(resolveScope("bogus", null, "open")).toBe("open");
  });

  test("an implicit scope carries to another view of the same account and project only", () => {
    carryScope(1, "7", "all");
    expect(resolveScope(null, carriedScope(1, "7"), "open")).toBe("all");
    expect(carriedScope(2, "7")).toBeNull();
    expect(carriedScope(1, "8")).toBeNull();
    expect(carriedScope(null, "7")).toBeNull();
  });
});
