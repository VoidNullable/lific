// What the narrow Inbox toolbar and its sheet read and change. Inbox.svelte
// backs it with accessors over its own state, so assigning a field is the
// same as using the wide toolbar.
import type { GroupBy, SortBy } from "./inbox";
import { DEFAULT_VIEW } from "./store";

export interface InboxFilterState {
  query: string;
  project: number | null;
  sort: SortBy;
  group: GroupBy;
  pressing: boolean;
  overdue: boolean;
  /** Assigning asks the server; it reads true once that answer is in. */
  hideBlocked: boolean;
  /** Issues "Hide blocked" left out. */
  readonly hidden: number;
  readonly pressingCount: number;
  readonly overdueCount: number;
  readonly projects: { value: number | null; label: string; emoji?: string | null }[];
  readonly sorts: { value: SortBy; label: string }[];
  readonly groups: { value: GroupBy; label: string }[];
}

export interface ActiveFilter {
  key: "blocked" | "project" | "pressing" | "overdue" | "sort" | "group";
  /** What it is, muted, before the value. */
  name: string;
  value: string;
  /** The button that puts it back to its default. */
  clearLabel: string;
  clear: () => void;
}

/** Everything set to something other than its default, in the order shown. */
export function activeFilters(s: InboxFilterState): ActiveFilter[] {
  const out: ActiveFilter[] = [];
  const label = <T>(options: { value: T; label: string }[], value: T) =>
    options.find((o) => o.value === value)?.label ?? "";
  if (s.hideBlocked) {
    out.push({
      key: "blocked",
      name: "Hide blocked",
      value: s.hidden > 0 ? `${s.hidden} hidden` : "",
      clearLabel: "Show blocked issues",
      clear: () => (s.hideBlocked = false),
    });
  }
  if (s.project !== null) {
    out.push({
      key: "project",
      name: "Project",
      value: label(s.projects, s.project) || `Project ${s.project}`,
      clearLabel: "Show all projects",
      clear: () => (s.project = null),
    });
  }
  if (s.pressing) {
    out.push({ key: "pressing", name: "Only", value: "urgent or high", clearLabel: "Show every priority", clear: () => (s.pressing = false) });
  }
  if (s.overdue) {
    out.push({ key: "overdue", name: "Only", value: "overdue", clearLabel: "Show more than overdue", clear: () => (s.overdue = false) });
  }
  if (s.sort !== DEFAULT_VIEW.sort) {
    const usual = label(s.sorts, DEFAULT_VIEW.sort).toLowerCase();
    out.push({ key: "sort", name: "Sort", value: label(s.sorts, s.sort), clearLabel: `Sort by ${usual} again`, clear: () => (s.sort = DEFAULT_VIEW.sort) });
  }
  if (s.group !== DEFAULT_VIEW.group) {
    const usual = label(s.groups, DEFAULT_VIEW.group).toLowerCase();
    out.push({ key: "group", name: "Group", value: s.group === "none" ? "None" : label(s.groups, s.group), clearLabel: `Group by ${usual} again`, clear: () => (s.group = DEFAULT_VIEW.group) });
  }
  return out;
}
