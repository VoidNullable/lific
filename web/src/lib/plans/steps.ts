// Questions about a plan's step tree. Free of Svelte and the API client.

import type { PlanStep } from "../api";

export interface StepSpot {
  step: PlanStep;
  parent: PlanStep | null;
  /** The step's sibling group, in display order, itself included. */
  siblings: PlanStep[];
  index: number;
}

export function locateStep(steps: PlanStep[], id: number, parent: PlanStep | null = null): StepSpot | null {
  for (const [index, step] of steps.entries()) {
    if (step.id === id) return { step, parent, siblings: steps, index };
    const found = locateStep(step.children, id, step);
    if (found) return found;
  }
  return null;
}

/** Every step below this one, at any depth. */
export function countSubSteps(step: PlanStep): number {
  return step.children.reduce((n, child) => n + 1 + countSubSteps(child), 0);
}

export type MoveDirection = "up" | "down";

/** The key writes that move a step one place among its siblings.
 *
 *  The server sorts siblings by `position`, then by id, and a write changes
 *  one step's key without shifting the others. Keys can repeat (an agent may
 *  move a step onto a taken key), so trading two keys is not always enough.
 *  Moving past a neighbour is the same as the lower one rising over the
 *  upper one: the riser takes the upper one's key, and each step after it is
 *  raised only as far as it needs to stay behind.
 *
 *  Raises come first, last step first, so every write before the final one
 *  leaves the visible order alone. An interrupted move is a move that didn't
 *  happen, never a shuffled list. */
export function moveWrites(
  steps: PlanStep[],
  id: number,
  direction: MoveDirection,
): { id: number; position: number }[] {
  const spot = locateStep(steps, id);
  if (!spot) return [];
  const upper = direction === "up" ? spot.index - 1 : spot.index;
  const riser = spot.siblings[upper + 1];
  const passed = spot.siblings[upper];
  if (!riser || !passed) return [];

  const raises: { id: number; position: number }[] = [];
  let last = { id: riser.id, position: passed.position };
  // The riser may still sort before what precedes it once it shares a key.
  const before = spot.siblings[upper - 1];
  if (before && !sortsAfter(last, before)) last.position = before.position + 1;
  const rise = { ...last };
  for (const step of [passed, ...spot.siblings.slice(upper + 2)]) {
    if (sortsAfter(step, last)) {
      last = step;
      continue;
    }
    last = { id: step.id, position: step.id > last.id ? last.position : last.position + 1 };
    raises.unshift(last);
  }
  return rise.position === riser.position ? raises : [...raises, rise];
}

function sortsAfter(a: { id: number; position: number }, b: { id: number; position: number }): boolean {
  return a.position > b.position || (a.position === b.position && a.id > b.id);
}

/** The step that takes focus once this one is gone: the next sibling, else
 *  the one before it, else the parent. Null when the plan is left empty. */
export function focusAfterDelete(steps: PlanStep[], id: number): number | null {
  const spot = locateStep(steps, id);
  if (!spot) return null;
  const next = spot.siblings[spot.index + 1] ?? spot.siblings[spot.index - 1] ?? spot.parent;
  return next?.id ?? null;
}
