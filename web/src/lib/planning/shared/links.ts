// The "…" menu entries that link an Issue or a Plan to a Feature or a
// Milestone. They live in the menu, never as empty aside fields, so an
// ordinary Issue's page looks exactly as before until someone links one.

import type { MenuItem } from "../../DeleteMenu.svelte";
import { FeatureMark, MilestoneMark } from "./marks";
import type { PlanningKind } from "./routes";
import { rememberOpener } from "./focusReturn";

export function linkMenuItems(open: (kind: PlanningKind) => void): MenuItem[] {
  const run = (kind: PlanningKind) => () => {
    // Focus goes back to the "…" button when the picker closes.
    rememberOpener();
    open(kind);
  };
  return [
    { label: "Link to a feature…", icon: FeatureMark, run: run("feature") },
    { label: "Add to a milestone…", icon: MilestoneMark, run: run("milestone") },
  ];
}

export interface LinkedRecord {
  id: number;
  emoji?: string | null;
  identifier: string;
  title: string;
  status: string;
}

export interface PlanningLinkState {
  features: LinkedRecord[];
  milestones: LinkedRecord[];
}

export const NO_LINKS: PlanningLinkState = Object.freeze({ features: [], milestones: [] }) as PlanningLinkState;
