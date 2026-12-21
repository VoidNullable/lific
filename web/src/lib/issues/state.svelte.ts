// Shared view/interaction state for the issue list + board (LIF-99 Phase 3).
//
// This is a Svelte 5 `$state` class holding the UI control state that is
// otherwise scattered across IssueList.svelte and shared between the topbar,
// the keyboard handler, and the rows. It deliberately does NOT own the data
// layer (issues, project, modules, labels, loading, fetches, auto-refresh) —
// that stays in the component, which constructs one instance of this class
// and passes it to the extracted sub-components.
//
// Phase 3a (filters / sort / display / popovers) lands first; selection /
// focus / dropdown state migrates in a follow-up so each step stays
// build-verifiable.

import type { SortField, SortDir } from "./sort";
import { defaultSortDir } from "./sort";
import type { GroupBy, Density, LaneBy } from "./grouping";
import { loadRightSidebarCollapsed, saveRightSidebarCollapsed } from "./rightSidebarPrefs";
import {
  loadListState,
  saveCollapsedGroups,
  loadCollapsedGroups,
  loadHiddenStatuses,
  saveHiddenStatuses,
  loadLaneBy,
  saveLaneBy,
  loadCollapsedLanes,
  saveCollapsedLanes,
  loadCollapsedColumns,
  saveCollapsedColumns,
} from "./persistence";
import { loadSubTab, saveSubTab } from "../subtab";
import { updateIssue, type Issue, type Module } from "../api";
import {
  assignmentNames,
  describeNames,
  type Person,
} from "./assignees";
import {
  toAssigneeFilterList,
  toFilterList,
  toggleFilterValue,
  type IssueFilters,
} from "./filters";
import { toast } from "../toast/toast.svelte";
import {
  ISSUE_SCOPES,
  carriedScope,
  carryScope,
  isIssueScope,
  resolveScope,
  type IssueScope,
} from "./scope";

// LIF-308: issue-list content slices are deliberately separate from the
// persisted filter/sort/group state below. A tab narrows the current result;
// it must never overwrite the user's underlying view preferences.
// The tab is the issue scope shared by List, Board and Graph (scope.ts).
export type IssueSubTab = IssueScope;
export const ISSUE_SUB_TAB_IDS = ISSUE_SCOPES;

// ── LIF-243: undo layer for status/priority/module mutations ────────────
//
// These are plain exported functions rather than IssueListState methods —
// they're used from IssueList's row/keyboard/board handlers *and* from
// IssueDetail's sidebar, which doesn't have an IssueListState instance at
// all. Keeping them here (rather than inline in each call site) is what
// makes the toast text, the "what changed" detection, and the undo
// semantics consistent across every entry point instead of drifting.
//
// Every patch/prevPatch closure captures only primitive values (ids,
// plain objects) — never a component's local state — so an Undo button
// keeps working correctly even after the user has navigated to a
// different route and the component that created the toast is long gone.
// `onApplied` is the one place a caller's local state gets touched; if
// that component has since unmounted, calling its setter is a harmless
// no-op (nothing is listening to render it anymore).

export function capitalize(s: string): string {
  return s.length ? s[0].toUpperCase() + s.slice(1) : s;
}

/** Human summary of the single field that actually changed between `patch`
 *  and `prevPatch` — status wins if present (it's the field every entry
 *  point can produce), then module, then priority. Falls back to a generic
 *  "updated" for shapes we don't specifically describe (e.g. a same-value
 *  resend). */
export function describeIssueChange(
  patch: Record<string, unknown>,
  prevPatch: Record<string, unknown>,
  modules: Module[],
  people: Person[] = [],
): string {
  if ("status" in patch && patch.status !== prevPatch.status) {
    return `→ ${capitalize(String(patch.status))}`;
  }
  if ("module_id" in patch && patch.module_id !== prevPatch.module_id) {
    const id = patch.module_id as number | null;
    const name = id == null ? "No module" : modules.find((m) => m.id === id)?.name ?? "a module";
    return `→ ${name}`;
  }
  if ("priority" in patch && patch.priority !== prevPatch.priority) {
    return `→ ${capitalize(String(patch.priority))} priority`;
  }
  // LIF-147: assignment, as the names a person reads.
  if ("assignees" in patch && Array.isArray(patch.assignees)) {
    return `→ ${describeNames(patch.assignees as string[], people)}`;
  }
  return "updated";
}

/** Build the inverse of `patch` from an issue's current field values —
 *  only for the keys `patch` actually touches, so the resulting undo call
 *  is a minimal, field-for-field opposite. */
export function prevPatchFor(issue: Issue, patch: Record<string, unknown>): Record<string, unknown> {
  const prev: Record<string, unknown> = {};
  if ("status" in patch) prev.status = issue.status;
  if ("priority" in patch) prev.priority = issue.priority;
  if ("module_id" in patch) prev.module_id = issue.module_id;
  if ("assignees" in patch) prev.assignees = assignmentNames(issue);
  return prev;
}

/** Apply `patch` to one issue, then offer a single-shot Undo that re-applies
 *  `prevPatch` via the same `updateIssue` call. Returns whether the forward
 *  mutation succeeded so callers keep their existing failure branching
 *  (e.g. IssueList's board-drop rollback-by-reload). Errors route through
 *  an error toast either way — including for call sites that previously
 *  failed silently. */
export async function updateIssueWithUndo(opts: {
  id: number;
  identifier: string;
  patch: Record<string, unknown>;
  prevPatch: Record<string, unknown>;
  modules: Module[];
  /** Resolves usernames in an assignment toast (LIF-147). */
  people?: Person[];
  /** Sync the caller's local issue list after the forward mutation AND
   *  after a successful undo (called again with `prevPatch` then).
   *  `updated` is the server's copy of the issue after that write. */
  onApplied?: (patch: Record<string, unknown>, updated: Issue) => void;
}): Promise<boolean> {
  const res = await updateIssue(opts.id, opts.patch);
  if (!res.ok) {
    toast(`Couldn't update ${opts.identifier}: ${res.error}`, { kind: "error" });
    return false;
  }
  opts.onApplied?.(opts.patch, res.data);
  toast(`${opts.identifier} ${describeIssueChange(opts.patch, opts.prevPatch, opts.modules, opts.people)}`, {
    kind: "success",
    action: {
      label: "Undo",
      fn: async () => {
        const undoRes = await updateIssue(opts.id, opts.prevPatch);
        if (undoRes.ok) {
          opts.onApplied?.(opts.prevPatch, undoRes.data);
          toast(`Restored ${opts.identifier}`, { kind: "info", duration: 3000 });
        } else {
          toast(`Couldn't undo ${opts.identifier}: ${undoRes.error}`, { kind: "error" });
        }
      },
    },
  });
  return true;
}

/** Bulk variant for BulkActionBar's Status/Priority/Module actions: applies
 *  `patch` to every target, then offers one Undo that restores each issue
 *  to *its own* captured prior value (not a blanket revert to a single
 *  prior state — selections are usually mixed). Both directions use
 *  Promise.allSettled and report partial failure honestly rather than
 *  implying an all-or-nothing result. */
export async function bulkUpdateIssuesWithUndo(opts: {
  targets: { id: number; identifier: string; prevPatch: Record<string, unknown> }[];
  patch: Record<string, unknown>;
  modules: Module[];
  /** Resolves usernames in an assignment toast (LIF-147). */
  people?: Person[];
  /** `updated` holds the server's copy of each issue the write changed. */
  onApplied?: (
    patches: Map<number, Record<string, unknown>>,
    updated: Map<number, Issue>,
  ) => void;
}): Promise<{ okIds: Set<number>; failedIds: Set<number> }> {
  const results = await Promise.allSettled(
    opts.targets.map((t) => updateIssue(t.id, opts.patch)),
  );
  const okIds = new Set<number>();
  const failedIds = new Set<number>();
  const updated = new Map<number, Issue>();
  results.forEach((r, i) => {
    const t = opts.targets[i];
    if (r.status === "fulfilled" && r.value.ok) {
      okIds.add(t.id);
      updated.set(t.id, r.value.data);
    } else failedIds.add(t.id);
  });

  if (okIds.size > 0) {
    const applied = new Map<number, Record<string, unknown>>();
    for (const id of okIds) applied.set(id, opts.patch);
    opts.onApplied?.(applied, updated);
  }

  if (failedIds.size > 0) {
    toast(
      okIds.size > 0
        ? `Updated ${okIds.size} of ${opts.targets.length} issues`
        : `Couldn't update ${opts.targets.length} issue${opts.targets.length === 1 ? "" : "s"}`,
      { kind: "error" },
    );
  }

  if (okIds.size > 0) {
    const okTargets = opts.targets.filter((t) => okIds.has(t.id));
    const label =
      okTargets.length === 1
        ? okTargets[0].identifier
        : `${okTargets.length} issue${okTargets.length === 1 ? "" : "s"}`;
    toast(`${label} ${describeIssueChange(opts.patch, okTargets[0].prevPatch, opts.modules, opts.people)}`, {
      kind: "success",
      action: {
        label: "Undo",
        fn: async () => {
          const undoResults = await Promise.allSettled(
            okTargets.map((t) => updateIssue(t.id, t.prevPatch)),
          );
          const restored = new Map<number, Record<string, unknown>>();
          const restoredIssues = new Map<number, Issue>();
          let failCount = 0;
          undoResults.forEach((r, i) => {
            if (r.status === "fulfilled" && r.value.ok) {
              restored.set(okTargets[i].id, okTargets[i].prevPatch);
              restoredIssues.set(okTargets[i].id, r.value.data);
            } else {
              failCount++;
            }
          });
          if (restored.size > 0) opts.onApplied?.(restored, restoredIssues);
          if (failCount > 0) {
            toast(`Restored ${restored.size} of ${okTargets.length}`, { kind: "error" });
          } else {
            toast(`Restored ${restored.size} issue${restored.size === 1 ? "" : "s"}`, {
              kind: "info",
              duration: 3000,
            });
          }
        },
      },
    });
  }

  return { okIds, failedIds };
}

export class IssueListState {
  // ── LIF-308: issue-list content slice ──
  issueSubTab = $state<IssueSubTab>("all");
  /** Numeric project id used by the shared sub-tab localStorage convention.
   *  Kept separately from the issue-view state key, which predates LIF-308
   *  and is keyed by project identifier. */
  private issueSubTabProjectId = $state<string | null>(null);
  /** Account the scope was resolved for, so an implicit scope carried to
   *  another view never crosses accounts (scope.ts). */
  private issueSubTabAccount: string | number | null = null;

  // ── Filters ──
  // Multi-select: each holds the chosen values, empty for no filter. An
  // issue matches a dimension when it matches any of its values. See
  // lib/issues/filters.ts.
  filterStatus = $state<string[]>([]);
  filterPriority = $state<string[]>([]);
  filterLabel = $state<string[]>([]);
  filterModule = $state<string[]>([]);
  /** LIF-147: values are "none", "human", "me" or "@username". See
   *  lib/issues/assignees.ts. */
  filterAssignee = $state<string[]>([]);
  searchQuery = $state("");

  // ── Sort ──
  sortField = $state<SortField>("priority");
  sortDir = $state<SortDir>("asc"); // default: urgent first

  // ── Display (group + density) ──
  groupBy = $state<GroupBy>("status");
  density = $state<Density>("compact");
  // Collapsed group keys, namespaced `${groupBy}:${groupKey}` so the same
  // header collapsed under one grouping doesn't hide a same-named one under
  // another. Persisted per project.
  collapsedGroups = $state<Set<string>>(new Set());

  // ── Board: per-status column visibility ──
  hiddenStatuses = $state<Set<string>>(new Set());

  // ── Board: swimlanes (LIF-241) ──
  // Which dimension splits the board into horizontal bands, on top of the
  // status columns. "none" = today's flat board (single implicit lane).
  laneBy = $state<LaneBy>("none");
  /** Collapsed lane keys (module id / "none" / priority name). Unlike
   *  collapsedGroups these aren't namespaced by laneBy — switching lanes
   *  clears the set's *meaning* anyway (a module-id key means nothing under
   *  priority lanes), so the component just treats the current laneBy's
   *  keys as the ones that matter and stale keys from a prior laneBy are
   *  harmless (never matched, quietly forgotten on next save). */
  collapsedLanes = $state<Set<string>>(new Set());
  /** Collapsed status columns — board-wide, independent of lane. A
   *  collapsed column shrinks to a slim drop-target rail. */
  collapsedColumns = $state<Set<string>>(new Set());

  // ── Topbar popovers (only one open at a time, but tracked separately so
  //    the global click/Escape handlers can close whichever is open) ──
  searchExpanded = $state(false);
  newMenuOpen = $state(false);
  /** Unified filter popover (LIF-222). Replaces the previous row of four
   *  inline `<Select>` filter triggers. */
  filterOpen = $state(false);
  /** View options: saved views, grouping, sort, density and swimlanes. */
  overflowOpen = $state(false);
  /** The scope picker (All / Recent / Open / Closed issues) at the start
   *  of the toolbar. */
  scopeOpen = $state(false);
  statsOpen = $state(!loadRightSidebarCollapsed());

  toggleStats(): void {
    this.statsOpen = !this.statsOpen;
    saveRightSidebarCollapsed(!this.statsOpen);
  }

  // ── Row interaction: keyboard focus, multi-select, inline dropdowns ──
  // Shared between the keyboard handler, the bulk handlers, and IssueRow.
  // The selection mutators (toggle/range/clear) stay in the component because
  // they depend on its `flatIssues` derived; they write these fields.
  focusedIndex = $state(-1);
  selectedIds = $state<Set<number>>(new Set());
  lastSelectedIdx = $state(-1);
  /** Selection mode, entered from Select in the options menu or the
   *  preview. A tap on a row then toggles it instead of opening it, and the
   *  toolbar shows the count with Select all. Selecting by keyboard or with
   *  a modifier click works without it. */
  selectMode = $state(false);
  /** Issue id whose inline status picker is open (or null). */
  statusDropdownId = $state<number | null>(null);
  /** Issue id whose inline priority picker is open (or null). */
  priorityDropdownId = $state<number | null>(null);
  /** Issue id whose inline module picker is open (or null). LIF-245: the
   *  row-level module picker, opened via click or the `m` shortcut —
   *  mirrors status/priority. */
  moduleDropdownId = $state<number | null>(null);
  /** Highlighted index within an open status picker (shared by inline-create
   *  and row dropdowns). Kept under the original name to limit churn. */
  inlineCreateStatusIdx = $state(0);
  /** Highlighted index within an open priority picker (row dropdown only —
   *  there's no inline-create equivalent for priority). LIF-245. */
  priorityPickerIdx = $state(0);
  /** Highlighted index within an open module picker. Index 0 is always
   *  "No module"; index n+1 is `modules[n]`. LIF-245. */
  modulePickerIdx = $state(0);

  /** True once a hydrate pass has run, so the persist effect doesn't clobber
   *  storage with defaults before the stored values are loaded. */
  hydrated = $state(false);

  clearSelection(): void {
    this.selectedIds = new Set();
    this.lastSelectedIdx = -1;
    this.selectMode = false;
  }

  // ── Filter helpers ──
  hasActiveFilters(): boolean {
    return this.activeFilterCount() > 0;
  }

  /** The filter selections, for applyIssueFilters. */
  filters(): IssueFilters {
    return {
      status: this.filterStatus,
      priority: this.filterPriority,
      label: this.filterLabel,
      module: this.filterModule,
      assignee: this.filterAssignee,
    };
  }

  clearFilters(): void {
    this.filterStatus = [];
    this.filterPriority = [];
    this.filterLabel = [];
    this.filterModule = [];
    this.filterAssignee = [];
    this.searchQuery = "";
  }

  togglePriorityFilter(p: string): void {
    this.filterPriority = toggleFilterValue(this.filterPriority, p);
  }

  toggleModuleFilter(name: string): void {
    this.filterModule = toggleFilterValue(this.filterModule, name);
  }

  toggleStatusFilter(status: string): void {
    this.filterStatus = toggleFilterValue(this.filterStatus, status);
  }

  toggleLabelFilter(name: string): void {
    this.filterLabel = toggleFilterValue(this.filterLabel, name);
  }

  toggleAssigneeFilter(value: string): void {
    const lower = value.toLowerCase();
    const present = this.filterAssignee.find((v) => v.toLowerCase() === lower);
    this.filterAssignee = present
      ? this.filterAssignee.filter((v) => v !== present)
      : [...this.filterAssignee, value];
  }

  // ── Sort helper ──
  /** Select a sort field (default direction) or, if already active, flip
   *  direction. Mirrors the spreadsheet-column pattern. */
  selectSort(field: SortField): void {
    if (this.sortField === field) {
      this.sortDir = this.sortDir === "asc" ? "desc" : "asc";
    } else {
      this.sortField = field;
      this.sortDir = defaultSortDir(field);
    }
  }

  // ── Group collapse helpers (persisted) ──
  private groupCollapseKey(key: string): string {
    return `${this.groupBy}:${key}`;
  }

  isGroupCollapsed(key: string): boolean {
    return this.collapsedGroups.has(this.groupCollapseKey(key));
  }

  toggleGroupCollapsed(projectId: string, key: string): void {
    const k = this.groupCollapseKey(key);
    const next = new Set(this.collapsedGroups);
    if (next.has(k)) next.delete(k);
    else next.add(k);
    this.collapsedGroups = next;
    saveCollapsedGroups(projectId, next);
  }

  // ── Board column visibility (persisted) ──
  toggleStatusVisibility(projectId: string, status: string): void {
    const next = new Set(this.hiddenStatuses);
    if (next.has(status)) next.delete(status);
    else next.add(status);
    this.hiddenStatuses = next;
    saveHiddenStatuses(projectId, next);
  }

  // ── Board swimlanes (persisted, LIF-241) ──
  setLaneBy(projectId: string, laneBy: LaneBy): void {
    this.laneBy = laneBy;
    saveLaneBy(projectId, laneBy);
  }

  isLaneCollapsed(key: string): boolean {
    return this.collapsedLanes.has(key);
  }

  toggleLaneCollapsed(projectId: string, key: string): void {
    const next = new Set(this.collapsedLanes);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    this.collapsedLanes = next;
    saveCollapsedLanes(projectId, next);
  }

  // ── Board collapsed columns (persisted, LIF-241) ──
  isColumnCollapsed(status: string): boolean {
    return this.collapsedColumns.has(status);
  }

  toggleColumnCollapsed(projectId: string, status: string): void {
    const next = new Set(this.collapsedColumns);
    if (next.has(status)) next.delete(status);
    else next.add(status);
    this.collapsedColumns = next;
    saveCollapsedColumns(projectId, next);
  }

  // ── Popover helpers ──
  /** Close every topbar popover. Used by the global click + Escape paths. */
  closePopovers(): void {
    this.newMenuOpen = false;
    this.filterOpen = false;
    this.overflowOpen = false;
    this.scopeOpen = false;
  }

  /** Count of active filters, for the topbar Filter button badge. */
  activeFilterCount(): number {
    let n = 0;
    if (this.filterStatus.length) n++;
    if (this.filterPriority.length) n++;
    if (this.filterLabel.length) n++;
    if (this.filterModule.length) n++;
    if (this.filterAssignee.length) n++;
    return n;
  }

  // ── LIF-308 sub-tab persistence ──
  /** Reset while a new project resolves so its previous tab cannot flash. */
  resetIssueSubTab(): void {
    this.issueSubTab = "all";
    this.issueSubTabProjectId = null;
  }

  /** Load a project's saved scope without writing a default. Without a
   *  saved choice, reuse the scope another issue view resolved for this
   *  account and project in this tab, then `fallback` (All for List and
   *  Board, Open for a Graph opened directly). */
  hydrateIssueSubTab(
    projectId: string,
    opts: { account?: string | number | null; fallback?: IssueSubTab } = {},
  ): void {
    const account = opts.account ?? null;
    this.issueSubTabProjectId = projectId;
    this.issueSubTabAccount = account;
    this.issueSubTab = resolveScope(
      loadSubTab("issues", projectId, ISSUE_SUB_TAB_IDS),
      carriedScope(account, projectId),
      opts.fallback ?? "all",
    );
    carryScope(account, projectId, this.issueSubTab);
  }

  /** Save only an explicit user selection; hydrate/reset never persist. */
  selectIssueSubTab(id: string): void {
    if (!isIssueScope(id)) return;
    this.issueSubTab = id;
    if (this.issueSubTabProjectId) {
      saveSubTab("issues", this.issueSubTabProjectId, id);
      carryScope(this.issueSubTabAccount, this.issueSubTabProjectId, id);
    }
  }

  /** Whether anything narrows the shown set: filters, search or a scope
   *  other than All. */
  isNarrowed(): boolean {
    return this.hasActiveFilters() || !!this.searchQuery.trim() || this.issueSubTab !== "all";
  }

  /** Clear filters, search and scope back to the full project. */
  showEverything(): void {
    this.clearFilters();
    if (this.issueSubTab !== "all") this.selectIssueSubTab("all");
  }

  // ── Persistence wiring ──
  /** Hydrate filters/sort/display + per-project collapsed/hidden sets from
   *  localStorage. Sets `hydrated` so the persist effect can start. */
  hydrate(projectId: string): void {
    const s = loadListState(projectId);
    this.clearSelection();
    this.filterStatus = toFilterList(s.filterStatus);
    this.filterPriority = toFilterList(s.filterPriority);
    this.filterLabel = toFilterList(s.filterLabel);
    this.filterModule = toFilterList(s.filterModule);
    this.filterAssignee = toAssigneeFilterList(s.filterAssignee);
    this.searchQuery = s.searchQuery ?? "";
    if (s.sortField) this.sortField = s.sortField;
    if (s.sortDir) this.sortDir = s.sortDir;
    if (s.groupBy) this.groupBy = s.groupBy;
    if (s.density) this.density = s.density;
    this.collapsedGroups = loadCollapsedGroups(projectId);
    this.hiddenStatuses = loadHiddenStatuses(projectId);
    this.laneBy = loadLaneBy(projectId);
    this.collapsedLanes = loadCollapsedLanes(projectId);
    this.collapsedColumns = loadCollapsedColumns(projectId);
    this.hydrated = true;
  }

  /** Snapshot of the persisted view-state slice (for saveListState). */
  snapshot() {
    return {
      filterStatus: this.filterStatus,
      filterPriority: this.filterPriority,
      filterLabel: this.filterLabel,
      filterModule: this.filterModule,
      filterAssignee: this.filterAssignee,
      searchQuery: this.searchQuery,
      sortField: this.sortField,
      sortDir: this.sortDir,
      groupBy: this.groupBy,
      density: this.density,
    };
  }
}
