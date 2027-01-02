import {
  Bot, ChartColumn, ChartGantt, CircleUserRound, FileText, History, Home, Inbox, Layers,
  LayoutDashboard, LayoutGrid, Library, List, ListChecks, Paperclip, ScrollText, Server,
  Settings, UserCheck, Waypoints,
} from "lucide-svelte";
import type { Project } from "../api";
import { inUse } from "../planning/shared/presence.svelte";
import { FeatureMark, MilestoneMark } from "../planning/shared/marks";
import type { SidebarGroup } from "./sidebarGroups";

interface Destination {
  slug: string;
  label: string;
  icon: typeof List;
}

/** A page the command palette can open by name. */
export interface NamedView extends Destination {
  /** Other words people type for it. */
  also?: readonly string[];
}

/** A workspace page, whose slug is only a key: Home has no path segment. */
export interface WorkspaceView extends NamedView {
  path: string;
}

export const dockItems = [
  { slug: "overview", label: "Overview", icon: LayoutDashboard },
  { slug: "issues", label: "Issues", icon: List },
  { slug: "planning", label: "Planning", icon: ChartGantt },
  { slug: "library", label: "Library", icon: Library },
] as const satisfies readonly Destination[];

type DockItem = (typeof dockItems)[number]["slug"];
export type DockSection = Exclude<DockItem, "overview">;
export type OpenDockMenu = (section: DockSection, trigger: HTMLButtonElement) => void;

// Each leaf keeps its existing URL. Section names are navigation, not routes.
const menus = {
  issues: [
    { slug: "issues", label: "List", icon: List },
    { slug: "board", label: "Board", icon: LayoutGrid },
    { slug: "graph", label: "Graph", icon: Waypoints },
  ],
  planning: [
    { slug: "plans", label: "Plans", icon: ListChecks },
    { slug: "modules", label: "Modules", icon: Layers },
    { slug: "features", label: "Features", icon: FeatureMark },
    { slug: "milestones", label: "Milestones", icon: MilestoneMark },
  ],
  library: [
    { slug: "pages", label: "Pages", icon: FileText },
    { slug: "files", label: "Files", icon: Paperclip },
    { slug: "activity", label: "Activity", icon: History },
  ],
} as const satisfies Record<DockSection, readonly Destination[]>;

// Pages of a project that the dock reaches from inside another view.
const insights = { slug: "insights", label: "Insights", icon: ChartColumn };
const conventions = { slug: "conventions", label: "Conventions", icon: ScrollText };
const projectSettings = { slug: "settings", label: "Project settings", icon: Settings };

const alsoCalled: Record<string, readonly string[]> = {
  issues: ["issues"],
  board: ["kanban"],
  graph: ["dependencies"],
  files: ["attachments"],
  activity: ["history"],
  settings: ["settings"],
};

/** Every page of a project, each opened at `/{IDENTIFIER}/{slug}`. */
export const projectViews: readonly NamedView[] = [
  dockItems[0], insights,
  ...menus.issues, ...menus.planning,
  ...menus.library.flatMap((view) => (view.slug === "pages" ? [view, conventions] : [view])),
  projectSettings,
].map((view) => ({ ...view, also: alsoCalled[view.slug] }));

/** The workspace pages the sidebar lists, in its order. */
export const workspaceViews = [
  { slug: "home", path: "/", label: "Home", icon: Home },
  { slug: "inbox", path: "/inbox", label: "Inbox", icon: Inbox },
  { slug: "assigned", path: "/assigned", label: "Assigned to me", icon: UserCheck, also: ["my issues"] },
  { slug: "agents", path: "/agents", label: "Agent activity", icon: Bot, also: ["agents"] },
] as const satisfies readonly WorkspaceView[];

export function settingsViews(admin: boolean): readonly WorkspaceView[] {
  return [
    { slug: "account-settings", path: "/settings", label: "Account settings", icon: CircleUserRound, also: ["settings"] },
    ...(admin
      ? [{ slug: "instance-settings", path: "/settings/instance", label: "Instance settings", icon: Server, also: ["settings", "admin"] }]
      : []),
  ];
}

export type PlanningSlug = (typeof menus.planning)[number]["slug"];

export function isPlanningSlug(slug: string): slug is PlanningSlug {
  return menus.planning.some((item) => item.slug === slug);
}

export function menuItems(section: DockSection): readonly Destination[] {
  return menus[section];
}

export function currentLeaf(route: string): string {
  const slug = route.split(/[/?#]/, 3)[2]?.toLowerCase();
  if (slug === "conventions") return "pages";
  if (slug === "insights") return "overview";
  return slug ?? "";
}

export function dockSection(route: string): DockItem | null {
  const leaf = currentLeaf(route);
  if (leaf === "overview") return leaf;
  for (const { slug } of dockItems) {
    if (slug !== "overview" && menus[slug].some((item) => item.slug === leaf)) return slug;
  }
  return null;
}

/** The inline sidebar group a route lands in, or null outside a project or outside the three groups. */
export function groupForRoute(route: string, identifier: string): SidebarGroup | null {
  const id = route.split(/[/?#]/, 3)[1] ?? "";
  if (id.toLowerCase() !== identifier.toLowerCase()) return null;
  const section = dockSection(route);
  return section && section !== "overview" ? section : null;
}

// The Projects switcher can jump straight into another project's views.
// First creation belongs to the active project's permission-aware flyout.
export function projectViewGroups(project: Project) {
  return dockItems.map(({ slug, label }) => ({
    slug,
    label,
    views: slug === "overview" ? [dockItems[0]] : menuItems(slug).filter((item) => {
      if (item.slug === "features") return inUse(project.id, "feature");
      if (item.slug === "milestones") return inUse(project.id, "milestone");
      return true;
    }),
  }));
}
