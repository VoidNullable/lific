import {
  getInsightsReport, getMilestone, listMilestoneActivity, listMilestones,
  type Milestone, type RequestResult,
} from "../api";
import type { ScopeHistory } from "./milestone";
import { validReport } from "./report";

/** The list endpoint returns at most 500, without a cursor. */
export async function reportScopes(projectId: number): Promise<RequestResult<Milestone[]>> {
  const list = new Map<number, Milestone>();
  const limit = 500;
  for (let offset = 0; ; offset += limit) {
    const result = await listMilestones({ project_id: projectId, limit, offset });
    if (!result.ok) return result;
    for (const m of result.data) list.set(m.id, m);
    if (result.data.length < limit) return { ok: true, data: [...list.values()] };
  }
}

// A removal has no date on the baseline itself. Look up only the needed
// events, newest first. A second path to an issue doesn't create an event.
async function detachments(m: Milestone): Promise<Map<number, string>> {
  const missing = new Set(m.removed.map(i => i.id));
  const dates = new Map<number, string>();
  let offset = 0;
  while (missing.size) {
    const res = await listMilestoneActivity(m.id, 200, offset);
    if (!res.ok) break;
    for (const a of res.data.items) {
      if (a.field === "issue" && a.action === "detach" && a.issue_id !== null && missing.delete(a.issue_id)) {
        dates.set(a.issue_id, a.ts);
      }
      if (a.field === "status" && a.new_value === "active") return dates;
    }
    if (!res.data.has_more || !res.data.items.length) break;
    offset += res.data.items.length;
  }
  return dates;
}

export interface DeliveryReport {
  milestone: Milestone;
  history: ScopeHistory | null;
}

export async function readDelivery(choice: Milestone): Promise<RequestResult<DeliveryReport>> {
  const result = await getMilestone(choice.id);
  if (!result.ok) return result;
  const milestone = result.data;
  if (milestone.project_id !== choice.project_id) return { ok: false, error: "Milestone unavailable.", status: 404 };
  if (milestone.status !== "active" || milestone.figures_final) {
    return { ok: true, data: { milestone, history: null } };
  }
  const [report, detached] = await Promise.all([getInsightsReport(choice.project_id, 12), detachments(milestone)]);
  if (!report.ok && [401, 403, 404].includes(report.status ?? 0)) return report;
  // A missing history must not turn into a zero pace, or hide live blockers.
  let history: ScopeHistory | null = null;
  if (report.ok && validReport(report.data, 12)) {
    const { weeks, through, outcomes } = report.data.details;
    history = { weeks, through, outcomes, detached };
  }
  return { ok: true, data: { milestone, history } };
}
