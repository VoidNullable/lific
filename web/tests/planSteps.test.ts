import { describe, expect, test } from "bun:test";
import type { PlanStep } from "../src/lib/api";
import { countSubSteps, focusAfterDelete, locateStep } from "../src/lib/plans/steps";

const step = (id: number, children: PlanStep[] = [], position = 0) =>
  ({ id, position, title: `Step ${id}`, children }) as PlanStep;

describe("plan steps", () => {
  const tree = [step(1), step(2, [step(3, [step(4)]), step(5)]), step(6)];

  test("counts the whole branch, not just direct children", () => {
    expect(countSubSteps(tree[1])).toBe(3);
    expect(countSubSteps(tree[0])).toBe(0);
  });

  test("locates a nested step with its parent and siblings", () => {
    const spot = locateStep(tree, 5)!;
    expect([spot.parent?.id, spot.index, spot.siblings.length]).toEqual([2, 1, 2]);
    expect(locateStep(tree, 99)).toBeNull();
  });

  test("focus moves to the next step, then the previous one, then the parent", () => {
    expect(focusAfterDelete(tree, 1)).toBe(2);
    expect(focusAfterDelete(tree, 6)).toBe(2);
    expect(focusAfterDelete(tree, 4)).toBe(3);
    expect(focusAfterDelete([step(1)], 1)).toBeNull();
  });
});
