<script lang="ts">
  // The list owns the available width. Folders open from the scope picker
  // and full Markdown only loads when someone requests a preview.
  import {
    listProjects,
    listFolders,
    listLabels,
    createPage,
    createFolder,
    deleteFolder,
    renameFolder,
    updatePage,
    getPagesMeta,
    saveArchiveDownload,
    type Folder,
    type Label,
    type PageMeta,
    type PageMetaPerson,
    type Project,
  } from "../lib/api";
  import {
    cacheProjects,
    cachedProject,
    ensureProjectModel,
    refreshProjectModel,
    setActiveProject,
    type ProjectReadModel,
  } from "../lib/sync/readModel.svelte";
  import type { PageRow as SyncPageRow } from "../lib/sync/types";
  import {
    ArrowUpRight,
    Copy,
    Eye,
    FileText,
    FolderClosed,
    FolderInput,
    Link as LinkIcon,
    Pin,
    Plus,
    X,
    Archive,
    CircleDot,
    CheckCircle2,
    PenLine,
    RotateCcw,
    ScrollText,
    ChevronDown,
    SquareCheck,
  } from "lucide-svelte";
  import { getContext, untrack } from "svelte";
  import Select from "../lib/Select.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ProjectLoadError from "../lib/ProjectLoadError.svelte";
  import { PROJECT_NOT_FOUND, projectFailure } from "../lib/sync/failure";
  import Skeleton from "../lib/Skeleton.svelte";
  import { now } from "../lib/now.svelte";
  import { fuzzyMatch, buildSnippet } from "../lib/fuzzy";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { copyToClipboard } from "../lib/clipboard";
  import { openContextMenu, type ContextMenuItem } from "../lib/contextMenuState.svelte";
  import { longpress } from "../lib/actions/longpress";
  import { shortcutsSuppressed } from "../lib/shortcuts";
  import { currentUser } from "../lib/userState";
  import { loadSeen, saveSeen, snapshotOf, isSeen, withSeen, pruneSeen, type SeenMap } from "../lib/seenStore";
  import { selectedIssueExport } from "../lib/issues/export";
  import { safeLabelColor } from "../lib/labelColors";
  import { conventionsState } from "../lib/pages/conventions";
  import FolderTree from "../lib/pages/FolderTree.svelte";
  import PageRowView from "../lib/pages/PageRow.svelte";
  import PagePreview from "../lib/pages/PagePreview.svelte";
  import PagesTopbar from "../lib/pages/PagesTopbar.svelte";
  import PageBulkBar from "../lib/pages/PageBulkBar.svelte";
  import { PageListView } from "../lib/pages/state.svelte";
  import {
    applyFilters,
    descendantIds,
    filterCount,
    folderPathLabel,
    folderStats,
    groupPages,
    hasFixedStatus,
    inScope,
    PAGE_SCOPES,
    personLabel,
    quietPages,
    sortPages,
    STATUS_LABEL,
    type FolderScope,
    type ListPage,
    type PageGroupBlock,
  } from "../lib/pages/list";

  let {
    navigate,
    projectIdentifier,
    initialFolderId = null,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    initialFolderId?: number | null;
  } = $props();

  // LIF-234: pages are content; viewers browse read-only.
  const canEdit = $derived(projectRole.canEdit);

  const topbarCtx = getContext<{ set: (s: import("svelte").Snippet | undefined) => void } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  // LIF-118: search tuning. Title hits beat identifier hits beat label and
  // first-line hits.
  const SCORE_THRESHOLD = 0.25;
  const RESULT_CAP = 50;
  const FOLDERS_WAIT_MS = 150;
  const CONTENT_WEIGHT = 0.6;
  const IDENTIFIER_WEIGHT = 0.9;
  const LABEL_WEIGHT = 0.55;

  let project = $state<Project | null>(null);
  let model = $state<ProjectReadModel | null>(null);
  // Local rows, re-seeded from the model whenever no write is in flight, so
  // optimistic changes survive until the server answers.
  let pages = $state<SyncPageRow[]>([]);
  let folders = $state<Folder[]>([]);
  let labels = $state<Label[]>([]);
  let projectLoading = $state(true);
  // Rows without their folders would all sit under Unfiled and then regroup,
  // so they wait a moment for them. The local copy has both.
  let foldersFetched = $state(false);
  let foldersLate = $state(false);
  let loading = $derived(
    model === null ? projectLoading : model.coldStart || (!foldersFetched && !foldersLate && model.folders === null),
  );
  let error = $state("");
  let failure = $derived(projectFailure(error, model));
  let mutationsInFlight = $state(0);
  let dragId = $state<number | null>(null);
  /** A folder, or null for Unfiled (the list's group header). */
  let dropTarget = $state<number | null | undefined>(undefined);

  const view = new PageListView();

  let searchInputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let previewId = $state<number | null>(null);
  let collapsed = $state(new Set<string>());

  // ── Data ─────────────────────────────────────────────

  $effect(() => {
    const m = model;
    if (!m) return;
    const rows = m.pageList;
    if (dragId !== null || mutationsInFlight > 0) return;
    pages = rows;
  });

  $effect(() => {
    if (foldersFetched) model?.keepFolders($state.snapshot(folders));
    else if (model?.folders) folders = model.folders;
  });

  $effect(() => {
    if (!model || model.coldStart || foldersFetched || model.folders) return;
    const timer = setTimeout(() => (foldersLate = true), FOLDERS_WAIT_MS);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const id = projectIdentifier;
    const folder = initialFolderId;
    untrack(() => {
      view.hydrate(id);
      if (folder !== null) view.scope = folder;
      previewId = null;
      collapsed = new Set();
      loadData(id);
    });
  });

  $effect(() => {
    void view.snapshot();
    view.save(projectIdentifier);
  });

  async function withMutation<T>(write: () => Promise<T>): Promise<T> {
    mutationsInFlight += 1;
    try {
      return await write();
    } finally {
      await model?.pull().catch(() => {});
      mutationsInFlight -= 1;
    }
  }

  async function loadData(ident: string) {
    projectLoading = true;
    error = "";
    seenFor = null;
    folders = [];
    foldersFetched = foldersLate = false;
    const cached = cachedProject(ident);
    // A project seen before needs no list of projects to ask about its folders.
    const ahead = cached ? loadFolders(cached.id) : null;
    if (cached) {
      project = cached;
      attachModel(cached);
    } else {
      project = null;
      model = null;
      pages = [];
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
      const found = projRes.data.find((p: Project) => p.identifier === ident);
      if (!found) {
        error = PROJECT_NOT_FOUND;
        projectLoading = false;
        return;
      }
      if (ident !== projectIdentifier) return;
      project = found;
      attachModel(found);
    }

    const resolved = project;
    if (!resolved) {
      projectLoading = false;
      return;
    }
    loadProjectRole(resolved.id);

    await (ahead && cached?.id === resolved.id ? ahead : loadFolders(resolved.id));
    if (ident === projectIdentifier) projectLoading = false;
  }

  async function loadFolders(projectId: number) {
    const ident = projectIdentifier;
    const [fRes, lRes] = await Promise.all([listFolders(projectId), listLabels(projectId)]);
    if (ident !== projectIdentifier) return;
    if (fRes.ok) folders = fRes.data;
    if (lRes.ok) labels = lRes.data;
    foldersFetched = fRes.ok;
    foldersLate = !fRes.ok;
  }

  function attachModel(found: Project) {
    model = ensureProjectModel(found.id);
    setActiveProject(found.id);
    metaMap = metaCache.get(found.id) ?? new Map();
  }

  // ── Page metadata ────────────────────────────────────
  // Reloaded a moment after any row moves; cached per project so a revisit
  // paints excerpts and editors on the first frame.
  const metaCache = new Map<number, Map<number, PageMeta>>();
  let metaMap = $state<Map<number, PageMeta>>(new Map());
  let metaTimer: ReturnType<typeof setTimeout> | null = null;

  const pagesStamp = $derived(pages.reduce((n, p) => Math.max(n, p.seq), 0) + ":" + pages.length);

  $effect(() => {
    const pid = project?.id;
    void pagesStamp;
    if (pid == null || loading) return;
    if (metaTimer) clearTimeout(metaTimer);
    const delay = metaCache.has(pid) ? 700 : 0;
    metaTimer = setTimeout(async () => {
      const res = await getPagesMeta(pid);
      if (!res.ok || project?.id !== pid) return;
      const next = new Map(res.data.pages.map((m) => [m.id, m]));
      metaCache.set(pid, next);
      metaMap = next;
    }, delay);
    return () => {
      if (metaTimer) clearTimeout(metaTimer);
    };
  });

  const myId = $derived($currentUser?.id ?? null);

  // ── Derived lists ────────────────────────────────────

  let conventions = $derived(conventionsState(pages));
  /** Every page but the conventions page, which has the project's
   *  Conventions tab. Nothing in this view lists, previews or edits it. */
  let treePages = $derived(pages.filter((p) => !p.conventions));
  let livePages = $derived(treePages.filter((p) => p.status !== "archived"));
  let archivedPages = $derived(treePages.filter((p) => p.status === "archived"));
  let drafts = $derived(livePages.filter((p) => p.status === "draft"));
  let quiet = $derived(quietPages(livePages, new Date(now())));
  let folderIds = $derived(new Set(folders.map((f) => f.id)));
  let stats = $derived(folderStats(livePages, folders));
  let scope = $derived<FolderScope>(
    typeof view.scope === "number" && !folderIds.has(view.scope) && !projectLoading ? "all" : view.scope,
  );
  let scopeIds = $derived(typeof scope === "number" ? descendantIds(folders, scope) : null);
  let scopeLabel = $derived(typeof scope === "number" ? folderPathLabel(folders, scope) || "Folder" : PAGE_SCOPES[scope]);
  let conventionsEntry = $derived<"on" | "off" | "missing">(
    conventions.kind === "page" ? (conventions.page.conventions_enabled !== false ? "on" : "off") : "missing",
  );
  let labelColors = $derived(new Map(labels.map((l) => [l.name, safeLabelColor(l.color)])));

  let activeFilters = $derived(hasFixedStatus(scope) ? { ...view.filters, statuses: [] } : view.filters);
  let scopedPages = $derived.by(() => {
    const current = scope;
    if (current === "archived") return archivedPages;
    if (current === "drafts") return drafts;
    if (current === "quiet") return quiet;
    return current === "all" ? livePages : livePages.filter((p) => inScope(p, current, folders, scopeIds));
  });
  let filtered = $derived(applyFilters(scopedPages, activeFilters, metaMap));
  const rankedByLinks = $derived(view.sort === "links" && view.group !== "edited");
  let showPinnedStrip = $derived(scope === "all" && filterCount(activeFilters) === 0 && !rankedByLinks);
  let pinnedPages = $derived(
    showPinnedStrip ? filtered.filter((p) => p.pinned).sort((a, b) => b.updated_at.localeCompare(a.updated_at)) : [],
  );
  let groups = $derived.by<PageGroupBlock[]>(() => {
    const rows = showPinnedStrip ? filtered.filter((p) => !p.pinned) : filtered;
    return groupPages(sortPages(rows, view.sort, metaMap), view.group, {
      folders,
      labelColors,
      scopeFolder: typeof scope === "number" ? scope : undefined,
    });
  });

  // Changing the set of results should never leave a match hidden behind
  // a previously folded heading.
  $effect(() => {
    void scope;
    void view.group;
    void view.filters;
    collapsed = new Set();
  });

  function toggleGroup(key: string) {
    const next = new Set(collapsed);
    if (!next.delete(key)) next.add(key);
    collapsed = next;
  }

  function hasHeading(group: PageGroupBlock) {
    return !!group.label && (view.group !== "folder" || groups.length > 1 || typeof scope !== "number");
  }

  interface SearchHit {
    page: ListPage;
    score: number;
    snippet: string | null;
  }

  let searchHits = $derived.by<SearchHit[]>(() => {
    const q = view.search.trim();
    if (!q) return [];
    const hits: SearchHit[] = [];
    // All pages search includes the archive. A folder or a filter narrows
    // search too, so the chips above the hits describe what was searched.
    const candidates = scope === "all" && !filterCount(activeFilters) ? treePages : filtered;
    for (const page of candidates) {
      const body = metaMap.get(page.id)?.excerpt || page.preview;
      const titleHit = fuzzyMatch(q, page.title);
      const idHit = fuzzyMatch(q, page.identifier);
      const contentHit = fuzzyMatch(q, body);
      const labelHit = page.labels.length > 0 ? fuzzyMatch(q, page.labels.join(" ")) : null;
      const titleScore = titleHit?.score ?? 0;
      const idScore = (idHit?.score ?? 0) * IDENTIFIER_WEIGHT;
      const contentScore = (contentHit?.score ?? 0) * CONTENT_WEIGHT;
      const labelScore = (labelHit?.score ?? 0) * LABEL_WEIGHT;
      const best = Math.max(titleScore, idScore, contentScore, labelScore);
      if (best < SCORE_THRESHOLD) continue;
      const snippet =
        contentHit && contentScore === best && best > 0 ? buildSnippet(body, contentHit.matchStart, contentHit.matchEnd) : null;
      hits.push({ page, score: best, snippet });
    }
    hits.sort((a, b) => b.score - a.score);
    return hits.slice(0, RESULT_CAP);
  });

  let searching = $derived(view.search.trim() !== "");

  /** The rows on screen, in order: what J/K walks and Ctrl+A selects. */
  let flatRows = $derived.by<ListPage[]>(() => {
    if (searching) return searchHits.map((h) => h.page);
    const rows = [...pinnedPages, ...groups.flatMap((g) => hasHeading(g) && collapsed.has(g.key) ? [] : g.pages)];
    // A page with several labels occurs in each of those groups. Visit
    // it once so keyboard navigation won't loop back to its first copy.
    return view.group === "label" ? [...new Set(rows)] : rows;
  });

  let shownCount = $derived(loading ? null : flatRows.length);

  let editors = $derived.by<PageMetaPerson[]>(() => {
    const seen = new Map<number, PageMetaPerson>();
    for (const m of metaMap.values()) if (m.updated_by) seen.set(m.updated_by.id, m.updated_by);
    return [...seen.values()].sort((a, b) => Number(a.is_bot) - Number(b.is_bot) || personLabel(a).localeCompare(personLabel(b)));
  });

  const preview = $derived(previewId === null ? null : treePages.find((p) => p.id === previewId));

  const pagePath = (id: number) => `/${projectIdentifier}/pages/${id}`;

  function resolveRef(identifier: string): string | null {
    const page = pages.find((p) => p.identifier.toLowerCase() === identifier.toLowerCase());
    if (page) return pagePath(page.id);
    if (/-DOC-\d+$/i.test(identifier) || /-PLAN-\d+$/i.test(identifier)) return null;
    return `/${identifier.split("-")[0]}/issues/${identifier}`;
  }

  function open(page: ListPage) {
    markSeen(page);
    navigate(pagePath(page.id));
  }

  function activate(page: ListPage) {
    if (canEdit && view.selecting) view.toggleSelected(page.id);
    else open(page);
  }

  function peek(page: ListPage) {
    markSeen(page);
    previewId = page.id;
  }

  // ── Changed since the last visit ─────────────────────

  let seenMap = $state<SeenMap>({});
  let seenFor = $state<string | null>(null);
  const seenKey = (ident: string) => `pages:${ident}`;

  $effect(() => {
    const ident = projectIdentifier;
    if (loading || model?.status !== "ready" || seenFor === ident) return;
    untrack(() => {
      const stored = loadSeen(seenKey(ident));
      seenMap = stored ?? snapshotOf(pages);
      if (!stored) saveSeen(seenKey(ident), seenMap);
      seenFor = ident;
    });
  });

  $effect(() => {
    const ident = projectIdentifier;
    return () => {
      if (seenFor !== ident) return;
      saveSeen(seenKey(ident), model?.status === "ready" ? pruneSeen(seenMap, pages) : seenMap);
    };
  });

  function markSeen(page: ListPage) {
    if (seenFor !== projectIdentifier) return;
    const next = withSeen(seenMap, page);
    if (next === seenMap) return;
    seenMap = next;
    saveSeen(seenKey(projectIdentifier), next);
  }

  let changedIds = $derived.by(() => {
    const out = new Set<number>();
    if (seenFor !== projectIdentifier) return out;
    for (const p of livePages) {
      if (isSeen(seenMap, p)) continue;
      // Your own edits are not news.
      const by = metaMap.get(p.id)?.updated_by;
      if (by && myId != null && by.id === myId) continue;
      out.add(p.id);
    }
    return out;
  });

  let changedCount = $derived(flatRows.filter((p) => changedIds.has(p.id)).length);

  function cycleChanged() {
    const n = flatRows.length;
    if (!n) return;
    const start = flatRows.findIndex((p) => p.id === view.focusedId);
    for (let step = 1; step <= n; step++) {
      const row = flatRows[(start + step + n) % n];
      if (!changedIds.has(row.id)) continue;
      focusRow(row.id);
      markSeen(row);
      return;
    }
  }

  // ── Rows that just changed glow once ─────────────────
  let flashIds = $state<Set<number>>(new Set());
  let prevStamps: Map<number, string> | null = null;
  let stampProject: string | null = null;
  $effect(() => {
    const list = pages;
    const proj = projectIdentifier;
    if (loading) return;
    const next = new Map(list.map((p) => [p.id, p.updated_at]));
    const prev = prevStamps;
    const same = stampProject === proj;
    prevStamps = next;
    stampProject = proj;
    if (!prev || !same) return;
    const changed: number[] = [];
    for (const [id, stamp] of next) if (prev.get(id) !== stamp) changed.push(id);
    if (changed.length === 0 || changed.length > 8) return;
    untrack(() => {
      flashIds = new Set([...flashIds, ...changed]);
      setTimeout(() => {
        const keep = new Set(flashIds);
        for (const id of changed) keep.delete(id);
        flashIds = keep;
      }, 1400);
    });
  });

  // ── Focus and keyboard ───────────────────────────────

  function focusRow(id: number | null) {
    view.focusedId = id;
    if (id == null) return;
    requestAnimationFrame(() => {
      const row = listEl?.querySelector<HTMLElement>(`[data-page-id="${id}"]`);
      const title = row?.matches("a") ? row : row?.querySelector("a");
      title?.focus({ preventScroll: true });
      row?.scrollIntoView({ block: "nearest" });
    });
  }

  function move(delta: number) {
    const n = flatRows.length;
    if (!n) return;
    const i = flatRows.findIndex((p) => p.id === view.focusedId);
    const next = i < 0 ? (delta > 0 ? 0 : n - 1) : Math.min(n - 1, Math.max(0, i + delta));
    focusRow(flatRows[next].id);
  }

  function movePreview(delta: number) {
    const i = flatRows.findIndex((p) => p.id === previewId);
    if (i >= 0 && flatRows[i + delta]) peek(flatRows[i + delta]);
  }

  function focusedRow(): ListPage | null {
    return flatRows.find((p) => p.id === view.focusedId) ?? null;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || shortcutsSuppressed() || preview || e.altKey) return;
    if (movePage) {
      if (e.key === "Escape") movePage = null;
      return;
    }
    if (view.popover) {
      if (e.key === "Escape") view.popover = null;
      return;
    }
    // Preserve native activation for buttons, links and menu triggers.
    if ((e.key === "Enter" || e.key === " ") && e.target instanceof Element &&
        e.target.closest("button,a") && !e.target.closest("a[data-page-title]")) return;
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === "a" && canEdit && flatRows.length) {
      e.preventDefault();
      view.selected = new Set(flatRows.map((p) => p.id));
      return;
    }
    if (mod) return;
    switch (e.key) {
      case "j":
      case "J":
      case "ArrowDown":
        e.preventDefault();
        move(1);
        return;
      case "k":
      case "K":
      case "ArrowUp":
        e.preventDefault();
        move(-1);
        return;
      case "Home":
        if (flatRows.length) { e.preventDefault(); focusRow(flatRows[0].id); }
        return;
      case "End":
        if (flatRows.length) { e.preventDefault(); focusRow(flatRows[flatRows.length - 1].id); }
        return;
      case "Enter": {
        const row = focusedRow();
        if (row) { e.preventDefault(); activate(row); }
        return;
      }
      case " ": {
        const row = focusedRow();
        if (row) { e.preventDefault(); peek(row); }
        return;
      }
      case "x":
      case "X": {
        const row = focusedRow();
        if (row && canEdit) { e.preventDefault(); view.toggleSelected(row.id); }
        return;
      }
      case "p":
      case "P": {
        const row = focusedRow();
        if (row && canEdit) { e.preventDefault(); void togglePin(row); }
        return;
      }
      case "c":
      case "C":
        if (canEdit) { e.preventDefault(); startCreate(); }
        return;
      case "/":
        e.preventDefault();
        view.clearSelection();
        view.searchOpen = true;
        requestAnimationFrame(() => searchInputEl?.focus());
        return;
      case "f":
      case "F": {
        e.preventDefault();
        if (!view.selecting) view.popover = "filter";
        return;
      }
      case "Escape":
        if (view.selecting) view.clearSelection();
        else if (view.search) view.search = "";
        else if (view.focusedId != null) view.focusedId = null;
        else return;
        e.preventDefault();
        return;
    }
  }

  function autofocus(node: HTMLInputElement) {
    requestAnimationFrame(() => node.focus());
  }

  $effect(() => {
    window.addEventListener("lific:pages-search-done", onSearchDone);
    return () => window.removeEventListener("lific:pages-search-done", onSearchDone);
  });

  function onSearchDone(e: Event) {
    const key = (e as CustomEvent<string>).detail;
    const first = flatRows[0];
    if (!first) return;
    if (key === "Enter" && searching) open(first);
    else focusRow(first.id);
  }

  // ── Writes ───────────────────────────────────────────

  function patchLocal(ids: Iterable<number>, patch: Partial<SyncPageRow>) {
    const set = new Set(ids);
    pages = pages.map((p) => (set.has(p.id) ? { ...p, ...patch } : p));
  }

  async function togglePin(page: ListPage) {
    const next = !page.pinned;
    patchLocal([page.id], { pinned: next });
    const res = await withMutation(() => updatePage(page.id, { pinned: next }));
    if (!res.ok) {
      patchLocal([page.id], { pinned: !next });
      toast(`Couldn't ${next ? "pin" : "unpin"} ${page.identifier}: ${res.error}`, { kind: "error" });
    }
    refreshProjectModel(project?.id);
  }

  async function setStatus(page: ListPage, status: string) {
    const before = page.status;
    patchLocal([page.id], { status });
    const res = await withMutation(() => updatePage(page.id, { status }));
    if (!res.ok) {
      patchLocal([page.id], { status: before });
      toast(`Couldn't change ${page.identifier}: ${res.error}`, { kind: "error" });
    } else if (status === "archived" || before === "archived") {
      toast(`${page.identifier} ${status === "archived" ? "archived" : "restored"}`, {
        kind: "success",
        duration: 2500,
      });
    }
    refreshProjectModel(project?.id);
  }

  async function moveToFolder(page: ListPage, folderId: number | null): Promise<boolean> {
    const before = page.folder_id ?? null;
    if (before === folderId) return true;
    patchLocal([page.id], { folder_id: folderId });
    const res = await withMutation(() => updatePage(page.id, { folder_id: folderId }));
    refreshProjectModel(project?.id);
    if (!res.ok) {
      patchLocal([page.id], { folder_id: before });
      toast(`Couldn't move ${page.identifier}: ${res.error}`, { kind: "error" });
      return false;
    }
    const where = folderId == null ? "Unfiled" : (folders.find((f) => f.id === folderId)?.name ?? "the folder");
    toast(`Moved ${page.identifier} to ${where}`, { kind: "success", duration: 2500 });
    return true;
  }

  // Bulk: one request per page, applied optimistically, reported once.
  let bulkBusy = $state(false);
  async function bulk(
    patch: (p: SyncPageRow) => Partial<SyncPageRow> | null,
    write: (p: SyncPageRow) => Parameters<typeof updatePage>[1],
    done: string,
  ) {
    const targets = treePages.filter((p) => view.selected.has(p.id));
    const work = targets.map((p) => ({ p, change: patch(p) })).filter((x) => x.change);
    if (!work.length) return;
    bulkBusy = true;
    const before = new Map(work.map(({ p }) => [p.id, p]));
    pages = pages.map((p) => {
      const w = work.find((x) => x.p.id === p.id);
      return w ? { ...p, ...w.change } : p;
    });
    const results = await withMutation(() => Promise.all(work.map(({ p }) => updatePage(p.id, write(p)))));
    const failed = work.filter((_, i) => !results[i].ok);
    if (failed.length) {
      pages = pages.map((p) => (failed.some((f) => f.p.id === p.id) ? before.get(p.id)! : p));
      toast(`${failed.length} of ${work.length} pages didn't change`, { kind: "error" });
    } else {
      toast(`${done} ${work.length} ${work.length === 1 ? "page" : "pages"}`, { kind: "success", duration: 2500 });
      view.clearSelection();
    }
    bulkBusy = false;
    refreshProjectModel(project?.id);
  }

  async function bulkExport() {
    const ids = treePages.filter((p) => view.selected.has(p.id)).map((p) => p.identifier);
    bulkBusy = true;
    try {
      const blob = await selectedIssueExport(ids, "pages");
      saveArchiveDownload(blob, `${projectIdentifier}-pages-${ids.length}.md`);
    } catch (err) {
      toast(err instanceof Error ? err.message : "Export failed", { kind: "error" });
    } finally {
      bulkBusy = false;
    }
  }

  // ── Create ───────────────────────────────────────────

  let composer = $state<{ status: "draft" | "active"; folderId: number | null } | null>(null);
  let composerTitle = $state("");
  let composerBusy = $state(false);

  function startCreate(folderId: number | null = typeof scope === "number" ? scope : null) {
    if (!canEdit) return;
    if (scope === "archived" || scope === "quiet") setScope("all");
    view.popover = null;
    view.clearSelection();
    view.search = "";
    composer = { status: "draft", folderId };
    composerTitle = "";
    listEl?.scrollTo({ top: 0 });
  }

  async function commitCreate() {
    if (!project || !composer || !composerTitle.trim() || composerBusy) return;
    composerBusy = true;
    const res = await createPage({
      project_id: project.id,
      title: composerTitle.trim(),
      status: composer.status,
      ...(composer.folderId != null ? { folder_id: composer.folderId } : {}),
    });
    composerBusy = false;
    if (!res.ok) {
      toast(`Couldn't create the page: ${res.error}`, { kind: "error" });
      return;
    }
    composer = null;
    navigate(pagePath(res.data.id));
  }

  // ── Folders ──────────────────────────────────────────

  async function createFolderIn(parentId: number | null, name: string): Promise<boolean> {
    if (!project) return false;
    const res = await createFolder({ project_id: project.id, name, ...(parentId != null ? { parent_id: parentId } : {}) });
    if (!res.ok) {
      toast(`Couldn't create the folder: ${res.error}`, { kind: "error" });
      return false;
    }
    folders = [...folders, res.data];
    return true;
  }

  async function renameFolderTo(id: number, name: string): Promise<boolean> {
    const res = await renameFolder(id, name);
    if (!res.ok) {
      toast(`Couldn't rename the folder: ${res.error}`, { kind: "error" });
      return false;
    }
    folders = folders.map((f) => (f.id === id ? { ...f, name: res.data.name } : f));
    return true;
  }

  async function removeFolder(id: number): Promise<boolean> {
    const name = folders.find((f) => f.id === id)?.name ?? "folder";
    const gone = descendantIds(folders, id);
    const res = await withMutation(() => deleteFolder(id));
    if (!res.ok) {
      toast(`Couldn't delete ${name}: ${res.error}`, { kind: "error" });
      return false;
    }
    folders = folders.filter((f) => !gone.has(f.id));
    pages = pages.map((p) => (p.folder_id != null && gone.has(p.folder_id) ? { ...p, folder_id: null } : p));
    if (typeof view.scope === "number" && gone.has(view.scope)) view.scope = "all";
    refreshProjectModel(project?.id);
    toast(`Deleted ${name}`, { kind: "success", duration: 2500 });
    return true;
  }

  function setScope(next: FolderScope) {
    if (next !== view.scope) {
      view.clearSelection();
      view.focusedId = null;
      composer = null;
    }
    view.scope = next;
    view.search = "";
    view.popover = null;
    listEl?.scrollTo({ top: 0 });
  }

  async function dropOn(target: number | null) {
    const id = dragId;
    dragId = null;
    dropTarget = undefined;
    view.popover = null;
    const page = pages.find((p) => p.id === id);
    if (page) await moveToFolder(page, target);
  }

  // ── Move picker (touch, and the context menu) ────────

  let movePage = $state<ListPage | null>(null);
  let moveFolderId = $state<number | null>(null);
  let moveOptions = $derived([
    { value: null, label: "Unfiled" },
    ...folders.map((f) => ({ value: f.id, label: folderPathLabel(folders, f.id) })),
  ]);

  // ── Context menu ─────────────────────────────────────

  function menuFor(page: ListPage, x: number, y: number, trigger: HTMLElement | null) {
    const items: ContextMenuItem[] = [
      { label: "Open", icon: ArrowUpRight, href: `#${pagePath(page.id)}` },
      { label: "Preview", icon: Eye, action: () => peek(page) },
      {
        label: "Copy link",
        icon: LinkIcon,
        action: () => copyToClipboard(`${location.origin}${location.pathname}#${pagePath(page.id)}`, "link"),
      },
      { label: `Copy ${page.identifier}`, icon: Copy, action: () => copyToClipboard(page.identifier) },
    ];
    if (canEdit) {
      items.push(
        { label: view.selected.has(page.id) ? "Deselect" : "Select", icon: SquareCheck, action: () => view.toggleSelected(page.id) },
        { label: page.pinned ? "Unpin" : "Pin", icon: Pin, action: () => togglePin(page) },
        {
          label: "Move to folder…",
          icon: FolderInput,
          action: () => {
            movePage = page;
            moveFolderId = page.folder_id ?? null;
          },
        },
      );
      if (page.status === "archived") {
        items.push({ label: "Restore", icon: RotateCcw, action: () => setStatus(page, "active") });
      } else {
        for (const [s, icon] of [["draft", PenLine], ["active", CircleDot], ["complete", CheckCircle2]] as const) {
          items.push({
            label: `Mark ${STATUS_LABEL[s].toLowerCase()}`,
            icon,
            disabled: page.status === s,
            action: () => setStatus(page, s),
          });
        }
        items.push({ label: "Archive", icon: Archive, action: () => setStatus(page, "archived") });
      }
    }
    openContextMenu(x, y, items, trigger);
  }

  function onRowContextMenu(page: ListPage, e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const trigger = e.currentTarget as HTMLElement;
    const bounds = trigger.getBoundingClientRect();
    if (e.type === "click") menuFor(page, bounds.right, bounds.bottom, trigger);
    else menuFor(page, e.clientX, e.clientY, trigger);
  }

  function onRowLongPress(page: ListPage, e: PointerEvent) {
    menuFor(page, e.clientX, e.clientY, e.target as HTMLElement);
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet topbarContent()}
  <PagesTopbar
    {view}
    count={shownCount}
    {scope}
    {labels}
    {editors}
    {changedCount}
    onCycleChanged={cycleChanged}
    {canEdit}
    {scopeLabel}
    onNewPage={() => startCreate()}
    onSelectAll={() => (view.selected = new Set(flatRows.map((p) => p.id)))}
    dragging={dragId !== null}
    bind:searchInputEl
  >
    <FolderTree
      {folders}
      {stats}
      allCount={livePages.length}
      draftCount={drafts.length}
      quietCount={quiet.length}
      archivedCount={archivedPages.length}
      {scope}
      {canEdit}
      {dropTarget}
      dragging={dragId !== null}
      onScope={setScope}
      onCreate={createFolderIn}
      onRename={renameFolderTo}
      onDelete={removeFolder}
      onNewPage={(id) => { setScope(id); startCreate(id); }}
      onDragOver={(t) => (dropTarget = t)}
      onDrop={dropOn}
    />
  </PagesTopbar>
{/snippet}

{#snippet row(page: ListPage, opts: { folder?: boolean; status?: boolean; snippet?: string | null; note?: import("svelte").Snippet } = {})}
  <PageRowView
    {page}
    meta={metaMap.get(page.id)}
    href="#{pagePath(page.id)}"
    folderLabel={opts.folder && page.folder_id != null ? folderPathLabel(folders, page.folder_id) : null}
    excerpts={view.excerpts}
    focused={view.focusedId === page.id}
    selected={view.selected.has(page.id)}
    selecting={canEdit && view.selecting}
    changed={changedIds.has(page.id)}
    flashing={flashIds.has(page.id)}
    dragging={dragId === page.id}
    {canEdit}
    showStatus={opts.status ?? (searching || (!hasFixedStatus(scope) && view.group !== "status"))}
    showLinks={rankedByLinks && !searching}
    snippet={opts.snippet ?? null}
    note={opts.note}
    onActivate={activate}
    onPreview={peek}
    onFocus={(id) => (view.focusedId = id)}
    onToggleSelect={(p) => view.toggleSelected(p.id)}
    onTogglePin={togglePin}
    onContextMenu={onRowContextMenu}
    onLongPress={onRowLongPress}
    onDragStart={(p, e) => {
      if (!canEdit) return;
      dragId = p.id;
      if (e.dataTransfer) {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", p.identifier);
      }
    }}
    onDragEnd={() => {
      dragId = null;
      dropTarget = undefined;
      view.popover = null;
    }}
  />
{/snippet}

{#snippet emptyState(title: string, body: string, action: { label: string; run: () => void } | null = null)}
  <div class="flex flex-col items-center py-16 gap-3 px-6 max-w-[440px] mx-auto text-center" data-testid="pages-empty">
    <Mascot src="/LizzyReading.png" nativeW={527} nativeH={674} scale={0.16} />
    <p class="text-heading font-medium text-[var(--text)]">{title}</p>
    {#if body}<p class="text-body-sm text-[var(--text-muted)] leading-relaxed">{body}</p>{/if}
    {#if action}
      <button
        class="mt-1 flex items-center gap-1.5 text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
               px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
        onclick={(e) => { e.stopPropagation(); action.run(); }}
      >
        {action.label}
      </button>
    {/if}
  </div>
{/snippet}

{#snippet sectionHead(text: string, extra: import("svelte").Snippet | null = null)}
  <div
    class="group-head sticky top-0 z-10 flex items-center gap-2 h-9 pr-3 sm:pr-5 border-b border-[var(--border)]
           text-caption text-[var(--text-muted)]"
  >
    <span class="font-medium text-[var(--text)]">{text}</span>
    {#if extra}{@render extra()}{/if}
  </div>
{/snippet}

  <div class="h-full min-w-0 flex flex-col min-h-0">
    <!-- The bulk bar floats over the list's foot; the padding lets the last
         rows scroll out from under it. -->
    <div
      class="list relative flex-1 overflow-y-auto min-h-0 @container scroll-pt-10 {view.selected.size > 0 && canEdit ? 'pb-32 scroll-pb-32' : ''}"
      bind:this={listEl}
      data-testid="pages-list"
    >
      {#if loading && !failure}
        <div class="flex flex-col">
          {#each [0, 1, 2, 3, 4, 5] as i (i)}
            <div class="page-loading flex items-center gap-3 pr-5 min-h-[3.4rem] border-b border-[var(--border)]">
              <div class="flex-1 flex flex-col gap-1.5">
                <Skeleton variant="bar" class="h-3.5 w-full max-w-[280px]" />
                <Skeleton variant="bar" class="h-2.5 w-4/5 max-w-[420px]" />
              </div>
              <Skeleton variant="bar" class="h-3 w-12" />
            </div>
          {/each}
        </div>
      {:else if failure}
        <ProjectLoadError {failure} title="Couldn't load pages" project={projectIdentifier} {navigate} onretry={() => loadData(projectIdentifier)} />
      {:else if searching}
        {#if searchHits.length === 0}
          {@render emptyState(`No pages match "${view.search.trim()}"`, "Search looks at titles, identifiers, labels and the opening text.", {
            label: "Clear search",
            run: () => { view.search = ""; view.searchOpen = false; },
          })}
        {:else}
          {#snippet hitsNote()}
            <span class="text-caption text-[var(--text-faint)]">by relevance{searchHits.length === RESULT_CAP ? `, top ${RESULT_CAP}` : ""}</span>
          {/snippet}
          {@render sectionHead(`${searchHits.length} ${searchHits.length === 1 ? "match" : "matches"}`, hitsNote)}
          {#each searchHits as hit (hit.page.id)}
            {@render row(hit.page, { folder: true, snippet: hit.snippet })}
          {/each}
        {/if}
      {:else}
        {#if scope === "all"}
          {@const state = conventionsEntry === "missing" ? "Not written" : conventionsEntry === "off" ? "Off" : "In briefings"}
          <div class="quick-links">
          {#if pinnedPages.length > 0}
            <div class="pins" data-testid="pinned-strip">
              {#each pinnedPages as page (page.id)}
                <a
                  href="#{pagePath(page.id)}"
                  class:current={view.focusedId === page.id}
                  class:selected={view.selected.has(page.id)}
                  data-page-title
                  data-page-id={page.id}
                  title={page.title}
                  onfocus={() => (view.focusedId = page.id)}
                  onclick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.altKey || e.button !== 0) return;
                    e.preventDefault();
                    if (e.shiftKey && canEdit) view.toggleSelected(page.id);
                    else activate(page);
                  }}
                  oncontextmenu={(e) => onRowContextMenu(page, e)}
                  use:longpress={{ onLongPress: (e) => onRowLongPress(page, e) }}
                >
                  {#if view.selected.has(page.id)}
                    <SquareCheck size={15} aria-label="Selected" />
                  {:else}
                    <Pin size={15} aria-label="Pinned" />
                  {/if}
                  <span class="truncate">{page.title || "Untitled"}</span>
                  {#if changedIds.has(page.id)}<span class="size-1.5 rounded-full bg-[var(--accent)] shrink-0"></span>{/if}
                </a>
              {/each}
            </div>
          {/if}
            <a href="#/{projectIdentifier}/conventions" class="conventions"
              title="Conventions: {state}" data-testid="conventions-entry" data-state={conventionsEntry}>
              <ScrollText size={15} /><span>Conventions</span>
              <span class:sr-only={pinnedPages.length > 0 || conventionsEntry === "on"} class="text-[var(--text-faint)]">{state}</span>
            </a>
          </div>
        {/if}
        {#if scope === "all" && treePages.length === 0 && folders.length === 0 && !composer}
          {@render emptyState(
            "No pages yet",
            "Pages hold the project's docs: specs, notes, decisions. Agents can read and write them too.",
            canEdit ? { label: "New page", run: () => startCreate() } : null,
          )}
        {:else}

          {#if composer}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div
              class="composer-in flex flex-wrap items-center gap-2 px-3 sm:px-5 py-2.5 border-b border-[var(--border)]
                     bg-[color-mix(in_srgb,var(--accent-subtle)_45%,transparent)]"
              data-testid="page-composer"
              onclick={(e) => e.stopPropagation()}
            >
              <FileText size={15} class="shrink-0 text-[var(--accent)]" />
              <input
                class="flex-1 min-w-[12rem] h-8 px-2 rounded-md text-body bg-[var(--surface)] text-[var(--text)]
                       border border-[var(--border)] focus:border-[var(--accent)] focus:shadow-[0_0_0_3px_var(--accent-subtle)] outline-none"
                placeholder="Page title"
                aria-label="New page title"
                bind:value={composerTitle}
                disabled={composerBusy}
                use:autofocus
                onkeydown={(e) => {
                  if (e.key === "Enter") { e.preventDefault(); void commitCreate(); }
                  if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); composer = null; }
                }}
              />
              <div class="inline-flex rounded-md border border-[var(--border)] overflow-hidden" role="group" aria-label="Start as">
                {#each ["draft", "active"] as const as s (s)}
                  <button
                    class="h-8 px-2.5 text-caption font-medium transition-colors
                           {composer.status === s ? 'bg-[var(--surface)] text-[var(--text)]' : 'text-[var(--text-muted)] hover:text-[var(--text)]'}
                           {s === 'active' ? 'border-l border-[var(--border)]' : ''}"
                    aria-pressed={composer.status === s}
                    onclick={() => composer && (composer = { ...composer, status: s })}
                  >
                    {STATUS_LABEL[s]}
                  </button>
                {/each}
              </div>
              <span class="flex items-center gap-1 text-caption text-[var(--text-muted)] min-w-0">
                <FolderClosed size={13} class="shrink-0 text-[var(--text-faint)]" />
                <span class="truncate max-w-[12rem]">{composer.folderId != null ? folderPathLabel(folders, composer.folderId) : "Unfiled"}</span>
              </span>
              <button
                class="h-8 px-3 rounded-md text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                       hover:bg-[var(--btn-success-hover)] disabled:opacity-50 transition-colors"
                disabled={!composerTitle.trim() || composerBusy}
                onclick={commitCreate}
              >
                Create
              </button>
              <button class="size-8 grid place-items-center rounded-md text-[var(--text-faint)] hover:text-[var(--text)]" aria-label="Cancel" onclick={() => (composer = null)}>
                <X size={14} />
              </button>
            </div>
          {/if}

          {#if groups.every((g) => g.pages.length === 0) && pinnedPages.length === 0}
            {#if filterCount(activeFilters) > 0}
              {@render emptyState("No pages match these filters", "", { label: "Clear filters", run: () => view.clearFilters() })}
            {:else if typeof scope === "number"}
              {@render emptyState(
                `No pages in ${scopeLabel} yet`,
                "",
                canEdit ? { label: "New page here", run: () => startCreate(scope as number) } : null,
              )}
            {:else if scope === "archived"}
              {@render emptyState("Nothing archived", "Archived pages are kept here, out of the way of the rest.")}
            {:else if scope === "drafts" && !composer}
              {@render emptyState("No drafts yet", "", canEdit ? { label: "New draft", run: () => startCreate() } : null)}
            {:else if scope === "quiet"}
              {@render emptyState("No quiet pages", "All active pages were edited in the last 60 days.")}
            {:else if !composer}
              {@render emptyState("No pages yet", "", canEdit ? { label: "New page", run: () => startCreate() } : null)}
            {/if}
          {:else}
            {#each groups as group (group.key)}
              {@const folded = hasHeading(group) && collapsed.has(group.key)}
              {#if hasHeading(group)}
                <div
                  class="group group-head sticky top-0 z-10 flex items-center gap-2 h-9 pr-3 sm:pr-6
                         text-caption text-[var(--text-muted)]
                         {dragId !== null && group.folderId !== undefined && dropTarget === group.folderId ? 'outline outline-1 outline-dashed outline-[var(--accent)]' : ''}"
                  role="presentation"
                  data-group={group.key}
                  ondragover={(e) => {
                    if (dragId === null || group.folderId === undefined) return;
                    e.preventDefault();
                    dropTarget = group.folderId;
                  }}
                  ondrop={(e) => {
                    if (group.folderId === undefined) return;
                    e.preventDefault();
                    void dropOn(group.folderId);
                  }}
                >
                  <button class="fold absolute grid place-items-center h-8 rounded hover:bg-[var(--surface)]"
                    aria-label="{folded ? 'Expand' : 'Collapse'} {group.label}" aria-expanded={!folded}
                    onclick={() => toggleGroup(group.key)}>
                    <ChevronDown size={15} class={folded ? "-rotate-90" : ""} />
                  </button>
                  {#if typeof group.folderId === "number" && group.folderId !== scope}
                    <button class="font-medium text-body-sm text-[var(--text)] hover:underline truncate h-full"
                      title={group.label} onclick={() => setScope(group.folderId as number)}>
                      {group.label}
                    </button>
                  {:else}
                    <button class="font-medium text-body-sm text-[var(--text)] truncate h-full"
                      aria-expanded={!folded} onclick={() => toggleGroup(group.key)}>{group.label}</button>
                  {/if}
                  <!-- After the name, so the name starts where the titles do. -->
                  {#if group.labelColor}
                    <span class="size-2 rounded-full shrink-0" style="background: {group.labelColor}"></span>
                  {/if}
                  <span class="tabular-nums text-[var(--text-faint)]">{group.pages.length}</span>
                  {#if canEdit && group.folderId !== undefined && !view.selecting}
                    <button
                      class="ml-auto flex shrink-0 items-center gap-1 h-7 px-1.5 rounded text-[var(--text-faint)] hover:text-[var(--text)]
                             hover:bg-[var(--bg-subtle)] opacity-0 group-hover:opacity-100 pointer-coarse:hidden focus-visible:opacity-100 transition-opacity"
                      onclick={(e) => { e.stopPropagation(); startCreate(group.folderId ?? null); }}
                    >
                      <Plus size={12} /> New page here
                    </button>
                  {/if}
                </div>
              {/if}
              {#if !folded && group.pages.length === 0}
                <p class="folder-empty pr-5 py-3 text-caption text-[var(--text-faint)] border-b border-[var(--border)]">
                  No pages directly in this folder.
                </p>
              {/if}
              {#each folded ? [] : group.pages as page (page.id)}
                {#if scope === "archived"}
                  {#snippet restore()}
                    {#if canEdit}
                      <button
                        class="shrink-0 h-6 px-2 rounded-md text-caption font-medium text-[var(--text-muted)] ring-1 ring-[var(--border)]
                               hover:text-[var(--text)] hover:ring-[var(--accent)] transition-shadow"
                        onclick={(e) => { e.stopPropagation(); void setStatus(page, "active"); }}
                      >
                        Restore
                      </button>
                    {/if}
                  {/snippet}
                  {@render row(page, { folder: view.group !== "folder", status: false, note: restore })}
                {:else}
                  {@render row(page, { folder: view.group !== "folder" })}
                {/if}
              {/each}
            {/each}
          {/if}
        {/if}
      {/if}
    </div>

    {#if view.selected.size > 0 && canEdit}
      <PageBulkBar
        count={view.selected.size}
        busy={bulkBusy}
        {folders}
        {labels}
        onMove={(fid) => bulk((p) => ((p.folder_id ?? null) === fid ? null : { folder_id: fid }), () => ({ folder_id: fid }), "Moved")}
        onStatus={(s) => bulk((p) => (p.status === s ? null : { status: s }), () => ({ status: s }), s === "archived" ? "Archived" : "Updated")}
        onLabel={(name) =>
          bulk(
            (p) => (p.labels.includes(name) ? null : { labels: [...p.labels, name] }),
            (p) => ({ labels: [...p.labels, name] }),
            "Labeled",
          )}
        onPin={(on) => bulk((p) => (p.pinned === on ? null : { pinned: on }), () => ({ pinned: on }), on ? "Pinned" : "Unpinned")}
        onExport={bulkExport}
        onClear={() => view.clearSelection()}
      />
    {/if}
  </div>

{#if preview}
  <PagePreview row={preview} meta={metaMap.get(preview.id)} {folders} {labels}
    href="#{pagePath(preview.id)}" {canEdit} {resolveRef} {navigate}
    onOpen={() => preview && open(preview)}
    onMove={movePreview}
    onClose={(moved) => {
      if (moved) focusRow(previewId);
      previewId = null;
    }}
    onTogglePin={() => preview && togglePin(preview)}
    onStatus={(s) => preview && setStatus(preview, s)}
  />
{/if}

{#if movePage}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div
    class="fixed inset-0 z-[100] bg-black/25 flex items-start justify-center pt-[14dvh] px-2"
    onclick={(e) => { if (e.target === e.currentTarget) movePage = null; }}
    onkeydown={(e) => { if (e.key === "Escape") movePage = null; }}
  >
    <div
      class="w-full sm:max-w-[420px] bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-[0_16px_48px_rgba(0,0,0,0.28)]"
      role="dialog"
      aria-modal="true"
      aria-label="Move page to folder"
      tabindex="-1"
    >
      <div class="flex items-center gap-3 px-4 py-3 border-b border-[var(--border)]">
        <FolderInput size={16} class="shrink-0 text-[var(--accent)]" />
        <div class="flex-1 min-w-0">
          <h2 class="text-body-lg font-semibold text-[var(--text)]">Move to folder</h2>
          <p class="text-caption text-[var(--text-faint)] truncate">{movePage.title}</p>
        </div>
        <button class="size-7 grid place-items-center rounded-md text-[var(--text-muted)] hover:bg-[var(--bg-subtle)]" aria-label="Close" onclick={() => (movePage = null)}>
          <X size={15} />
        </button>
      </div>
      <div class="px-4 py-4">
        <Select
          options={moveOptions}
          bind:value={moveFolderId}
          onchange={async (o) => {
            const target = movePage;
            if (target && (await moveToFolder(target, o.value as number | null))) movePage = null;
          }}
        />
      </div>
    </div>
  </div>
{/if}

<style>
  /* One column of titles: folder names, page titles, pins and the
     Conventions link all start at --title-x, in every grouping. Chevrons,
     checkboxes and the changed dot share the gutter before it. */
  .list > :global(*) {
    --gutter-x: 1.7rem;
    --gutter-gap: 0.45rem;
    --title-x: calc(var(--gutter-x) + 15px + var(--gutter-gap));
    --gutter-mid: calc(var(--gutter-x) + 7.5px);
  }
  @container (width < 40rem) {
    .list > :global(*) { --gutter-x: 1rem; --gutter-gap: 0.35rem; }
  }
  .group-head, .folder-empty, .page-loading { padding-left: var(--title-x); }
  .fold { left: calc(var(--gutter-mid) - 0.875rem); width: 1.75rem; }
  .group-head {
    background: color-mix(in oklab, var(--bg) 58%, var(--chrome));
  }
  .quick-links, .pins, .quick-links a {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  .quick-links {
    gap: 1rem;
    justify-content: space-between;
    padding-inline: var(--gutter-x) 1.7rem;
    border-bottom: 1px solid var(--border);
  }
  .pins { gap: 1.25rem; overflow-x: auto; scrollbar-width: thin; }
  .quick-links a {
    gap: var(--gutter-gap);
    min-height: max(2.85rem, 44px);
    flex: none;
    color: var(--text);
    font-size: var(--text-body-sm);
    font-weight: 500;
    outline-offset: -2px;
  }
  .pins a { max-width: min(25rem, 100%); }
  .pins :global(svg) { flex: none; color: var(--accent); }
  .pins a.current, .pins a.selected { color: var(--accent); }
  .quick-links .conventions { font-size: var(--text-caption); color: var(--text-muted); }
  @container (width < 40rem) {
    .quick-links { padding-right: 1rem; gap: 0.65rem; }
    .quick-links a { min-height: 44px; }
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
</style>
