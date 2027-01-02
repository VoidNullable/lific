export type SidebarGroup = "issues" | "planning" | "library";

export const SIDEBAR_GROUPS: readonly SidebarGroup[] = ["issues", "planning", "library"];
export const SIDEBAR_GROUPS_KEY = "lific:sidebar:groups";

export interface GroupStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function defaultStorage(): GroupStorage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function isGroup(value: unknown): value is SidebarGroup {
  return typeof value === "string" && (SIDEBAR_GROUPS as readonly string[]).includes(value);
}

export function loadOpenGroups(storage: GroupStorage | null = defaultStorage()): SidebarGroup[] {
  try {
    const raw = storage?.getItem(SIDEBAR_GROUPS_KEY);
    if (!raw) return [...SIDEBAR_GROUPS];
    const data: unknown = JSON.parse(raw);
    if (!Array.isArray(data) || !data.every(isGroup)) return [...SIDEBAR_GROUPS];
    return SIDEBAR_GROUPS.filter((group) => data.includes(group));
  } catch {
    return [...SIDEBAR_GROUPS];
  }
}

export function saveOpenGroups(groups: readonly SidebarGroup[], storage: GroupStorage | null = defaultStorage()): void {
  try {
    storage?.setItem(SIDEBAR_GROUPS_KEY, JSON.stringify(SIDEBAR_GROUPS.filter((group) => groups.includes(group))));
  } catch {
    // Private mode or a full store must not break navigation.
  }
}

export function toggleGroup(groups: readonly SidebarGroup[], group: SidebarGroup): SidebarGroup[] {
  return groups.includes(group)
    ? groups.filter((g) => g !== group)
    : SIDEBAR_GROUPS.filter((g) => g === group || groups.includes(g));
}

/** Open one group without changing the rest. Already open returns the same array. */
export function ensureOpen(groups: readonly SidebarGroup[], group: SidebarGroup | null | undefined): readonly SidebarGroup[] {
  if (!group || groups.includes(group)) return groups;
  return SIDEBAR_GROUPS.filter((g) => g === group || groups.includes(g));
}
