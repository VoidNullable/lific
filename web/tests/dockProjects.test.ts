import { afterEach, expect, test } from "bun:test";
import type { DockPinChange, Project } from "../src/lib/api";
import { applyPinChange, loadPins, pinnedProjects, pinsKey, replayPins, returnPath } from "../src/lib/dock/projects";

const storage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
afterEach(() => {
  if (storage) Object.defineProperty(globalThis, "localStorage", storage);
  else Reflect.deleteProperty(globalThis, "localStorage");
});

test("the same browser can have different pins and a deliberately empty dock", () => {
  const data = new Map([[pinsKey(1), "[3,2,3]"], [pinsKey(2), "[]"]]);
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true, value: { getItem: (key: string) => data.get(key) ?? null },
  });
  expect(loadPins(1)).toEqual([3, 2]);
  expect(loadPins(2)).toEqual([]);
  expect(loadPins(3)).toBeNull();
});

test("broken or inaccessible pin preferences still allow a first-use dock", () => {
  for (const value of ["{", "[0,1]", "[1.5]", "[\"1\"]"]) {
    Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: () => value } });
    expect(loadPins(1)).toBeNull();
  }
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get() { throw new Error("disabled"); } });
  expect(loadPins(1)).toBeNull();
});

test("a project rename cannot reopen the previous identifier", () => {
  expect(returnPath({ identifier: "SHOP" }, "/PAY/features/PAY-FEAT-4")).toBe("/SHOP/overview");
  expect(returnPath({ identifier: "SHOP" }, "/SHOP/milestones/PAY-MS-1?check=3")).toBe("/SHOP/overview");
});

test("switching projects restores records and checks without restoring form inputs or foreign identifiers", () => {
  const p = { identifier: "PAY" };
  expect(returnPath(p, "/pay/issues/pay-23")).toBe("/PAY/issues/PAY-23");
  expect(returnPath(p, "/PAY/features/7")).toBe("/PAY/features/PAY-FEAT-7");
  expect(returnPath(p, "/PAY/milestones/PAY-MS-5?check=3")).toBe("/PAY/milestones/PAY-MS-5?check=3");
  expect(returnPath(p, "/PAY/issues/new?module=3")).toBe("/PAY/issues");
  expect(returnPath(p, "/PAY/pages/4?token=private")).toBe("/PAY/pages/4");
  for (const path of ["/PAY/issues/OTHER-1", "/PAYMENT/modules", "/PAY/settings?section=danger", "/PAY/issues/../new"]) {
    expect(returnPath(p, path)).toBe("/PAY/overview");
  }
});

test("a dock never reconstructs a hidden project from a stale pin", () => {
  const accessible = [1, 2, 3, 4, 5].map((id) => ({ id } as Project));
  expect(pinnedProjects(accessible, [3, 8, 1]).map((p) => p.id)).toEqual([3, 1]);
  expect(pinnedProjects(accessible, null)).toEqual(accessible.slice(0, 4));
  expect(pinnedProjects(accessible, [])).toEqual([]);
});

test("a first dock edit starts from the first four projects shown", () => {
  const order = [1, 2, 3, 4, 5, 6];
  expect(applyPinChange(null, { project_id: 6, pinned: true }, order)).toEqual([6, 1, 2, 3, 4]);
  expect(applyPinChange(null, { project_id: 2, pinned: false }, order)).toEqual([1, 3, 4]);
});

test("a pin edit changes one project and keeps pins of projects the reader can't see", () => {
  const order = [1, 2, 3];
  expect(applyPinChange([9, 3], { project_id: 1, pinned: true }, order)).toEqual([1, 9, 3]);
  expect(applyPinChange([9, 3], { project_id: 3, pinned: true }, order)).toEqual([9, 3]);
  expect(applyPinChange([9, 3], { project_id: 3, pinned: false }, order)).toEqual([9]);
  expect(applyPinChange([9, 3], { project_id: 2, pinned: false }, order)).toEqual([9, 3]);
});

test("browser pins only set up an account with none saved, minus duplicates and hidden projects", () => {
  const order = [1, 2, 3];
  expect(applyPinChange(null, { import_ids: [3, 8, 3, 1] }, order)).toEqual([3, 1]);
  expect(applyPinChange(null, { import_ids: [] }, order)).toEqual([]);
  expect(applyPinChange([2], { import_ids: [3, 1] }, order)).toEqual([2]);
});

test("edits replayed over a read that already includes some of them land the same", () => {
  const order = [1, 2, 3, 4, 5];
  const edits: DockPinChange[] = [
    { import_ids: [4, 2] },
    { project_id: 5, pinned: true },
    { project_id: 2, pinned: false },
    { project_id: 2, pinned: true },
    { project_id: 5, pinned: false },
  ];
  const states = [null as number[] | null];
  for (const edit of edits) states.push(applyPinChange(states.at(-1)!, edit, order));
  expect(states.at(-1)).toEqual([2, 4]);
  for (const state of states) expect(replayPins(state, edits, order)).toEqual([2, 4]);
});
