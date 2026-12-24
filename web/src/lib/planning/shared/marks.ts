// The visual vocabulary Features and Milestones share across every surface:
// one mark per record type, one glyph and word per status. Use these rather
// than choosing icons per page, so a Feature looks the same in the sidebar,
// the palette, an Issue's aside and its own page.

import {
  Archive,
  Circle,
  CircleCheckBig,
  CircleDashed,
  CircleDot,
  CircleX,
  Flag,
  Puzzle,
} from "lucide-svelte";
import type { CheckResult, FeatureStatus, MilestoneStatus } from "../../api";
import type { PlanningKind } from "./routes";

/** The record-type marks. */
export const FeatureMark = Puzzle;
export const MilestoneMark = Flag;

export function markFor(kind: PlanningKind) {
  return kind === "feature" ? FeatureMark : MilestoneMark;
}

export const KIND_LABEL: Record<PlanningKind, { one: string; many: string }> = {
  feature: { one: "Feature", many: "Features" },
  milestone: { one: "Milestone", many: "Milestones" },
};

export interface StatusMeta {
  label: string;
  /** A CSS color expression. Purpose only: success delivered, accent in
   *  progress, faint for not started or closed without delivery. */
  color: string;
  icon: typeof Circle;
}

export const MILESTONE_STATUS: Record<MilestoneStatus, StatusMeta> = {
  planned: { label: "Planned", color: "var(--text-faint)", icon: CircleDashed },
  active: { label: "Active", color: "var(--accent)", icon: CircleDot },
  completed: { label: "Completed", color: "var(--success)", icon: CircleCheckBig },
  cancelled: { label: "Cancelled", color: "var(--text-faint)", icon: CircleX },
};

export const FEATURE_STATUS: Record<FeatureStatus, StatusMeta> = {
  active: { label: "Active", color: "var(--text-muted)", icon: Puzzle },
  archived: { label: "Archived", color: "var(--text-faint)", icon: Archive },
};

/** Check results. Red is reserved for a failed check and nothing else. */
export const CHECK_RESULT: Record<CheckResult, StatusMeta> = {
  failed: { label: "Failed", color: "var(--error)", icon: CircleX },
  passed: { label: "Passed", color: "var(--success)", icon: CircleCheckBig },
  pending: { label: "Pending", color: "var(--text-faint)", icon: CircleDashed },
};

export function milestoneStatus(status: string): StatusMeta {
  return MILESTONE_STATUS[status as MilestoneStatus] ?? MILESTONE_STATUS.planned;
}

export function featureStatus(status: string): StatusMeta {
  return FEATURE_STATUS[status as FeatureStatus] ?? FEATURE_STATUS.active;
}

export function checkResult(result: string): StatusMeta {
  return CHECK_RESULT[result as CheckResult] ?? CHECK_RESULT.pending;
}

/** Open or closed in the Milestone sense: closed ones accept no new scope. */
export function milestoneIsClosed(status: string): boolean {
  return status === "completed" || status === "cancelled";
}
