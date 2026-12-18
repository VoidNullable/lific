import {
  ChartGantt, FileText, History, Layers, LayoutDashboard, LayoutGrid,
  Library, List, ListChecks, Paperclip, Waypoints,
} from "lucide-svelte";
import type { Project } from "../api";
import { inUse } from "../planning/shared/presence.svelte";
import { FeatureMark, MilestoneMark } from "../planning/shared/marks";

interface Destination {
  slug: string;
  label: string;
  icon: typeof List;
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
