/** Unsaved text on a plan: one entry per account and plan, kept for this
 *  browser tab. Leaving the plan keeps it. Saving and cancelling end it. */
import { readModelScope } from "../sync/account";

const KEY = "lific:plan-draft:";

export interface StoredDraft {
  value: string;
  /** The stored text when editing began, to notice someone else's change. */
  base: string;
}

export interface PlanDrafts {
  /** By what the field edits: `title:<step>`, `note:<step>`, `add:<parent>`. */
  fields: Record<string, StoredDraft>;
  /** New steps the server refused while the next one was being typed. */
  unsent: { parent: number; title: string }[];
}

const slot = (planId: number) => `${KEY}${readModelScope()}${planId}`;

export function readPlanDrafts(planId: number): PlanDrafts {
  const drafts: PlanDrafts = { fields: {}, unsent: [] };
  try {
    const stored = JSON.parse(sessionStorage.getItem(slot(planId)) ?? "null");
    for (const [key, draft] of Object.entries<any>(stored?.fields ?? {})) {
      if (/^(title|note|add):-?\d+$/.test(key) && typeof draft?.value === "string" && typeof draft.base === "string") {
        drafts.fields[key] = { value: draft.value, base: draft.base };
      }
    }
    for (const step of Array.isArray(stored?.unsent) ? stored.unsent : []) {
      if (typeof step?.parent === "number" && typeof step.title === "string") {
        drafts.unsent.push({ parent: step.parent, title: step.title });
      }
    }
  } catch {
    // Unreadable or blocked: start clean.
  }
  return drafts;
}

export function writePlanDrafts(planId: number, drafts: PlanDrafts): void {
  try {
    if (Object.keys(drafts.fields).length || drafts.unsent.length) {
      sessionStorage.setItem(slot(planId), JSON.stringify(drafts));
    } else sessionStorage.removeItem(slot(planId));
  } catch {
    // Storage full or blocked: editing still works, the text just won't
    // survive leaving the plan.
  }
}
