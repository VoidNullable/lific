// Making a Feature or Milestone from anywhere: the command palette, an
// Issue's or Plan's "…" menu, or an index page. Each starts from a name
// only; everything else is set on the record's own page. Creating one marks
// the project as using that kind, so its navigation row appears at once.

import {
  createFeature,
  createMilestone,
  newIdempotencyKey,
  type Feature,
  type Milestone,
  type RequestResult,
} from "../../api";
import { markPresent } from "./presence.svelte";
import { featureRoute, milestoneRoute } from "./routes";

export interface CreateLinks {
  issue_ids?: number[];
  plan_ids?: number[];
}

export async function createFeatureNamed(
  project: { id: number; identifier: string },
  title: string,
  links: CreateLinks & { emoji?: string; module_id?: number } = {},
): Promise<RequestResult<Feature> & { route?: string }> {
  const res = await createFeature(
    { project_id: project.id, title: title.trim(), ...links },
    { idempotencyKey: newIdempotencyKey() },
  );
  if (!res.ok) return res;
  markPresent(project.id, "feature");
  return { ...res, route: featureRoute(project.identifier, res.data.identifier) };
}

export async function createMilestoneNamed(
  project: { id: number; identifier: string },
  title: string,
  links: CreateLinks = {},
): Promise<RequestResult<Milestone> & { route?: string }> {
  const res = await createMilestone(
    { project_id: project.id, title: title.trim(), ...links },
    { idempotencyKey: newIdempotencyKey() },
  );
  if (!res.ok) return res;
  markPresent(project.id, "milestone");
  return { ...res, route: milestoneRoute(project.identifier, res.data.identifier) };
}
