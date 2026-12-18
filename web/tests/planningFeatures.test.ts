import { describe, expect, test } from "bun:test";
import type { Feature, FeatureIssue, FeaturePlan, PlanStep } from "../src/lib/api";
import {
  indexFigures,
  groupByHome,
  matchingFeatures,
  moduleNote,
  nameList,
  planLine,
  splitIndex,
  splitWork,
  statementLead,
  stepPlaceText,
  stepPlaces,
  summaryLine,
} from "../src/lib/planning/features/model";

const NOW = new Date(2026, 11, 17, 12);

function issue(id: number, status: string, extra: Partial<FeatureIssue> = {}): FeatureIssue {
  return {
    id,
    identifier: `PAY-${id}`,
    title: `Issue ${id}`,
    status,
    priority: "none",
    module_id: 1,
    module_name: "Billing",
    linked_at: "2026-11-20 10:00:00",
    ...extra,
  };
}

function feature(extra: Partial<Feature> = {}): Feature {
  return {
    id: 1,
    project_id: 1,
    sequence: 1,
    identifier: "PAY-FEAT-1",
    module_id: 1,
    module_name: "Billing",
    title: "Refunds",
    description: "Customers can return all or part of a payment.",
    status: "active",
    created_at: "2026-11-09 10:00:00",
    updated_at: "2026-11-20 10:00:00",
    issue_count: 2,
    open_issue_count: 1,
    plan_count: 2,
    issues: [],
    plans: [],
    ...extra,
  };
}

function step(id: number, issueId: number | null, children: PlanStep[] = []): PlanStep {
  return {
    id,
    plan_id: 2,
    parent_step_id: null,
    position: id,
    title: `Step ${id}`,
    description: "",
    issue_id: issueId,
    done: false,
    created_at: "2026-11-09 10:00:00",
    edited_at: null,
    children,
  };
}

describe("feature work", () => {
  test("open work comes first, closed work after, in the server's order", () => {
    const rows = [issue(1, "done"), issue(2, "todo"), issue(3, "cancelled"), issue(4, "active")];
    const split = splitWork(rows);
    expect(split.open.map((i) => i.id)).toEqual([2, 4]);
    expect(split.closed.map((i) => i.id)).toEqual([1, 3]);
    expect(split.hiddenClosed).toBe(0);
  });

  test("only five closed Issues show until the reader asks for all", () => {
    const rows = Array.from({ length: 8 }, (_, i) => issue(i + 1, "done"));
    expect(splitWork(rows).closed).toHaveLength(5);
    expect(splitWork(rows).hiddenClosed).toBe(3);
    expect(splitWork(rows, true).closed).toHaveLength(8);
  });

  test("a cross-Module Issue keeps and shows its own Module", () => {
    const f = feature();
    expect(moduleNote(issue(1, "todo"), f)).toBeNull();
    expect(moduleNote(issue(2, "todo", { module_id: 4, module_name: "Email" }), f)).toBe("Email");
    // Without a home Module every Issue's Module is worth reading.
    expect(moduleNote(issue(3, "todo"), feature({ module_id: null, module_name: undefined }))).toBe("Billing");
    expect(moduleNote(issue(4, "todo", { module_id: null, module_name: undefined }), f)).toBeNull();
  });

  test("an Issue inside a nested Plan step says where", () => {
    const plan = { id: 2, identifier: "PAY-PLAN-2", steps: [step(1, null), step(2, null, [step(3, null), step(4, 7)]), step(5, 9)] };
    const places = stepPlaces([plan]);
    expect(stepPlaceText(places.get(7))).toBe("Step 2.2 of PAY-PLAN-2");
    expect(stepPlaceText(places.get(9))).toBe("Step 3 of PAY-PLAN-2");
    expect(stepPlaceText(places.get(1))).toBeNull();
  });
});

describe("plan rail", () => {
  const plan = (status: string, extra: Partial<FeaturePlan> = {}): FeaturePlan => ({
    id: 2,
    identifier: "PAY-PLAN-2",
    title: "Make refund retries safe",
    status,
    step_count: 3,
    done_count: 3,
    linked_at: "2026-11-20 10:00:00",
    ...extra,
  });

  test("a finished Plan stays and says what it did and who shares it", () => {
    expect(planLine(plan("done"), ["Receipts"], NOW)).toBe("Finished · 3 of 3 steps · linked Nov 20 · also linked to Receipts");
  });

  test("an active Plan and an empty one read plainly", () => {
    expect(planLine(plan("active", { done_count: 0, step_count: 2 }), [], NOW)).toBe("Active · 0 of 2 steps · linked Nov 20");
    expect(planLine(plan("archived", { step_count: 0, done_count: 0 }), [], NOW)).toBe("Archived · No steps yet · linked Nov 20");
    expect(planLine(plan("active", { step_count: 1, done_count: 1 }), [], NOW)).toContain("1 of 1 step ·");
  });

  test("shared names join as a sentence", () => {
    expect(nameList(["A", "B"])).toBe("A and B");
    expect(nameList(["A", "B", "C"])).toBe("A, B and C");
    expect(nameList(["A", "B", "C", "D", "E"])).toBe("A, B and 3 more");
  });
});

describe("feature narrative", () => {
  test("the summary names home, Plans and open work, omitting what is absent", () => {
    expect(summaryLine(feature())).toBe("Home module Billing · changed by 2 Plans · 1 open Issue");
    expect(summaryLine(feature({ module_name: undefined, module_id: null, plan_count: 1, open_issue_count: 0 }))).toBe(
      "changed by 1 Plan · all linked work closed",
    );
    expect(summaryLine(feature({ module_name: undefined, module_id: null, plan_count: 0, issue_count: 0, open_issue_count: 0 }))).toBe("");
  });

  test("the index shows the statement's first readable line", () => {
    expect(statementLead("## Refunds\n\nCustomers can **return** a [payment](https://x).")).toBe("Refunds");
    expect(statementLead("\n\n- Customers can _return_ part of a payment")).toBe("Customers can return part of a payment");
    expect(statementLead("")).toBe("");
    expect(statementLead("x".repeat(300)).length).toBe(160);
  });

  test("index figures", () => {
    expect(indexFigures({ open_issue_count: 3, issue_count: 4, plan_count: 2 })).toEqual({ open: "3 open", hasOpen: true, plans: "2 plans" });
    expect(indexFigures({ open_issue_count: 0, issue_count: 4, plan_count: 1 })).toEqual({ open: "All closed", hasOpen: false, plans: "1 plan" });
    expect(indexFigures({ open_issue_count: 0, issue_count: 0, plan_count: 0 })).toEqual({ open: null, hasOpen: false, plans: null });
  });

  test("finds features by home and title, exact sequence or identifier, including archived records", () => {
    const a = feature({ module_id: null, module_name: undefined, title: "Refunds" });
    const b = feature({ id: 2, sequence: 10, identifier: "PAY-FEAT-10", title: "Refund rules", status: "archived", open_issue_count: 0 });
    expect(matchingFeatures([a, b], "billing REFUND", false)).toEqual([b]);
    expect(matchingFeatures([a, b], "refund", true)).toEqual([a]);
    expect(matchingFeatures([a, b], "#1", false)).toEqual([a]);
    expect(matchingFeatures([a, b], "pay-feat-10", false)).toEqual([b]);
    expect(groupByHome([a, b]).map((g) => g.id)).toEqual([1, null]);
  });

  test("archived Features sort after active ones, each by title", () => {
    const rows = [
      { status: "archived", title: "Coupons" },
      { status: "active", title: "refunds" },
      { status: "active", title: "Invoices" },
    ];
    const split = splitIndex(rows);
    expect(split.active.map((r) => r.title)).toEqual(["Invoices", "refunds"]);
    expect(split.archived.map((r) => r.title)).toEqual(["Coupons"]);
  });
});
