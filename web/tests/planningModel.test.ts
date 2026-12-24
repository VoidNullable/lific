import { describe, expect, test } from "bun:test";
import type { Milestone, MilestoneCheck, MilestoneIssue } from "../src/lib/api";
import {
  blockingReason,
  deliveryModel,
  gateModel,
  milestoneVerdict,
  outstanding,
  shortDay,
  targetIsDraft,
} from "../src/lib/planning/shared/milestoneModel";

const NOW = new Date(2026, 11, 17, 12);

function issue(id: number, status: string, extra: Partial<MilestoneIssue> = {}): MilestoneIssue {
  return {
    id,
    identifier: `PAY-${id}`,
    title: `Issue ${id}`,
    status,
    priority: "none",
    module_id: null,
    in_baseline: true,
    sources: [{ kind: "direct", id, identifier: `PAY-${id}`, added_at: "2026-12-03 08:00:00" }],
    blocked_by: [],
    added_at: "2026-12-03 08:00:00",
    ...extra,
  };
}

function check(number: number, result: MilestoneCheck["result"], required = true, at = "2026-12-16 15:00:00"): MilestoneCheck {
  return {
    id: 100 + number,
    milestone_id: 1,
    number,
    identifier: `PAY-MS-1-C${number}`,
    title: `Check ${number}`,
    description: "",
    required,
    result,
    created_at: "2026-12-03 08:00:00",
    updated_at: at,
    history: result === "pending" ? [] : [{
      id: number, result, note: "", url: null, attachment: null, verified_by: "blake", transport: "web", recorded_at: at,
    }],
  };
}

/** The refunds pilot from the design brief: four Issues closed, one added
 *  after the start, one removed, C1 failed, C2 passed. */
function pilot(over: Partial<Milestone> = {}): Milestone {
  const issues = [issue(1, "done"), issue(2, "done"), issue(3, "done"), issue(11, "done", { in_baseline: false })];
  const checks = [check(1, "failed"), check(2, "passed")];
  return {
    id: 1,
    project_id: 1,
    sequence: 1,
    identifier: "PAY-MS-1",
    title: "Refunds pilot",
    goal: "Open refunds to ten pilot stores once retries are safe.",
    status: "active",
    start_date: null,
    target_date: "2026-12-31",
    activated_at: "2026-12-03 08:02:00",
    activated_by: "blake",
    closed_at: null,
    closed_by: null,
    created_at: "2026-12-01 08:00:00",
    updated_at: "2026-12-16 15:00:00",
    figures: { baseline: 4, scope: 4, added: 1, removed: 1, delivered: 4, baseline_delivered: 3, cancelled: 0, open: 0, blocked: 0 },
    figures_final: false,
    plan_count: 1,
    feature_count: 0,
    check_summary: { total: 2, required: 2, passed: 1, failed: 1, pending: 0, blocking: 1 },
    can_complete: false,
    issues,
    plans: [],
    features: [],
    removed: [{ id: 6, identifier: "PAY-6", title: "Rate limit", baseline_status: "todo", status: "done" }],
    checks,
    ...over,
  };
}

describe("the line", () => {
  test("a closed milestone draws its frozen figures, not today's statuses", () => {
    const m = pilot({
      status: "completed",
      figures_final: true,
      issues: [issue(1, "todo"), issue(2, "todo"), issue(3, "done"), issue(4, "done")],
    });
    const model = deliveryModel(m);
    expect(model.delivered).toBe(m.figures.delivered);
    expect(model.counted).toBe(m.figures.delivered + m.figures.open);
  });

  test("one segment per counted Issue, delivered first, added ones marked", () => {
    const model = deliveryModel(pilot());
    expect(model.counted).toBe(4);
    expect(model.delivered).toBe(4);
    expect(model.segments.map((s) => s.state)).toEqual(["delivered", "delivered", "delivered", "delivered"]);
    expect(model.segments.filter((s) => s.added).map((s) => s.identifier)).toEqual(["PAY-11"]);
    expect(model.lead).toBe("4 of 4");
    expect(model.rest).toBe(" delivered · 1 added and 1 removed since the start");
    expect(model.label).toBe("4 of 4 delivered, 1 added and 1 removed since the start");
    expect(model.merged).toBe(false);
  });

  test("cancelled work is not on the line, in-progress work is told apart", () => {
    const m = pilot({
      issues: [issue(1, "done"), issue(2, "active"), issue(3, "todo"), issue(4, "cancelled")],
      figures: { baseline: 4, scope: 4, added: 0, removed: 0, delivered: 1, baseline_delivered: 1, cancelled: 1, open: 2, blocked: 0 },
    });
    const model = deliveryModel(m, { changes: false });
    expect(model.segments.map((s) => s.state)).toEqual(["delivered", "progress", "open"]);
    expect(`${model.lead}${model.rest}`).toBe("1 of 3 delivered · 1 in progress");
  });

  test("before activation nothing is marked as added", () => {
    const m = pilot({ status: "planned", activated_at: null, figures: { ...pilot().figures, baseline: null, added: 0, removed: 0 } });
    const model = deliveryModel(m);
    expect(model.started).toBe(false);
    expect(model.segments.some((s) => s.added)).toBe(false);
    expect(model.rest).toBe(" delivered");
  });

  test("a list payload still draws from the figures", () => {
    const model = deliveryModel(pilot({ issues: [], checks: [] }));
    expect(model.counted).toBe(4);
    expect(model.delivered).toBe(4);
  });

  test("over forty Issues the segments merge into one meter", () => {
    const many = Array.from({ length: 41 }, (_, i) => issue(i + 1, i < 10 ? "done" : "todo"));
    const model = deliveryModel(pilot({ issues: many }));
    expect(model.merged).toBe(true);
    expect(model.counted).toBe(41);
  });
});

describe("the gate and the verdict", () => {
  test("each check is a stamp named by result, linked into its milestone", () => {
    const stamps = gateModel(pilot({ checks: [check(2, "passed", false), check(1, "failed")] }), "PAY");
    expect(stamps.map((s) => s.name)).toEqual(["C1 failed", "C2 passed (optional)"]);
    expect(stamps[0].href).toBe("/PAY/milestones/PAY-MS-1?check=1");
  });

  test("every Issue closed, a check failed: not ready, and why", () => {
    const verdict = milestoneVerdict(pilot(), NOW);
    expect(verdict.tone).toBe("blocked");
    expect(verdict.title).toBe("Not ready to complete");
    expect(verdict.detail).toBe("All 4 Issues are closed. Check C1 failed on Dec 16.");
    expect(blockingReason(pilot())).toBe("C1 failed");
  });

  test("every required check passed: ready, even with optional ones pending", () => {
    const m = pilot({
      checks: [check(1, "passed"), check(2, "pending", false)],
      check_summary: { total: 2, required: 1, passed: 1, failed: 0, pending: 1, blocking: 0 },
      can_complete: true,
    });
    const verdict = milestoneVerdict(m, NOW);
    expect(verdict.tone).toBe("ready");
    expect(verdict.detail).toBe("All 4 Issues are closed. Every required check passed.");
    expect(blockingReason(m)).toBe("");
  });

  test("open work with nothing blocking is not called ready", () => {
    const m = pilot({
      issues: [issue(1, "done"), issue(2, "todo")],
      figures: { ...pilot().figures, scope: 2, delivered: 1, open: 1 },
      checks: [],
      check_summary: { total: 0, required: 0, passed: 0, failed: 0, pending: 0, blocking: 0 },
      can_complete: true,
    });
    const verdict = milestoneVerdict(m, NOW);
    expect(verdict.tone).toBe("open");
    expect(verdict.title).toBe("Work still open");
    expect(verdict.detail).toBe("1 Issue is still open. No required checks.");
  });

  test("pending checks and open work are both named", () => {
    const m = pilot({
      issues: [issue(1, "done"), issue(2, "todo")],
      figures: { ...pilot().figures, scope: 2, delivered: 1, open: 1 },
      checks: [check(1, "pending"), check(2, "pending")],
      check_summary: { total: 2, required: 2, passed: 0, failed: 0, pending: 2, blocking: 2 },
    });
    expect(milestoneVerdict(m, NOW).detail).toBe("1 Issue is still open. Checks C1 and C2 have no result yet.");
    expect(blockingReason(m)).toBe("C1 pending, C2 pending");
  });

  test("a failed check does not hide a pending one", () => {
    const m = pilot({
      checks: [check(1, "failed"), check(2, "pending"), check(3, "pending", false)],
      check_summary: { total: 3, required: 2, passed: 0, failed: 1, pending: 2, blocking: 2 },
    });
    expect(milestoneVerdict(m, NOW).detail).toBe(
      "All 4 Issues are closed. Check C1 failed on Dec 16. Check C2 has no result yet.",
    );
  });

  test("many blocking checks stay one short line", () => {
    const at = (numbers: number[], result: MilestoneCheck["result"]) => numbers.map((n) => check(n, result));
    const detail = (checks: MilestoneCheck[]) => milestoneVerdict(pilot({ checks }), NOW).detail.replace("All 4 Issues are closed. ", "");
    expect(detail([...at([1, 2, 3], "failed"), ...at([4, 5, 6, 7, 8, 9, 10, 11, 12], "pending")])).toBe(
      "Checks C1 to C3 failed. Checks C4 to C12 have no result yet.",
    );
    // A passed check between two others is never read as part of a range.
    expect(detail([...at([1, 3], "pending"), check(2, "passed")])).toBe("Checks C1 and C3 have no result yet.");
    expect(detail(at([1, 3, 5, 7, 9, 10, 11], "pending"))).toBe("Checks C1, C3, C5 and 4 more have no result yet.");
  });

  test("planned, completed and cancelled read as such", () => {
    expect(milestoneVerdict(pilot({ status: "planned", activated_at: null }), NOW).title).toBe("Not started");
    const done = milestoneVerdict(pilot({ status: "completed", closed_at: "2026-12-20 10:00:00" }), NOW);
    expect(done.title).toBe("Completed on Dec 20");
    expect(done.detail).toBe("4 of 4 delivered.");
    expect(milestoneVerdict(pilot({ status: "cancelled", closed_at: "2026-12-18 10:00:00" }), NOW).tone).toBe("cancelled");
  });
});

describe("outstanding", () => {
  test("failed checks first, then pending, then Issues held by a blocker", () => {
    const blocker = { id: 10, project_id: 1, identifier: "PAY-10", title: "Upgrade the SDK", status: "todo" };
    const m = pilot({
      issues: [issue(13, "todo", { blocked_by: [blocker] }), issue(14, "done", { blocked_by: [blocker] })],
      checks: [check(2, "pending"), check(1, "failed"), check(3, "passed")],
    });
    const items = outstanding(m, "PAY");
    expect(items.map((i) => (i.kind === "check" ? `${i.check.number}:${i.check.result}` : `${i.issue.identifier}<${i.blocker.identifier}`)))
      .toEqual(["1:failed", "2:pending", "PAY-13<PAY-10"]);
    expect(items[0].kind === "check" && items[0].href).toBe("/PAY/milestones/PAY-MS-1?check=1");
  });

  test("nothing outstanding when every required check passed and nothing is blocked", () => {
    expect(outstanding(pilot({ checks: [check(1, "passed")] }), "PAY")).toEqual([]);
  });
});

describe("dates", () => {
  test("server timestamps are UTC; plain dates are calendar days", () => {
    expect(shortDay("2026-12-31", NOW)).toBe("Dec 31");
    expect(shortDay("2025-01-02", NOW)).toBe("Jan 2, 2025");
    expect(shortDay("2026-12-16 15:00:00", NOW)).toMatch(/^Dec 1[67]$/);
  });

  test("a target is a draft only while the milestone is planned", () => {
    expect(targetIsDraft({ status: "planned", target_date: "2027-01-16" })).toBe(true);
    expect(targetIsDraft({ status: "active", target_date: "2026-12-31" })).toBe(false);
    expect(targetIsDraft({ status: "planned", target_date: null })).toBe(false);
  });
});
