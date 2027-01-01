// Every page in its own file. App keeps the current page on screen until the
// next one is here (see `applyRoute`).
import { part, type Part } from "./part";

export const routeParts = {
  login: part(() => import("../../routes/Login.svelte")),
  signup: part(() => import("../../routes/Signup.svelte")),
  home: part(() => import("../../routes/Home.svelte")),
  inbox: part(() => import("../../routes/Inbox.svelte")),
  "all-issues": part(() => import("../../routes/AllIssues.svelte")),
  assigned: part(() => import("../../routes/Assigned.svelte")),
  agents: part(() => import("../../routes/AgentActivity.svelte")),
  settings: part(() => import("../../routes/Settings.svelte")),
  "instance-settings": part(() => import("../../routes/InstanceSettings.svelte")),
  "project-new": part(() => import("../../routes/ProjectNew.svelte")),
  "project-import": part(() => import("../../routes/ProjectImport.svelte")),
  "project-overview": part(() => import("../../routes/ProjectOverview.svelte")),
  "project-settings": part(() => import("../../routes/ProjectSettings.svelte")),
  issues: part(() => import("../../routes/IssueList.svelte")),
  graph: part(() => import("../../routes/DependencyGraph.svelte")),
  "issue-new": part(() => import("../../routes/IssueNew.svelte")),
  "issue-detail": part(() => import("../../routes/IssueDetail.svelte")),
  pages: part(() => import("../../routes/PageList.svelte")),
  files: part(() => import("../../routes/Files.svelte")),
  conventions: part(() => import("../../routes/Conventions.svelte")),
  "page-detail": part(() => import("../../routes/PageDetail.svelte")),
  modules: part(() => import("../../routes/ModuleList.svelte")),
  "module-detail": part(() => import("../../routes/ModuleDetail.svelte")),
  plans: part(() => import("../../routes/PlanList.svelte")),
  "plan-detail": part(() => import("../../routes/PlanDetail.svelte")),
  features: part(() => import("../../routes/FeatureList.svelte")),
  "feature-detail": part(() => import("../../routes/FeatureDetail.svelte")),
  milestones: part(() => import("../../routes/MilestoneList.svelte")),
  "milestone-detail": part(() => import("../../routes/MilestoneDetail.svelte")),
  activity: part(() => import("../../routes/ProjectActivity.svelte")),
  insights: part(() => import("../../routes/Insights.svelte")),
};

export type RoutePart = keyof typeof routeParts;

/** The list and the board are one component, so switching keeps its state. */
export function routePart(page: RoutePart | "board"): Part<unknown> {
  return routeParts[page === "board" ? "issues" : page];
}

/** The component for a page. App only draws a page whose part has loaded. */
export function routeView<K extends RoutePart>(page: K) {
  type Module = NonNullable<ReturnType<(typeof routeParts)[K]["ready"]>>;
  const module = routeParts[page].ready() as Module | null;
  if (!module) throw new Error(`The ${page} page has not loaded.`);
  return module.default as Module["default"];
}

/** Pages worth having before they are asked for, most likely first. The graph
 *  waits for a hover: it brings a drawing library few people open. */
export const LIKELY_NEXT: RoutePart[] = [
  "issues", "issue-detail", "home", "all-issues", "inbox", "pages", "page-detail", "project-overview", "plan-detail", "plans",
  "modules", "module-detail", "milestones", "milestone-detail", "features", "feature-detail", "assigned", "activity",
  "issue-new", "files", "insights", "agents", "conventions", "project-settings", "settings", "project-new",
  "instance-settings", "project-import",
];
