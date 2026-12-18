import {
  FileText, History, Layers, LayoutDashboard, LayoutGrid, List, ListChecks,
  Paperclip, ScrollText, TrendingUp, Waypoints,
} from "lucide-svelte";
import type { Project } from "../api";
import { inUse } from "../planning/shared/presence.svelte";
import { FeatureMark, MilestoneMark } from "../planning/shared/marks";

export interface ProjectView {
  slug: string;
  label: string;
  icon: typeof List;
  group: "work" | "planning" | "library" | "activity";
}

const destinations: ProjectView[] = [
  { slug: "overview", label: "Overview", icon: LayoutDashboard, group: "work" },
  { slug: "issues", label: "Issues", icon: List, group: "work" },
  { slug: "board", label: "Board", icon: LayoutGrid, group: "work" },
  { slug: "graph", label: "Graph", icon: Waypoints, group: "work" },
  { slug: "plans", label: "Plans", icon: ListChecks, group: "planning" },
  { slug: "features", label: "Features", icon: FeatureMark, group: "planning" },
  { slug: "milestones", label: "Milestones", icon: MilestoneMark, group: "planning" },
  { slug: "modules", label: "Modules", icon: Layers, group: "library" },
  { slug: "pages", label: "Pages", icon: FileText, group: "library" },
  { slug: "files", label: "Files", icon: Paperclip, group: "library" },
  { slug: "conventions", label: "Conventions", icon: ScrollText, group: "library" },
  { slug: "activity", label: "Activity", icon: History, group: "activity" },
  { slug: "insights", label: "Insights", icon: TrendingUp, group: "activity" },
];

export function projectViews(project: Project): ProjectView[] {
  return destinations.filter(({ slug }) => {
    if (slug === "features") return inUse(project.id, "feature");
    if (slug === "milestones") return inUse(project.id, "milestone");
    return true;
  });
}
