import { describe, expect, test } from "bun:test";
import type { Issue, IssueWait } from "../src/lib/api";
import { describeDue, holdsOf } from "../src/lib/issues/holds";

const issue = (fields: Partial<Issue>) => ({ status: "todo", ...fields }) as Issue;
const read = (statuses: Record<string, string>) =>
  new Map(Object.entries(statuses).map(([id, status]) => [id, issue({ identifier: id, status })]));
const TODAY = "2026-12-22";

describe("holdsOf", () => {
  const blocked = issue({ blocked_by: ["A-1", "A-2", "A-3", "A-3"] });

  test("only done clears a blocker: a cancelled one still holds", () => {
    const holds = holdsOf(blocked, read({ "A-1": "done", "A-2": "cancelled", "A-3": "active" }), true, TODAY);
    expect(holds.blockers.map((b) => b.id)).toEqual(["A-2", "A-3"]);
    expect(holds.checking).toBe(false);
  });

  test("an unread status is neither a blocker nor an all-clear until reads settle", () => {
    const partial = read({ "A-1": "done", "A-3": "todo" });
    const loading = holdsOf(blocked, partial, false, TODAY);
    expect(loading.blockers.map((b) => b.id)).toEqual(["A-3"]);
    expect(loading.checking).toBe(true);
    const settled = holdsOf(blocked, partial, true, TODAY);
    expect(settled.blockers.map((b) => b.id)).toEqual(["A-2", "A-3"]);
    expect(settled.checking).toBe(false);
  });

  test("a hidden blocker holds without a name, and nothing means nothing", () => {
    expect(holdsOf(issue({ hidden_blocker: true }), new Map(), true, TODAY)).toMatchObject({ blockers: [], hidden: true });
    expect(holdsOf(issue({}), new Map(), false, TODAY)).toEqual({ blockers: [], hidden: false, checking: false, waits: [] });
  });

  test("waits come most pressing first", () => {
    const date = (id: number, earliest: string, latest: string) =>
      ({ id, issue_id: 1, kind: "date", earliest, latest, state: "holding" }) as IssueWait;
    const waits = [date(1, "2026-12-20", "2026-12-24"), date(2, "2026-12-28", "2026-12-28"), date(3, "2026-12-01", "2026-12-10")];
    expect(holdsOf(issue({ waits }), new Map(), true, TODAY).waits.map((w) => w.state)).toEqual(["overdue", "holding", "due"]);
  });
});

test("describeDue names nearby days and never calls closed work late", () => {
  const now = new Date(2026, 11, 22, 12).getTime();
  const due = (target_date: string | null, status = "todo") => describeDue({ target_date, status } as Issue, now);
  expect(due(null)).toBeNull();
  expect(due("2026-12-22")).toMatchObject({ value: "Today", text: "Due today" });
  expect(due("2026-12-23")).toMatchObject({ value: "Tomorrow", text: "Due tomorrow" });
  expect(due("2026-12-10")!.text).toStartWith("Overdue, due ");
  expect(due("2026-12-10", "done")).toMatchObject({ tone: "" });
  expect(due("2026-12-10", "done")!.text).toStartWith("Due ");
});
