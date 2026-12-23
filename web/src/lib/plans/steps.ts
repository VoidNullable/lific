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

/** The step that takes focus once this one is gone: the next sibling, else
 *  the one before it, else the parent. Null when the plan is left empty. */
export function focusAfterDelete(steps: PlanStep[], id: number): number | null {
  const spot = locateStep(steps, id);
  if (!spot) return null;
  const next = spot.siblings[spot.index + 1] ?? spot.siblings[spot.index - 1] ?? spot.parent;
  return next?.id ?? null;
}
