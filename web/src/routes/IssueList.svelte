<script lang="ts">
  import {
    listProjects,
    listModules,
    listLabels,
    updateIssue,
    createIssue,
    type IssueStatusCounts,
    type Issue,
    type Project,
    type Module,
    type Label,
  } from "../lib/api";
  import { Plus, ChevronRight, Layers, PanelLeftClose, PanelLeftOpen } from "lucide-svelte";
  import Tooltip from "../lib/Tooltip.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import StatusIcon, { statusCssColor } from "../lib/StatusIcon.svelte";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ProjectLoadError from "../lib/ProjectLoadError.svelte";
  import { PROJECT_NOT_FOUND, projectFailure } from "../lib/sync/failure";
  import Skeleton from "../lib/Skeleton.svelte";
  import { dndzone, SHADOW_ITEM_MARKER_PROPERTY_NAME, SOURCES, TRIGGERS, type DndEvent } from "svelte-dnd-action";
  import { flip } from "svelte/animate";
  import { slide } from "svelte/transition";
  import { motionReduced } from "../lib/theme";
  import { getContext, tick, untrack } from "svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import FilterChips from "../lib/issues/FilterChips.svelte";
  // LIF-442: rows come from the per-project delta read model, not from a
  // per-route fetch + poll. No autoRefresh, no lific:realtime listener here.
  import {
    acknowledgeCreatedIssue,
    cacheProjects,
    cachedProject,
    ensureProjectModel,
    refreshProjectModel,
    setActiveProject,
    type ProjectReadModel,
  } from "../lib/sync/readModel.svelte";
  import { readModelScope } from "../lib/sync/account";
  import { toIssue } from "../lib/sync/adapt";
  import { compareIssues as compareIssuesPure } from "../lib/issues/sort";
  import { computeSearchResult, RESULT_CAP } from "../lib/issues/search";
  import {
    STATUSES, PRIORITIES, buildGroups,
    buildLanes, laneKeyForIssue,
  } from "../lib/issues/grouping";
  import { applyIssueFilters, statusFilterSet } from "../lib/issues/filters";
  import { scopeAdmitsStatus, scopeIssues } from "../lib/issues/scope";
  import { saveListState, saveLayout } from "../lib/issues/persistence";
  import {
    loadSeen,
    saveSeen,
    snapshotOf,
    isSeen,
    withSeen,
    pruneSeen,
    type SeenMap,
    type SeenIssue,
  } from "../lib/seenStore"; // LIF-153
  import IssueCard from "../lib/issues/IssueCard.svelte";
  import BoardColumnTabs from "../lib/issues/BoardColumnTabs.svelte";
  import { ColumnPager } from "../lib/issues/columnPager.svelte";
  import BulkActionBar, {
    type BulkMenu,
  } from "../lib/issues/BulkActionBar.svelte";
  import IssueRow from "../lib/issues/IssueRow.svelte";
  import { idColumnWidth } from "../lib/issues/idColumn";
  import {
    composerKeyboardAction,
    composerOpenShortcutLabel,
  } from "../lib/issues/composer";
  import Topbar from "../lib/issues/Topbar.svelte";
  import { openPeek, peekState, registerPeekSync, registerPeekSelect } from "../lib/issues/peek.svelte"; // LIF-244 / LIF-248
  import { MediaQuery } from "svelte/reactivity";
  import {
    IssueListState,
    updateIssueWithUndo,
    bulkUpdateIssuesWithUndo,
    prevPatchFor,
  } from "../lib/issues/state.svelte"; // LIF-243: undo layer
  import { scheduleDelete } from "../lib/issues/deferredDelete.svelte"; // LIF-283
  import {
    assigneesIn,
    assignmentNames,
    sameNames,
    type Person,
  } from "../lib/issues/assignees"; // LIF-147
  import { currentUser } from "../lib/userState";
  import { shortcutsSuppressed } from "../lib/shortcuts"; // LIF-245
  import { selectedIssueExport } from "../lib/issues/export";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234
  import { fetchFoldersAhead } from "../lib/pages/folders";

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  // Register our toolbar with Layout's chrome topbar slot. Clear it on
  // unmount so the next route doesn't inherit our content.
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
    layout = "list",
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    /** Render mode. Both modes share data loading, filters, sort, and
     *  topbar; only the body below the chrome differs. */
    layout?: "list" | "board";
  } = $props();

  let project = $state<Project | null>(null);
  /** LIF-442: this project's read model. Warm from the first frame on a
   *  revisit; bootstrapped from `/index` on a genuine cold start. */
  let model = $state<ProjectReadModel | null>(null);
  // `issues` holds the full project set. The list and board apply filters
  // locally so changing a filter never needs another fetch.
  //
  // It stays a local `$state` array rather than a `$derived` of the model
  // because every mutation path in this component stamps its result onto it
  // optimistically (board drops, bulk actions, the row pickers, the peek
  // panel). The sync effect below re-seeds it from the model whenever the
  // model changes and no local write is in flight, so server truth always
  // wins in the end without the optimistic paths having to be rewritten.
  let issues = $state<Issue[]>([]);
  // LIF-442: `/index` ships every live row, so these are true project-wide
  // tallies derived from the replica rather than a separate counts fetch.
  let modules = $state<Module[]>([]);
  let labels = $state<Label[]>([]);
  /** True while the project itself (and its modules/labels) is resolving.
   *  Distinct from the read model's own cold start — see `loading`. */
  let projectLoading = $state(true);
  let error = $state("");

  // LIF-283: ids removed optimistically by a deferred delete. The model
  // still has these rows until the real DELETE lands, so the sync effect
  // has to keep filtering them out or the row would visibly resurrect
  // during the undo window.
  let locallyRemoved = $state<Set<number>>(new Set());

  // LIF-442: the model → local array sync. `dragActive` / `mutationsInFlight`
  // are read here on purpose: while either is set the effect bails without
  // writing, and because both are `$state` it re-runs (and applies the
  // latest rows) the moment they settle. That is the same "don't land server
  // data on top of an unacknowledged optimistic change" guarantee the old
  // auto-refresh `isBusy` veto provided, minus the polling.
  $effect(() => {
    const m = model;
    if (!m) return;
    const rows = m.issueList;
    const removed = locallyRemoved;
    if (dragActive || mutationsInFlight > 0) return;
    issues = rows
      .filter((row) => !removed.has(row.id))
      .map((row) => toIssue(row, m.projectId));
  });

  /** Cold start = nothing to show and nothing shown before. A warm project
   *  never sets this, so switching between the list and the board (or
   *  returning from an issue) renders instantly instead of flashing a
   *  skeleton over rows we already have. */
  let loading = $derived(model === null ? projectLoading : model.coldStart);
  let failure = $derived(projectFailure(error, model));

  // LIF-161 / LIF-442: per-status tallies. Derived from the replica, which
  // holds every live issue in the project, so they stay authoritative
  // without the extra `/projects/{id}/issue-counts` round trip.
  let issueCounts = $derived.by((): IssueStatusCounts | null => {
    if (!model || model.coldStart) return null;
    const counts: IssueStatusCounts = {
      backlog: 0,
      todo: 0,
      active: 0,
      done: 0,
      cancelled: 0,
      total: 0,
    };
    for (const issue of issues) {
      if (issue.status in counts) {
        counts[issue.status as keyof IssueStatusCounts]++;
      }
      counts.total++;
    }
    return counts;
  });

  // ── LIF-153: "what changed since you last looked" ────
  // `seenMap` is the baseline every row is diffed against: issue id →
  // the `updated_at` it carried the last time the user looked at this
  // project's list (see lib/seenStore.ts for the storage shape). It is
  // deliberately a plain per-component field rather than part of
  // IssueListState: it belongs to the data layer this component owns,
  // exactly like `issues` itself, not to the view/interaction state the
  // topbar and rows share.
  //
  // `seenProject` names the project the map was loaded for. Every read
  // checks it, so the frame between a project switch and that project's
  // snapshot landing shows no dots rather than the previous project's.
  let seenMap = $state<SeenMap>({});
  let seenProject = $state<string | null>(null);

  // LIF-99 Phase 3: shared view/interaction state lives in a $state class.
  // The component still owns the data layer (issues, project, fetches).
  const view = new IssueListState();

  // LIF-234: content mutation gate. When false (a viewer), hide create
  // affordances, disable board drag, and drop the inline status/priority/bulk
  // controls. The server denies these anyway; this just stops offering them.
  // True for admins and maintainer+, and while the role is still unknown.
  const canEdit = $derived(projectRole.canEdit);

  // LIF-246: shared duration for every animate:flip / dndzone
  // flipDurationMs in this component (list-row reorder, board card
  // drag-reorder/status-move, collapsed-column drop rail). Checked fresh
  // at the moment each flip/drag fires (not memoized) so a live toggle of
  // the appearance system's motion preference takes effect on the very
  // next reorder — same call-fresh pattern as Toaster/PeekPanel's
  // enterParams()/panelInParams().
  function flipMs(): number {
    return motionReduced() ? 0 : 150;
  }

  // LIF-246: group expand/collapse. `slide` animates height/padding (not
  // transform), so it's containing-block-safe by construction — no risk
  // to any fixed-position Select/Tooltip content nested in the rows it
  // reveals (see the KNOWN TRAP note on transform-holding containers).
  function slideParams() {
    return motionReduced() ? { duration: 0 } : { duration: 150 };
  }

  function priorityCssColor(p: string): string {
    switch (p) {
      case "urgent": return "var(--error)";
      case "high": return "var(--warn)";
      case "medium": return "var(--accent)";
      case "low": return "var(--text-muted)";
      case "none": return "var(--text-faint)";
      default: return "var(--text-faint)";
    }
  }

  // ── Rows that just changed glow once ─────────────────
  // Diff every row's `updated_at` against the previous render of the same
  // project: anything new or bumped flashes, whether the change came from
  // this tab (a picker, a drop, the composer) or from the realtime stream.
  // A burst larger than a handful is a resync, not news, so it stays quiet.
  let flashIds = $state<Set<number>>(new Set());
  let prevStamps: Map<number, string> | null = null;
  let stampProject: string | null = null;
  const FLASH_MS = 1400;
  const FLASH_BURST = 8;

  $effect(() => {
    const list = issues;
    const proj = projectIdentifier;
    if (loading) return;
    const next = new Map(list.map((i) => [i.id, i.updated_at]));
    const prev = prevStamps;
    const sameProject = stampProject === proj;
    prevStamps = next;
    stampProject = proj;
    if (!prev || !sameProject) return;
    const changed: number[] = [];
    for (const [id, stamp] of next) {
      if (prev.get(id) !== stamp) changed.push(id);
    }
    if (changed.length === 0 || changed.length > FLASH_BURST) return;
    untrack(() => flash(changed));
  });

  function flash(ids: number[]) {
    flashIds = new Set([...flashIds, ...ids]);
    setTimeout(() => {
      const keep = new Set(flashIds);
      for (const id of ids) keep.delete(id);
      flashIds = keep;
    }, FLASH_MS);
  }

  // ── Persisted list/board view state ──────────────────
  // Filters, search, and sort are remembered per-project so navigating
  // away (e.g. into an issue detail) and back doesn't reset the view.
  // Layout (list vs board) is remembered too so IssueDetail's back arrow
  // knows where to send the user. The view state itself lives on `view`;
  // these effects drive its hydrate/snapshot against localStorage.

  // LIF-153: flush the seen snapshot on unmount / navigation. Marks are
  // already written through as they happen (see markIssueSeen: opening an
  // issue unmounts this component mid-navigation, so deferring the write to
  // here would lose it), which leaves this doing the one thing a per-mark
  // write can't: pruning entries for issues that have since been deleted,
  // so a long-lived project's map can't grow forever.
  //
  // Declared BEFORE the project-load effect below so that on a project
  // switch this teardown runs while `seenMap` still holds the OLD project's
  // data. The `seenProject` guard makes the reverse order safe too: it
  // skips the write rather than stamping an empty map over a real one.
  $effect(() => {
    const id = projectIdentifier;
    return () => {
      if (seenProject !== id) return;
      // Only prune against a COMPLETE view of the project. LIF-442: the read
      // model holds every live row (`/index` is not limit-capped the way the
      // old bounded list fetch was), so once it is ready the array in hand
      // IS the whole project and pruning is always safe.
      const next =
        model?.status === "ready" ? pruneSeen(seenMap, model.issueList) : seenMap;
      saveSeen(id, next);
    };
  });

  // Re-run when the project prop changes (read it synchronously so Svelte tracks it)
  $effect(() => {
    const id = projectIdentifier;
    view.hydrated = false;
    view.resetIssueSubTab();
    // view.hydrate loads filters/sort/display + collapsed/hidden sets, and
    // flips view.hydrated so the persist effect can start.
    view.hydrate(id);
    loadProject(id);
  });

  // Remember which layout the user is on so IssueDetail's back arrow
  // returns to the right route (/board vs /issues).
  $effect(() => {
    saveLayout(projectIdentifier, layout);
  });

  // Persist filter/sort/search state on change. Gated on view.hydrated
  // to avoid clobbering storage with defaults during the hydrate pass.
  $effect(() => {
    const id = projectIdentifier;
    const snapshot = view.snapshot();
    if (!view.hydrated) return;
    saveListState(id, snapshot);
  });

  // NOTE: filters no longer trigger a fetch. They're applied client-side in
  // `controlFilteredIssues` (LIF-222 perf), so changing a filter is a pure
  // in-memory recompute — instant, no round-trip. LIF-442: the full set now
  // comes from the project's read model, which reconciles by delta.

  async function loadProject(identifier: string) {
    projectLoading = true;
    error = "";
    // LIF-245: a stale keyboard focus/lastFocusedId from the previous
    // project could otherwise "resurrect" onto a same-numbered issue id in
    // the new project once its issues load (see the flatIssues-relocate
    // effect below) — ids are global, so this is astronomically unlikely
    // in practice, but free to rule out entirely on a project switch.
    view.focusedIndex = -1;
    lastFocusedId = null;
    locallyRemoved = new Set();
    // LIF-153: drop the previous project's baseline before its successor's
    // rows can be diffed against it. Synchronous (before the first await),
    // so no frame can render the wrong project's dots.
    seenProject = null;
    seenMap = {};

    // LIF-442: attach to the read model synchronously when this project has
    // been resolved before, so a revisit paints its rows on the first frame
    // instead of waiting a round trip for `listProjects` just to learn an id
    // we already knew.
    const cached = cachedProject(identifier);
    if (cached) {
      project = cached;
      attachModel(cached);
      // Resolve the scope now too, so a view reached from the Graph never
      // flashes All before the project list answers.
      untrack(() => view.hydrateIssueSubTab(String(cached.id), { account: $currentUser?.id }));
    } else {
      project = null;
      model = null;
      issues = [];
    }

    const projRes = await listProjects();
    if (!projRes.ok) {
      if (!cached) {
        error = projRes.error;
        projectLoading = false;
        return;
      }
    } else {
      cacheProjects(projRes.data);
      const found = projRes.data.find(
        (p: Project) => p.identifier.toLowerCase() === identifier.toLowerCase()
      );
      if (!found) {
        error = PROJECT_NOT_FOUND;
        projectLoading = false;
        return;
      }
      // A slow response for a project the user has already navigated away
      // from must not re-point this component at it.
      if (identifier !== projectIdentifier) return;
      project = found;
      attachModel(found);
    }

    const resolved = project;
    if (!resolved) {
      projectLoading = false;
      return;
    }
    loadProjectRole(resolved.id); // LIF-234: prime role gating for this project
    fetchFoldersAhead(resolved.id);
    view.hydrateIssueSubTab(String(resolved.id), { account: $currentUser?.id });

    // Modules and labels feed the filter/group dropdowns and are not part of
    // the sync stream, so they stay ordinary fetches — one per navigation,
    // no poll.
    const [modRes, lblRes] = await Promise.all([
      listModules(resolved.id),
      listLabels(resolved.id),
    ]);

    if (modRes.ok) modules = modRes.data;
    if (lblRes.ok) labels = lblRes.data;

    projectLoading = false;

    // LIF-153: only establish the seen baseline once the replica is
    // populated. A failed bootstrap leaves the model empty, and seeding a
    // first visit from nothing would persist a wrong snapshot.
    await model?.bootstrap();
    if (model?.status === "ready") initSeen(identifier, model.issueList);
  }

  /** Point this component at a project's read model: bootstrap or catch up,
   *  and make it the project the websocket resumes for. */
  function attachModel(found: Project) {
    model = ensureProjectModel(found.id);
    setActiveProject(found.id);
  }

  /** LIF-153: establish this project's baseline once its issues have landed.
   *
   *  No stored snapshot means the project has never been opened on this
   *  device. Seed it silently from the rows we just loaded, so a first visit
   *  shows no dots at all instead of lighting up every row in the project.
   *  "Everything is new" is the one thing this indicator must never say. */
  function initSeen(identifier: string, loaded: readonly SeenIssue[]) {
    // A slow response for a project the user has already navigated away from
    // must not write that project's baseline over the current one.
    if (identifier !== projectIdentifier) return;
    const stored = loadSeen(identifier);
    if (stored === null) {
      const seeded = snapshotOf(loaded);
      saveSeen(identifier, seeded);
      seenMap = seeded;
    } else {
      seenMap = stored;
    }
    seenProject = identifier;
  }

  /** Record that the user has now looked at this row at its current
   *  revision, which drops its dot and decrements the topbar chip on the
   *  next frame. Written through to storage immediately rather than left
   *  to the unmount flush: the main call site is opening an issue, which
   *  unmounts this component as it navigates. */
  function markIssueSeen(issue: Issue) {
    if (seenProject !== projectIdentifier) return;
    const next = withSeen(seenMap, issue);
    if (next === seenMap) return; // already seen at this revision
    seenMap = next;
    saveSeen(projectIdentifier, next);
  }

  // ── LIF-442: mutation gating ─────────────────────────
  //
  // The 15s poll and the `lific:realtime` listener are gone: rows arrive as
  // deltas from the read model. What survives from the auto-refresh era is
  // the reason it needed an `isBusy` veto — a server row must not land on
  // top of an optimistic change the PUT has not acknowledged yet (the
  // card-snaps-back race). `mutationsInFlight` and `dragActive` are read by
  // the model→`issues` sync effect above, which re-applies the moment they
  // settle, so the veto costs a few frames of staleness instead of a whole
  // refresh cycle.
  let mutationsInFlight = $state(0);
  let dragActive = $state(false);
  // True while a drag is active so every board column shows the dashed
  // drop-target outline. svelte-dnd-action's own dropTargetStyle also
  // outlines every zone at drag start, but its zone box is the visible
  // scroller rather than the column, so those outlines clip and jump while
  // scrolling. Drawing the highlight on the column wrapper keeps the
  // original all-zones behavior with stable bounds.
  let dropTargetsVisible = $state(false);
  /** The cell the card lands in if it is let go now. Its outline is the
   *  strong one, so this must follow every move the library reports. */
  let dropCell = $state<string | null>(null);
  /** A pointer is holding a card. Replacing the cells now would throw away
   *  the library's placeholder and with it the drop. */
  let pointerDrag = $state(false);

  async function trackMutation<T>(p: Promise<T>): Promise<T> {
    mutationsInFlight++;
    try {
      return await p;
    } finally {
      // Releasing the veto re-seeds `issues` from the model, so catch the
      // model up first. Waiting for a realtime event instead snapped the row
      // back to its old status, for good when no socket was connected.
      await model?.pull().catch(() => {});
      mutationsInFlight--;
    }
  }

  /** Reconcile against the server now. Used on the failure paths where a
   *  local optimistic change may not match what actually landed. */
  function reconcile() {
    refreshProjectModel(project?.id);
  }

  // LIF-222 perf: status / priority / label / module filtering applied
  // client-side over the full in-memory set. This used to be a server fetch
  // per filter change (2-3 round-trips of up to 1000 full records each);
  // doing it in-memory makes filter toggles instant and lets optimistic row
  // edits (status/priority cycle, bulk) re-derive without a refetch. Module
  // is matched by name → id via the loaded `modules` so the stored filter
  // value (a name) still works.
  // Each filter is multi-select (lib/issues/filters.ts).
  let controlFilteredIssues = $derived(
    applyIssueFilters(issues, view.filters(), modules, $currentUser),
  );

  // LIF-147: everyone named on this project's issues, for the filter's
  // people list.
  let projectAssignees = $derived(assigneesIn(issues));

  // LIF-119: fuzzy full-text search. The scoring/ranking lives in
  // lib/issues/search.ts; we wrap it in one $derived so downstream code can
  // read `filteredIssues` and `issueSearchScores` as projections of the
  // single result (avoids writing $state from inside a $derived). Fed the
  // control-filtered set so search composes with the active filters.
  let searchResult = $derived(computeSearchResult(view.searchQuery, controlFilteredIssues));

  let filteredIssues = $derived(searchResult.issues);
  let issueSearchScores = $derived(searchResult.scores);

  // Sort, display (group/density), collapsed groups, and the filter/sort
  // helpers now live on `view` (lib/issues/state.svelte.ts).

  // Sort applied to filtered issues. We make a fresh array so we don't
  // mutate the underlying `issues` state in place. The comparator is the
  // pure compareIssues from lib/issues/sort.ts, fed the current search
  // query + score map so relevance ordering still wins during search.
  let sortedIssues = $derived(
    [...filteredIssues].sort((a, b) =>
      compareIssuesPure(a, b, {
        searchQuery: view.searchQuery,
        scores: issueSearchScores,
        sortField: view.sortField,
        sortDir: view.sortDir,
      }),
    ),
  );

  // LIF-308: the scope (All / Recent / Open / Closed) is a client-side slice
  // layered after the filter/search/sort pipeline, over the complete read
  // model. List, Board and Graph share it (lib/issues/scope.ts), so one set
  // follows the user between them. Recent overrides only the rendered order,
  // never the persisted sort or group preferences.
  let subTabIssues = $derived(scopeIssues(sortedIssues, view.issueSubTab));

  // Every list row shares one identifier width: the longest identifier the
  // list can show, collapsed groups included, so expanding one never shifts
  // the titles.
  let idWidth = $derived(idColumnWidth(subTabIssues.map((i) => i.identifier)));

  // LIF-191: generalized grouping for the list view (logic in
  // lib/issues/grouping.ts). Returns ordered groups for the active
  // `groupBy`, or null when the view should render flat.
  let groups = $derived(
    view.issueSubTab === "recent"
      ? null
      : buildGroups({
          sortedIssues: subTabIssues,
          modules,
          groupBy: view.groupBy,
          searchQuery: view.searchQuery,
          filterStatus: view.filterStatus,
        }),
  );

  // ── LIF-161: topbar tallies ──────────────────────────
  // Per-status counts for the cluster next to the breadcrumb. Server truth,
  // independent of the (capped) list fetch and of any active filters.
  let statusCounts = $derived.by(() => {
    const c = issueCounts;
    if (!c) return [];
    return STATUSES.map((s) => ({
      status: s,
      count: c[s as keyof IssueStatusCounts],
    }));
  });

  // The number beside "Issues"/"Board". Shows the true total; when the view
  // is narrowed (filters or search) it becomes "shown of total" so the two
  // numbers can't be mistaken for each other.
  let countLabel = $derived.by(() => {
    // List and Board show the same scoped set, so they count it the same way.
    const shown = subTabIssues.length;
    if (!issueCounts) return loading ? "" : String(shown);
    const total = issueCounts.total;
    return view.isNarrowed() && shown !== total
      ? `${shown} of ${total}`
      : String(total);
  });

  // ── Topbar UI state ─────────────────────────────────
  // Filters, sort, group/density, and the popover flags now live on `view`.
  // searchInputEl stays here — it's a DOM-element ref the component owns.
  let searchInputEl = $state<HTMLInputElement | null>(null);

  // ── Board view: drag-and-drop state ──────────────────
  // svelte-dnd-action needs each zone to own a writable items array
  // that it can mutate during consider/finalize. We sync that from the
  // sorted-issues derived value (so filters + sort feed into it), and
  // svelte-dnd-action takes over during the drag lifecycle.
  //
  // LIF-241: with swimlanes, a "zone" is (lane, status) rather than just
  // status, so the map is keyed by a composite string. NO_LANE is the key
  // used when laneBy === "none" (today's flat single-lane board).
  const NO_LANE = "__all__";
  function cellKey(laneKey: string, status: string): string {
    return `${laneKey}::${status}`;
  }

  // The board shows the same scoped set as the list (Open means open on
  // both), so lanes and cells are built from `subTabIssues`.
  let boardLanes = $derived(
    buildLanes({ sortedIssues: subTabIssues, modules, laneBy: view.laneBy }),
  );

  // Statuses that render as columns: respects the status filter and the
  // "Columns" visibility pills. Shared by every lane's column row (and the
  // single implicit lane when swimlanes are off). Columns outside the scope
  // (Done under Open, say) stay as slim drop rails: see `outOfScope`.
  let visibleStatuses = $derived.by(() => {
    const allowed = statusFilterSet(view.filterStatus);
    return STATUSES.filter((s) => (!allowed || allowed.has(s)) && !view.hiddenStatuses.has(s));
  });

  /** A column the scope excludes. It renders as a collapsed rail that still
   *  takes drops, so closing an issue from the Open board stays one drag. */
  function outOfScope(status: string): boolean {
    return !scopeAdmitsStatus(view.issueSubTab, status);
  }

  // ── Phone board: jump between columns ────────────────
  // The same breakpoint as the columns' snap panels.
  const phone = new MediaQuery("(width < 48rem)");
  const pager = new ColumnPager(untrack(() => projectIdentifier), () => phone.current);
  $effect(() => pager.open(projectIdentifier));
  /** The columns a phone can jump to. Hidden, filtered and out-of-scope
   *  ones have nothing to show; View brings a hidden column back. */
  let jumpColumns = $derived(
    visibleStatuses
      .filter((s) => !outOfScope(s))
      .map((status) => ({ status, count: subTabIssues.filter((i) => i.status === status).length })),
  );

  function jumpToColumn(status: string) {
    // The label promises the column, so a collapsed one opens.
    if (view.isColumnCollapsed(status)) view.toggleColumnCollapsed(projectIdentifier, status);
    pager.jump(status);
  }

  $effect(() => {
    void [phone.current, visibleStatuses, view.issueSubTab, view.collapsedColumns];
    tick().then(() => pager.settle());
  });

  function showHiddenColumns() {
    for (const status of view.hiddenStatuses) view.toggleStatusVisibility(projectIdentifier, status);
  }

  let boardItems = $state<Record<string, Issue[]>>({});

  // Set when the issues change under a held card, to catch up on the drop.
  let cellsStale = false;
  let cellsVersion = $state(0);

  $effect(() => {
    if (layout !== "board") return;
    void cellsVersion;
    void [subTabIssues, boardLanes];
    if (untrack(() => pointerDrag)) {
      cellsStale = true;
      return;
    }
    const next: Record<string, Issue[]> = {};
    if (boardLanes) {
      for (const lane of boardLanes) {
        for (const s of STATUSES) {
          next[cellKey(lane.key, s)] = lane.issues.filter((i) => i.status === s);
        }
      }
    } else {
      for (const s of STATUSES) {
        next[cellKey(NO_LANE, s)] = subTabIssues.filter((i) => i.status === s);
      }
    }
    boardItems = next;
  });

  function handleConsider(
    laneKey: string,
    status: string,
    e: CustomEvent<DndEvent<Issue>>,
  ) {
    // A drag is in progress — veto auto-refresh until finalize.
    // DRAG_STOPPED ends a keyboard drag, whose last finalize came earlier.
    const trigger = e.detail.info.trigger;
    dragActive = trigger !== TRIGGERS.DRAG_STOPPED;
    const cell = cellKey(laneKey, status);
    const items = e.detail.items as (Issue & { [SHADOW_ITEM_MARKER_PROPERTY_NAME]?: boolean })[];
    if (trigger === TRIGGERS.DRAG_STARTED) {
      dropTargetsVisible = true;
      dropCell = cell;
      pointerDrag = e.detail.info.source === SOURCES.POINTER;
      dragCancelled = false;
    } else if (!dragActive) dropTargetsVisible = false;
    if (items.some((i) => i[SHADOW_ITEM_MARKER_PROPERTY_NAME])) dropCell = cell;
    boardItems[cell] = items;
  }

  // The system can take a touch away mid-drag (a call, a gesture, a lost
  // window). The library only ends a drag on mouseup or touchend, so tell it
  // the card left every column, which puts its placeholder back where it
  // started, and then let go. Nothing is stored either way.
  let dragCancelled = false;
  async function cancelDrag() {
    if (!pointerDrag || dragCancelled) return;
    dragCancelled = true;
    document
      .querySelector("[data-drop-target]")
      ?.closest("[data-board-column]")
      ?.querySelector("[data-board-zone]")
      ?.dispatchEvent(new CustomEvent("draggedLeft", { detail: { type: "outsideOfAny" } }));
    await tick();
    window.dispatchEvent(new MouseEvent("mouseup"));
  }

  async function handleFinalize(
    laneKey: string,
    status: string,
    e: CustomEvent<DndEvent<Issue>>,
  ) {
    const newItems = e.detail.items as Issue[];
    boardItems[cellKey(laneKey, status)] = newItems;
    // A keyboard drag finalizes on every step and stays picked up.
    if (e.detail.info.source === SOURCES.POINTER) {
      dropTargetsVisible = false;
      pointerDrag = false;
      if (cellsStale || dragCancelled) {
        cellsStale = false;
        cellsVersion++;
      }
    } else if (e.detail.info.trigger === TRIGGERS.DROPPED_INTO_ZONE) {
      dropCell = cellKey(laneKey, status);
    }

    if (dragCancelled) {
      dragActive = false;
      return;
    }

    // Find the issue that landed in this cell with a stale status and/or
    // lane value — that's a cross-column and/or cross-lane drop. The
    // dragged issue object is untouched until the PUT below resolves, so
    // comparing its (still-old) status/lane to this cell's is the same
    // "what changed" trick for both dimensions at once. There can only
    // ever be one such item per finalize (a single drag op).
    const moved = newItems.find((i) => {
      if (String(i.id) !== String(e.detail.info.id)) return false;
      if (i.status !== status) return true;
      if (view.laneBy !== "none" && laneKeyForIssue(i, view.laneBy) !== laneKey) return true;
      return false;
    });

    if (!moved) {
      dragActive = false;
      return;
    }

    // Build the update payload from the *destination cell*, not from a
    // diff — always sending both the status and (when lanes are on) the
    // lane field in one PUT, even if one of them didn't actually change.
    // Simpler than conditionally including fields, and idempotent (a
    // same-lane cross-status drop just resends the current module_id/
    // priority, which is a no-op server-side).
    const update: Record<string, unknown> = { status };
    if (view.laneBy === "module") {
      update.module_id = laneKey === "none" ? null : Number(laneKey);
    } else if (view.laneBy === "priority") {
      update.priority = laneKey;
    }

    // LIF-243: capture the pre-drop fields for Undo before anything else
    // touches `moved` — it still carries the stale (pre-drop) values here,
    // mirroring `update`'s shape field-for-field.
    const prevPatch: Record<string, unknown> = { status: moved.status };
    if ("module_id" in update) prevPatch.module_id = moved.module_id;
    if ("priority" in update) prevPatch.priority = moved.priority;

    // Optimistic: stamp both fields onto the master issues list so
    // sortedIssues/boardLanes/the cell all stay coherent until the API
    // resolves.
    const idx = issues.findIndex((i) => i.id === moved.id);
    if (idx >= 0) {
      issues = issues.map((i) =>
        i.id === moved.id ? { ...i, ...(update as Partial<Issue>) } : i,
      );
    }

    const movedId = moved.id;
    const movedIdentifier = moved.identifier;

    // trackMutation keeps auto-refresh paused until the PUT resolves;
    // clear dragActive only after, so no poll lands between drop and ack.
    // updateIssueWithUndo shows the success/Undo toast (or an error toast
    // on failure, replacing the previous silent failure path) and, on
    // Undo, re-stamps `prevPatch` back onto `issues` via onApplied.
    const ok = await trackMutation(
      updateIssueWithUndo({
        id: movedId,
        identifier: movedIdentifier,
        patch: update,
        prevPatch,
        modules,
        onApplied: (patch, updated) => {
          model?.acknowledge(updated);
          issues = issues.map((i) =>
            i.id === movedId ? { ...i, ...(patch as Partial<Issue>) } : i,
          );
        },
      }),
    );
    // Another card may have been picked up while this one was saving.
    if (!pointerDrag) dragActive = false;
    if (!ok) {
      // Rollback by re-fetching. Simpler than trying to undo the local
      // mutation surgically — drop failures should be rare. This also
      // covers the two-field case: a partial server failure still leaves
      // the client fully consistent because the reload replaces both
      // fields from server truth, not just the one that failed.
      reconcile();
    }
  }

  function openSearch() {
    view.searchExpanded = true;
    requestAnimationFrame(() => searchInputEl?.focus());
  }

  // ── Keyboard navigation ──────────────────────────────
  // focusedIndex, the selection set, and the inline status/priority dropdown
  // ids now live on `view`. The inline-create form vars + DOM refs stay here.
  let inlineCreateActive = $state(false);
  let inlineCreateStatus = $state("backlog");
  let inlineCreateStatusOpen = $state(false);
  let inlineCreateTitle = $state("");
  let inlineCreateSaving = $state(false);
  /** Presets carried by the composer when it was opened from a group
   *  header's "+", so the new issue lands in the group it was made in. */
  let inlineCreatePriority = $state("none");
  let inlineCreateModuleId = $state<number | null>(null);
  /** How many issues this composer session has made, for its hint line. */
  let inlineCreateMade = $state(0);
  let inlineCreateTitleEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);

  // ── LIF-149: multi-select + bulk actions ─────────────
  // Selection (view.selectedIds) is ephemeral. `x` toggles the focused row,
  // shift+click / shift+j/k extend, ctrl/cmd+click toggles, Esc clears. The
  // selection mutators live here because they read the `flatIssues` derived.
  // Which action-bar menu is open (popovers open upward from the bar).
  let bulkMenu = $state<BulkMenu>(null);
  /** The floating bulk bar's own height, so the list can reserve room for it
   *  at the bottom: the last row scrolls clear of the bar, and keyboard focus
   *  stops above it instead of beneath it. */
  let bulkBarHeight = $state(0);
  let bulkReserve = $derived(view.selectedIds.size > 0 && canEdit ? bulkBarHeight + 24 : 0);
  /** LIF-147: the selection's shared assignment, or null when it differs
   *  between selected issues. Seeds the bulk assign picker. */
  let selectedAssignment = $derived.by((): string[] | null => {
    let shared: string[] | null = null;
    for (const i of issues) {
      if (!view.selectedIds.has(i.id)) continue;
      const names = assignmentNames(i);
      if (shared === null) shared = names;
      else if (!sameNames(shared, names)) return null;
    }
    return shared;
  });
  let bulkBusy = $state(false);
  let bulkError = $state("");

  /** Touch has no modifier keys and no hover, so a selection there always
   *  means selection mode: taps toggle rows until the person exits. */
  const coarsePointer = new MediaQuery("(pointer: coarse)");
  let selecting = $derived(
    canEdit && layout === "list" && (view.selectMode || (coarsePointer.current && view.selectedIds.size > 0)),
  );

  // The preview's Select starts selection mode with that issue picked.
  $effect(() => {
    if (!canEdit || layout !== "list") return;
    return registerPeekSelect((id) => {
      const idx = flatIssues.findIndex((i) => i.id === id);
      if (idx < 0) return;
      return () => {
        view.selectMode = true;
        view.selectedIds = new Set([...view.selectedIds, id]);
        view.lastSelectedIdx = idx;
        view.focusedIndex = idx;
      };
    });
  });

  function selectAll() {
    if (!canEdit || bulkBusy) return;
    view.selectedIds = new Set(flatIssues.map((i) => i.id));
    view.lastSelectedIdx = flatIssues.length ? 0 : -1;
  }

  async function bulkExport() {
    if (bulkBusy || !view.selectedIds.size) return;
    const identifiers = flatIssues.filter((i) => view.selectedIds.has(i.id)).map((i) => i.identifier);
    const filename = `${projectIdentifier}-selected-issues.md`;
    bulkBusy = true;
    bulkMenu = null;
    bulkError = "";
    try {
      const blob = await selectedIssueExport(identifiers);
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = filename;
      document.body.appendChild(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch (e) {
      bulkError = e instanceof Error ? e.message : "Could not export selected issues. Try again.";
    } finally {
      bulkBusy = false;
    }
  }

  function toggleSelect(id: number, idx: number) {
    const next = new Set(view.selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    view.selectedIds = next;
    view.lastSelectedIdx = idx;
  }

  function rangeSelect(idx: number) {
    if (view.lastSelectedIdx < 0 || view.lastSelectedIdx >= flatIssues.length) {
      toggleSelect(flatIssues[idx].id, idx);
      return;
    }
    const [a, b] =
      view.lastSelectedIdx < idx
        ? [view.lastSelectedIdx, idx]
        : [idx, view.lastSelectedIdx];
    const next = new Set(view.selectedIds);
    for (let i = a; i <= b; i++) next.add(flatIssues[i].id);
    view.selectedIds = next;
    view.lastSelectedIdx = idx;
  }

  function clearSelection() {
    view.clearSelection();
    bulkMenu = null;
    bulkError = "";
  }

  // Prune selection to rows that still exist — filters, search, and the
  // background poll can all remove rows out from under a selection. Only
  // writes when something actually fell out, so the effect settles.
  $effect(() => {
    const visible = new Set(flatIssues.map((i) => i.id));
    if ([...view.selectedIds].some((id) => !visible.has(id))) {
      view.selectedIds = new Set(
        [...view.selectedIds].filter((id) => visible.has(id)),
      );
    }
  });

  /** Apply the same field update to every selected issue. Optimistic:
   *  stamps the change locally on success; converges via reload if any
   *  PUT fails (rare — same tradeoff as the board's drop handler).
   *  LIF-243: each target's prior value is captured before the mutation so
   *  the resulting toast's Undo restores every issue to *its own* prior
   *  status/priority/module rather than a single blanket value. */
  async function bulkUpdate(input: Record<string, unknown>) {
    if (bulkBusy || view.selectedIds.size === 0) return;
    bulkBusy = true;
    bulkMenu = null;
    skipFocusReset = true;
    const targets = issues
      .filter((i) => view.selectedIds.has(i.id))
      .map((i) => ({ id: i.id, identifier: i.identifier, prevPatch: prevPatchFor(i, input) }));
    const { failedIds } = await trackMutation(
      bulkUpdateIssuesWithUndo({
        targets,
        patch: input,
        modules,
        onApplied: (patches) => {
          issues = issues.map((i) =>
            patches.has(i.id) ? { ...i, ...(patches.get(i.id) as Partial<Issue>) } : i,
          );
        },
      }),
    );
    bulkBusy = false;
    if (failedIds.size > 0) {
      reconcile();
    }
  }

  /** LIF-147: give every selected issue the same assignment, with one Undo
   *  that restores each issue's own previous assignment. Issues that
   *  already have it are skipped. The server's copy of each issue is
   *  stamped back, since names go out and people come back. */
  async function bulkAssign(names: string[], people: Person[]) {
    if (bulkBusy || view.selectedIds.size === 0) return;
    bulkBusy = true;
    bulkMenu = null;
    skipFocusReset = true;
    const targets = issues
      .filter((i) => view.selectedIds.has(i.id) && !sameNames(assignmentNames(i), names))
      .map((i) => ({
        id: i.id,
        identifier: i.identifier,
        prevPatch: { assignees: assignmentNames(i) } as Record<string, unknown>,
      }));
    if (targets.length === 0) {
      bulkBusy = false;
      return;
    }
    const { failedIds } = await trackMutation(
      bulkUpdateIssuesWithUndo({
        targets,
        patch: { assignees: names },
        modules,
        people,
        onApplied: (_patches, updated) => {
          issues = issues.map((i) => {
            const fresh = updated.get(i.id);
            return fresh
              ? { ...i, needs_human: fresh.needs_human, assignees: fresh.assignees }
              : i;
          });
        },
      }),
    );
    bulkBusy = false;
    if (failedIds.size > 0) reconcile();
  }

  /** Add one label to every selected issue (union — issues that already
   *  carry it are skipped, not toggled, so the action is idempotent). */
  async function bulkAddLabel(name: string) {
    if (bulkBusy || view.selectedIds.size === 0) return;
    bulkBusy = true;
    bulkMenu = null;
    skipFocusReset = true;
    const targets = issues.filter(
      (i) => view.selectedIds.has(i.id) && !i.labels.includes(name),
    );
    const results = await Promise.all(
      targets.map((i) =>
        trackMutation(updateIssue(i.id, { labels: [...i.labels, name] })),
      ),
    );
    bulkBusy = false;
    if (results.some((r) => !r.ok)) {
      reconcile();
    } else {
      const targetIds = new Set(targets.map((t) => t.id));
      issues = issues.map((i) =>
        targetIds.has(i.id) ? { ...i, labels: [...i.labels, name] } : i,
      );
    }
  }

  async function bulkDelete() {
    if (bulkBusy || view.selectedIds.size === 0) return;
    // LIF-283: deferred delete. Capture the exact rows (with their current
    // array positions) BEFORE removing them, so Undo can splice them back in
    // place rather than reload and jump scroll/selection. The confirm popover
    // in BulkActionBar has already gated this — Undo is the second safety net.
    bulkMenu = null;
    const ids = new Set(view.selectedIds);
    const removed = issues
      .map((issue, index) => ({ issue, index }))
      .filter(({ issue }) => ids.has(issue.id));
    if (removed.length === 0) return;

    // Optimistic local removal + clear selection. LIF-442: the read model
    // still holds these rows until the real DELETE lands, so record the ids
    // as locally removed — the model→`issues` sync effect filters them out,
    // and a delta arriving mid-undo-window can't resurrect them.
    locallyRemoved = new Set([...locallyRemoved, ...ids]);
    issues = issues.filter((i) => !ids.has(i.id));
    clearSelection();

    const forget = () => {
      const next = new Set(locallyRemoved);
      for (const id of ids) next.delete(id);
      locallyRemoved = next;
    };

    scheduleDelete(
      removed.map((r) => r.issue),
      {
        onRestore: () => {
          // Reinsert each captured row at its original index (ascending, so
          // earlier splices don't shift later indices). Falls back to append
          // if the array has since changed length underneath us.
          const next = [...issues];
          for (const { issue, index } of removed) {
            if (index <= next.length) next.splice(index, 0, issue);
            else next.push(issue);
          }
          issues = next;
          forget();
        },
        onCommit: () => {
          // The server has the deletes now; the model's tombstones make the
          // local suppression redundant. Reconcile so the replica converges
          // even if the websocket event was missed.
          forget();
          reconcile();
        },
      },
    );
  }

  // Status picker keyboard index now lives on view.inlineCreateStatusIdx
  // (shared by inline create and row dropdowns).

  // Debounce: prevent key-repeat from spamming actions
  let statusUpdating = false;
  let lastKeyAction = 0;
  const KEY_DEBOUNCE = 150; // ms — blocks repeat-fire for held keys

  function canFireKey(): boolean {
    const now = Date.now();
    if (now - lastKeyAction < KEY_DEBOUNCE) return false;
    lastKeyAction = now;
    return true;
  }

  // Mouse suppression after keyboard use
  let keyboardActiveUntil = 0;
  let lastMouseX = 0;
  let lastMouseY = 0;
  const KEYBOARD_COOLDOWN = 750; // ms
  const MOUSE_MOVE_THRESHOLD = 8; // px

  function markKeyboardActive() {
    keyboardActiveUntil = Date.now() + KEYBOARD_COOLDOWN;
  }

  function handleMouseMove(e: MouseEvent) {
    lastMouseX = e.clientX;
    lastMouseY = e.clientY;
  }

  function shouldAcceptMouse(e: MouseEvent): boolean {
    if (Date.now() < keyboardActiveUntil) {
      // Only accept if the mouse has moved meaningfully
      const dx = e.clientX - lastMouseX;
      const dy = e.clientY - lastMouseY;
      if (Math.abs(dx) + Math.abs(dy) < MOUSE_MOVE_THRESHOLD) return false;
    }
    return true;
  }

  // Flat ordered list for keyboard indexing (matches render order).
  // Collapsed groups contribute no rows, so they're excluded — keyboard
  // nav and selection indices stay aligned with what's on screen.
  let flatIssues = $derived.by(() => {
    if (layout === "list" && groups) {
      const flat: Issue[] = [];
      for (const g of groups) {
        if (view.isGroupCollapsed(g.key)) continue;
        flat.push(...g.issues);
      }
      return flat;
    }
    return subTabIssues;
  });

  // ── LIF-245: keyboard focus survives a list refetch ──────────────────
  // `flatIssues` is a fresh array every time `issues` changes reference —
  // which happens on every 15s auto-refresh poll, not just on a genuine
  // reorder — so naively resetting `focusedIndex` here would drop keyboard
  // focus out from under the user on every poll tick, even when the exact
  // same issue is still sitting right there. Instead: remember which
  // *issue* (by id) was focused, and when the list changes shape, try to
  // relocate it by id in the new flatIssues before falling back to -1.
  //
  // `skipFocusReset` stays for the handful of call sites (s/p/status-picker
  // mutations) that already relocate focus manually and don't want this
  // effect to race them — those keep working unchanged; this effect's
  // fallback logic below is what upgrades every OTHER case (auto-refresh
  // poll, filter/search/sort/group changes) from "always drop focus" to
  // "keep it if the issue is still visible."
  let skipFocusReset = false;
  let lastFocusedId: number | null = null;
  $effect(() => {
    const flat = flatIssues;
    if (skipFocusReset) {
      skipFocusReset = false;
    } else if (lastFocusedId !== null) {
      view.focusedIndex = flat.findIndex((i) => i.id === lastFocusedId);
    } else {
      view.focusedIndex = -1;
    }
  });

  // Keep `lastFocusedId` in sync with whatever `focusedIndex` currently
  // points at (from ANY source — keyboard nav, mouse hover, the relocation
  // above, or a manual set inside a mutation handler). Plain reads of
  // `view.focusedIndex` and `flatIssues` here are enough to track it
  // reactively without every call site needing to remember to update it.
  $effect(() => {
    const idx = view.focusedIndex;
    const flat = flatIssues;
    lastFocusedId = idx >= 0 && idx < flat.length ? flat[idx].id : null;
  });

  // Scroll focused row into view — only when driven by keyboard
  let scrollOnFocus = false;

  $effect(() => {
    if (view.focusedIndex < 0 || !listEl || !scrollOnFocus) {
      scrollOnFocus = false;
      return;
    }
    scrollOnFocus = false;
    const row = listEl.querySelector(`[data-issue-index="${view.focusedIndex}"]`) as HTMLElement | null;
    if (!row) return;

    requestAnimationFrame(() => {
      const listRect = listEl!.getBoundingClientRect();
      const rowRect = row.getBoundingClientRect();

      const stickyHeader = listEl!.querySelector(".sticky") as HTMLElement | null;
      const headerHeight = stickyHeader ? stickyHeader.offsetHeight : 0;

      const visibleTop = listRect.top + headerHeight;
      const visibleBottom = listRect.bottom - bulkReserve;
      const pad = 4;

      if (rowRect.top < visibleTop + pad) {
        listEl!.scrollTop -= (visibleTop + pad - rowRect.top);
      } else if (rowRect.bottom > visibleBottom - pad) {
        listEl!.scrollTop += (rowRect.bottom - visibleBottom + pad);
      }
    });
  });

  // ── LIF-153: which rows changed since the snapshot ───
  // Diffed over the FULL loaded set (not the filtered one) so a row's dot
  // is a property of the row itself, stable no matter which filter, search
  // or sub-tab happens to be showing it.
  let changedIds = $derived.by(() => {
    const out = new Set<number>();
    if (seenProject !== projectIdentifier) return out;
    for (const issue of issues) {
      if (!isSeen(seenMap, issue)) out.add(issue.id);
    }
    return out;
  });

  // The chip's number, by contrast, counts only rows that are actually on
  // screen: `focusNextChanged` walks `flatIssues`, so counting anything
  // beyond it would advertise rows the chip can never take you to (filtered
  // out, sliced off by a sub-tab, or inside a collapsed group).
  let changedCount = $derived(
    flatIssues.reduce((n, issue) => n + (changedIds.has(issue.id) ? 1 : 0), 0),
  );

  /** The list renders status, priority or module groups (not a search,
   *  Recent or a flat list). Each group's heading then carries its own
   *  "N updated" action, so the toolbar chip stands down. */
  let listGrouped = $derived(
    layout === "list" && !!groups && !view.searchQuery.trim() && view.issueSubTab !== "recent",
  );

  /** Status shows on rows only where no status heading already says it. */
  let rowShowsStatus = $derived(!(listGrouped && view.groupBy === "status"));

  /** Chip click: move keyboard focus to the next changed row after the
   *  cursor (wrapping at the end) and mark it seen. Marking removes it from
   *  `changedIds`, so successive clicks walk forward through what's left and
   *  the count ticks down to zero as the user works through the list. */
  function focusNextChanged(range?: { from: number; count: number }) {
    const from = range?.from ?? 0;
    const n = range?.count ?? flatIssues.length;
    if (n === 0 || changedIds.size === 0) return;
    // -1 before any focus (or focus outside the range), so step 1 lands on
    // the range's first row.
    const at = view.focusedIndex - from;
    const start = at >= 0 && at < n ? at : -1;
    for (let step = 1; step <= n; step++) {
      const idx = from + (((start + step) % n) + n) % n;
      const candidate = flatIssues[idx];
      if (!changedIds.has(candidate.id)) continue;
      markKeyboardActive();
      scrollOnFocus = true;
      view.focusedIndex = idx;
      markIssueSeen(candidate);
      return;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    // LIF-245: single shared guard — typing in a field, the peek panel,
    // the command palette, or the shortcut help overlay all own their own
    // keyboard input, so list shortcuts (j/k nav, x select, c create,
    // s/p/m pickers) must not fire on the row behind them. Replaces the
    // old `peekState.open` early-return + a separate `isInputFocused()`
    // check further down — both folded into one predicate in
    // lib/shortcuts.ts so every handler in the app agrees on the rule.
    if (shortcutsSuppressed()) return;
    // Enter, Space and arrows inside a toolbar menu belong to that menu.
    // In particular, Enter must not open a previously hovered issue.
    if (e.key !== "Escape" && (view.scopeOpen || view.overflowOpen || view.filterOpen || view.newMenuOpen || bulkMenu)) return;
    if ((e.key === "Enter" || e.key === " ") && e.target instanceof Element &&
      e.target.closest("[data-issue-toolbar] button, [data-bulk-bar] button")) return;

    // Row picker keyboard navigation: status / priority / module dropdown,
    // or the literal inline-create status picker. Only one can ever be
    // open at a time (opening one closes the others — see
    // toggleStatusDropdown/togglePriorityDropdown/toggleModuleDropdown
    // below), so branching on which id is non-null is unambiguous.
    if (
      inlineCreateStatusOpen ||
      view.statusDropdownId !== null ||
      view.priorityDropdownId !== null ||
      view.moduleDropdownId !== null
    ) {
      const moduleOptionIds: (number | null)[] = [null, ...modules.map((m) => m.id)];
      const pickingStatus = inlineCreateStatusOpen || view.statusDropdownId !== null;
      const pickingPriority = !pickingStatus && view.priorityDropdownId !== null;
      const pickingModule = !pickingStatus && !pickingPriority && view.moduleDropdownId !== null;
      const optionCount = pickingStatus
        ? STATUSES.length
        : pickingPriority
          ? PRIORITIES.length
          : moduleOptionIds.length;

      if (e.key === "ArrowDown" || e.key === "j") {
        e.preventDefault();
        if (pickingStatus) view.inlineCreateStatusIdx = Math.min(view.inlineCreateStatusIdx + 1, optionCount - 1);
        else if (pickingPriority) view.priorityPickerIdx = Math.min(view.priorityPickerIdx + 1, optionCount - 1);
        else if (pickingModule) view.modulePickerIdx = Math.min(view.modulePickerIdx + 1, optionCount - 1);
        return;
      }
      if (e.key === "ArrowUp" || e.key === "k") {
        e.preventDefault();
        if (pickingStatus) view.inlineCreateStatusIdx = Math.max(view.inlineCreateStatusIdx - 1, 0);
        else if (pickingPriority) view.priorityPickerIdx = Math.max(view.priorityPickerIdx - 1, 0);
        else if (pickingModule) view.modulePickerIdx = Math.max(view.modulePickerIdx - 1, 0);
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        if (inlineCreateStatusOpen) {
          // Inline create: pick status, move to title
          inlineCreateStatus = STATUSES[view.inlineCreateStatusIdx];
          inlineCreateStatusOpen = false;
          requestAnimationFrame(() => inlineCreateTitleEl?.focus());
        } else if (view.statusDropdownId !== null) {
          const target = issues.find((i) => i.id === view.statusDropdownId);
          if (target) pickRowStatus(target, STATUSES[view.inlineCreateStatusIdx]);
        } else if (view.priorityDropdownId !== null) {
          const target = issues.find((i) => i.id === view.priorityDropdownId);
          if (target) pickRowPriority(target, PRIORITIES[view.priorityPickerIdx]);
        } else if (view.moduleDropdownId !== null) {
          const target = issues.find((i) => i.id === view.moduleDropdownId);
          if (target) pickRowModule(target, moduleOptionIds[view.modulePickerIdx]);
        }
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        if (inlineCreateStatusOpen) {
          inlineCreateStatusOpen = false;
          requestAnimationFrame(() => inlineCreateTitleEl?.focus());
        } else {
          view.statusDropdownId = null;
          view.priorityDropdownId = null;
          view.moduleDropdownId = null;
        }
        return;
      }
      return; // Swallow all other keys while a picker is open
    }

    if (
      inlineCreateActive &&
      (e.target === document.body || e.target === document.documentElement) &&
      composerKeyboardAction(e, {
        target: "composer",
        hasTitle: Boolean(inlineCreateTitle.trim()),
        statusOpen: inlineCreateStatusOpen,
      }) === "create-open"
    ) {
      e.preventDefault();
      void submitInlineCreate(true);
      return;
    }

    // Leave Enter and Space to native activation on inline-composer buttons.
    if ((e.key === "Enter" || e.key === " ") && e.target instanceof Element &&
      e.target.closest("[data-inline-composer] button")) return;

    // ── LIF-245: keyboard row-focus + row-mutation shortcuts are scoped to
    // list mode. Board cards have no visual "focused" state (drag-and-drop
    // + click-to-open/peek are its interaction model — see IssueCard.svelte)
    // so before this gate, j/k/Enter/x/s/p/m/space silently acted on
    // whatever `flatIssues[focusedIndex]` happened to be while looking at
    // the board — invisibly, and occasionally on a stale index left over
    // from a prior list session (e.g. Enter would navigate to a random
    // issue). `c` (new issue) and `/` (search) aren't row-scoped, so they
    // stay available in both layouts, same as before.
    const listOnly = layout === "list";

    if (listOnly && canEdit && (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "a") {
      e.preventDefault();
      selectAll();
      return;
    }

    switch (e.key) {
      case "ArrowDown":
      case "j":
      case "J": {
        if (!listOnly) break;
        e.preventDefault();
        if (!canFireKey()) break;
        markKeyboardActive();
        scrollOnFocus = true;
        const prevDown = view.focusedIndex;
        view.focusedIndex = Math.min(view.focusedIndex + 1, flatIssues.length - 1);
        // Shift extends the selection across the rows the cursor sweeps.
        // Gated like the row checkboxes: selection exists for the bulk
        // actions, and a reader who has none must not reach the bar.
        if (e.shiftKey && canEdit && view.focusedIndex >= 0) {
          const next = new Set(view.selectedIds);
          if (prevDown >= 0 && flatIssues[prevDown]) next.add(flatIssues[prevDown].id);
          if (flatIssues[view.focusedIndex]) next.add(flatIssues[view.focusedIndex].id);
          view.selectedIds = next;
          view.lastSelectedIdx = view.focusedIndex;
        }
        break;
      }
      case "ArrowUp":
      case "k":
      case "K": {
        if (!listOnly) break;
        e.preventDefault();
        if (!canFireKey()) break;
        markKeyboardActive();
        scrollOnFocus = true;
        const prevUp = view.focusedIndex;
        view.focusedIndex = Math.max(view.focusedIndex - 1, 0);
        if (e.shiftKey && canEdit && view.focusedIndex >= 0) {
          const next = new Set(view.selectedIds);
          if (prevUp >= 0 && flatIssues[prevUp]) next.add(flatIssues[prevUp].id);
          if (flatIssues[view.focusedIndex]) next.add(flatIssues[view.focusedIndex].id);
          view.selectedIds = next;
          view.lastSelectedIdx = view.focusedIndex;
        }
        break;
      }
      case "Home":
        if (!listOnly || flatIssues.length === 0) break;
        e.preventDefault();
        markKeyboardActive();
        scrollOnFocus = true;
        view.focusedIndex = 0;
        break;
      case "End":
        if (!listOnly || flatIssues.length === 0) break;
        e.preventDefault();
        markKeyboardActive();
        scrollOnFocus = true;
        view.focusedIndex = flatIssues.length - 1;
        break;
      case "x":
        // Toggle selection on the focused row (LIF-149). LIF-234: selection
        // only drives bulk mutations, so it's a no-op for viewers.
        if (!canEdit) break;
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          toggleSelect(flatIssues[view.focusedIndex].id, view.focusedIndex);
        }
        break;
      case "Enter":
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          // Routed through openIssue (rather than navigate directly) so the
          // keyboard path marks the row seen exactly like a click does.
          openIssue(flatIssues[view.focusedIndex]);
        }
        break;
      case " ":
        // LIF-245: space opens the peek panel on the focused row (mirrors
        // the row's hover peek button). preventDefault so the page
        // doesn't scroll — but only once a row is actually focused, so an
        // idle space press (before any j/k) still scrolls normally.
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          peekIssue(flatIssues[view.focusedIndex]);
        }
        break;
      case "c":
        if (!canEdit) break; // LIF-234: creation is maintainer-gated
        e.preventDefault();
        openComposer({}, true);
        break;
      case "f":
        if (e.ctrlKey || e.metaKey || e.altKey) break;
        e.preventDefault();
        view.closePopovers();
        view.filterOpen = true;
        break;
      case "/":
        // Expand the topbar search and focus it.
        e.preventDefault();
        openSearch();
        break;
      case "s":
        // LIF-245: opens the status picker popover (same UI the row's
        // click trigger opens) rather than cycling — see the s/p decision
        // in the report. Cycling lives on shift+S below.
        // LIF-234: read-only for viewers.
        if (!canEdit) break;
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          toggleStatusDropdown(flatIssues[view.focusedIndex]);
        }
        break;
      case "S":
        if (!canEdit) break; // LIF-234
        // Fast-path: cycle status without opening the picker. Previously
        // bound to plain `s`; shift+S was an unbound no-op before this
        // change (the old switch only matched lowercase "s"), so this is
        // a pure addition, not a behavior change for existing users.
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length && !statusUpdating && canFireKey()) {
          e.preventDefault();
          const focusedIssue = flatIssues[view.focusedIndex];
          const focusedId = focusedIssue.id;
          const sIdx = STATUSES.indexOf(focusedIssue.status);
          const nextStatus = STATUSES[(sIdx + 1) % STATUSES.length];
          const prevStatus = focusedIssue.status;
          skipFocusReset = true;
          statusUpdating = true;
          trackMutation(
            updateIssueWithUndo({
              id: focusedIssue.id,
              identifier: focusedIssue.identifier,
              patch: { status: nextStatus },
              prevPatch: { status: prevStatus },
              modules,
              onApplied: (patch) => {
                issues = issues.map((i) =>
                  i.id === focusedId ? { ...i, ...(patch as Partial<Issue>) } : i,
                );
                const newIdx = flatIssues.findIndex((i) => i.id === focusedId);
                if (newIdx >= 0) {
                  scrollOnFocus = true;
                  view.focusedIndex = newIdx;
                }
              },
            }),
          ).then(() => {
            statusUpdating = false;
          });
        }
        break;
      case "p":
        // LIF-245: opens the priority picker popover — mirrors `s`.
        // LIF-234: read-only for viewers.
        if (!canEdit) break;
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          togglePriorityDropdown(flatIssues[view.focusedIndex]);
        }
        break;
      case "P":
        if (!canEdit) break; // LIF-234
        // Fast-path: cycle priority (previously plain `p`; shift+P was an
        // unbound no-op before this change — see the `S` case comment).
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length && canFireKey()) {
          e.preventDefault();
          const pIssue = flatIssues[view.focusedIndex];
          const pId = pIssue.id;
          const pIdx = PRIORITIES.indexOf(pIssue.priority);
          const nextP = PRIORITIES[(pIdx + 1) % PRIORITIES.length];
          const prevP = pIssue.priority;
          skipFocusReset = true;
          trackMutation(
            updateIssueWithUndo({
              id: pIssue.id,
              identifier: pIssue.identifier,
              patch: { priority: nextP },
              prevPatch: { priority: prevP },
              modules,
              onApplied: (patch) => {
                issues = issues.map((i) =>
                  i.id === pId ? { ...i, ...(patch as Partial<Issue>) } : i,
                );
                const newIdx = flatIssues.findIndex((i) => i.id === pId);
                if (newIdx >= 0) { scrollOnFocus = true; view.focusedIndex = newIdx; }
              },
            }),
          );
        }
        break;
      case "m":
        // LIF-245: opens the module picker popover — mirrors `s`/`p`. No
        // prior binding existed for module, so there's no cycle fast-path
        // to preserve (module sets aren't a small fixed enum like status/
        // priority, so cycling wouldn't be a great fit anyway).
        // LIF-234: read-only for viewers.
        if (!canEdit) break;
        if (listOnly && view.focusedIndex >= 0 && view.focusedIndex < flatIssues.length) {
          e.preventDefault();
          toggleModuleDropdown(flatIssues[view.focusedIndex]);
        }
        break;
      case "Escape":
        if (view.newMenuOpen || view.filterOpen || view.overflowOpen || view.scopeOpen) {
          view.closePopovers();
        } else if (bulkMenu !== null) {
          bulkMenu = null;
        } else if (view.moduleDropdownId !== null) {
          view.moduleDropdownId = null;
        } else if (view.priorityDropdownId !== null) {
          view.priorityDropdownId = null;
        } else if (view.statusDropdownId !== null) {
          view.statusDropdownId = null;
        } else if (view.selectedIds.size > 0 || view.selectMode) {
          clearSelection();
        } else if (inlineCreateActive) {
          inlineCreateActive = false;
          inlineCreateStatusOpen = false;
          inlineCreateTitle = "";
        } else {
          view.focusedIndex = -1;
        }
        break;
    }
  }

  /** Open the inline composer. `pickStatus` starts on the status picker
   *  (the `c` flow); otherwise focus goes straight to the title. */
  function openComposer(
    preset: { status?: string; priority?: string; moduleId?: number | null },
    pickStatus = false,
  ) {
    if (!canEdit) return; // LIF-234: creation is maintainer-gated
    if (layout === "board") {
      // The board has no composer row; its quick path is the full editor.
      navigate(`/${projectIdentifier}/issues/new?status=${preset.status ?? "backlog"}`);
      return;
    }
    inlineCreateActive = true;
    inlineCreateStatus = preset.status ?? "backlog";
    inlineCreatePriority = preset.priority ?? "none";
    inlineCreateModuleId = preset.moduleId ?? null;
    inlineCreateMade = 0;
    inlineCreateTitle = "";
    inlineCreateStatusOpen = pickStatus;
    view.inlineCreateStatusIdx = Math.max(0, STATUSES.indexOf(inlineCreateStatus));
    if (!pickStatus) tick().then(() => inlineCreateTitleEl?.focus());
  }

  function closeComposer() {
    inlineCreateActive = false;
    inlineCreateStatusOpen = false;
    inlineCreateTitle = "";
  }

  const openShortcutLabel = composerOpenShortcutLabel();

  function handleComposerKeydown(e: KeyboardEvent) {
    const action = composerKeyboardAction(e, {
      target: e.target === inlineCreateTitleEl ? "title" : "composer",
      hasTitle: Boolean(inlineCreateTitle.trim()),
      statusOpen: inlineCreateStatusOpen,
    });
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    if (action === "create-next") {
      void submitInlineCreate(false);
    } else if (action === "create-open") {
      void submitInlineCreate(true);
    } else if (action === "close-status") {
      inlineCreateStatusOpen = false;
      requestAnimationFrame(() => inlineCreateTitleEl?.focus());
    } else if (action === "close") {
      closeComposer();
    }
  }

  // Empty-state CTA and the topbar's New button.
  function startInlineCreateFromEmpty() {
    openComposer({});
  }

  /** Group header "+": a composer pre-set to that group's value. */
  function quickAddToGroup(kind: string, key: string) {
    if (kind === "status") openComposer({ status: key });
    else if (kind === "priority") openComposer({ priority: key });
    else if (kind === "module") openComposer({ moduleId: key === "none" ? null : Number(key) });
  }

  /** Enter creates and keeps the composer open for the next one, so a
   *  burst of issues is a burst of typing; Ctrl/Cmd+Enter creates and opens
   *  it, the old behavior, for when the description matters now. */
  async function submitInlineCreate(open = false) {
    if (!project || !inlineCreateTitle.trim() || inlineCreateSaving) return;
    inlineCreateSaving = true;
    const scope = readModelScope();
    const input: Parameters<typeof createIssue>[0] = {
      project_id: project.id,
      title: inlineCreateTitle.trim(),
      status: inlineCreateStatus,
    };
    if (inlineCreatePriority !== "none") input.priority = inlineCreatePriority;
    if (inlineCreateModuleId != null) input.module_id = inlineCreateModuleId;
    const res = await createIssue(input);
    inlineCreateSaving = false;
    if (!res.ok) {
      toast(`Couldn't create the issue: ${res.error}`, { kind: "error" });
      requestAnimationFrame(() => inlineCreateTitleEl?.focus());
      return;
    }
    const created = res.data;
    // Update the warm read model before navigating away so returning via Back
    // paints the new issue on the first frame (and the unmount pruneSeen pass
    // keeps its seen mark). Reconcile in the background to advance the cursor.
    acknowledgeCreatedIssue(created, scope);
    // You made it, so it isn't news to you: no "updated" dot or chip.
    markIssueSeen(created);
    if (open) {
      if (readModelScope() === scope) refreshProjectModel(created.project_id);
      closeComposer();
      navigate(`/${projectIdentifier}/issues/${created.identifier}`);
      return;
    }
    inlineCreateTitle = "";
    inlineCreateMade++;
    requestAnimationFrame(() => inlineCreateTitleEl?.focus());
    toast(`Created ${created.identifier}`, {
      kind: "success",
      action: {
        label: "Open",
        fn: () => navigate(`/${projectIdentifier}/issues/${created.identifier}`),
      },
    });
    // Bring the new row in now rather than on the next realtime event, then
    // show the user where it landed. The diff effect makes it glow.
    await trackMutation(Promise.resolve());
    await tick();
    const row = listEl?.querySelector(`[data-issue-id="${created.id}"]`);
    row?.scrollIntoView({ block: "nearest", behavior: motionReduced() ? "auto" : "smooth" });
  }

  // ── Row interaction handlers (fed to <IssueRow> as callbacks) ─────────
  // The row component is presentational; these own the shared-state writes
  // and the optimistic issue updates that used to live inline in the row.
  function openIssue(issue: Issue) {
    markIssueSeen(issue); // LIF-153: reading it is the point, so it's seen now
    navigate(`/${projectIdentifier}/issues/${issue.identifier}`);
  }
  // LIF-244: peek panel. openPeek() is the module-level singleton entry
  // point (lib/issues/peek.svelte.ts) — PeekPanel itself is mounted once
  // below and reads that same store.
  function boardCard(identifier: string) {
    return document.querySelector<HTMLElement>(`[data-board-card="${CSS.escape(identifier)}"]`);
  }
  function peekIssue(issue: Issue) {
    if (layout === "board") {
      // The panel returns focus to whatever had it, and a press or a click
      // doesn't give it to the card: the drag library cancels that.
      peekedCard = issue.identifier;
      const card = boardCard(issue.identifier);
      if (!card?.contains(document.activeElement)) card?.focus({ preventScroll: true });
    }
    openPeek(issue.identifier);
  }

  // An edit in the preview can move the card to another column, where it is
  // a new element, so look it up again.
  let peekedCard: string | null = null;
  $effect(() => {
    if (peekState.open || !peekedCard) return;
    const id = peekedCard;
    peekedCard = null;
    tick().then(() => {
      const now = document.activeElement;
      if (now && now !== document.body && !now.closest('[role="dialog"]')) return;
      boardCard(id)?.focus({ preventScroll: true });
    });
  });
  // Mirrors every other row/keyboard/board handler's onApplied: stamp the
  // patch onto the master `issues` array so sortedIssues/groups/boardLanes
  // (and thus the row/card behind the peek's scrim) reflect a mutation
  // made from inside the peek panel, without a refetch.
  function onPeekIssueChanged(id: number, patch: Record<string, unknown>) {
    issues = issues.map((i) => (i.id === id ? { ...i, ...(patch as Partial<Issue>) } : i));
    reconcile();
  }
  // LIF-248: PeekPanel is now mounted globally in Layout.svelte, not here —
  // register our sync callback with the peek.svelte.ts singleton instead
  // of passing it as a prop. Unregisters on unmount/navigation so a peek
  // mutation made after this list is gone can't call into a stale closure.
  $effect(() => registerPeekSync(onPeekIssueChanged));
  function onMouseEnterRow(e: MouseEvent, idx: number) {
    if (shouldAcceptMouse(e)) view.focusedIndex = idx;
  }
  function toggleStatusDropdown(issue: Issue) {
    view.priorityDropdownId = null;
    view.moduleDropdownId = null;
    if (view.statusDropdownId === issue.id) {
      view.statusDropdownId = null;
    } else {
      view.statusDropdownId = issue.id;
      view.inlineCreateStatusIdx = Math.max(0, STATUSES.indexOf(issue.status));
    }
  }
  function togglePriorityDropdown(issue: Issue) {
    view.statusDropdownId = null;
    view.moduleDropdownId = null;
    if (view.priorityDropdownId === issue.id) {
      view.priorityDropdownId = null;
    } else {
      view.priorityDropdownId = issue.id;
      view.priorityPickerIdx = Math.max(0, PRIORITIES.indexOf(issue.priority));
    }
  }
  // LIF-245: mirrors toggleStatusDropdown/togglePriorityDropdown. Index 0
  // of the picker is always "No module"; index n+1 is `modules[n]` — see
  // IssueRow's rendering and the moduleOptionIds array in handleKeydown.
  function toggleModuleDropdown(issue: Issue) {
    view.statusDropdownId = null;
    view.priorityDropdownId = null;
    if (view.moduleDropdownId === issue.id) {
      view.moduleDropdownId = null;
    } else {
      view.moduleDropdownId = issue.id;
      const idx = issue.module_id == null ? -1 : modules.findIndex((m) => m.id === issue.module_id);
      view.modulePickerIdx = Math.max(0, idx + 1);
    }
  }
  function pickRowStatus(issue: Issue, status: string) {
    view.statusDropdownId = null;
    if (status === issue.status) return;
    skipFocusReset = true;
    const issueId = issue.id;
    trackMutation(
      updateIssueWithUndo({
        id: issueId,
        identifier: issue.identifier,
        patch: { status },
        prevPatch: { status: issue.status },
        modules,
        onApplied: (patch) => {
          issues = issues.map((i) =>
            i.id === issueId ? { ...i, ...(patch as Partial<Issue>) } : i,
          );
        },
      }),
    );
  }
  function pickRowPriority(issue: Issue, priority: string) {
    view.priorityDropdownId = null;
    if (priority === issue.priority) return;
    skipFocusReset = true;
    const issueId = issue.id;
    trackMutation(
      updateIssueWithUndo({
        id: issueId,
        identifier: issue.identifier,
        patch: { priority },
        prevPatch: { priority: issue.priority },
        modules,
        onApplied: (patch) => {
          issues = issues.map((i) =>
            i.id === issueId ? { ...i, ...(patch as Partial<Issue>) } : i,
          );
        },
      }),
    );
  }
  function pickRowModule(issue: Issue, moduleId: number | null) {
    view.moduleDropdownId = null;
    if (moduleId === issue.module_id) return;
    skipFocusReset = true;
    const issueId = issue.id;
    trackMutation(
      updateIssueWithUndo({
        id: issueId,
        identifier: issue.identifier,
        patch: { module_id: moduleId },
        prevPatch: { module_id: issue.module_id },
        modules,
        onApplied: (patch) => {
          issues = issues.map((i) =>
            i.id === issueId ? { ...i, ...(patch as Partial<Issue>) } : i,
          );
        },
      }),
    );
  }

</script>

<svelte:window
  onkeydown={handleKeydown}
  onmousemove={handleMouseMove}
  ontouchcancel={cancelDrag}
  onclick={() => {
    view.statusDropdownId = null;
    view.priorityDropdownId = null;
    view.moduleDropdownId = null;
    inlineCreateStatusOpen = false;
    view.closePopovers();
    bulkMenu = null;
  }}
/>

<!-- Register the shared issue toolbar with Layout. -->
{#snippet topbarContent()}
  <Topbar
    {view}
    {projectIdentifier}
    {layout}
    {navigate}
    {canEdit}
    {statusCounts}
    countsLoading={issueCounts === null}
    {countLabel}
    changedCount={listGrouped ? 0 : changedCount}
    onCycleChanged={() => focusNextChanged()}
    {labels}
    {modules}
    assignees={projectAssignees}
    {priorityCssColor}
    bind:searchInputEl
    onOpenSearch={openSearch}
    onQuickCreate={startInlineCreateFromEmpty}
    selectableCount={loading || error ? 0 : flatIssues.length}
    selectedCount={view.selectedIds.size}
    selectionBusy={bulkBusy}
    onSelectAll={selectAll}
    onClearSelection={clearSelection}
    boardLeading={layout !== "board" ? undefined : !phone.current ? boardColumns : jumpColumns.length > 1 ? columnTabs : undefined}
  />
{/snippet}

<!-- Phones show one column at a time, so the strip jumps between them. -->
{#snippet columnTabs()}
  <BoardColumnTabs
    columns={jumpColumns}
    current={pager.current ?? jumpColumns[0].status}
    onJump={jumpToColumn}
  />
{/snippet}

<!-- Board column visibility, rendered by the Topbar's toolbar tier. Visible
     columns sit raised; hidden ones sit recessed in the track. -->
{#snippet boardColumns()}
  <div class="flex items-center gap-2">
    <span class="text-caption text-[var(--text-muted)]" aria-hidden="true">Columns</span>
    <div
      class="flex items-center gap-0.5 p-0.5 rounded-lg
             bg-[var(--bg)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)]"
      role="group"
      aria-label="Visible columns"
    >
      {#each STATUSES as status (status)}
        {@const visible = !view.hiddenStatuses.has(status)}
        {@const count = subTabIssues.filter((i) => i.status === status).length}
        <Tooltip
          content={`${visible ? "Hide" : "Show"} the ${status} column`}
          placement="bottom"
        >
          <button
            class="flex items-center gap-1.5 h-7 px-2 pointer-coarse:h-9 pointer-coarse:min-w-11
                   pointer-coarse:justify-center rounded-md
                   text-caption font-medium transition-[background,color,box-shadow]
                   {visible
              ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.12)]'
              : 'text-[var(--text-faint)] hover:text-[var(--text-muted)]'}"
            aria-pressed={visible}
            onclick={() => view.toggleStatusVisibility(projectIdentifier, status)}
          >
            <span class={visible ? "" : "opacity-50"}><StatusIcon {status} size={12} /></span>
            <span class="capitalize hidden @4xl:inline">{status}</span>
            <span class="sr-only @4xl:hidden">{status}</span>
            <span class="tabular-nums text-micro {visible ? 'text-[var(--text-muted)]' : 'text-[var(--text-faint)]'}">
              {count}
            </span>
          </button>
        </Tooltip>
      {/each}
    </div>
  </div>
{/snippet}

<!-- Position the bulk bar over the rows, above the mobile dock. -->
<div class="@container relative h-full min-w-0">
{#if layout === "board"}
  <!-- ── BOARD LAYOUT ──────────────────────────────────────────
       Horizontally-scrolling kanban. Columns are statuses (filterable
       to one via the Status filter, or toggled in/out via the visibility
       pills above, or View on a phone). Within a column, cards honor the
       active sort.
       v1 = click-card-to-open; drag-and-drop tracked in LIF-100. -->
  <div class="h-full flex flex-col">
    <!-- Board body. Column visibility lives in the Topbar's toolbar tier
         (the boardColumns snippet below). -->
    {#if loading && !failure}
      <!-- LIF-281: board skeleton with shape+position parity to the loaded
           flat board. Column widths now match the loaded snap panels
           (w-[85vw] md:w-[300px]) instead of a fixed w-[300px] that
           overflowed + snapped on phones, and the outer scroller mirrors
           the loaded flat-board container (h-full flex overflow-x-auto).
           Column header (px-3 py-2.5 border-b) and cards (p-2.5, mb-1.5 top
           row, mt-2 bottom row) copy the real column + IssueCard paddings. -->
      <div class="relative flex-1 min-h-0">
        <div class="h-full flex overflow-x-auto overflow-y-hidden">
          {#each [0, 1, 2] as col (col)}
            <div
              class="relative shrink-0 snap-start flex flex-col
                     border-r border-[var(--border)] last:border-r-0
                     w-[85vw] md:w-[300px] h-full"
            >
              <!-- Column header — mirrors the real header at px-3 py-2.5. -->
              <div
                class="shrink-0 flex items-center gap-2 px-3 py-2.5
                       border-b border-[var(--border)]"
              >
                <Skeleton variant="circle" class="size-3.5 shrink-0" />
                <Skeleton variant="bar" class="h-2.5 w-16" />
                <Skeleton variant="bar" class="h-2.5 w-4 shrink-0" />
              </div>
              <!-- Cards container — matches the real p-2 / gap-2 flow. -->
              <div class="flex-1 overflow-y-hidden p-2 min-h-0 flex flex-col gap-2">
                {#each [0, 1, 2] as card (card)}
                  <!-- Card — IssueCard paddings: p-2.5, mb-1.5 top row,
                       mt-2 bottom row. -->
                  <div class="rounded-md border border-[var(--border)] bg-[var(--surface)] p-2.5">
                    <div class="flex items-center gap-2 mb-1.5">
                      <Skeleton variant="bar" class="h-2.5 w-12" />
                      <div class="flex-1"></div>
                      <Skeleton variant="circle" class="size-3.5 shrink-0" />
                    </div>
                    <Skeleton variant="bar" class="h-3 w-full" />
                    <Skeleton variant="bar" class="h-3 w-2/3 mt-1" />
                    <div class="flex items-center mt-2">
                      <div class="flex-1"></div>
                      <Skeleton variant="bar" class="h-2.5 w-10 shrink-0" />
                    </div>
                  </div>
                {/each}
              </div>
            </div>
          {/each}
        </div>
      </div>
    {:else if failure}
      <div class="flex-1 min-h-0 overflow-y-auto">
        <ProjectLoadError {failure} title="Couldn't load this board" project={projectIdentifier} {navigate} onretry={() => loadProject(projectIdentifier)} />
      </div>
    {:else}
      <!-- One column: a status cell within a given lane (or NO_LANE when
           swimlanes are off). Shared by the lane rows below and the
           single-lane fallback so the two render paths can't drift.
           LIF-225/mobile: below md, columns are 85vw scroll-snap panels
           with a subtle edge-fade hint on the scroller; at sm+ they're a
           fixed 300px in a plain horizontally-scrolling row. -->
      {#snippet column(laneKey: string, status: string)}
        {@const cell = cellKey(laneKey, status)}
        {@const colIssues = boardItems[cell] ?? []}
        {@const excluded = outOfScope(status)}
        {@const collapsed = excluded || view.isColumnCollapsed(status)}
        <div
          class="relative shrink-0 snap-start snap-always flex flex-col
                 border-r border-[var(--border)] last:border-r-0
                 {collapsed ? 'w-10' : 'w-[85vw] md:w-[300px]'}
                 {boardLanes ? 'h-[380px]' : 'h-full'}"
          data-board-column={cell}
          data-board-rail={collapsed || undefined}
        >
          {#if collapsed}
            <!-- Collapsed rail: slim drop target. The dndzone IS the
                 visible-sized element; its items render at ~0 size so they
                 don't visually leak, while the chrome overlay on top is
                 pointer-events-none so drags pass through to the zone. The
                 drop highlight is drawn on the column wrapper below, the
                 same way as an expanded column. -->
            <div
              class="h-full w-full overflow-hidden"
              data-board-zone
              use:dndzone={{
                items: colIssues,
                flipDurationMs: flipMs(),
                type: "lific-issues",
                dragDisabled: !canEdit,
                dropTargetStyle: {},
              }}
              onconsider={(e) => handleConsider(laneKey, status, e as CustomEvent<DndEvent<Issue>>)}
              onfinalize={(e) => handleFinalize(laneKey, status, e as CustomEvent<DndEvent<Issue>>)}
            >
              {#each colIssues as issue (issue.id)}
                <div animate:flip={{ duration: flipMs() }} class="h-px opacity-0"></div>
              {/each}
            </div>
            {#if dropTargetsVisible}
              <div
                class="pointer-events-none absolute inset-1 z-[1] rounded-md border-2 border-dashed border-[var(--accent)]
                       {dropCell === cell ? '' : 'opacity-35'}"
                data-board-drop-indicator
                data-drop-target={dropCell === cell || undefined}
                aria-hidden="true"
              ></div>
            {/if}
            <div
              class="pointer-events-none absolute inset-0 flex flex-col items-center pt-2.5 pb-3 gap-2"
              data-scope-rail={excluded ? status : undefined}
            >
              {#if excluded}
                <!-- Outside the scope: the column's issues are not part of
                     this set. Dropping here still moves a card; the button
                     widens the scope to All so the column opens. -->
                <Tooltip content="Not in {view.issueSubTab} issues. Show all issues" placement="right">
                  <button
                    aria-label="Show all issues to open the {status} column"
                    class="touch-target pointer-events-auto size-5 flex items-center justify-center rounded
                           text-[var(--text-faint)] hover:text-[var(--text)]
                           hover:bg-[var(--bg-subtle)] transition-colors"
                    onclick={() => {
                      view.selectIssueSubTab("all");
                      // The promise is an open column: undo a collapse the
                      // user made earlier, or All would still show a rail.
                      if (view.isColumnCollapsed(status)) view.toggleColumnCollapsed(projectIdentifier, status);
                    }}
                  >
                    <PanelLeftOpen size={12} />
                  </button>
                </Tooltip>
              {:else}
              <Tooltip content="Expand {status} column" placement="right">
                <button
                  aria-label="Expand {status} column"
                  class="touch-target pointer-events-auto size-5 flex items-center justify-center rounded
                         text-[var(--text-faint)] hover:text-[var(--text)]
                         hover:bg-[var(--bg-subtle)] transition-colors"
                  onclick={() => view.toggleColumnCollapsed(projectIdentifier, status)}
                >
                  <PanelLeftOpen size={12} />
                </button>
              </Tooltip>
              {/if}
              <StatusIcon {status} size={13} />
              <span
                class="flex-1 text-caption font-semibold uppercase tracking-widest text-[var(--text-muted)]"
                style="writing-mode: vertical-rl; transform: rotate(180deg);"
              >
                {status}
              </span>
              {#if !excluded}
                <span class="text-micro text-[var(--text-faint)] tabular-nums">{colIssues.length}</span>
              {/if}
            </div>
          {:else}
            <!-- Column header. Sticky-like: not scrollable with cards. -->
            <div
              class="shrink-0 flex items-center gap-2 px-3 py-2.5
                     border-b border-[var(--border)]"
            >
              <StatusIcon {status} size={14} />
              <span
                class="text-caption font-semibold uppercase tracking-widest
                       text-[var(--text-muted)]"
              >
                {status}
              </span>
              <span class="text-caption text-[var(--text-faint)] tabular-nums">
                {colIssues.length}
              </span>
              <div class="flex-1"></div>
              <Tooltip content="Collapse column" placement="bottom">
                <button
                  aria-label="Collapse {status} column"
                  class="size-5 pointer-coarse:size-8 flex items-center justify-center rounded
                         text-[var(--text-faint)] hover:text-[var(--text)]
                         hover:bg-[var(--bg-subtle)] transition-colors"
                  onclick={() => view.toggleColumnCollapsed(projectIdentifier, status)}
                >
                  <PanelLeftClose size={12} />
                </button>
              </Tooltip>
                {#if canEdit}
                <Tooltip content="New {status} issue" placement="bottom">
                  <button
                    aria-label="New {status} issue"
                    class="size-5 pointer-coarse:size-8 flex items-center justify-center rounded
                           text-[var(--text-faint)] hover:text-[var(--accent)]
                           hover:bg-[var(--bg-subtle)] transition-colors"
                    onclick={() =>
                      navigate(`/${projectIdentifier}/issues/new?status=${status}`)}
                  >
                    <Plus size={12} />
                  </button>
                </Tooltip>
              {/if}
            </div>

            <!-- Cards container wraps the dndzone so we can render the
                 empty-state placeholder as a sibling (svelte-dnd-action
                 treats every direct child of a dndzone as an item, so
                 non-item children would break drag accounting). The drop
                 highlight sits on this non-scrolling wrapper, above the
                 cards, so it keeps the same bounds as the column body while
                 the list scrolls and whether or not the column is empty. -->
            <div class="relative flex-1 min-h-0">
              {#if dropTargetsVisible}
                <!-- Dashed outline marks every column as a drop target while
                     a drag is active. Drawn on this non-scrolling wrapper
                     above the cards, outline only, so it keeps the column
                     body's bounds while the list scrolls. It stays below
                     the swimlanes' sticky headers (z-10). -->
                <div
                  class="pointer-events-none absolute inset-1 z-[1] rounded-lg border-2 border-dashed border-[var(--accent)]
                         {dropCell === cell ? '' : 'opacity-35'}"
                  data-board-drop-indicator
                  data-drop-target={dropCell === cell || undefined}
                  aria-hidden="true"
                ></div>
              {/if}
              <div class="h-full overflow-y-auto p-2 min-h-0 flex flex-col">
                {#if colIssues.length === 0}
                  <!-- Visual-only empty placeholder at the top of the column.
                       It lies over the drop zone and takes no space, so a card
                       let go on it lands in the column. Kept as a sibling of
                       the dndzone (svelte-dnd-action treats every direct child
                       of a zone as an item). -->
                  <div
                    class="pointer-events-none absolute inset-x-2 top-2 flex flex-col items-center
                           gap-1.5 pt-4 pb-2"
                  >
                    <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.1} />
                    <span class="text-caption text-[var(--text-faint)]">
                      All quiet
                    </span>
                  </div>
                {/if}
                <!-- Drop zone. All zones share `type: "lific-issues"` so an
                     item dragged from any (lane, status) cell drops into any
                     other: cross-column, cross-lane, or both at once.
                     dropTargetStyle is emptied because the library draws its
                     outline on the scroller-sized zone; the all-columns
                     highlight is drawn on the column wrappers instead. -->
                <div
                  class="flex flex-col gap-2 flex-1 min-h-[40px]"
                  data-board-cell={cell}
                  data-board-zone
                  use:dndzone={{
                    items: colIssues,
                    flipDurationMs: flipMs(),
                    type: "lific-issues",
                    dragDisabled: !canEdit,
                    dropTargetStyle: {},
                  }}
                  onconsider={(e) => handleConsider(laneKey, status, e as CustomEvent<DndEvent<Issue>>)}
                  onfinalize={(e) => handleFinalize(laneKey, status, e as CustomEvent<DndEvent<Issue>>)}
                >
                  {#each colIssues as issue (issue.id)}
                    <!-- Wrapper carries animate:flip (svelte-dnd-action animates
                         each direct zone child) and is the draggable item; the
                         visual card lives in IssueCard. -->
                    <div animate:flip={{ duration: flipMs() }}>
                      <IssueCard
                        {issue}
                        {labels}
                        draggable={canEdit}
                        onOpen={(i) =>
                          navigate(`/${projectIdentifier}/issues/${i.identifier}`)}
                        onPeek={peekIssue}
                      />
                    </div>
                  {/each}
                </div>
              </div>
            </div>
          {/if}
        </div>
      {/snippet}

      {#if visibleStatuses.length === 0}
        <!-- Every column the filter allows is hidden, which would leave a
             blank board with no way to tell why. -->
        <div class="flex-1 flex flex-col items-center justify-center gap-3 px-6 text-center">
          <p class="text-[var(--text)] text-heading font-medium">All columns are hidden</p>
          <button
            class="touch-target text-body-sm font-medium text-[var(--accent)] hover:underline underline-offset-2"
            onclick={showHiddenColumns}
          >
            Show hidden columns
          </button>
        </div>
      {:else if boardLanes}
        <!-- Swimlanes on: vertically-stacked bands, each its own
             horizontally-scrolling column row (mobile: each lane gets its
             own snap-scroll row, stacked one after another — no nested
             horizontal scrollers competing for the same gesture). -->
        <div class="flex-1 min-h-0 overflow-y-auto overflow-x-hidden">
          {#each boardLanes as lane (lane.key)}
            {@const laneCollapsed = view.isLaneCollapsed(lane.key)}
            <div class="border-b border-[var(--border)] last:border-b-0">
              <!-- Lane header -->
              <button
                class="w-full flex items-center gap-2 px-4 py-2 sticky top-0 z-10
                       bg-[var(--bg)] border-b border-[var(--border)]
                       hover:bg-[var(--bg-subtle)] transition-colors text-left"
                onclick={() => view.toggleLaneCollapsed(projectIdentifier, lane.key)}
                aria-expanded={!laneCollapsed}
              >
                <ChevronRight
                  size={13}
                  class="shrink-0 text-[var(--text-faint)] transition-transform
                         {laneCollapsed ? '' : 'rotate-90'}"
                />
                {#if lane.kind === "module"}
                  <Layers size={13} class="shrink-0 text-[var(--text-faint)]" />
                {:else if lane.kind === "priority"}
                  <PriorityIcon priority={lane.priority ?? "none"} size={13} />
                {/if}
                <span class="text-caption font-semibold uppercase tracking-widest text-[var(--text-muted)] truncate">
                  {lane.label}
                </span>
                <span class="text-caption text-[var(--text-faint)] tabular-nums">
                  {lane.issues.length}
                </span>
              </button>
              {#if !laneCollapsed}
                <div class="relative">
                  <div
                    class="flex overflow-x-auto pb-3
                           max-md:snap-x max-md:snap-mandatory max-md:scroll-smooth
                           max-md:[mask-image:linear-gradient(to_right,transparent,black_16px,black_calc(100%-16px),transparent)]"
                    use:pager.row
                  >
                    {#each visibleStatuses as status (status)}
                      {@render column(lane.key, status)}
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        <!-- Swimlanes off: today's flat board, filling the remaining height. -->
        <div class="relative flex-1 min-h-0">
          <div
            class="h-full flex overflow-x-auto overflow-y-hidden
                   max-md:snap-x max-md:snap-mandatory max-md:scroll-smooth
                   max-md:[mask-image:linear-gradient(to_right,transparent,black_16px,black_calc(100%-16px),transparent)]"
            use:pager.row
          >
            {#each visibleStatuses as status (status)}
              {@render column(NO_LANE, status)}
            {/each}
          </div>
        </div>
      {/if}
    {/if}
  </div>
{:else}

<div class="h-full flex flex-col">
  <!-- Inline composer. A card rather than a tinted strip: it names where the
       new issue will land (status, and the group preset it came from), and
       its footer says what Enter and ⌘/Ctrl+Enter do. Enter keeps it open for
       the next one. -->
  {#if inlineCreateActive}
    {@const presetModule = inlineCreateModuleId == null ? null : modules.find((m) => m.id === inlineCreateModuleId)}
    <div class="composer-in shrink-0 px-3 @lg:px-6 pt-3 pb-2 border-b border-[var(--border)] bg-[var(--bg)]">
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        data-inline-composer
        onkeydown={handleComposerKeydown}
        class="rounded-xl border border-[var(--accent)] bg-[var(--surface)]
               shadow-[0_0_0_3px_var(--accent-subtle),0_4px_14px_rgba(0,0,0,0.08)]"
      >
        <div class="flex items-center gap-3 px-3 h-11">
          <div class="relative shrink-0 flex">
            <button
              class="h-7 flex items-center gap-1.5 pl-1.5 pr-2 rounded-md text-caption font-medium capitalize
                     text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
              title="Set status"
              onclick={(e) => { e.stopPropagation(); inlineCreateStatusOpen = !inlineCreateStatusOpen; }}
            >
              <StatusIcon status={inlineCreateStatus} size={15} />
              {inlineCreateStatus}
            </button>
            {#if inlineCreateStatusOpen}
              <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
              <div
                class="popover-in origin-top-left absolute left-0 top-full mt-1.5 z-30 w-[176px]
                       bg-[var(--surface)] border border-[var(--border)]
                       rounded-xl shadow-lg p-1"
                onclick={(e) => e.stopPropagation()}
              >
                {#each STATUSES as s, si}
                  <button
                    class="w-full flex items-center gap-2 px-2.5 h-8 rounded-md text-left
                           text-body-sm transition-colors capitalize
                           {si === view.inlineCreateStatusIdx
                      ? 'text-[var(--accent)] bg-[var(--accent-subtle)] font-medium'
                      : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                    onclick={() => {
                      inlineCreateStatus = s;
                      inlineCreateStatusOpen = false;
                      requestAnimationFrame(() => inlineCreateTitleEl?.focus());
                    }}
                    onmouseenter={() => { view.inlineCreateStatusIdx = si; }}
                  >
                    <StatusIcon status={s} size={14} />
                    {s}
                  </button>
                {/each}
              </div>
            {/if}
          </div>

          <!-- svelte-ignore a11y_autofocus -->
          <input
            type="text"
            bind:this={inlineCreateTitleEl}
            bind:value={inlineCreateTitle}
            class="flex-1 min-w-0 text-body-lg bg-transparent text-[var(--text)]
                   placeholder:text-[var(--text-faint)] outline-none border-none"
            placeholder="What needs doing?"
            aria-label="New issue title"
            autofocus={!inlineCreateStatusOpen}
            readonly={inlineCreateSaving}
            onblur={() => {
              // Small delay so clicking the status picker doesn't close it,
              // and a refocus after a create doesn't either.
              setTimeout(() => {
                if (document.activeElement === inlineCreateTitleEl) return;
                if (!inlineCreateTitle.trim() && !inlineCreateStatusOpen) closeComposer();
              }, 150);
            }}
          />
          {#if inlineCreateSaving}
            <span class="size-4 shrink-0 rounded-full border-2 border-[var(--accent)] border-t-transparent animate-spin" aria-label="Creating"></span>
          {/if}
        </div>
        <div
          class="flex items-center gap-2 px-3 h-8 border-t border-[var(--border)]
                 text-micro text-[var(--text-faint)]"
        >
          {#if inlineCreatePriority !== "none"}
            <span class="inline-flex items-center gap-1 h-5 px-1.5 rounded-md bg-[var(--bg-subtle)] text-[var(--text-muted)] capitalize">
              <PriorityIcon priority={inlineCreatePriority} size={11} /> {inlineCreatePriority}
            </span>
          {/if}
          {#if presetModule}
            <span class="inline-flex items-center gap-1 h-5 px-1.5 rounded-md bg-[var(--bg-subtle)] text-[var(--text-muted)]">
              <Layers size={11} /> {presetModule.name}
            </span>
          {/if}
          {#if inlineCreateMade > 0}
            <span class="text-[var(--success)] font-medium">{inlineCreateMade} created</span>
          {/if}
          <span class="flex-1"></span>
          <span class="hidden @lg:inline"><kbd class="composer-kbd">Enter</kbd> create &amp; next</span>
          <span class="hidden @lg:inline"><kbd class="composer-kbd">{openShortcutLabel}</kbd> create &amp; open</span>
          <span><kbd class="composer-kbd">Esc</kbd> done</span>
        </div>
      </div>
    </div>
  {/if}

  <!-- Scroll the rows independently of the toolbar and bulk actions. -->
  <div
    class="@container relative flex-1 overflow-y-auto"
    bind:this={listEl}
    data-issue-scroller
    data-bottom-reserve={bulkReserve}
    style:scroll-padding-bottom={bulkReserve ? `${bulkReserve}px` : null}
  >
    {#if loading && !failure}
      <!-- LIF-281: grouped-list skeleton with shape+position parity to the
           loaded state. The default view (groupBy="status", density=
           "compact") renders status group headers with rows beneath them,
           so the skeleton mirrors BOTH: sticky group-header bars (matching
           the real header's px-6 py-2 / border-b markup) interleaved with
           row skeletons whose container metrics are copied verbatim from
           IssueRow.svelte at compact density (gap-2 @lg:gap-3, px-3 @lg:px-6,
           py-2.5, border-b border-l-2) — leading size-4 checkbox slot,
           size-4 status circle, the sm+-only identifier (rows size it to
           the list's longest id; the bar holds a typical 8ch, like
           `ACME-123`, in the row's mono caption font), flex-1 title, and
           the sm+-only w-[60px] trailing time — so nothing snaps when real
           rows land. -->
      <div>
        {#each [4, 3] as rowCount, gi (gi)}
          <div class="border-b border-[var(--border)] last:border-b-0">
            <!-- Group header — mirrors the real button at IssueList's
                 grouped view: sticky, px-6 py-2, border-b. -->
            <div
              class="w-full sticky top-0 z-10 flex items-center gap-2 pl-3.5 @lg:pl-6 pr-3 h-11
                     group-head border-b border-[var(--border)]"
            >
              <Skeleton variant="bar" class="size-3.5 shrink-0" />
              <Skeleton variant="bar" class="h-2.5 w-16" />
              <Skeleton variant="bar" class="h-2.5 w-4 shrink-0" />
            </div>
            {#each Array(rowCount) as _, i (i)}
              <!-- Row: IssueRow's compact metrics. Narrow lists stack the
                   title over its metadata line; wide ones run identifier,
                   title and the metadata columns across. -->
              <div
                class="w-full flex items-center gap-1 @lg:gap-3 pl-4 pr-0.5 @lg:px-6
                       min-h-[3.625rem] py-[0.4375rem] @lg:min-h-[3.0625rem] @lg:py-2"
              >
                <Skeleton variant="bar" class="hidden @lg:block h-3 w-[8ch] shrink-0" />
                <div class="flex-1 min-w-0 flex flex-col gap-1.5">
                  <Skeleton variant="bar" class="h-3.5 w-full max-w-[420px]" />
                  <Skeleton variant="bar" class="@lg:hidden h-2.5 w-28" />
                </div>
                <Skeleton variant="bar" class="hidden @lg:block h-3 w-[5.5rem] @2xl:w-[7.75rem] shrink-0" />
                <Skeleton variant="bar" class="hidden @2xl:block h-3 w-9 shrink-0" />
                <span class="@lg:hidden size-11 shrink-0"></span>
              </div>
            {/each}
          </div>
        {/each}
      </div>
    {:else if failure}
      <ProjectLoadError {failure} title="Couldn't load issues" project={projectIdentifier} {navigate} onretry={() => loadProject(projectIdentifier)} />
    {:else if subTabIssues.length === 0}
      {#if view.hasActiveFilters() || view.searchQuery || view.issueSubTab !== "all"}
        <!-- Filtered-empty: the work exists, something is hiding it. Say
             how much and what, and make each cause one click to undo. -->
        {@const hidden = issues.length}
        <div class="flex flex-col items-center justify-center py-16 px-6 gap-4 text-center animate-reveal">
          <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.16} />
          <div class="flex flex-col gap-1">
            <p class="text-[var(--text)] text-heading font-medium">Nothing matches</p>
            <p class="text-[var(--text-muted)] text-body">
              {#if view.issueSubTab !== "all" && !view.hasActiveFilters() && !view.searchQuery.trim()}
                No {view.issueSubTab} issues in this project yet.
              {:else}
                {hidden} {hidden === 1 ? "issue is" : "issues are"} hidden by what's below.
              {/if}
            </p>
          </div>
          <div class="flex flex-col items-center gap-3">
            <FilterChips {view} {labels} {modules} size="md" />
            {#if view.issueSubTab !== "all"}
              <button
                class="text-body-sm font-medium text-[var(--accent)] hover:underline underline-offset-2"
                onclick={() => view.selectIssueSubTab("all")}
              >
                Show all issues instead of {view.issueSubTab}
              </button>
            {/if}
          </div>
        </div>
      {:else if !inlineCreateActive}
        <!-- Truly-empty: nothing to do. Hidden while the inline create
             row is open so the mascot doesn't fight the input. -->
        <div class="flex flex-col items-center justify-center py-20 gap-4">
          <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.25} />
          <div class="flex flex-col items-center gap-1.5 text-center">
            <p class="text-[var(--text)] text-heading font-medium">
              All quiet here
            </p>
            <p class="text-[var(--text-muted)] text-body">
              No issues yet. Time for a nap… or a fresh idea.
            </p>
          </div>
          {#if canEdit}
            <button
              class="flex items-center gap-1.5 mt-1 text-body-sm font-medium
                     text-[var(--btn-success-text)] bg-[var(--btn-success)]
                     px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)]
                     transition-colors"
              onclick={startInlineCreateFromEmpty}
            >
              <Plus size={15} />
              Create an issue
            </button>
          {/if}
        </div>
      {/if}
    {:else if view.searchQuery.trim() || view.issueSubTab === "recent"}
      <!-- LIF-119 search and LIF-308 Recent both bypass grouping. Search
           orders by relevance; Recent orders by most recently updated. -->
      {#if view.searchQuery.trim() && view.issueSubTab === "all" && subTabIssues.length === RESULT_CAP}
        <div class="text-micro text-[var(--text-faint)] uppercase tracking-widest font-semibold px-6 py-2 border-b border-[var(--border)] bg-[var(--surface)]">
          Top {RESULT_CAP} matches — narrow the query for fewer results
        </div>
      {/if}
      {#each subTabIssues as issue, i (issue.id)}
        <div animate:flip={{ duration: flipMs() }}>
          {@render issueRow(issue, i, i === subTabIssues.length - 1)}
        </div>
      {/each}
    {:else if groups}
      <!-- LIF-191: grouped view (group-by status / priority / module).
           Offsets only count NON-collapsed preceding groups so keyboard
           focus indices line up with flatIssues. -->
      {#each groups as g, _gi (g.key)}
        {@const collapsed = view.isGroupCollapsed(g.key)}
        {@const groupOffset = groups.slice(0, _gi).reduce((n, gg) => n + (view.isGroupCollapsed(gg.key) ? 0 : gg.issues.length), 0)}
        {@const mix = g.kind === "status" ? null : STATUSES.map((s) => [s, g.issues.filter((i) => i.status === s).length] as const).filter(([, n]) => n > 0)}
        {@const groupName = g.kind === "priority" && g.key === "none" ? "No priority" : g.label}
        {@const groupChanged = collapsed ? 0 : g.issues.reduce((n, i) => n + (changedIds.has(i.id) ? 1 : 0), 0)}
        <div class="border-b border-[var(--border)] last:border-b-0" data-group-key={g.key}>
          <!-- Header: the toggle is its own button so the "N updated" action
               and the quick-add "+" can sit beside it (buttons can't nest). -->
          <div
            class="group/gh sticky top-0 z-10 flex items-center pr-2 @lg:pr-5
                   group-head border-b border-[var(--border)]"
          >
            <button
              class="flex-1 min-w-0 flex items-center gap-2 pl-3.5 @lg:pl-6 h-11 text-left"
              aria-expanded={!collapsed}
              onclick={() => view.toggleGroupCollapsed(projectIdentifier, g.key)}
            >
              <ChevronRight
                size={15}
                class="shrink-0 text-[var(--text-faint)] group-hover/gh:text-[var(--text)]
                       motion-safe:transition-transform motion-safe:duration-200 {collapsed ? '' : 'rotate-90'}"
              />
              {#if g.kind === "priority"}
                <span class="w-[15px] flex justify-center"><PriorityIcon priority={g.key} size={15} /></span>
              {:else if g.kind === "module" && g.module?.emoji}
                <ProjectIcon value={g.module.emoji} size={15} class="text-[var(--text-muted)]" />
              {/if}
              <span
                class="text-[0.84375rem] @lg:text-body font-semibold truncate {g.kind === 'module' ? '' : 'capitalize'}
                       {collapsed ? 'text-[var(--text-muted)]' : 'text-[var(--text)]'}"
              >
                {groupName}
              </span>
              <span class="text-caption @lg:text-body-sm tabular-nums text-[var(--text-muted)]">{g.issues.length}</span>
            </button>
            {#if groupChanged > 0}
              <!-- LIF-153: one action for the group's changes. When every row
                   changed it replaces their dots; otherwise the changed rows
                   keep theirs. Steps through them like the toolbar chip. -->
              <button
                class="shrink-0 h-8 px-2 -mr-1 rounded-md text-caption font-medium tabular-nums
                       text-[var(--accent)] hover:bg-[var(--accent-subtle)] transition-colors"
                aria-label="{groupChanged} updated in {groupName} since you last looked. Focus the next one."
                data-group-updated
                onclick={(e) => {
                  e.stopPropagation();
                  focusNextChanged({ from: groupOffset, count: g.issues.length });
                }}
              >
                {groupChanged} updated
              </button>
            {/if}
            {#if mix && mix.length > 0}
              <!-- Status mix of a priority or module group, at a glance. -->
              <span
                class="hidden @lg:flex w-20 h-1.5 rounded-full overflow-hidden gap-px mr-2 bg-[var(--border)]"
                title={mix.map(([s, n]) => `${n} ${s}`).join(" · ")}
              >
                {#each mix as [s, n] (s)}
                  <span class="h-full" style="flex-grow: {n}; background: {statusCssColor(s)}; opacity: {s === 'cancelled' ? 0.4 : 1}"></span>
                {/each}
              </span>
            {/if}
            {#if canEdit}
              <!-- Pointer only: on touch, New and its menu cover this. -->
              <Tooltip content="New issue in {groupName}" placement="left">
                <button
                  class="size-7 grid place-items-center rounded-md text-[var(--text-faint)]
                         hover:text-[var(--accent)] hover:bg-[var(--bg-subtle)]
                         opacity-0 group-hover/gh:opacity-100 focus-visible:opacity-100
                         pointer-coarse:hidden transition-[opacity,color,background]"
                  aria-label="New issue in {g.label}"
                  onclick={(e) => { e.stopPropagation(); quickAddToGroup(g.kind, g.key); }}
                >
                  <Plus size={15} />
                </button>
              </Tooltip>
            {/if}
          </div>
          {#if !collapsed}
            <div transition:slide={slideParams()}>
              {#each g.issues as issue, si (issue.id)}
                <div animate:flip={{ duration: flipMs() }}>
                  {@render issueRow(issue, groupOffset + si, si === g.issues.length - 1, groupChanged === g.issues.length)}
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    {:else}
      <!-- Flat list (active when a single status filter is applied, so
           grouping is skipped). Honors the same sort as grouped view. -->
      {#each subTabIssues as issue, i (issue.id)}
        <div animate:flip={{ duration: flipMs() }}>
          {@render issueRow(issue, i, i === subTabIssues.length - 1)}
        </div>
      {/each}
    {/if}
    {#if bulkReserve}
      <!-- Room under the last row for the floating bulk bar. -->
      <div aria-hidden="true" style:height="{bulkReserve}px"></div>
    {/if}
  </div>

  <!-- LIF-149: floating bulk-action bar (component in lib/issues). Appears
       while anything is selected. bulkMenu is bound so the parent's Escape
       handler and outside-click can close the open menu. -->
  {#if view.selectedIds.size > 0 && canEdit}
    <BulkActionBar
      selectedCount={view.selectedIds.size}
      {bulkBusy}
      error={bulkError}
      bind:bulkMenu
      bind:height={bulkBarHeight}
      {modules}
      {labels}
      projectId={project?.id ?? null}
      selectedAssignment={selectedAssignment}
      onAssign={bulkAssign}
      onUpdate={bulkUpdate}
      onAddLabel={bulkAddLabel}
      onDelete={bulkDelete}
      onExport={bulkExport}
    />
  {/if}
</div>
{/if}
</div>

{#snippet issueRow(issue: Issue, idx: number, isLast: boolean = false, groupAllChanged: boolean = false)}
  <IssueRow
    {issue}
    {idx}
    {isLast}
    editable={canEdit}
    {idWidth}
    {modules}
    density={view.density}
    showStatus={rowShowsStatus}
    isFocused={idx === view.focusedIndex}
    isSelected={view.selectedIds.has(issue.id)}
    isChanged={changedIds.has(issue.id) && !groupAllChanged}
    {selecting}
    selectionActive={view.selectedIds.size > 0}
    isFlashing={flashIds.has(issue.id)}
    hitSnippet={issueSearchScores.get(issue.id)?.snippet ?? null}
    statusOpen={view.statusDropdownId === issue.id}
    priorityOpen={view.priorityDropdownId === issue.id}
    moduleOpen={view.moduleDropdownId === issue.id}
    statusPickerIdx={view.inlineCreateStatusIdx}
    priorityPickerIdx={view.priorityPickerIdx}
    modulePickerIdx={view.modulePickerIdx}
    onOpen={openIssue}
    onPeek={peekIssue}
    onRangeSelect={rangeSelect}
    onToggleSelect={toggleSelect}
    {onMouseEnterRow}
    onToggleStatusDropdown={toggleStatusDropdown}
    onTogglePriorityDropdown={togglePriorityDropdown}
    onToggleModuleDropdown={toggleModuleDropdown}
    onPickStatus={pickRowStatus}
    onPickPriority={pickRowPriority}
    onPickModule={pickRowModule}
    onHoverStatusOption={(si) => { view.inlineCreateStatusIdx = si; }}
    onHoverPriorityOption={(pi) => { view.priorityPickerIdx = pi; }}
    onHoverModuleOption={(mi) => { view.modulePickerIdx = mi; }}
  />
{/snippet}

<style>
  /* svelte-dnd-action focuses its cloned dragged element, so the browser
     paints its default focus ring around the card while it is dragged.
     Suppress that outline on the clone only. */
  :global(#dnd-action-dragged-el) {
    outline: none;
  }

  /* Sticky group headers: opaque (rows scroll under them) but a step off
     the list floor, so they read as dividers rather than as rows. */
  .group-head {
    background: color-mix(in srgb, var(--bg-subtle) 55%, var(--bg));
  }

  @keyframes composer-in {
    from {
      opacity: 0;
      transform: translateY(-6px);
    }
  }
  .composer-in {
    animation: composer-in 180ms var(--ease-out-expo);
  }

  .composer-kbd {
    display: inline-grid;
    place-items: center;
    min-width: 1.15rem;
    height: 1.15rem;
    padding: 0 0.3rem;
    margin-right: 0.3rem;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.625rem;
    line-height: 1;
  }
</style>
