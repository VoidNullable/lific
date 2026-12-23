import { describe, expect, test } from "bun:test";
import type { PlanStep } from "../src/lib/api";
import { countSubSteps, focusAfterDelete, locateStep, moveWrites } from "../src/lib/plans/steps";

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

  // The server's order: position, then id.
  const sorted = (steps: PlanStep[]) => [...steps].sort((a, b) => a.position - b.position || a.id - b.id);
  const order = (steps: PlanStep[]) => sorted(steps).map((s) => s.id);

  test("moving swaps exactly two neighbours whatever the keys, and only on the last write", () => {
    let seed = 7;
    const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    for (let round = 0; round < 3000; round++) {
      const size = 2 + random(6);
      const ids = Array.from({ length: size }, (_, i) => i + 1).sort(() => random(3) - 1);
      const siblings = sorted(ids.map((id) => step(id, [], random(4))));
      const before = order(siblings);
      const at = random(size);
      const direction = random(2) ? "up" : "down";
      const other = direction === "up" ? at - 1 : at + 1;
      const writes = moveWrites(siblings, before[at], direction);
      if (other < 0 || other >= size) {
        expect(writes).toEqual([]);
        continue;
      }
      const wanted = [...before];
      [wanted[at], wanted[other]] = [wanted[other], wanted[at]];
      const now = siblings.map((s) => ({ ...s }));
      for (const [i, write] of writes.entries()) {
        expect(write.position).toBeGreaterThanOrEqual(0);
        now.find((s) => s.id === write.id)!.position = write.position;
        if (i < writes.length - 1) expect(order(now)).toEqual(before);
      }
      expect(order(now)).toEqual(wanted);
    }
  });

  test("a move between distinct keys costs at most two writes", () => {
    const siblings = [step(1, [], 0), step(2, [], 1), step(3, [], 2), step(4, [], 3)];
    expect(moveWrites(siblings, 3, "up")).toEqual([{ id: 2, position: 2 }, { id: 3, position: 1 }]);
    expect(moveWrites(siblings, 1, "up")).toEqual([]);
  });
});
