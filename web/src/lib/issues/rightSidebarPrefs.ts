// Right (issues) sidebar collapsed persistence. Mirrors the left-nav
// helpers in ../sidebarWidth.ts (LIF-360) but under its own storage key so
// the two sidebars collapse independently. Every accessor swallows storage
// failures so private-mode and quota errors keep the list full width.

const collapsedKey = "lific:rightSidebar:collapsed";

/** Only an explicit "0" opens Statistics, including choices made before 4.0. */
export function loadRightSidebarCollapsed(): boolean {
  try {
    return localStorage.getItem(collapsedKey) !== "0";
  } catch {
    return true;
  }
}

/** Persist the collapsed state. Silently no-ops on storage failure. */
export function saveRightSidebarCollapsed(collapsed: boolean): void {
  try {
    localStorage.setItem(collapsedKey, collapsed ? "1" : "0");
  } catch {
    // ignore
  }
}
