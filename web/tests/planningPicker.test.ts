import { describe, expect, test } from "bun:test";
import type { Feature, Milestone, Plan } from "../src/lib/api";
import { canOfferCreate, filterRecords, orderMilestones, pickerRecords } from "../src/lib/planning/shared/picker";

const row = (id: number, title: string, status: string, identifier = `PAY-FEAT-${id}`) =>
  ({ id, title, status, identifier }) as unknown as Feature;

describe("record picker", () => {
  test("features: active first by name, linked ones kept but marked", () => {
    const records = pickerRecords("feature", [row(1, "Refunds", "active"), row(2, "Archive export", "archived"), row(3, "Receipts", "active")], [3]);
    expect(records.map((r) => `${r.title}${r.linked ? "*" : ""}`)).toEqual(["Receipts*", "Refunds", "Archive export"]);
  });

  test("milestones: closed ones are never offered, active before planned", () => {
    const rows = [
      row(1, "Done pilot", "completed", "PAY-MS-1"),
      row(2, "Later", "planned", "PAY-MS-2"),
      row(3, "Pilot", "active", "PAY-MS-3"),
      row(4, "Dropped", "cancelled", "PAY-MS-4"),
    ] as unknown as Milestone[];
    expect(pickerRecords("milestone", rows).map((r) => r.identifier)).toEqual(["PAY-MS-3", "PAY-MS-2"]);
  });

  test("plans: current, then finished, then archived", () => {
    const rows = [row(1, "B", "archived", "PAY-PLAN-1"), row(2, "A", "done", "PAY-PLAN-2"), row(3, "C", "active", "PAY-PLAN-3")] as unknown as Plan[];
    expect(pickerRecords("plan", rows).map((r) => r.identifier)).toEqual(["PAY-PLAN-3", "PAY-PLAN-2", "PAY-PLAN-1"]);
  });

  test("typing an identifier or its number puts that record first", () => {
    const records = pickerRecords("feature", [row(1, "Refunds", "active"), row(12, "Refund receipts", "active"), row(2, "Payouts", "active")]);
    expect(filterRecords(records, "PAY-FEAT-12")[0].id).toBe(12);
    expect(filterRecords(records, "2")[0].id).toBe(2);
    expect(filterRecords(records, "feat-12")[0].id).toBe(12);
    expect(filterRecords(records, "refund").map((r) => r.id)).toEqual([1, 12]);
    expect(filterRecords(records, "zzz")).toEqual([]);
    expect(filterRecords(records, "  ")).toBe(records);
  });

  test("create is offered only for a new name", () => {
    const records = pickerRecords("feature", [row(1, "Refunds", "active")]);
    expect(canOfferCreate(records, "refunds ")).toBe(false);
    expect(canOfferCreate(records, "PAY-FEAT-1")).toBe(false);
    expect(canOfferCreate(records, "Receipts")).toBe(true);
    expect(canOfferCreate(records, "")).toBe(false);
  });

  test("an aside lists milestones active, planned, then closed", () => {
    const ordered = orderMilestones([
      { status: "completed", title: "A" },
      { status: "planned", title: "B" },
      { status: "active", title: "C" },
      { status: "cancelled", title: "D" },
    ]);
    expect(ordered.map((m) => m.title)).toEqual(["C", "B", "A", "D"]);
  });
});
