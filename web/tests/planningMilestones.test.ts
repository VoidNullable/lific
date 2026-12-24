import { describe, expect, test } from "bun:test";
import type { Milestone, MilestoneCheckSummary, MilestoneIssue } from "../src/lib/api";
import {
  acceptanceSummary,
  baselineRows,
  featureNote,
  groupMilestones,
  headerMeta,
  planNote,
  reachNote,
  removedNote,
  rowDate,
  scopeRows,
  workCount,
} from "../src/lib/planning/milestones/model";

const NOW = new Date(2026, 11, 17, 12);

function issue(id: number, status: string, extra: Partial<MilestoneIssue> = {}): MilestoneIssue {
  return {
    id,
    identifier: `PAY-${id}`,
    title: `Issue ${id}`,
    status,
    priority: "none",
    module_id: 1,
    module_name: "Billing",
    in_baseline: true,
    sources: [{ kind: "direct", id, identifier: `PAY-${id}`, added_at: "2026-12-03 08:00:00" }],
    blocked_by: [],
    added_at: "2026-12-03 08:00:00",
    ...extra,
  };
}

const summary = (over: Partial<MilestoneCheckSummary> = {}): MilestoneCheckSummary => ({
  total: 0, required: 0, passed: 0, failed: 0, pending: 0, blocking: 0, ...over,
});

function milestone(over: Partial<Milestone> = {}): Milestone {
  return {
    id: 1,
    project_id: 1,
    sequence: 1,
    identifier: "PAY-MS-1",
    title: "Refunds pilot",
    goal: "",
    status: "active",
    start_date: null,
    target_date: null,
    activated_at: "2026-12-03 20:02:00",
    activated_by: "blake",
    closed_at: null,
    closed_by: null,
    created_at: "2026-12-01 08:00:00",
    updated_at: "2026-12-16 08:00:00",
    figures: {
      baseline: 4, scope: 4, added: 1, removed: 1, delivered: 4, baseline_delivered: 3, cancelled: 0, open: 0, blocked: 0,
    },
    figures_final: false,
    plan_count: 0,
    feature_count: 0,
    check_summary: summary(),
    can_complete: true,
    issues: [],
    plans: [],
    features: [],
    removed: [],
    checks: [],
    ...over,
  };
}

describe("reachNote", () => {
  test("an Issue picked directly and through a Plan is counted once", () => {
    const i = issue(1, "done", {
      sources: [
        { kind: "direct", id: 1, identifier: "PAY-1", added_at: "" },
        { kind: "plan", id: 2, identifier: "PAY-PLAN-2", added_at: "" },
      ],
    });
    expect(reachNote(i)).toBe("Also in PAY-PLAN-2, counted once");
  });

  test("an Issue reached only through a Plan names it", () => {
    expect(reachNote(issue(3, "todo", { sources: [{ kind: "plan", id: 4, identifier: "PAY-PLAN-4", added_at: "" }] })))
      .toBe("Through PAY-PLAN-4");
  });

  test("two containers and no direct pick still read as one Issue", () => {
    expect(
      reachNote(issue(3, "todo", {
        sources: [
          { kind: "plan", id: 4, identifier: "PAY-PLAN-4", added_at: "" },
          { kind: "feature", id: 1, identifier: "PAY-FEAT-1", added_at: "" },
        ],
      })),
    ).toBe("Through PAY-PLAN-4 and PAY-FEAT-1, counted once");
  });

  test("a direct pick alone says nothing", () => {
    expect(reachNote(issue(1, "todo"))).toBeNull();
  });
});

describe("scopeRows", () => {
  test("open work first, delivered next, cancelled last and not counted", () => {
    const m = milestone({
      issues: [issue(1, "done"), issue(2, "cancelled"), issue(3, "todo"), issue(4, "active")],
    });
    const rows = scopeRows(m, NOW);
    expect(rows.map((r) => r.issue.identifier)).toEqual(["PAY-4", "PAY-3", "PAY-1", "PAY-2"]);
    expect(rows.find((r) => r.issue.id === 2)).toMatchObject({ counted: false, note: "Cancelled, not counted" });
  });

  test("work added after the start says when, in place of its Module", () => {
    const m = milestone({ issues: [issue(11, "done", { in_baseline: false, added_at: "2026-12-09 15:00:00" })] });
    expect(scopeRows(m, NOW)[0].side).toEqual({ text: "Added Dec 9", tone: "added" });
  });

  test("before activation nothing is 'added': the Module shows", () => {
    const m = milestone({
      status: "planned",
      activated_at: null,
      figures: { ...milestone().figures, baseline: null },
      issues: [issue(5, "todo", { in_baseline: false })],
    });
    expect(scopeRows(m, NOW)[0].side).toEqual({ text: "Billing", tone: "faint" });
  });

  test("an open Issue names its blockers; a closed one does not", () => {
    const blocker = { id: 10, project_id: 1, identifier: "PAY-10", title: "SDK", status: "todo" };
    const m = milestone({
      issues: [issue(13, "todo", { blocked_by: [blocker] }), issue(14, "done", { blocked_by: [blocker] })],
    });
    const rows = scopeRows(m, NOW);
    expect(rows[0].note).toBe("Blocked by PAY-10, not in this milestone");
    expect(rows[1].note).toBeNull();

    // One in scope is already listed; the other has to be named as outside.
    const inScope = { ...blocker, id: 12, identifier: "PAY-12" };
    const both = milestone({ issues: [issue(12, "todo"), issue(13, "todo", { blocked_by: [inScope, blocker] })] });
    expect(scopeRows(both, NOW)[1].note).toBe("Blocked by PAY-12 · Blocked by PAY-10, not in this milestone");
  });
});

describe("baselineRows", () => {
  test("the starting scope keeps removed work, at its starting status", () => {
    const m = milestone({
      issues: [issue(3, "done", { baseline_status: "active" }), issue(11, "done", { in_baseline: false })],
      removed: [{ id: 6, identifier: "PAY-6", title: "Rate limit", baseline_status: "todo", status: "todo" }],
    });
    expect(baselineRows(m)).toEqual([
      { id: 3, identifier: "PAY-3", title: "Issue 3", status: "active", inScope: true },
      { id: 6, identifier: "PAY-6", title: "Rate limit", status: "todo", inScope: false },
    ]);
  });

  test("removed work is never delivered, even when it is done", () => {
    expect(removedNote({ id: 6, identifier: "PAY-6", title: "", baseline_status: "todo", status: "done" })).toBe("Not counted");
    expect(removedNote({ id: 6, identifier: "PAY-6", title: "", baseline_status: "todo", status: null })).toBe("No longer in this project, not counted");
  });
});

describe("notes on linked Plans and Features", () => {
  test("a Plan speaks of the Issues chosen from it, not its later steps", () => {
    expect(planNote({ chosen_count: 3, step_count: 5, done_count: 5 })).toBe("3 Issues chosen · 5 of 5 steps done");
    expect(planNote({ chosen_count: 0, step_count: 1, done_count: 0 })).toBe("No Issues chosen · 0 of 1 step done");
  });

  test("a Feature linked with none of its Issues brings no backlog", () => {
    expect(featureNote({ chosen_count: 0 })).toBe("Linked for context, none of its Issues chosen");
    expect(featureNote({ chosen_count: 1 })).toBe("1 Issue chosen");
  });
});

describe("headerMeta", () => {
  test("an active Milestone states its start, size and committed target", () => {
    const parts = headerMeta(milestone({ target_date: "2026-12-31" }), NOW);
    expect(parts).toEqual([
      { before: "Started ", value: "Dec 3", after: " with 4 Issues" },
      { before: "Target ", value: "Dec 31", after: undefined, draft: false },
    ]);
  });

  test("a planned target is a draft, and a planned start is only a plan", () => {
    const m = milestone({
      status: "planned",
      activated_at: null,
      start_date: "2026-12-27",
      target_date: "2027-01-16",
      figures: { ...milestone().figures, baseline: null },
    });
    expect(headerMeta(m, NOW)).toEqual([
      { before: "Planned to start ", value: "Dec 27" },
      { before: "Target ", value: "Jan 16, 2027", after: ", draft", draft: true },
    ]);
  });

  test("missing dates are left out, not dashed", () => {
    expect(headerMeta(milestone({ status: "planned", activated_at: null }), NOW)).toEqual([]);
  });
});

describe("index", () => {
  test("active, then planned, then closed with the latest close first", () => {
    const rows = [
      milestone({ id: 1, sequence: 1, status: "completed", closed_at: "2026-11-01 00:00:00" }),
      milestone({ id: 2, sequence: 2, status: "planned" }),
      milestone({ id: 3, sequence: 3, status: "active", target_date: "2027-01-10" }),
      milestone({ id: 4, sequence: 4, status: "active", target_date: "2026-12-31" }),
      milestone({ id: 5, sequence: 5, status: "cancelled", closed_at: "2026-12-01 00:00:00" }),
      milestone({ id: 6, sequence: 6, status: "active" }),
    ];
    expect(groupMilestones(rows).map((g) => [g.key, g.rows.map((m) => m.id)])).toEqual([
      ["active", [4, 3, 6]],
      ["planned", [2]],
      ["closed", [5, 1]],
    ]);
  });

  test("a project with none gets no empty groups", () => {
    expect(groupMilestones([])).toEqual([]);
  });

  test("acceptance is counts, worst first, never a percentage", () => {
    expect(acceptanceSummary(summary())).toEqual({ tone: "none", text: "No checks" });
    expect(acceptanceSummary(summary({ total: 2, required: 2, passed: 1, failed: 1, blocking: 1 })))
      .toEqual({ tone: "failed", text: "1 check failed" });
    expect(acceptanceSummary(summary({ total: 2, required: 2, passed: 1, pending: 1, blocking: 1 })))
      .toEqual({ tone: "pending", text: "1 awaiting a result" });
    expect(acceptanceSummary(summary({ total: 2, required: 2, passed: 2 })))
      .toEqual({ tone: "passed", text: "All checks passed" });
    for (const s of [summary({ total: 3, required: 2, passed: 2, pending: 1 })]) {
      expect(acceptanceSummary(s).text).not.toContain("%");
    }
  });

  test("delivered work at 100% still shows a failed check beside it", () => {
    const m = milestone({ check_summary: summary({ total: 2, required: 2, passed: 1, failed: 1, blocking: 1 }), can_complete: false });
    expect(workCount(m)).toEqual({ delivered: 4, counted: 4 });
    expect(acceptanceSummary(m.check_summary).tone).toBe("failed");
  });

  test("cancelled Issues are not counted", () => {
    const m = milestone({ figures: { ...milestone().figures, scope: 5, cancelled: 1 } });
    expect(workCount(m).counted).toBe(4);
  });

  test("the date column: a draft target, then the actual close", () => {
    expect(rowDate(milestone({ status: "planned", target_date: "2027-01-16" }), NOW)).toEqual({ text: "Jan 16, 2027, draft", draft: true });
    expect(rowDate(milestone({ target_date: "2026-12-31" }), NOW)).toEqual({ text: "Dec 31", draft: false });
    expect(rowDate(milestone({ status: "completed", target_date: "2026-12-31", closed_at: "2026-12-20 10:00:00" }), NOW))
      .toEqual({ text: "Done Dec 20", draft: false });
    expect(rowDate(milestone(), NOW)).toBeNull();
  });
});
