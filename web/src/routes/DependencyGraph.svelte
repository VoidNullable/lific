<script lang="ts">
  /*
   * LIF-363 — Dependency graph, now on Svelte Flow (@xyflow/svelte).
   *
   * Two canvases behind one toggle:
   *   Linked   — issues with at least one visible relation, laid out as a
   *              layered DAG (blocks edges drive the layering, other
   *              relation types only cluster). The default view.
   *   Unlinked — issues with no visible relations, packed in a grid so they
   *              can be wired up: drag from a card's right dot onto another
   *              card and a menu asks what kind of relation to create.
   *
   * Positions are never persisted. Both canvases relayout from scratch on
   * every load (and after every link/unlink) via {#key} remounts — the
   * layout algorithm is the source of truth, not saved coordinates.
   *
   * Editing: drag-to-connect opens the relation-type menu; clicking an edge
   * opens a manage menu (reverse / remove). Both are gated on the caller's
   * project role (viewer = read-only, same as the rest of the UI; the
   * server enforces regardless).
   */
  import { type Node, type Edge, MarkerType, Position, type Connection } from "@xyflow/svelte";
  import "@xyflow/svelte/dist/style.css";
  import {
    listProjects,
    listModules,
    listLabels,
    getGraphIndex,
    linkIssues,
    unlinkIssues,
    reverseRelation as reverseRelationRequest,
    type Project,
    type Issue,
    type ProjectRelation,
    type RelationType,
    type Module,
    type Label,
  } from "../lib/api";
  import Topbar from "../lib/issues/Topbar.svelte";
  import FilterChips from "../lib/issues/FilterChips.svelte";
  import { IssueListState } from "../lib/issues/state.svelte";
  import { applyIssueFilters } from "../lib/issues/filters";
  import { computeSearchResult } from "../lib/issues/search";
  import { issueCardSignature, sameIssueRows, scopeIssues } from "../lib/issues/scope";
  import type { IssueRow } from "../lib/sync/types";
  import { saveLayout, saveListState } from "../lib/issues/persistence";
  import { firstIssueViewVisit } from "../lib/issues/views";
  import { STATUSES } from "../lib/issues/grouping";
  import { assigneesIn } from "../lib/issues/assignees";
  import { currentUser } from "../lib/userState";
  import { shortcutsSuppressed } from "../lib/shortcuts";
  import { toIssue } from "../lib/sync/adapt";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { layoutGraph, layoutGrid } from "../lib/graph/layout";
  import GraphCanvas from "../lib/graph/GraphCanvas.svelte";
  import IssueHoverCard from "../lib/IssueHoverCard.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ProjectLoadError from "../lib/ProjectLoadError.svelte";
  import { PROJECT_NOT_FOUND, isGone, projectFailure } from "../lib/sync/failure";
  import Skeleton from "../lib/Skeleton.svelte";
  import StatusIcon from "../lib/StatusIcon.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { openPeek } from "../lib/issues/peek.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { MoveRight, ArrowLeftRight, Unlink, X } from "lucide-svelte";
  import { getContext, untrack } from "svelte";
  import { cachedProject } from "../lib/sync/readModel.svelte";

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  // ── Geometry ──────────────────────────────────────────────
  const NODE_W = 200;
  const NODE_H = 58;
  const DAG_OPTS = { nodeWidth: NODE_W, nodeHeight: NODE_H, gapX: 90, gapY: 18, componentGap: 48 };
  const GRID_OPTS = { nodeWidth: NODE_W, nodeHeight: NODE_H, gapX: matchMedia("(pointer: coarse)").matches ? 48 : 24, gapY: 16 };

  // ── Data ──────────────────────────────────────────────────
  let project = $state<Project | null>(null);
  let issues = $state.raw<Issue[]>([]);
  /** The index rows `issues` was adapted from, for change detection. */
  let rows: IssueRow[] = [];
  let relations = $state.raw<ProjectRelation[]>([]);
  let modules = $state<Module[]>([]);
  let labels = $state<Label[]>([]);
  let loading = $state(true);
  let error = $state("");
  let failure = $derived(projectFailure(error, null));
  let canvas = $state<"linked" | "unlinked">("linked");
  /** Bumped after every successful link/unlink; keys the canvas remount so
   *  both views relayout with fresh data (positions are never persisted). */
  let revision = $state(0);

  // The same filters, search and scope as the List and Board, read from and
  // written to the same per-project storage, so switching views through the
  // Issues menu keeps one issue set (lib/issues/scope.ts).
  const listView = new IssueListState();
  let searchInputEl = $state<HTMLInputElement | null>(null);

  $effect(() => {
    const id = projectIdentifier;
    canvas = "linked";
    // No popover, open search or stale rows carry over from another project.
    listView.closePopovers();
    listView.searchExpanded = false;
    rows = [];
    listView.hydrated = false;
    listView.resetIssueSubTab();
    listView.hydrate(id);
    loadProject(id);
  });

  // IssueDetail's back arrow returns to the view the issue was opened from.
  $effect(() => {
    // A direct Graph visit starts this tab's issue session too. A saved
    // List or Board default must not override a later switch from Graph.
    firstIssueViewVisit(projectIdentifier);
    saveLayout(projectIdentifier, "graph");
  });

  // One menu at a time: a topbar popover (filter, new issue) and the
  // canvas's relation menu or hover card never show together.
  $effect(() => {
    if (!(listView.filterOpen || listView.newMenuOpen || listView.scopeOpen)) return;
    untrack(() => {
      menu = null;
      menuOpener = null;
      pendingPair = null;
      hideHoverNow();
    });
  });

  // Persist filter and search changes made here, exactly as the list does.
  $effect(() => {
    const id = projectIdentifier;
    const snapshot = listView.snapshot();
    if (!listView.hydrated) return;
    saveListState(id, snapshot);
  });

  async function loadProject(ident: string) {
    loading = true;
    error = "";
    project = null;
    menu = null;
    modules = [];
    labels = [];
    // A project this tab has resolved before gives its scope at once, so the
    // tabs never flash All while the project list loads.
    const cached = cachedProject(ident);
    if (cached) {
      untrack(() =>
        listView.hydrateIssueSubTab(String(cached.id), { account: $currentUser?.id, fallback: "open" }),
      );
    }
    const projRes = await listProjects();
    if (ident !== projectIdentifier) return;
    if (!projRes.ok) { error = projRes.error; loading = false; return; }
    const found = projRes.data.find((p) => p.identifier === ident);
    if (!found) { error = PROJECT_NOT_FOUND; loading = false; return; }
    project = found;
    loadProjectRole(found.id); // role-gates editing affordances (LIF-234)
    // Without a saved scope, a graph opened directly shows open work; one
    // reached from the List or Board keeps the scope shown there.
    listView.hydrateIssueSubTab(String(found.id), { account: $currentUser?.id, fallback: "open" });
    // Modules and labels name the filter choices; a failure leaves them
    // empty without blocking the graph, as on the list.
    void Promise.all([listModules(found.id), listLabels(found.id)]).then(([modRes, lblRes]) => {
      if (project?.id !== found.id) return;
      if (modRes.ok) modules = modRes.data;
      if (lblRes.ok) labels = lblRes.data;
    });
    await reloadData();
    if (ident !== projectIdentifier) return;
    loading = false;
  }

  $effect(() => startAutoRefresh({
    refresh: async () => { await reloadData(); },
    isBusy: () => loading || busy || !!menu,
    shouldRefresh: (event) => event.type === "resync.required" || event.project_id === project?.id,
    realtimeDebounceMs: 750,
    realtimeMaxWaitMs: 5000,
  }));

  let requestId = 0;
  async function reloadData(): Promise<boolean> {
    if (!project) return false;
    const id = project.id;
    const request = ++requestId;
    const res = await getGraphIndex(id);
    if (request !== requestId || project?.id !== id) return false;
    if (!res.ok || !res.data.relations) {
      if (!res.ok && isGone(res.status)) error = PROJECT_NOT_FOUND;
      // A refresh that failed on the way leaves the graph on screen.
      else if (loading || error) error = res.ok ? "The server did not return the project links." : res.error;
      return false;
    }
    error = "";
    const next = res.data;
    // A focus refresh with no changes must preserve pan and zoom. Compare
    // every field filters, search and scope read (scope.ts), so a label,
    // module, assignee, preview or update-stamp change still re-derives the
    // visible set; that alone relayouts only when the set itself changes.
    const relationsChanged =
      relations.length !== next.relations.length ||
      next.relations.some((r, n) => relationKey(r) !== relationKey(relations[n]));
    if (!relationsChanged && sameIssueRows(rows, next.issues)) return true;
    const cardsChanged =
      relationsChanged ||
      rows.length !== next.issues.length ||
      next.issues.some((row, n) => issueCardSignature(row) !== issueCardSignature(rows[n]));
    rows = next.issues;
    issues = next.issues.map((row) => toIssue(row, id));
    relations = next.relations;
    if (cardsChanged) revision++;
    return true;
  }

  // ── The shared issue set: filters, then search, then scope ──
  let filteredIssues = $derived(
    computeSearchResult(
      listView.searchQuery,
      applyIssueFilters(issues, listView.filters(), modules, $currentUser),
    ).issues,
  );
  let visibleIssues = $derived(scopeIssues(filteredIssues, listView.issueSubTab));

  /** The Closed issues toggle is a view of the scope: pressed whenever the
   *  set includes closed work. Turning it on shows All; off shows Open. */
  let showClosed = $derived(listView.issueSubTab !== "open");
  function toggleClosed() {
    listView.selectIssueSubTab(showClosed ? "open" : "all");
  }

  let narrowedByFilters = $derived(listView.hasActiveFilters() || !!listView.searchQuery.trim());
  /** Relayout whenever the visible set changes. */
  let visibleKey = $derived(visibleIssues.map((i) => i.id).join(","));

  // ── Topbar inputs: complete-snapshot tallies, like the list's ──
  let statusCounts = $derived(
    STATUSES.map((status) => ({
      status,
      count: issues.filter((i) => i.status === status).length,
    })),
  );
  let countLabel = $derived.by(() => {
    if (loading) return "";
    const shown = visibleIssues.length;
    return listView.isNarrowed() && shown !== issues.length
      ? `${shown} of ${issues.length}`
      : String(issues.length);
  });
  let projectAssignees = $derived(assigneesIn(issues));

  function priorityCssColor(p: string): string {
    switch (p) {
      case "urgent": return "var(--error)";
      case "high": return "var(--warn)";
      case "medium": return "var(--accent)";
      case "low": return "var(--text-muted)";
      default: return "var(--text-faint)";
    }
  }

  function openSearch() {
    listView.searchExpanded = true;
    requestAnimationFrame(() => searchInputEl?.focus());
  }

  // ── Partition: linked vs unlinked ─────────────────────────
  let visibleIds = $derived(new Set(visibleIssues.map((i) => i.id)));
  let issueById = $derived(new Map(issues.map((i) => [i.id, i])));

  /** Relations whose endpoints are both on-screen under the current filter. */
  let visibleRelations = $derived(
    relations.filter(
      (r) => visibleIds.has(r.source_id) && visibleIds.has(r.target_id),
    ),
  );

  let linkedIds = $derived.by(() => {
    const s = new Set<number>();
    for (const r of visibleRelations) {
      s.add(r.source_id);
      s.add(r.target_id);
    }
    return s;
  });
  let linkedIssues = $derived(visibleIssues.filter((i) => linkedIds.has(i.id)));
  let unlinkedIssues = $derived(visibleIssues.filter((i) => !linkedIds.has(i.id)));

  // ── Layouts → flow nodes/edges ────────────────────────────
  let linkedLayout = $derived(
    layoutGraph(
      linkedIssues.map((i) => i.id),
      visibleRelations.map((r) => ({
        id: relationKey(r),
        source: r.source_id,
        target: r.target_id,
        blocks: r.relation_type === "blocks",
        arrow: edgeStyle(r.relation_type).marker,
      })),
      DAG_OPTS,
    ),
  );
  let unlinkedLayout = $derived(
    layoutGrid(unlinkedIssues.map((i) => i.id), GRID_OPTS),
  );

  let flowNodes = $derived.by<Node[]>(() => {
    const [list, layout] =
      canvas === "linked"
        ? [linkedIssues, linkedLayout]
        : [unlinkedIssues, unlinkedLayout];
    return list.map((issue) => ({
      id: String(issue.id),
      type: "issue",
      position: layout.positions.get(issue.id) ?? { x: 0, y: 0 },
      // onLongPress: touch's stand-in for the desktop hover card — opens
      // the issue peek bottom sheet (mounted globally in Layout).
      data: { issue, onLongPress: (i: Issue) => openPeek(i.identifier) },
      deletable: false,
      // Cards are fixed-size with fixed handle spots, so declare BOTH
      // statically (xyflow's SSR path). Without this, nodes hide behind
      // `visibility: hidden` and edges refuse to draw until a
      // ResizeObserver measurement pass lands — declared dimensions and
      // handle bounds make the whole graph render deterministically with
      // no dependency on that pass.
      width: NODE_W,
      height: NODE_H,
      handles: [
        { type: "target" as const, position: Position.Left, x: 0, y: NODE_H / 2 },
        { type: "source" as const, position: Position.Right, x: NODE_W, y: NODE_H / 2 },
      ],
    }));
  });

  function edgeStyle(t: string): { style: string; marker: boolean } {
    switch (t) {
      case "blocks":
        return { style: "stroke: var(--text-faint); stroke-opacity: 0.55; stroke-width: 1.5;", marker: true };
      case "duplicate":
        return { style: "stroke: var(--text-faint); stroke-opacity: 0.4; stroke-width: 1.5; stroke-dasharray: 2 3;", marker: true };
      default: // relates_to — undirected, drawn quietest
        return { style: "stroke: var(--text-faint); stroke-opacity: 0.4; stroke-width: 1.5; stroke-dasharray: 5 4;", marker: false };
    }
  }

  const relationKey = (r: ProjectRelation) => `${r.source_id}:${r.target_id}:${r.relation_type}`;
  let relationByEdgeId = $derived(
    new Map(
      visibleRelations.map((r) => [
        relationKey(r),
        r,
      ]),
    ),
  );

  let flowEdges = $derived.by<Edge[]>(() => {
    if (canvas !== "linked") return [];
    return visibleRelations.map((r) => {
      const { style, marker } = edgeStyle(r.relation_type);
      return {
        id: relationKey(r),
        type: "routed",
        source: String(r.source_id),
        target: String(r.target_id),
        style,
        deletable: false,
        ...(marker
          ? { markerEnd: { type: MarkerType.ArrowClosed, color: "var(--text-faint)", width: 16, height: 16 } }
          : {}),
      };
    });
  });

  let editable = $derived(projectRole.canEdit);

  // ── Relation menus ────────────────────────────────────────
  type Menu =
    | { kind: "create"; source: Issue; target: Issue; x: number; y: number }
    | { kind: "edge"; relation: ProjectRelation; x: number; y: number };
  let menu = $state<Menu | null>(null);
  let busy = $state(false);
  let menuEl = $state<HTMLDivElement | null>(null);
  /** Where focus was when the menu opened (an edge or a handle), so closing
   *  it hands focus back instead of dropping it on the page. */
  let menuOpener: HTMLElement | SVGElement | null = null;

  function openMenu(next: Menu) {
    listView.closePopovers();
    hideHoverNow();
    // Edges are SVG groups, so an SVGElement counts as an opener too.
    const active = document.activeElement;
    menuOpener = active instanceof HTMLElement || active instanceof SVGElement ? active : null;
    menu = next;
  }

  function closeMenu() {
    menu = null;
    const opener = menuOpener;
    menuOpener = null;
    if (opener?.isConnected) opener.focus({ preventScroll: true });
  }

  // Place the menu once it has rendered, from its real size: the large app
  // type makes it wider than its nominal 280px, and on phones the thumb dock
  // owns the bottom of the viewport. The graph pane ends where the dock
  // starts, so its bottom edge is the floor. Below the pointer when it fits,
  // otherwise above it.
  let graphEl = $state<HTMLDivElement | null>(null);
  let toolbarEl = $state<HTMLDivElement | null>(null);
  $effect(() => {
    if (!menu || !menuEl) return;
    const el = menuEl;
    const { x, y } = menu;
    const rect = el.getBoundingClientRect();
    const floor = graphEl?.getBoundingClientRect().bottom ?? window.innerHeight;
    const bottom = Math.min(window.innerHeight, floor) - 8;
    const left = Math.max(8, Math.min(x, window.innerWidth - rect.width - 8));
    const top = y + rect.height <= bottom ? y : Math.max(8, Math.min(y - rect.height, bottom - rect.height));
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.style.visibility = "visible";
    el.querySelector<HTMLButtonElement>("[role='menuitem']:not(:disabled)")?.focus({ preventScroll: true });
  });

  function onMenuKeydown(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") return;
    const items = [...(menuEl?.querySelectorAll<HTMLButtonElement>("[role='menuitem']:not(:disabled)") ?? [])];
    if (items.length === 0) return;
    e.preventDefault();
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const next =
      e.key === "Home" ? 0
      : e.key === "End" ? items.length - 1
      : e.key === "ArrowDown" ? (at + 1) % items.length
      : (at - 1 + items.length) % items.length;
    items[next].focus();
  }

  // onconnect delivers the node pair but no pointer position; the position
  // arrives one tick later in onconnectend. Stash the pair, then place the
  // menu where the finger/cursor actually let go.
  let pendingPair: { source: Issue; target: Issue } | null = null;

  function onconnect(conn: Connection) {
    if (!editable || conn.source === conn.target) return;
    const source = issueById.get(Number(conn.source));
    const target = issueById.get(Number(conn.target));
    if (!source || !target) return;
    pendingPair = { source, target };
  }

  function onconnectend(event: MouseEvent | TouchEvent, state?: { fromNode?: { id: string } | null }) {
    const p = "changedTouches" in event ? event.changedTouches[0] : event;
    if (!pendingPair && editable && state?.fromNode) {
      // The canvas only connects when the drop lands within reach of the
      // target dot. "Drag onto another card" is the promise, and on a phone
      // the dot is a few pixels wide, so a drop anywhere on a card counts.
      const card = document
        .elementFromPoint(p.clientX, p.clientY)
        ?.closest<HTMLElement>(".svelte-flow__node[data-id]");
      const source = issueById.get(Number(state.fromNode.id));
      const target = card ? issueById.get(Number(card.dataset.id)) : undefined;
      if (source && target && source.id !== target.id) pendingPair = { source, target };
    }
    if (!pendingPair) return;
    openMenu({ kind: "create", ...pendingPair, x: p.clientX, y: p.clientY });
    pendingPair = null;
  }

  function onedgeclick({ edge, event }: { edge: Edge; event: MouseEvent | TouchEvent }) {
    if (!editable) return;
    const relation = relationByEdgeId.get(edge.id);
    if (!relation) return;
    const p = "changedTouches" in event ? event.changedTouches[0] : event;
    openMenu({ kind: "edge", relation, x: p.clientX, y: p.clientY });
  }

  async function createRelation(source: Issue, target: Issue, type: RelationType) {
    busy = true;
    const res = await linkIssues(source.identifier, target.identifier, type);
    busy = false;
    menu = null;
    if (!res.ok) {
      toast(res.error, { kind: "error" });
      return;
    }
    const wasUnlinked = canvas === "unlinked";
    if (!await reloadData()) return;
    toast(
      wasUnlinked
        ? `Linked — ${source.identifier} and ${target.identifier} moved to the Linked view.`
        : `Linked ${source.identifier} and ${target.identifier}.`,
      { kind: "success" },
    );
  }

  async function removeRelation(r: ProjectRelation) {
    busy = true;
    const res = await unlinkIssues(r.source_identifier, r.target_identifier);
    busy = false;
    menu = null;
    if (!res.ok) {
      toast(res.error, { kind: "error" });
      return;
    }
    if (!await reloadData()) return;
    toast(`Removed the link between ${r.source_identifier} and ${r.target_identifier}.`, { kind: "success" });
  }

  // LIF-413: one server-side call. This used to unlink and then link the
  // other way around, so a failed second request deleted the relation for
  // good. The server swaps the direction in a single write now, and a
  // failure leaves the original edge alone.
  async function reverseRelation(r: ProjectRelation) {
    busy = true;
    const res = await reverseRelationRequest(r.source_identifier, r.target_identifier);
    busy = false;
    menu = null;
    if (!res.ok) {
      toast(res.error, { kind: "error" });
      return;
    }
    await reloadData();
  }

  // ── Node hover preview (LIF-363 follow-up) ────────────────
  //
  // Same choreography as Markdown.svelte's auto-link hover cards: a 350ms
  // intent delay before showing, a short grace period on leave so the
  // pointer can travel onto the card, and the shared IssueHoverCard (with
  // the description preview turned on — the node already shows the
  // metadata, so content is the card's whole job here). Mouse only: on
  // touch there is no hover, and a tap keeps meaning "open the issue".
  const HOVER_SHOW_MS = 350;
  const HOVER_HIDE_MS = 200;
  let hoverIdent = $state<string | null>(null);
  let hoverAnchor = $state<HTMLElement | null>(null);
  let hoverShowTimer: ReturnType<typeof setTimeout> | undefined;
  let hoverHideTimer: ReturnType<typeof setTimeout> | undefined;

  function nodeHoverEnter({ node, event }: { node: Node; event: PointerEvent }) {
    if (event.pointerType !== "mouse") return;
    clearTimeout(hoverShowTimer);
    clearTimeout(hoverHideTimer);
    const issue = (node.data as { issue: Issue }).issue;
    // The wrapper xyflow renders for the node carries data-id; anchoring to
    // it keeps the card glued to the card's on-screen rect at any zoom.
    const anchor = document.querySelector<HTMLElement>(
      `.svelte-flow__node[data-id="${node.id}"]`,
    );
    if (!anchor) return;
    hoverShowTimer = setTimeout(() => {
      hoverIdent = issue.identifier;
      hoverAnchor = anchor;
    }, HOVER_SHOW_MS);
  }

  function nodeHoverLeave() {
    clearTimeout(hoverShowTimer);
    hoverHideTimer = setTimeout(() => {
      hoverIdent = null;
      hoverAnchor = null;
    }, HOVER_HIDE_MS);
  }

  function hoverCardEnter() {
    clearTimeout(hoverHideTimer);
  }

  /** Immediate hide: any press or wheel means the graph is about to move
   *  under the card's fixed coordinates (pan, drag, zoom, menu open). */
  function hideHoverNow() {
    clearTimeout(hoverShowTimer);
    clearTimeout(hoverHideTimer);
    hoverIdent = null;
    hoverAnchor = null;
  }

  function relationVerb(t: string): string {
    return t === "blocks" ? "blocks" : t === "duplicate" ? "duplicates" : "relates to";
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && menu) {
      closeMenu();
      e.stopPropagation();
      return;
    }
    if (e.key === "Escape" && (listView.newMenuOpen || listView.filterOpen || listView.scopeOpen)) {
      listView.closePopovers();
      return;
    }
    // The list's search and filter keys work here too.
    if (shortcutsSuppressed() || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "/") {
      e.preventDefault();
      openSearch();
    } else if (e.key === "f") {
      e.preventDefault();
      listView.closePopovers();
      listView.filterOpen = true;
    }
  }

  let hasAnyIssues = $derived(issues.length > 0);
</script>

<svelte:window
  onkeydown={onKeydown}
  onclick={() => listView.closePopovers()}
/>

{#snippet topbarContent()}
  <Topbar
    view={listView}
    {projectIdentifier}
    layout="graph"
    {navigate}
    canEdit={editable}
    {statusCounts}
    countsLoading={loading}
    {countLabel}
    {labels}
    {modules}
    assignees={projectAssignees}
    {priorityCssColor}
    bind:searchInputEl
    onOpenSearch={openSearch}
    onQuickCreate={() => navigate(`/${projectIdentifier}/issues/new`)}
  />
{/snippet}

<div class="h-full flex flex-col">
  {#if loading}
    <div class="flex-1 p-6">
      <Skeleton variant="block" class="h-full w-full rounded-xl" />
    </div>
  {:else if failure}
    <ProjectLoadError {failure} title="Couldn't load the graph" project={projectIdentifier} {navigate} onretry={() => loadProject(projectIdentifier)} />
  {:else if !hasAnyIssues}
    <div class="flex flex-col overflow-y-auto items-center py-8 md:py-20 gap-4 px-6 max-w-[480px] mx-auto text-center">
      <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.25} />
      <div class="flex flex-col items-center gap-1.5">
        <p class="text-heading font-medium text-[var(--text)]">Nothing to graph yet</p>
        <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
          Link two issues to show which one blocks the other.
        </p>
      </div>
      <button type="button" class="rounded-md bg-[var(--btn-success)] px-3 py-2 text-body-sm font-medium text-[var(--btn-success-text)] hover:bg-[var(--btn-success-hover)]"
        onclick={() => navigate(`/${projectIdentifier}/issues${editable ? "/new" : ""}`)}>
        {editable ? "Create an issue" : "View issues"}
      </button>
    </div>
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      bind:this={graphEl}
      class="relative flex-1 min-h-0 dep-graph @container"
      onpointerdowncapture={hideHoverNow}
      onwheelcapture={hideHoverNow}
    >
      {#key `${canvas}-${visibleKey}-${revision}`}
        {#if flowNodes.length === 0}
          <!-- Empty state for the current canvas; the switcher stays usable. -->
          <div class="h-full flex flex-col items-center justify-center gap-4 px-6 text-center">
            <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.22} />
            <div class="flex flex-col items-center gap-1.5 max-w-[440px]">
              {#if narrowedByFilters && visibleIssues.length === 0}
                <!-- Filters or search hide every issue: say so, and make
                     each cause one click to undo. -->
                <p class="text-heading font-medium text-[var(--text)]">Nothing matches</p>
                <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
                  The filters and search below hide every issue in this view.
                </p>
                <div class="mt-2 flex flex-col items-center gap-3">
                  <FilterChips view={listView} {labels} {modules} size="md" />
                  <button
                    class="text-body-sm font-medium text-[var(--accent)] hover:underline underline-offset-2"
                    onclick={() => listView.showEverything()}
                  >
                    Show every issue
                  </button>
                </div>
              {:else if canvas === "linked"}
                <p class="text-heading font-medium text-[var(--text)]">
                  {showClosed ? "No links yet" : "No open links"}
                </p>
                <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
                  {#if unlinkedIssues.length > 0}
                    Switch to Unlinked and drag between cards to start
                    building chains — drag from a card's right dot onto
                    another card.
                  {:else if !showClosed}
                    Every linked chain is closed out. Toggle closed issues to
                    see the history.
                  {:else}
                    No issues are linked to each other yet.
                  {/if}
                </p>
              {:else}
                <p class="text-heading font-medium text-[var(--text)]">Everything is linked</p>
                <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
                  No loose issues under the current filter — every visible
                  issue is part of a chain.
                </p>
              {/if}
            </div>
          </div>
        {:else}
          <GraphCanvas
            initialNodes={flowNodes}
            initialEdges={flowEdges}
            links={linkedLayout.links}
            topInset={() => toolbarEl ? toolbarEl.offsetTop + toolbarEl.offsetHeight : 0}
            {editable}
            {onconnect}
            {onconnectend}
            {onedgeclick}
            onnodeopen={(node) => {
              const issue = (node.data as { issue: Issue }).issue;
              navigate(`/${projectIdentifier}/issues/${issue.identifier}`);
            }}
            onpaneclick={() => {
              menu = null;
              menuOpener = null;
            }}
            onnodepointerenter={nodeHoverEnter}
            onnodepointerleave={nodeHoverLeave}
          />
        {/if}
      {/key}

      <!-- ── View switcher + filters (floating, works on all canvases) ── -->
      <div bind:this={toolbarEl} class="graph-toolbar absolute top-3 left-3 z-10 flex flex-wrap items-center gap-2 max-w-[calc(100%-1.5rem)]">
        <div
          class="inline-flex p-0.5 rounded-lg bg-[var(--surface)] border border-[var(--border)]
                 shadow-[0_1px_2px_rgba(0,0,0,0.06)]"
        >
          <button
            class="px-2.5 py-1 pointer-coarse:py-1.5 rounded-md text-caption font-medium transition
                   {canvas === 'linked'
              ? 'bg-[var(--bg-subtle)] text-[var(--text)]'
              : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
            aria-pressed={canvas === "linked"}
            onclick={() => {
              hideHoverNow();
              canvas = "linked";
            }}
          >
            Linked
            <span class="text-[var(--text-faint)] tabular-nums ml-0.5">{linkedIssues.length}</span>
          </button>
          <button
            class="px-2.5 py-1 pointer-coarse:py-1.5 rounded-md text-caption font-medium transition
                   {canvas === 'unlinked'
              ? 'bg-[var(--bg-subtle)] text-[var(--text)]'
              : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
            aria-pressed={canvas === "unlinked"}
            onclick={() => {
              hideHoverNow();
              canvas = "unlinked";
            }}
          >
            Unlinked
            <span class="text-[var(--text-faint)] tabular-nums ml-0.5">{unlinkedIssues.length}</span>
          </button>
        </div>

        <button
          class="flex items-center gap-1.5 h-8 pointer-coarse:h-9 px-2.5 rounded-lg text-caption font-medium
                 border transition-colors
                 {showClosed
            ? 'bg-[var(--accent-subtle)] border-[var(--accent)] text-[var(--text)]'
            : 'bg-[var(--surface)] border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text)]'}"
          aria-pressed={showClosed}
          onclick={() => {
            hideHoverNow();
            toggleClosed();
          }}
        >
          <StatusIcon status="done" size={12} />
          <!-- A phone fits both controls on one row with the short label. -->
          <span>Closed<span class="@max-sm:sr-only">{" issues"}</span></span>
        </button>

        {#if canvas === "linked"}
          <span
            class="hidden @xl:flex items-center gap-1.5 h-8 px-2.5 rounded-lg text-caption
                   bg-[var(--surface)] border border-[var(--border)] text-[var(--text-faint)]"
          >
            blocker <MoveRight size={12} /> blocked
          </span>
        {:else if editable}
          <span
            class="hidden @xl:flex items-center h-8 px-2.5 rounded-lg text-caption
                   bg-[var(--surface)] border border-[var(--border)] text-[var(--text-faint)]"
          >
            Drag between cards to link them
          </span>
        {/if}
      </div>

      <!-- ── Relation menu ─────────────────────────────────── -->
      {#if menu}
        <div
          bind:this={menuEl}
          class="relation-menu fixed z-50 w-70 max-w-[calc(100vw-1rem)] rounded-lg bg-[var(--surface)]
                 border border-[var(--border)] shadow-[0_8px_24px_rgba(0,0,0,0.16)] py-1.5"
          style="left: {menu.x}px; top: {menu.y}px; visibility: hidden;"
          role="menu"
          tabindex="-1"
          onkeydown={onMenuKeydown}
        >
          {#if menu.kind === "create"}
            {@const m = menu}
            <div class="flex items-center gap-2 px-3 pb-1.5 border-b border-[var(--border)]">
              <span class="text-caption font-medium text-[var(--text-muted)]">
                Link {m.source.identifier} and {m.target.identifier}
              </span>
              <button
                class="ml-auto size-6 pointer-coarse:size-8 -my-1 grid place-items-center rounded text-[var(--text-faint)]
                       hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
                aria-label="Cancel"
                onclick={closeMenu}
              >
                <X size={13} />
              </button>
            </div>
            <div class="pt-1">
              <button
                class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--text)]
                       hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                role="menuitem"
                disabled={busy}
                onclick={() => createRelation(m.source, m.target, "blocks")}
              >
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.source.identifier}</span>
                <MoveRight size={12} class="text-[var(--text-faint)]" />
                blocks
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.target.identifier}</span>
              </button>
              <button
                class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--text)]
                       hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                role="menuitem"
                disabled={busy}
                onclick={() => createRelation(m.target, m.source, "blocks")}
              >
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.target.identifier}</span>
                <MoveRight size={12} class="text-[var(--text-faint)]" />
                blocks
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.source.identifier}</span>
              </button>
              <button
                class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--text)]
                       hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                role="menuitem"
                disabled={busy}
                onclick={() => createRelation(m.source, m.target, "relates_to")}
              >
                <ArrowLeftRight size={12} class="text-[var(--text-faint)]" />
                Relates to <span class="text-micro text-[var(--text-faint)]">(no direction)</span>
              </button>
              <button
                class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--text)]
                       hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                role="menuitem"
                disabled={busy}
                onclick={() => createRelation(m.source, m.target, "duplicate")}
              >
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.source.identifier}</span>
                duplicates
                <span class="font-mono text-micro text-[var(--text-faint)]">{m.target.identifier}</span>
              </button>
            </div>
          {:else}
            {@const r = menu.relation}
            <div class="flex items-center gap-2 px-3 pb-1.5 border-b border-[var(--border)]">
              <span class="text-caption font-medium text-[var(--text-muted)]">
                {r.source_identifier} {relationVerb(r.relation_type)} {r.target_identifier}
              </span>
              <button
                class="ml-auto size-6 pointer-coarse:size-8 -my-1 grid place-items-center rounded text-[var(--text-faint)]
                       hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
                aria-label="Close"
                onclick={closeMenu}
              >
                <X size={13} />
              </button>
            </div>
            <div class="pt-1">
              {#if r.relation_type !== "relates_to"}
                <button
                  class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--text)]
                         hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                  role="menuitem"
                disabled={busy}
                  onclick={() => reverseRelation(r)}
                >
                  <ArrowLeftRight size={13} class="text-[var(--text-faint)]" />
                  Reverse direction
                </button>
              {/if}
              <button
                class="menu-item w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm text-[var(--error)]
                       hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
                role="menuitem"
                disabled={busy}
                onclick={() => removeRelation(r)}
              >
                <Unlink size={13} />
                Remove link
              </button>
            </div>
          {/if}
        </div>
      {/if}

      <!-- ── Node hover preview ────────────────────────────── -->
      {#if hoverIdent && hoverAnchor}
        <IssueHoverCard
          identifier={hoverIdent}
          anchorEl={hoverAnchor}
          onEnter={hoverCardEnter}
          onLeave={nodeHoverLeave}
          showDescription
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  /* Svelte Flow theming: its defaults assume white; point the pieces we
     actually use at the app's CSS vars so dark mode just works. */
  .dep-graph :global(.svelte-flow) {
    background: var(--bg);
  }
  .dep-graph :global(.svelte-flow__attribution) {
    background: transparent;
    color: var(--text-faint);
  }
  .dep-graph :global(.svelte-flow__handle) {
    /* Handles are styled per-node (IssueNode); keep hit area finger-sized
       without inflating the visible dot. */
    min-width: 10px;
    min-height: 10px;
  }
  @media (pointer: coarse) {
    /* Enlarge the drag surface, not the port or its edge coordinates.
       At the opening 0.6 zoom a 44px graph target covers 26 screen px. */
    .dep-graph :global(.svelte-flow__handle)::before {
      content: "";
      position: absolute;
      inset: -19px;
    }
  }
  .dep-graph :global(.svelte-flow__edge) {
    cursor: pointer;
  }
  .dep-graph :global(.svelte-flow__edge.selected .svelte-flow__edge-path) {
    stroke: var(--accent);
    stroke-opacity: 1;
  }
  /* Floating controls sit on a busy canvas: give keyboard focus the accent
     ring instead of the browser default. */
  .graph-toolbar :global(button:focus-visible),
  .dep-graph :global(.svelte-flow__panel button:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .relation-menu:focus {
    outline: none;
  }
  .menu-item:focus-visible {
    outline: none;
    background: var(--bg-subtle);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  /* Finger-sized rows; the menu opens under the thumb. */
  @media (pointer: coarse) {
    .menu-item {
      min-height: 2.75rem;
    }
  }
</style>
