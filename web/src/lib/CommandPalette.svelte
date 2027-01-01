<script lang="ts">
  // LIF-159 — command palette. cmd+k / ctrl+k from anywhere.
  //
  // One input that understands what you mean:
  //   "OMN156" / "omn 156" / "OMN-156"  → issue OMN-156, resolved directly
  //   "lif doc 3" / "LIF-DOC-3"         → that page
  //   "156" / "#156"                     → issue #156 probed in EVERY project,
  //                                        the current project's pinned first
  //   "doc 3"                            → page 3 of the current project
  //   (empty)                            → recently viewed, then projects
  //   "board" / "omni board"             → that view, here or in Omni
  //   anything else                      → local search over the selected
  //                                        project's warm read model, merged
  //                                        with client fuzzy over projects,
  //                                        modules and folders, then topped
  //                                        up by server FTS if thin
  //
  // LIF-445: the local pass is synchronous and runs on the keystroke, so a
  // warm project answers before the next frame. The server round trip is
  // debounced and only fires when the in-memory answer is thin (fewer than
  // LOCAL_HIT_SERVER_THRESHOLD issue/page hits) or the project is cold.
  //
  // Mounted once in Layout so the session-cached catalog (projects ×
  // modules × folders) survives route changes. Selection navigates;
  // action commands are a follow-up.

  import {
    listProjects,
    listModules,
    listFolders,
    listPages,
    listPlans,
    listFeatures,
    listMilestones,
    createPage,
    getPage,
    resolveIssue,
    updateIssue,
    search as searchApi,
    type Project,
    type Module,
    type Folder,
    type Plan,
    type IssueAssignee,
    type SearchResult,
  } from "./api";
  import { fuzzyMatch } from "./fuzzy";
  import { mobileNavState } from "./mobileNavState.svelte";
  // 4.0: Features and Milestones, found by name and made on demand.
  import { featureRoute, milestoneRoute } from "./planning/shared/routes";
  import { createFeatureNamed, createMilestoneNamed } from "./planning/shared/create";
  import { FeatureMark, MilestoneMark } from "./planning/shared/marks";
  import { planningInUse } from "./planning/shared/presence.svelte";
  import { projectRole } from "./projectRole.svelte";
  import { currentUser } from "./userState";
  import OpenCountChip from "./OpenCountChip.svelte";
  import { projectViews, settingsViews, workspaceViews, type NamedView } from "./dock/views";
  import { projectViewHits, viewScore } from "./dock/destinations";
  import {
    CURRENT_PROJECT_REF_SCORE,
    EXACT_REF_SCORE,
    LOCAL_HIT_SERVER_THRESHOLD,
    dedupeByKey,
    highlightSegments,
    isStaleSearch,
    localScoreToPaletteScore,
    matchRanges,
    parseRefQuery,
    preserveSelection,
    refIdentifier,
    projectCatalogChanged,
    searchLocalDocsPerKind,
    serverHitsToShow,
    type RefQuery,
  } from "./paletteSearch";
  import {
    cachedProject, getProjectModel, peekProjectModel, refreshProjectModel,
  } from "./sync/readModel.svelte";
  import { toast } from "./toast/toast.svelte";
  import { copyToClipboard } from "./clipboard";
  import { STATUSES, PRIORITIES } from "./issues/grouping";
  import { getRecents, recentRoute } from "./home/recents";
  import { safeLabelColor } from "./labelColors";
  import { commandPaletteState } from "./commandPaletteState.svelte";
  import { shortcutHelpState } from "./shortcutHelpState.svelte";
  import ProjectIcon from "./ProjectIcon.svelte";
  import { CONVENTIONS_TITLE, pageRoute } from "./pages/conventions"; // LIF-524
  import {
    Search, CircleDot, FileText, Layers, FolderClosed, Box,
    Zap, ChevronRight, X, ListChecks, SquarePen, FilePlus, ArrowLeftRight, FolderPlus, ChevronsUpDown,
    CornerDownLeft, ExternalLink, Link, Hash, SignalHigh, Paperclip, MessageSquare,
  } from "lucide-svelte";
  import { tick, untrack } from "svelte";
  import StatusIcon from "./StatusIcon.svelte";
  import PriorityIcon from "./PriorityIcon.svelte";
  import type { PaletteAction, PaletteActionChild } from "./palette";

  let {
    navigate,
    route = "",
    actions = [],
  }: {
    navigate: (path: string) => void;
    /** The current path, from Layout. The palette is mounted once and
     *  outlives every route, so this prop (not the location bar) is the
     *  authoritative answer to "which project am I in". */
    route?: string;
    /** Context-aware actions registered by the current route (via
     *  Layout's "lific:palette" context → DocumentDetail). */
    actions?: PaletteAction[];
  } = $props();

  // ── Open/close + modes ───────────────────────────────
  //
  // root    — navigation search + action list
  // submenu — an action's children (statuses, labels, modules…)
  // prompt  — text input feeding an action (rename)

  // item    — actions on one selected result (Ctrl/⌘ .)
  //
  // A submenu or prompt opened from an item's actions remembers that item
  // as its parent, so Esc steps back one level rather than to the root.

  type RootSnapshot = { query: string; key: string | null; idx: number };
  type ItemMode = { type: "item"; result: PaletteResult; back: RootSnapshot };
  type Mode =
    | { type: "root" }
    | ItemMode
    | { type: "submenu"; action: PaletteAction; parent?: ItemMode }
    | { type: "prompt"; action: PaletteAction; parent?: ItemMode };

  let open = $state(false);
  // Phones get a shorter syntax hint: the overlay is full-screen there and
  // the line has no card to sit in.
  let innerWidth = $state(1024);
  let narrow = $derived(innerWidth < 640);
  // Room for a preview column beside the results.
  let wide = $derived(innerWidth >= 1024);
  let mode = $state<Mode>({ type: "root" });
  let query = $state("");
  let inputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let selectedIdx = $state(0);
  let openingGeneration = 0;

  // ── Scope ────────────────────────────────────────────
  // One chip in the input row narrows the list to a kind. Tab and Shift+Tab
  // cycle it (focus never leaves the modal anyway), and the empty-input
  // hint names the key so the model is discoverable.
  type Scope = "all" | "issue" | "page" | "plan" | "project" | "action";
  const SCOPES: Array<{ id: Scope; label: string }> = [
    { id: "all", label: "All" },
    { id: "issue", label: "Issues" },
    { id: "page", label: "Pages" },
    { id: "plan", label: "Plans" },
    { id: "project", label: "Projects" },
    { id: "action", label: "Actions" },
  ];
  let scope = $state<Scope>("all");
  let scopeLabel = $derived(SCOPES.find((s) => s.id === scope)?.label ?? "All");

  function cycleScope(step: 1 | -1) {
    const at = SCOPES.findIndex((s) => s.id === scope);
    scope = SCOPES[(at + step + SCOPES.length) % SCOPES.length].id;
    selectedIdx = 0;
    runSearch(query);
    inputEl?.focus();
  }

  /** Only issue and page hits come from the server. */
  function scopeWantsServer(): boolean {
    return scope === "all" || scope === "issue" || scope === "page";
  }

  // Reopening soon after closing picks up where you left off: same query,
  // scope and row, with the query selected so typing starts afresh.
  const RESTORE_WINDOW_MS = 60_000;
  type Session = RootSnapshot & { scope: Scope; at: number };
  let lastSession: Session | null = null;

  /** The root list's state, even from inside an item's action list. */
  function rootSnapshot(): RootSnapshot {
    if (mode.type === "item") return mode.back;
    if ((mode.type === "submenu" || mode.type === "prompt") && mode.parent) return mode.parent.back;
    if (mode.type !== "root") return { query: "", key: null, idx: 0 };
    const it = flatItems[selectedIdx];
    return { query, key: it ? flatKey(it) : null, idx: selectedIdx };
  }

  // Where focus goes back to when the palette is dismissed (Esc, the close
  // button, the scrim, the toggle chord). A pick navigates or runs an action
  // that may focus something of its own, so it never restores.
  let returnFocus: HTMLElement | null = null;

  async function show() {
    if (!open) {
      const active = document.activeElement;
      returnFocus = active instanceof HTMLElement && active !== document.body ? active : null;
    }
    const generation = ++openingGeneration;
    const restore =
      lastSession && Date.now() - lastSession.at < RESTORE_WINDOW_MS ? lastSession : null;
    open = true;
    commandPaletteState.open = true;
    cancelSearch();
    mode = { type: "root" };
    query = restore?.query ?? "";
    scope = restore?.scope ?? "all";
    selectedIdx = 0;
    await tick();
    if (generation !== openingGeneration || !open) return;
    inputEl?.focus();
    if (query) inputEl?.select();
    // The project switcher only needs projects. Module and folder metadata
    // can finish loading after the palette becomes usable.
    await ensureProjects();
    if (generation === openingGeneration && open && mode.type === "root") {
      runSearch(query);
      if (restore) restoreSelection(restore);
    }
    void ensureCatalog();
  }

  function hide(restoreFocus = false) {
    if (open) lastSession = { ...rootSnapshot(), scope, at: Date.now() };
    openingGeneration++;
    open = false;
    commandPaletteState.open = false;
    // A response that lands after the palette closes must not repopulate it.
    cancelSearch();
    mode = { type: "root" };
    const target = restoreFocus ? returnFocus : null;
    returnFocus = null;
    if (target) {
      // Once the overlay is gone focus has fallen to <body>; put it back on
      // the launcher or row that opened the palette, if it still exists.
      void tick().then(() => {
        const active = document.activeElement;
        if (target.isConnected && (!active || active === document.body || !active.isConnected)) {
          target.focus({ preventScroll: true });
        }
      });
    }
  }

  // LIF-192: let the sidebar's "Jump to…" button summon the palette.
  export function openPalette() {
    void show();
  }

  /** Esc / backspace-on-empty: submenu/prompt step back; root closes. */
  function stepBack() {
    if (mode.type === "root") {
      hide(true);
      return;
    }
    if ((mode.type === "submenu" || mode.type === "prompt") && mode.parent) {
      mode = mode.parent;
      query = "";
      selectedIdx = 0;
      inputEl?.focus();
      return;
    }
    const back = mode.type === "item" ? mode.back : null;
    mode = { type: "root" };
    query = back?.query ?? "";
    runSearch(query);
    if (back) restoreSelection(back);
    inputEl?.focus();
  }

  /** Put the cursor back on the row it was on, once the list is rebuilt. */
  function restoreSelection(snap: RootSnapshot) {
    selectedIdx = preserveSelection(snap.key, flatItems.map(flatKey), snap.idx);
    cursorMoved = selectedIdx > 0;
    scrollSelectedIntoView();
  }

  function enterAction(a: PaletteAction) {
    if (a.run) {
      hide();
      a.run();
      return;
    }
    const parent = mode.type === "item" ? mode : undefined;
    if (a.children) {
      cancelSearch(); // a nav response must not land on top of the submenu
      mode = { type: "submenu", action: a, parent };
      query = "";
      selectedIdx = 0;
      inputEl?.focus();
      return;
    }
    if (a.prompt) {
      cancelSearch();
      mode = { type: "prompt", action: a, parent };
      query = a.prompt.initial ?? "";
      selectedIdx = 0;
      tick().then(() => inputEl?.select());
    }
  }

  function onWindowKeydown(e: KeyboardEvent) {
    // cmd/ctrl+K and cmd/ctrl+P both summon the palette (P overrides
    // the browser print dialog — jumping beats printing). LIF-245: don't
    // summon it on top of the shortcut help overlay — that one owns Esc
    // via its own listener and the two stacking would just be confusing.
    if ((e.metaKey || e.ctrlKey) && ["k", "p"].includes(e.key.toLowerCase())) {
      if (shortcutHelpState.open || mobileNavState.open) return;
      e.preventDefault();
      if (open) hide(true);
      else void show();
      return;
    }
    if (!open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      stepBack();
      return;
    }
    // The palette is modal. The input owns Tab (it cycles the scope); from
    // the scope chip or the close button, Tab returns to the input rather
    // than walking into the page behind the scrim.
    if (e.key === "Tab" && e.target !== inputEl) {
      e.preventDefault();
      inputEl?.focus();
    }
  }

  // A software keyboard shrinks the visual viewport but not the layout
  // viewport that `position: fixed` follows, so the bottom of the results
  // would sit under the keys. While open, pin the overlay to what is
  // actually visible. Pinch zoom also shrinks it; leave that alone.
  let visibleBox = $state<{ top: number; height: number } | null>(null);
  $effect(() => {
    if (!open) return;
    const vv = window.visualViewport;
    if (!vv) return;
    const sync = () => {
      const keyboard = Math.abs(vv.scale - 1) < 0.01 && vv.height < window.innerHeight - 1;
      visibleBox = keyboard ? { top: Math.round(vv.offsetTop), height: Math.round(vv.height) } : null;
    };
    sync();
    vv.addEventListener("resize", sync);
    vv.addEventListener("scroll", sync);
    return () => {
      vv.removeEventListener("resize", sync);
      vv.removeEventListener("scroll", sync);
      visibleBox = null;
    };
  });

  // ── Catalog: projects × (modules, folders), session-cached ──

  type Catalog = {
    projects: Project[];
    modules: Array<Module & { projectIdent: string }>;
    folders: Array<Folder & { projectIdent: string }>;
    plans: Array<Plan & { projectIdent: string }>;
    /** Features and open Milestones of every visible project: one
     *  cross-project read each, whatever the project count. */
    planning: Array<{
      kind: "feature" | "milestone";
      emoji?: string | null;
      id: number;
      identifier: string;
      title: string;
      projectIdent: string;
    }>;
  };
  let catalog = $state<Catalog>({ projects: [], modules: [], folders: [], plans: [], planning: [] });
  let catalogAt = 0;
  let projectsAt = 0;
  const CATALOG_TTL = 60_000;
  let catalogLoad: Promise<void> | null = null;
  let projectsLoad: Promise<Project[] | null> | null = null;
  let catalogGeneration = 0;

  function ensureProjects(): Promise<Project[] | null> {
    if (Date.now() - projectsAt < CATALOG_TTL) return Promise.resolve(catalog.projects);
    if (projectsLoad) return projectsLoad;

    projectsLoad = listProjects()
      .then((response) => {
        if (!response.ok) return null;
        const projectsChanged = projectCatalogChanged(catalog.projects, response.data);
        catalog = projectsChanged
          ? { projects: response.data, modules: [], folders: [], plans: [], planning: [] }
          : { ...catalog, projects: response.data };
        if (projectsChanged) {
          catalogAt = 0;
          catalogGeneration += 1;
        }
        projectsAt = Date.now();
        return response.data;
      })
      .finally(() => {
        projectsLoad = null;
      });
    return projectsLoad;
  }

  async function ensureCatalog(): Promise<void> {
    if (Date.now() - catalogAt < CATALOG_TTL) return;
    if (catalogLoad) return catalogLoad;
    let loadedGeneration: number | null = null;
    catalogLoad = (async () => {
      const projects = await ensureProjects();
      if (!projects) return;
      const generation = catalogGeneration;
      loadedGeneration = generation;
      const modules: Catalog["modules"] = [];
      const folders: Catalog["folders"] = [];
      const plans: Catalog["plans"] = [];
      const identOf = new Map(projects.map((p) => [p.id, p.identifier]));
      const planningLoad = Promise.all([listFeatures({ limit: 500 }), listMilestones({ limit: 500 })]);
      // Bound the fanout: three requests per project, four projects per batch.
      for (let start = 0; start < projects.length; start += 4) {
        if (!open || generation !== catalogGeneration) return;
        const batch = await Promise.all(
          projects.slice(start, start + 4).map(async (project) => {
            const [mods, flds, plns] = await Promise.all([
              listModules(project.id),
              listFolders(project.id),
              listPlans(project.id, undefined, 50),
            ]);
            return { project, mods, flds, plns };
          }),
        );
        for (const { project, mods, flds, plns } of batch) {
          if (plns.ok) plans.push(...plns.data
            .filter((plan) => plan.status !== "archived")
            .map((plan) => ({ ...plan, projectIdent: project.identifier })));
          if (mods.ok) modules.push(...mods.data.map((mod) => ({
            ...mod, projectIdent: project.identifier,
          })));
          if (flds.ok) folders.push(...flds.data.map((folder) => ({
            ...folder, projectIdent: project.identifier,
          })));
        }
      }
      const [features, milestones] = await planningLoad;
      const planning: Catalog["planning"] = [
        ...(features.ok ? features.data.filter((f) => f.status !== "archived").map((f) => ({ ...f, kind: "feature" as const })) : []),
        ...(milestones.ok
          ? milestones.data
              .filter((m) => m.status === "planned" || m.status === "active")
              .map((m) => ({ ...m, kind: "milestone" as const }))
          : []),
      ].flatMap((r) => {
        const projectIdent = identOf.get(r.project_id);
        return projectIdent
          ? [{ kind: r.kind, id: r.id, identifier: r.identifier, title: r.title, projectIdent, emoji: r.kind === "feature" ? r.emoji : null }]
          : [];
      });
      if (generation !== catalogGeneration) return;
      catalog = { projects, modules, folders, plans, planning };
      catalogAt = Date.now();
      // A scoped empty query lists catalog rows (projects, plans), so it too
      // needs a refresh once the catalog lands.
      if (open && mode.type === "root" && (query.trim() || scope !== "all")) {
        refreshCatalogSearch();
      }
    })().finally(() => {
      catalogLoad = null;
      if (open && loadedGeneration !== null && loadedGeneration !== catalogGeneration) {
        void ensureCatalog();
      }
    });
    return catalogLoad;
  }

  // ── Results ──────────────────────────────────────────

  type PaletteResult = {
    kind:
      | "issue" | "page" | "plan" | "feature" | "milestone" | "project" | "module" | "folder"
      | "comment" | "attachment";
    title: string;
    /** For a comment or file, the issue or page it belongs to. */
    identifier?: string;
    /** Several files can share a name and an issue, so their id tells them apart. */
    fileId?: number;
    /** Owning project's name, shown as the row's muted right column. */
    project?: string;
    /** Server FTS snippet with `**match**` markers: why a server hit matched. */
    snippet?: string;
    emoji?: string | null;
    /** Issue status, when known, drawn as the row's icon. */
    status?: string;
    /** Issue priority, when known, drawn as a small trailing icon. */
    priority?: string;
    route: string;
    score: number;
    remote?: boolean;
    /** Server hit that contains only some of the query's words. */
    partial?: boolean;
    /** A recently viewed item, listed in its own group on an empty query. */
    recent?: boolean;
  };

  /** Title runs with the query's matched characters marked. A reference
   *  query ("34") names an identifier, so it marks nothing in titles. */
  function titleSegments(title: string) {
    const q = query.trim();
    if (!q || (mode.type === "root" && parseRefQuery(q))) {
      return [{ text: title, hit: false }];
    }
    return highlightSegments(title, matchRanges(q, title));
  }

  type SnippetSegment = { text: string; highlighted: boolean };

  /** Split paired FTS `**match**` markers without interpreting any HTML. */
  function snippetSegments(snippet: string): SnippetSegment[] {
    const segments: SnippetSegment[] = [];
    let cursor = 0;

    while (cursor < snippet.length) {
      const start = snippet.indexOf("**", cursor);
      if (start === -1) {
        segments.push({ text: snippet.slice(cursor), highlighted: false });
        break;
      }

      const end = snippet.indexOf("**", start + 2);
      if (end === -1) {
        // An unmatched trailing marker is content, not formatting.
        segments.push({ text: snippet.slice(cursor), highlighted: false });
        break;
      }

      if (start > cursor) {
        segments.push({ text: snippet.slice(cursor, start), highlighted: false });
      }
      if (end > start + 2) {
        segments.push({ text: snippet.slice(start + 2, end), highlighted: true });
      }
      cursor = end + 2;
    }

    return segments;
  }

  const GROUP_ORDER: PaletteResult["kind"][] = [
    "issue", "page", "plan", "feature", "milestone", "project", "module", "folder",
    "comment", "attachment",
  ];
  const GROUP_LABEL: Record<PaletteResult["kind"], string> = {
    issue: "Issues",
    page: "Pages",
    plan: "Plans",
    feature: "Features",
    milestone: "Milestones",
    project: "Projects",
    module: "Modules",
    folder: "Folders",
    comment: "Comments",
    attachment: "Files",
  };
  const GROUP_CAP = 8;

  let results = $state<PaletteResult[]>([]);
  let searching = $state(false);
  /** The last server search failed, so an empty list proves nothing. */
  let searchFailed = $state(false);
  let searchGen = 0;

  // Universal actions, available from every view. The first three are the
  // empty palette's "what next": they stand in for the old wall of projects.
  let globalActions = $derived.by<PaletteAction[]>(() => {
    const here = activeProject();
    const projectChildren = (go: (p: Project) => void): (() => PaletteActionChild[]) =>
      () => catalog.projects.map((p) => ({
        title: p.name,
        emoji: p.emoji ?? "",
        hint: p.identifier,
        run: () => go(p),
      }));
    // Pages are found by typing. Conventions, and Features and Milestones
    // where a project uses them, are also listed before anything is typed.
    const listed = (slug: string) =>
      slug === "conventions" ||
      ((slug === "features" || slug === "milestones") && !!here && planningInUse(here.id));
    const pages = projectViews.map((view): PaletteAction & { view: NamedView } => ({
      ...(here
        ? openView(view, here)
        : {
            id: viewCommand(view).id,
            title: `${viewCommand(view).title}…`,
            children: projectChildren((p) => navigate(`/${p.identifier}/${view.slug}`)),
          }),
      view,
      onlyWhenTyped: !listed(view.slug),
    }));
    const placed = ["features", "milestones", "conventions"];
    const pagesIn = (slugs: string[]) => pages.filter((a) => slugs.includes(a.view.slug));
    const otherPages = pages.filter((a) => !placed.includes(a.view.slug));
    const workspace = [...workspaceViews, ...settingsViews($currentUser?.is_admin === true)].map(
      (view): PaletteAction => ({
        ...viewCommand(view),
        view,
        path: view.path,
        onlyWhenTyped: true,
        run: () => navigate(view.path),
      }),
    );
    return [
      here
        ? {
            id: "new-issue",
            title: "New issue",
            hint: here.name,
            run: () => navigate(`/${here.identifier}/issues/new`),
          }
        : {
            id: "new-issue",
            title: "New issue…",
            children: projectChildren((p) => navigate(`/${p.identifier}/issues/new`)),
          },
      here
        ? {
            id: "new-page",
            title: "New page…",
            hint: here.name,
            prompt: {
              placeholder: `New page title in ${here.name}`,
              submit: (title: string) => void createPageIn(here, title),
            },
          }
        : {
            id: "new-page",
            title: "New page…",
            children: projectChildren((p) => navigate(`/${p.identifier}/pages`)),
          },
      {
        id: "switch-project",
        title: "Switch project…",
        hint: here?.name,
        children: () => catalog.projects.map((p) => ({
          title: p.name,
          emoji: p.emoji ?? "",
          hint: p.id === here?.id ? "current" : p.identifier,
          run: () => navigate(`/${p.identifier}/overview`),
        })),
      },
      ...planningActions(here),
      ...pagesIn(["features", "milestones"]),
      {
        id: "new-project",
        title: "New project",
        run: () => navigate("/projects/new"),
      },
      ...pagesIn(["conventions"]),
      ...(here ? [...otherPages, ...workspace] : [...workspace, ...otherPages]),
    ];
  });

  /** Opens one of a project's pages. */
  function openView(view: NamedView, project: Project): PaletteAction {
    const path = `/${project.identifier}/${view.slug}`;
    const { id, title } = viewCommand(view);
    return { id, title, hint: project.name, view, path, run: () => navigate(path) };
  }

  function viewCommand(view: NamedView): { id: string; title: string } {
    return view.slug === "conventions"
      ? { id: "open-conventions", title: "Open conventions" }
      : { id: `go-${view.slug}`, title: `Go to ${view.label}` };
  }

  /** New Features and Milestones on demand (4.0): reachable even in a
   *  project that has neither, once you type for them. They start from a
   *  name; the rest is set on the record's page. */
  function planningActions(here: Project | null): PaletteAction[] {
    // The role store describes the active project once loaded; until then
    // it fails open like every other gate, and the server still decides.
    if (!here || (projectRole.projectId === here.id && !projectRole.canEdit)) return [];
    return [
      {
        id: "new-feature",
        title: "New feature…",
        hint: here.name,
        onlyWhenTyped: true,
        prompt: {
          placeholder: `Name a feature in ${here.name}, e.g. Refunds`,
          submit: (title: string) => void createPlanningIn("feature", here, title),
        },
      },
      {
        id: "new-milestone",
        title: "New milestone…",
        hint: here.name,
        onlyWhenTyped: true,
        prompt: {
          placeholder: `Name a milestone in ${here.name}, e.g. Refunds pilot`,
          submit: (title: string) => void createPlanningIn("milestone", here, title),
        },
      },
    ];
  }

  async function createPlanningIn(kind: "feature" | "milestone", project: Project, title: string) {
    if (!title.trim()) return;
    const res = kind === "feature"
      ? await createFeatureNamed(project, title)
      : await createMilestoneNamed(project, title);
    if (!res.ok) {
      toast(`Couldn't create the ${kind}: ${res.error}`, { kind: "error" });
      return;
    }
    catalogAt = 0;
    if (res.route) navigate(res.route);
  }

  async function createPageIn(project: Project, title: string) {
    const res = await createPage({ project_id: project.id, title });
    if (!res.ok) {
      toast(`Couldn't create the page: ${res.error}`, { kind: "error" });
      return;
    }
    refreshProjectModel(project.id);
    navigate(`/${project.identifier}/pages/${res.data.id}`);
  }

  const ACTION_ICONS: Record<string, typeof Zap> = {
    "new-issue": SquarePen,
    "new-page": FilePlus,
    "switch-project": ArrowLeftRight,
    "new-project": FolderPlus,
    "new-feature": FeatureMark,
    "new-milestone": MilestoneMark,
    "item-open": CornerDownLeft,
    "item-new-tab": ExternalLink,
    "item-copy-link": Link,
    "item-copy-id": Hash,
    "item-status": CircleDot,
    "item-priority": SignalHigh,
  };

  // Context actions (registered by the current route) list first: on a
  // detail page they're the more likely intent.
  let allActions = $derived([...actions, ...globalActions]);

  // Actions matched against the query (root mode only). Empty query
  // lists them all.
  let actionHits = $derived.by(() => {
    if (mode.type !== "root" || (scope !== "all" && scope !== "action")) {
      return [] as PaletteAction[];
    }
    const q = query.trim();
    if (!q) return allActions.filter((a) => !a.onlyWhenTyped);
    // A reference is navigation. Actions list above results, so letting
    // one fuzzy-match "34" would bury the issue it names.
    if (parseRefQuery(q)) return [] as PaletteAction[];
    const scored = allActions.map((a) => ({
      a,
      score: a.view ? viewScore(q, a.view) : (fuzzyMatch(q, a.title)?.score ?? 0),
    }));
    const here = activeProject()?.id;
    for (const { project, view, score } of projectViewHits(q, catalog.projects, projectViews)) {
      const a = openView(view, project);
      scored.push({ a: project.id === here ? a : { ...a, id: `${a.id}:${project.id}` }, score });
    }
    return dedupeByKey(
      scored.filter((x) => x.score >= 0.3).sort((x, y) => y.score - x.score).map((x) => x.a),
      (a) => a.id,
    );
  });

  /** Results that outrank the pages a query names: a record of the current
   *  project (of any, outside one) titled exactly that, or such a project. */
  let exactHits = $derived.by(() => {
    if (scope !== "all" || !actionHits.some((a) => a.view)) return [] as PaletteResult[];
    const q = query.trim().toLowerCase();
    const here = activeProject()?.identifier;
    return results.filter((r) => {
      if (r.recent || !EXACT_KINDS.has(r.kind)) return false;
      if (r.title.trim().toLowerCase() !== q && r.identifier?.toLowerCase() !== q) return false;
      // Every project has a page by this name, and the command opens it.
      if (r.kind === "page" && r.title === CONVENTIONS_TITLE) return false;
      return r.kind === "project" || !here || r.route.startsWith(`/${here}/`);
    });
  });
  const EXACT_KINDS = new Set<PaletteResult["kind"]>([
    "issue", "page", "plan", "feature", "milestone", "project",
  ]);

  // Submenu children filtered by the query.
  let childHits = $derived.by(() => {
    if (mode.type !== "submenu") return [] as PaletteActionChild[];
    const all = mode.action.children?.() ?? [];
    const q = query.trim();
    if (!q) return all;
    return all.filter((c) => (fuzzyMatch(q, c.title)?.score ?? 0) >= 0.3);
  });

  // A page already offered as a command is not listed a second time.
  let commandPaths = $derived(new Set(actionHits.map((a) => a.path)));

  // Groups order by their strongest hit, not a fixed sequence — typing
  // a project name must surface Projects above a pile of FTS issue
  // matches (especially on detail pages, where Actions already sit on
  // top). GROUP_ORDER only breaks ties.
  let grouped = $derived.by(() => {
    const groups = [false, true].flatMap((remote) => {
      const section = GROUP_ORDER.map((kind, gi) => {
        const rs = results.filter(
          (r) =>
            !r.recent && r.kind === kind && Boolean(r.remote) === remote &&
            !exactHits.includes(r) && !(scope === "all" && commandPaths.has(r.route)),
        );
        return { kind, gi, rs, remote, best: rs.reduce((m, r) => Math.max(m, r.score), 0) };
      }).filter((g) => g.rs.length > 0);
      return section.sort((a, b) => b.best - a.best || a.gi - b.gi);
    });
    return groups.map((g) => ({
      label: g.remote
        ? g.rs.some((r) => r.partial)
          ? `${GROUP_LABEL[g.kind]} (server, partial matches)`
          : `${GROUP_LABEL[g.kind]} (server)`
        : GROUP_LABEL[g.kind],
      rs: g.rs,
    }));
  });

  type Section = { label: string; entries: Array<{ it: FlatItem; flatIdx: number }> };

  /** Everything the list shows, in display order, each row numbered in the
   *  flat keyboard order. An empty query leads with recents and follows
   *  with actions; a typed one leads with the actions it matched. */
  let sections = $derived.by<Section[]>(() => {
    const raw: Array<{ label: string; items: FlatItem[] }> = [];
    if (mode.type === "submenu") {
      raw.push({ label: "", items: childHits.map((c) => ({ t: "child" as const, c })) });
    } else if (mode.type === "item") {
      raw.push({ label: "", items: itemHits.map((a) => ({ t: "action" as const, a })) });
    } else if (mode.type === "root") {
      const actionSection = {
        label: "Actions",
        items: actionHits.map((a) => ({ t: "action" as const, a })),
      };
      // A comment is part of its issue or page.
      const inScope = (r: PaletteResult) =>
        scope === "all" || r.kind === scope ||
        (r.kind === "comment" && r.route.split("/")[2] === `${scope}s`);
      const recent = results.filter((r) => r.recent && inScope(r));
      if (!query.trim()) {
        raw.push({ label: "Recent", items: recent.map((r) => ({ t: "nav" as const, r })) });
      }
      for (const kind of GROUP_ORDER) {
        raw.push({
          label: GROUP_LABEL[kind],
          items: exactHits.filter((r) => r.kind === kind).map((r) => ({ t: "nav" as const, r })),
        });
      }
      raw.push(actionSection);
      for (const g of grouped) {
        raw.push({
          label: g.label,
          items: g.rs.filter(inScope).map((r) => ({ t: "nav" as const, r })),
        });
      }
    }
    let flatIdx = 0;
    return raw
      .filter((sec) => sec.items.length > 0)
      .map((sec) => ({
        label: sec.label,
        entries: sec.items.map((it) => ({ it, flatIdx: flatIdx++ })),
      }));
  });

  function projectName(ident: string): string {
    return projectByIdent(ident)?.name ?? ident;
  }

  function projectByIdent(ident: string): Project | undefined {
    return catalog.projects.find(
      (p) => p.identifier.toLowerCase() === ident.toLowerCase(),
    );
  }

  /** The project a reference points into. An unqualified one ("34",
   *  "doc 3") means the project you are in. */
  function refProject(ref: RefQuery): Project | null {
    return ref.project === null ? activeProject() : (projectByIdent(ref.project) ?? null);
  }

  /** Unqualified references into the current project are pinned above
   *  everything; any other exact reference ranks as before. */
  function refScore(ref: RefQuery, project: Project): number {
    return ref.project === null && project.id === activeProject()?.id
      ? CURRENT_PROJECT_REF_SCORE
      : EXACT_REF_SCORE;
  }

  function issueResult(
    project: Project,
    issue: { title: string; identifier: string; status: string; priority?: string },
    score: number,
  ): PaletteResult {
    return {
      kind: "issue",
      title: issue.title,
      identifier: issue.identifier,
      project: project.name,
      status: issue.status,
      priority: issue.priority,
      route: `/${project.identifier}/issues/${issue.identifier}`,
      score,
    };
  }

  /** Resolve a reference from a warm replica, without a network call, so
   *  "34" lands on the current project's issue in the same frame. Only
   *  peeks: a lookup must not register a replica for an unopened project. */
  function modelRefHit(project: Project, ref: RefQuery, score: number): PaletteResult | null {
    const model = peekProjectModel(project.id);
    if (model?.status !== "ready") return null;
    const want = refIdentifier(project.identifier, ref).toLowerCase();
    if (ref.kind === "issue") {
      const row = model.issueList.find((r) => r.identifier.toLowerCase() === want);
      return row ? issueResult(project, row, score) : null;
    }
    const page = model.pageList.find((r) => r.identifier.toLowerCase() === want);
    return page
      ? {
          kind: "page",
          title: page.title,
          identifier: page.identifier,
          project: project.name,
          route: pageRoute(project.identifier, page),
          score,
        }
      : null;
  }

  /** The synchronous half of the reference fast path. */
  function localRefHits(q: string): PaletteResult[] {
    const ref = parseRefQuery(q);
    if (!ref) return [];
    const project = refProject(ref);
    if (!project) return [];
    const hit = modelRefHit(project, ref, refScore(ref, project));
    return hit ? [hit] : [];
  }

  /** Identifier fast-paths. Returns results for exact-shape queries. */
  async function identifierHits(q: string): Promise<PaletteResult[]> {
    const ref = parseRefQuery(q);
    if (!ref) return [];

    // PROJ-DOC-n / "proj doc n" / "doc n" → page
    if (ref.kind === "page") {
      const project = refProject(ref);
      if (!project) return [];
      const res = await listPages(project.id);
      if (!res.ok) return [];
      const page = res.data.find((p) => p.sequence === ref.n);
      return page
        ? [{
            kind: "page",
            title: page.title,
            identifier: page.identifier,
            project: project.name,
            route: pageRoute(project.identifier, page),
            score: refScore(ref, project),
          }]
        : [];
    }

    // PROJ-n / "proj n" / "PROJn" → issue
    if (ref.project !== null) {
      const project = projectByIdent(ref.project);
      if (!project) return [];
      const res = await resolveIssue(refIdentifier(project.identifier, ref));
      return res.ok ? [issueResult(project, res.data, EXACT_REF_SCORE)] : [];
    }

    // Bare number → probe every project for issue #n. The current project
    // leads (and scores above the rest), so Enter means "#n here".
    const current = activeProject();
    const others = catalog.projects.filter((p) => p.id !== current?.id);
    const probes = await Promise.all(
      (current ? [current, ...others] : others).map(async (p) => {
        const res = await resolveIssue(refIdentifier(p.identifier, ref));
        return res.ok ? issueResult(p, res.data, refScore(ref, p)) : null;
      }),
    );
    return probes.filter((h): h is PaletteResult => h !== null);
  }

  /** Client fuzzy over the cached catalog (projects/modules/folders). */
  function catalogHits(q: string): PaletteResult[] {
    const hits: PaletteResult[] = [];
    const ql = q.toLowerCase();
    for (const p of catalog.projects) {
      const m =
        fuzzyMatch(q, p.name) ??
        fuzzyMatch(q, p.identifier);
      if (m && m.score >= 0.3) {
        // Exact or prefix project matches outrank FTS text hits: typing
        // a project's name means "take me there", and Enter should land
        // on its issue list (the project's default view).
        let score = m.score;
        if (p.identifier.toLowerCase() === ql || p.name.toLowerCase() === ql) {
          score = 2.6;
        } else if (
          p.name.toLowerCase().startsWith(ql) ||
          p.identifier.toLowerCase().startsWith(ql)
        ) {
          score = Math.max(score, 2.2);
        }
        hits.push({
          kind: "project",
          title: p.name,
          identifier: p.identifier,
          emoji: p.emoji,
          route: `/${p.identifier}/overview`,
          score,
        });
      }
    }
    for (const mod of catalog.modules) {
      const m = fuzzyMatch(q, mod.name);
      if (m && m.score >= 0.3) {
        hits.push({
          kind: "module",
          title: mod.name,
          project: projectName(mod.projectIdent),
          emoji: mod.emoji,
          route: `/${mod.projectIdent}/modules/${mod.id}`,
          score: m.score,
        });
      }
    }
    for (const plan of catalog.plans) {
      const m = fuzzyMatch(q, plan.title);
      if (m && m.score >= 0.3) {
        hits.push({
          kind: "plan",
          title: plan.title,
          identifier: plan.identifier,
          project: projectName(plan.projectIdent),
          route: `/${plan.projectIdent}/plans/${plan.id}`,
          score: m.score,
        });
      }
    }
    for (const r of catalog.planning) {
      const m = fuzzyMatch(q, r.title);
      const exact = r.identifier.toLowerCase() === q.trim().toLowerCase();
      if (exact || (m && m.score >= 0.3)) {
        hits.push({
          kind: r.kind,
          title: r.title,
          identifier: r.identifier,
          emoji: r.emoji,
          project: projectName(r.projectIdent),
          route: r.kind === "feature"
            ? featureRoute(r.projectIdent, r.identifier)
            : milestoneRoute(r.projectIdent, r.identifier),
          score: exact ? EXACT_REF_SCORE : m!.score,
        });
      }
    }
    for (const f of catalog.folders) {
      const m = fuzzyMatch(q, f.name);
      if (m && m.score >= 0.3) {
        hits.push({
          kind: "folder",
          title: f.name,
          project: projectName(f.projectIdent),
          route: `/${f.projectIdent}/pages`,
          score: m.score,
        });
      }
    }
    return hits;
  }

  // ── Local pass (LIF-445) ─────────────────────────────
  //
  // Which project's read model we search is derived reactively from the
  // `route` prop, so navigating out from under an open palette both cancels
  // the in-flight request and re-runs the local pass against the new
  // project — rather than merging project A's local rows with project B's
  // server rows.

  let activeProjectIdent = $derived(
    route.match(/^\/([A-Za-z][A-Za-z0-9_-]*)\//)?.[1] ?? null,
  );

  function activeProject(): Project | null {
    const ident = activeProjectIdent;
    if (!ident) return null;
    return projectByIdent(ident) ?? cachedProject(ident);
  }

  /** The example reference names a project you know: the one you are in,
   *  or outside one, the first you can open. */
  let hintPrefix = $derived((activeProject() ?? catalog.projects[0])?.identifier);

  /** Issue + page hits from the selected project's read model, but only when
   *  it is `ready`. A loading or cold model has nothing to say, and guessing
   *  from a half-filled replica would rank worse than the server. */
  function localHits(q: string): PaletteResult[] {
    const project = activeProject();
    if (!project) return [];
    const model = getProjectModel(project.id);
    if (model.status !== "ready") return [];

    // Per kind, not a shared budget: pages must not be crowded out by a
    // project whose issues all match.
    const docs = [...model.issueList, ...model.pageList];
    return searchLocalDocsPerKind(q, docs, GROUP_CAP).map(({ doc, score }) => ({
      kind: doc.kind,
      title: doc.title,
      identifier: doc.identifier,
      project: project.name,
      status: doc.kind === "issue" ? doc.status : undefined,
      priority: doc.kind === "issue" ? doc.priority : undefined,
      route:
        doc.kind === "page"
          ? pageRoute(project.identifier, doc)
          : `/${project.identifier}/issues/${doc.identifier}`,
      score: localScoreToPaletteScore(score),
    }));
  }

  /** Stable identity for a result row, matching the `{#each}` key. */
  function resultKey(r: PaletteResult): string {
    return r.fileId ? `file:${r.fileId}` : r.route + (r.identifier ?? r.title);
  }

  function flatKey(it: FlatItem): string {
    if (it.t === "action") return `a:${it.a.id}`;
    if (it.t === "child") return `c:${it.c.title}`;
    return `n:${resultKey(it.r)}`;
  }

  /** Sort, cap per group, and publish. */
  function publish(merged: PaletteResult[], keepSelection: boolean) {
    const previousKey = keepSelection
      ? (flatItems[selectedIdx] ? flatKey(flatItems[selectedIdx]) : null)
      : null;
    const previousIdx = selectedIdx;

    merged.sort((a, b) => b.score - a.score);
    // Sort THEN dedupe: the identifier fast path and the read model both
    // answer "LIF-445" with the same row, and the higher-scoring exact
    // reference is the one worth keeping. Two rows sharing a `{#each}` key
    // is a Svelte runtime error, so this is not optional.
    const unique = dedupeByKey(merged, resultKey);

    const counts = new Map<string, number>();
    results = unique.filter((r) => {
      const c = counts.get(r.kind) ?? 0;
      if (c >= GROUP_CAP) return false;
      counts.set(r.kind, c + 1);
      return true;
    });

    // Only a cursor the user moved is worth keeping. An untouched one sits on
    // the top row by default, and a late exact reference belongs there.
    selectedIdx = keepSelection && cursorMoved
      ? preserveSelection(previousKey, flatItems.map(flatKey), previousIdx)
      : 0;
  }

  /** Set by the arrow keys, cleared by every new query. */
  let cursorMoved = false;

  const RECENT_CAP = 5;

  /** What a scope lists before anything is typed: the current project's
   *  latest issues or pages, plans (current project first), or every
   *  project. "All" and "Actions" browse nothing extra. */
  function scopeBrowse(): PaletteResult[] {
    if (scope === "project") {
      return catalog.projects.map((p) => ({
        kind: "project" as const,
        title: p.name,
        identifier: p.identifier,
        emoji: p.emoji,
        route: `/${p.identifier}/overview`,
        score: 1,
      }));
    }
    const here = activeProject();
    if (scope === "plan") {
      const ident = here?.identifier.toLowerCase();
      return [...catalog.plans]
        .sort((a, b) =>
          Number(b.projectIdent.toLowerCase() === ident) -
            Number(a.projectIdent.toLowerCase() === ident) ||
          (a.updated_at < b.updated_at ? 1 : -1))
        .slice(0, GROUP_CAP)
        .map((plan) => ({
          kind: "plan" as const,
          title: plan.title,
          identifier: plan.identifier,
          project: projectName(plan.projectIdent),
          route: `/${plan.projectIdent}/plans/${plan.id}`,
          score: 1,
        }));
    }
    if ((scope !== "issue" && scope !== "page") || !here) return [];
    const model = getProjectModel(here.id);
    if (model.status !== "ready") return [];
    const rows = scope === "issue" ? model.issueList : model.pageList;
    return [...rows]
      .sort((a, b) => (a.updated_at < b.updated_at ? 1 : -1))
      .slice(0, GROUP_CAP)
      .map((row) => ({
        kind: row.kind,
        title: row.title,
        identifier: row.identifier,
        project: here.name,
        status: row.kind === "issue" ? row.status : undefined,
        priority: row.kind === "issue" ? row.priority : undefined,
        route: row.kind === "page"
          ? pageRoute(here.identifier, row)
          : `/${here.identifier}/issues/${row.identifier}`,
        score: 1,
      }));
  }

  /** Recently viewed items for the empty palette, minus the one on screen.
   *  Titles and statuses refresh from a warm replica when there is one, and
   *  an item that replica no longer has is dropped as deleted or moved. */
  function recentResults(): PaletteResult[] {
    const here = route.toLowerCase();
    const known = new Set(catalog.projects.map((p) => p.identifier.toLowerCase()));
    const out: PaletteResult[] = [];
    for (const e of getRecents()) {
      if (out.length >= RECENT_CAP) break;
      const path = recentRoute(e);
      if (path.toLowerCase() === here) continue;
      if (known.size > 0 && !known.has(e.project.toLowerCase())) continue;
      const project = projectByIdent(e.project) ?? cachedProject(e.project);
      const r: PaletteResult = {
        kind: e.type,
        title: e.title,
        identifier: e.identifier,
        project: project?.name ?? e.project,
        route: path,
        score: 1,
        recent: true,
      };
      const model = project ? peekProjectModel(project.id) : null;
      if (model?.status === "ready" && e.type !== "plan") {
        if (e.type === "issue") {
          const want = e.identifier.toLowerCase();
          const row = model.issueList.find((i) => i.identifier.toLowerCase() === want);
          if (!row) continue;
          r.title = row.title;
          r.status = row.status;
          r.priority = row.priority;
        } else {
          const row = model.pages.get(Number(e.routeId));
          if (!row) continue;
          r.title = row.title;
        }
      }
      out.push(r);
    }
    return out;
  }

  // The synchronous half of the last search, replayed when the server half
  // lands so a slow response never drops the local answer.
  let pendingQuery = "";
  let pendingLocal: PaletteResult[] = [];
  let pendingCatalog: PaletteResult[] = [];
  let completedRemote: {
    query: string;
    projectIdent: string | null;
    generation: number;
    results: PaletteResult[];
  } | null = null;
  /** The project the pending local rows were computed from. A response is
   *  only allowed to merge with local rows from the same project. */
  let pendingProjectIdent: string | null = null;

  /** Everything answerable without a network call. Renders immediately. */
  function runLocal(q: string): number {
    const trimmed = q.trim();
    cursorMoved = false;

    // Empty query: jump back to something recent; actions follow.
    if (!trimmed) {
      pendingQuery = "";
      pendingLocal = [];
      pendingCatalog = [];
      pendingProjectIdent = activeProjectIdent;
      // Projects are one "Switch project…" away rather than a wall here,
      // unless a scope asks to browse a kind.
      const recent = recentResults();
      const taken = new Set(recent.map(resultKey));
      results = [...recent, ...scopeBrowse().filter((r) => !taken.has(resultKey(r)))];
      selectedIdx = 0;
      return 0;
    }

    updatePendingHits(trimmed);
    publish([...pendingLocal, ...pendingCatalog], false);
    return pendingLocal.length;
  }

  function updatePendingHits(trimmed: string) {
    pendingQuery = trimmed;
    pendingProjectIdent = activeProjectIdent;
    pendingLocal = [...localRefHits(trimmed), ...localHits(trimmed)];
    pendingCatalog = catalogHits(trimmed);
  }

  /** Rebuild local/catalog hits without restarting an already completed
   *  identifier or FTS request for the same query and project. */
  function refreshCatalogSearch() {
    const trimmed = query.trim();
    if (!trimmed) {
      runLocal(query);
      return;
    }

    updatePendingHits(trimmed);
    const cached = completedRemote;
    const remote =
      cached &&
      cached.query === trimmed &&
      cached.projectIdent === activeProjectIdent &&
      cached.generation === searchGen
        ? cached.results
        : [];
    publish([...remote, ...pendingLocal, ...pendingCatalog], true);
  }

  /** A server hit as a row, or null when it has nowhere to open. Files and
   *  comments open the issue or page they belong to. */
  function serverResult(r: SearchResult, project: Project): PaletteResult | null {
    const base = `/${project.identifier}`;
    const host = r.parent_page_id
      ? `${base}/pages/${r.parent_page_id}`
      : r.identifier ? `${base}/issues/${r.identifier}` : null;
    const row = {
      title: r.title,
      identifier: r.identifier ?? undefined,
      project: project.name,
      snippet: r.snippet || undefined,
      score: 0,
      remote: true,
      partial: r.partial_match === true,
    };
    if (r.result_type === "page") return { ...row, kind: "page", route: `${base}/pages/${r.id}` };
    if (!host) return null;
    if (r.result_type === "comment") {
      // A comment has no title of its own; what it says is the row.
      const said = snippetSegments(r.snippet).map((seg) => seg.text).join("");
      return { ...row, kind: "comment", title: said, snippet: undefined, route: `${host}?comment=${r.id}` };
    }
    if (r.result_type === "attachment") {
      // A name match only repeats the name.
      const repeats = snippetSegments(r.snippet).map((seg) => seg.text).join("") === r.title;
      return { ...row, kind: "attachment", fileId: r.id, snippet: repeats ? undefined : row.snippet, route: host };
    }
    return r.result_type === "issue" ? { ...row, kind: "issue", route: host } : null;
  }

  /** The network half: identifier fast paths always, server FTS only when
   *  the local answer was thin. Both are guarded by `gen` and by the project
   *  they were issued against. */
  async function runRemote(q: string, gen: number, wantFts: boolean) {
    const trimmed = q.trim();
    if (!trimmed) return;
    const issued = { gen, projectIdent: activeProjectIdent };

    searching = true;
    let idHits: PaletteResult[] = [];
    let fts: Awaited<ReturnType<typeof searchApi>> | null = null;
    try {
      [idHits, fts] = await Promise.all([
        identifierHits(trimmed),
        wantFts ? searchApi(trimmed) : Promise.resolve(null),
      ]);
    } finally {
      if (gen === searchGen) searching = false;
    }

    // Superseded by a newer keystroke, a mode change, a close, or a project
    // switch. `searchGen` covers the first three; the project check covers
    // navigating out from under an in-flight request.
    if (isStaleSearch(issued, { gen: searchGen, projectIdent: activeProjectIdent })) {
      return;
    }
    // The local rows must come from the same project as this response, or
    // the merge would splice project A's issues into project B's results.
    if (pendingProjectIdent !== issued.projectIdent || pendingQuery !== trimmed) {
      enterWhenSettled = null;
      return;
    }

    searchFailed = fts?.ok === false;
    const remoteResults: PaletteResult[] = [...idHits];

    if (fts?.ok) {
      // FTS rank is positional — decay the score with position so identifier
      // hits, local hits and strong catalog matches outrank weak FTS tails.
      // A failed request is simply not merged: the local results stand.
      const fresh = serverHitsToShow(fts.data, [
        ...idHits.map((h) => h.identifier),
        ...pendingLocal.map((h) => h.identifier),
      ]);
      fresh.forEach((r, i) => {
        const project = catalog.projects.find((p) => p.id === r.project_id);
        const hit = project ? serverResult(r, project) : null;
        if (hit) remoteResults.push({ ...hit, score: 1 - i * 0.03 });
      });
    }

    completedRemote = {
      query: trimmed,
      projectIdent: issued.projectIdent,
      generation: gen,
      results: remoteResults,
    };
    publish([...remoteResults, ...pendingLocal, ...pendingCatalog], true);

    // Enter pressed while this reference was still resolving: open the top
    // result now that it is the right one.
    if (enterWhenSettled) {
      const { newTab } = enterWhenSettled;
      enterWhenSettled = null;
      const it = flatItems[selectedIdx];
      if (it) pickItem(it, newTab);
    }
  }

  /** Cancel the debounce AND invalidate any response already in flight, so a
   *  stale answer cannot land after the query, mode or project moved on. */
  function cancelSearch() {
    searchGen++;
    if (debounce) {
      clearTimeout(debounce);
      debounce = null;
    }
    flushRemote = null;
    enterWhenSettled = null;
    searching = false;
  }

  // Typing "fic 34⏎" faster than the debounce used to open whatever the
  // local pass had ranked first. For a reference whose answer is still on
  // its way, Enter is remembered and carried out when the answer lands.
  let flushRemote: (() => void) | null = null;
  let enterWhenSettled: { newTab: boolean } | null = null;

  function shouldAwaitReference(): boolean {
    if (mode.type !== "root" || cursorMoved) return false;
    if (!debounce && !searching) return false;
    const ref = parseRefQuery(query);
    if (!ref) return false;
    const current = activeProject();
    // A bare number probes every project even outside one; anything else
    // needs a project to resolve against.
    if (!refProject(ref) && !(ref.kind === "issue" && ref.project === null)) return false;
    const top = flatItems[0];
    if (top?.t === "nav" && top.r.score >= EXACT_REF_SCORE) {
      // Already resolved locally. An unqualified reference inside a project
      // is only settled once that project's own match is on top.
      if (ref.project !== null || !current) return false;
      if (top.r.score >= CURRENT_PROJECT_REF_SCORE) return false;
    }
    return true;
  }

  function runSearch(q: string) {
    cancelSearch();
    const gen = searchGen;
    const local = runLocal(q);
    if (!q.trim() || !scopeWantsServer()) return;
    void runRemote(q, gen, local < LOCAL_HIT_SERVER_THRESHOLD);
  }

  // The route can move under an open palette (a peek panel, a background
  // navigation). When it crosses a project boundary the pending local rows
  // are from the wrong replica, so cancel whatever is in flight and redo the
  // search against the new project instead of letting the two merge.
  $effect(() => {
    const ident = activeProjectIdent;
    if (!open || mode.type !== "root") return;
    if (ident === pendingProjectIdent) return;
    untrack(() => runSearch(query));
  });

  // Local results render on the keystroke; only the server half is debounced.
  let debounce: ReturnType<typeof setTimeout> | null = null;
  function onInput() {
    if (mode.type === "prompt") return; // prompt input isn't a search
    if (mode.type === "submenu" || mode.type === "item") {
      selectedIdx = 0; // childHits and itemHits derive from query directly
      return;
    }
    cancelSearch();
    const gen = searchGen;
    const q = query;
    const local = runLocal(q);
    if (!q.trim() || !scopeWantsServer()) return;
    const fire = () => {
      if (debounce) clearTimeout(debounce);
      debounce = null;
      flushRemote = null;
      void runRemote(q, gen, local < LOCAL_HIT_SERVER_THRESHOLD);
    };
    flushRemote = fire;
    debounce = setTimeout(fire, 120);
  }

  // ── Selection + dispatch ─────────────────────────────

  type FlatItem =
    | { t: "action"; a: PaletteAction }
    | { t: "nav"; r: PaletteResult }
    | { t: "child"; c: PaletteActionChild };

  let flatItems = $derived<FlatItem[]>(
    sections.flatMap((sec) => sec.entries.map((e) => e.it)),
  );

  // ── Item actions (Ctrl/⌘ .) ──────────────────────────

  function absoluteLink(path: string): string {
    return `${location.origin}${location.pathname}${location.search}#${path}`;
  }

  async function issueIdFor(r: PaletteResult): Promise<number | null> {
    const project = resultProject(r);
    const want = r.identifier?.toLowerCase();
    const row = project
      ? peekProjectModel(project.id)?.issueList.find((i) => i.identifier.toLowerCase() === want)
      : undefined;
    if (row) return row.id;
    if (!r.identifier) return null;
    const res = await resolveIssue(r.identifier);
    return res.ok ? res.data.id : null;
  }

  async function updateResultIssue(r: PaletteResult, patch: { status?: string; priority?: string }) {
    const id = await issueIdFor(r);
    if (id === null) {
      toast(`Couldn't find ${r.identifier}`, { kind: "error" });
      return;
    }
    const res = await updateIssue(id, patch);
    if (!res.ok) {
      toast(`Couldn't update ${r.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    const [field, value] = Object.entries(patch)[0] ?? ["", ""];
    toast(`${r.identifier} ${field} set to ${value}`, { kind: "info", duration: 2500 });
    delete fetchedPreview[r.route];
    refreshProjectModel(resultProject(r)?.id);
  }

  /** The actions one result offers. Status and priority only for issues;
   *  the server still decides whether the caller may change them. */
  function itemActions(r: PaletteResult): PaletteAction[] {
    const noun = KIND_NOUN[r.kind].toLowerCase();
    const list: PaletteAction[] = [
      { id: "item-open", title: "Open", keys: ["↵"], run: () => navigate(r.route) },
      {
        id: "item-new-tab",
        title: "Open in new tab",
        keys: [`${modKey} ↵`],
        run: () => openInNewTab(r.route),
      },
      {
        id: "item-copy-link",
        title: "Copy link",
        run: () => void copyToClipboard(absoluteLink(r.route), `link to ${r.identifier ?? noun}`),
      },
    ];
    if (r.identifier && r.kind !== "attachment" && r.kind !== "comment") {
      list.push({
        id: "item-copy-id",
        title: "Copy identifier",
        hint: r.identifier,
        run: () => void copyToClipboard(r.identifier!, r.identifier),
      });
    }
    if (r.kind === "issue" && r.identifier) {
      const known = modelDetail(r) ?? fetchedPreview[r.route];
      const status = known?.status ?? r.status;
      const priority = known?.priority ?? r.priority;
      list.push(
        {
          id: "item-status",
          title: "Set status…",
          hint: status,
          children: () => STATUSES.map((s) => ({
            title: s,
            status: s,
            hint: s === status ? "current" : undefined,
            run: () => void updateResultIssue(r, { status: s }),
          })),
        },
        {
          id: "item-priority",
          title: "Set priority…",
          hint: priority,
          children: () => PRIORITIES.map((p) => ({
            title: p === "none" ? "No priority" : p,
            priority: p,
            hint: p === priority ? "current" : undefined,
            run: () => void updateResultIssue(r, { priority: p }),
          })),
        },
      );
    }
    return list;
  }

  function openItemActions() {
    if (mode.type !== "root") return;
    const it = flatItems[selectedIdx];
    if (it?.t !== "nav") return;
    cancelSearch();
    mode = {
      type: "item",
      result: it.r,
      back: { query, key: flatKey(it), idx: selectedIdx },
    };
    query = "";
    selectedIdx = 0;
    inputEl?.focus();
  }

  let itemHits = $derived.by(() => {
    if (mode.type !== "item") return [] as PaletteAction[];
    const all = itemActions(mode.result);
    const q = query.trim();
    if (!q) return all;
    return all.filter((a) => (fuzzyMatch(q, a.title)?.score ?? 0) >= 0.3);
  });

  /** Breadcrumb for the input row outside the root list. */
  let crumb = $derived.by(() => {
    if (mode.type === "root") return "";
    const itemLabel = (m: ItemMode) => m.result.identifier ?? m.result.title;
    if (mode.type === "item") return itemLabel(mode);
    const title = mode.action.title.replace(/…$/, "");
    return mode.parent ? `${itemLabel(mode.parent)} · ${title}` : title;
  });

  // ── Preview ──────────────────────────────────────────
  //
  // The selected issue or page, described from the warm read model when it
  // has the row, otherwise fetched once (debounced, cached per route) so a
  // server hit from another project still gets a real preview.

  type PreviewDetail = {
    status?: string;
    priority?: string;
    assignees?: IssueAssignee[];
    needsHuman?: boolean;
    labels?: string[];
    text?: string;
  };

  let fetchedPreview = $state<Record<string, PreviewDetail>>({});
  /** The route whose preview could not be read; moving away clears it. */
  let previewFailed = $state("");
  let previewTimer: ReturnType<typeof setTimeout> | null = null;

  /** Markdown flattened to a few readable sentences. */
  function plainText(markdown: string, cap = 320): string {
    const flat = markdown
      .replace(/```[\s\S]*?```/g, " ")
      .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
      .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/^#+\s*/gm, "")
      .replace(/[*_`>~]/g, "")
      .replace(/\s+/g, " ")
      .trim();
    return flat.length > cap ? `${flat.slice(0, cap).trimEnd()}…` : flat;
  }

  function resultProject(r: PaletteResult): Project | null {
    const ident = r.route.split("/")[1] ?? "";
    return projectByIdent(ident) ?? cachedProject(ident);
  }

  /** What the warm read model knows, or null to fetch. */
  function modelDetail(r: PaletteResult): PreviewDetail | null {
    const project = resultProject(r);
    const model = project ? peekProjectModel(project.id) : null;
    if (model?.status !== "ready") return null;
    if (r.kind === "issue" && r.identifier) {
      const want = r.identifier.toLowerCase();
      const row = model.issueList.find((i) => i.identifier.toLowerCase() === want);
      return row
        ? {
            status: row.status,
            priority: row.priority,
            assignees: row.assignees ?? [],
            needsHuman: row.needs_human ?? false,
            labels: row.labels,
            text: row.preview,
          }
        : null;
    }
    if (r.kind === "page") {
      const row = model.pages.get(Number(r.route.split("/").pop()));
      return row ? { labels: row.labels, text: row.preview } : null;
    }
    return null;
  }

  let selectedItem = $derived(flatItems[selectedIdx] ?? null);
  let showPreview = $derived(
    wide && (mode.type === "root" || mode.type === "item") && flatItems.length > 0,
  );

  let preview = $derived.by(() => {
    const it = selectedItem;
    // An item's action list keeps previewing the item it acts on.
    const r = mode.type === "item" ? mode.result : it?.t === "nav" ? it.r : null;
    if (!showPreview || !r) return null;
    const detail =
      r.kind === "issue" || r.kind === "page"
        ? (modelDetail(r) ?? fetchedPreview[r.route] ?? null)
        : null;
    const project = resultProject(r);
    return {
      r,
      projectName: r.kind === "project" ? null : (r.project ?? project?.name ?? null),
      description: r.kind === "project"
        ? (catalog.projects.find((p) => p.identifier === r.identifier)?.description ?? "")
        : "",
      detail,
      pending: (r.kind === "issue" || r.kind === "page") && !detail,
    };
  });

  // Fetch a preview the model could not answer, once the cursor rests.
  $effect(() => {
    const p = preview;
    if (previewTimer) clearTimeout(previewTimer);
    previewTimer = null;
    if (!p?.pending) return;
    const r = p.r;
    previewTimer = setTimeout(async () => {
      previewTimer = null;
      previewFailed = "";
      if (r.kind === "issue" && r.identifier) {
        const res = await resolveIssue(r.identifier);
        if (!res.ok) { previewFailed = r.route; return; }
        fetchedPreview[r.route] = {
          status: res.data.status,
          priority: res.data.priority,
          assignees: res.data.assignees ?? [],
          needsHuman: res.data.needs_human ?? false,
          labels: res.data.labels,
          text: plainText(res.data.description ?? ""),
        };
      } else if (r.kind === "page") {
        const res = await getPage(Number(r.route.split("/").pop()));
        if (!res.ok) { previewFailed = r.route; return; }
        fetchedPreview[r.route] = { labels: res.data.labels, text: plainText(res.data.content ?? "") };
      }
    }, 150);
    return () => {
      if (previewTimer) clearTimeout(previewTimer);
      previewTimer = null;
    };
  });

  function capitalize(v: string): string {
    return v ? v[0].toUpperCase() + v.slice(1) : v;
  }

  /** Who the issue is for, in the issue view's words. */
  function assigneeText(d: PreviewDetail): string {
    const people = (d.assignees ?? []).map((a) => a.display_name || a.username);
    if (people.length > 0) return people.join(", ");
    return d.needsHuman ? "Any person" : "Any agent";
  }

  const KIND_NOUN: Record<PaletteResult["kind"], string> = {
    issue: "Issue",
    page: "Page",
    plan: "Plan",
    feature: "Feature",
    milestone: "Milestone",
    project: "Project",
    module: "Module",
    folder: "Folder",
    comment: "Comment",
    attachment: "File",
  };

  // ⌘ on Mac, Ctrl elsewhere, for the footer keycaps.
  const isMac =
    typeof navigator !== "undefined" && /Mac|iP(hone|ad|od)/.test(navigator.platform);
  const modKey = isMac ? "⌘" : "Ctrl";

  /** Routes are hash paths, so a new tab is this page with another hash. */
  function openInNewTab(path: string) {
    window.open(`${location.pathname}${location.search}#${path}`, "_blank", "noopener");
  }

  /** Rows that open a page, so a new-tab gesture means something. */
  function opensPage(it: FlatItem): boolean {
    return it.t === "nav" || (it.t === "action" && !!it.a.path);
  }

  function pickItem(it: FlatItem, newTab = false) {
    if (it.t === "nav") {
      hide();
      if (newTab) openInNewTab(it.r.route);
      else navigate(it.r.route);
    } else if (it.t === "action" && it.a.path && newTab) {
      hide();
      openInNewTab(it.a.path);
    } else if (it.t === "action") {
      enterAction(it.a);
    } else {
      hide();
      it.c.run();
    }
  }

  function onInputKeydown(e: KeyboardEvent) {
    if (e.key === "Tab") {
      // The palette is modal: Tab cycles the scope instead of leaving it.
      e.preventDefault();
      if (mode.type === "root") cycleScope(e.shiftKey ? -1 : 1);
      return;
    }
    if (e.key === "." && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      openItemActions();
      return;
    }
    if (mode.type === "prompt") {
      if (e.key === "Enter") {
        e.preventDefault();
        const submit = mode.action.prompt?.submit;
        const value = query.trim();
        hide();
        if (submit && value) submit(value);
      }
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      cursorMoved = true;
      selectedIdx = Math.min(selectedIdx + 1, flatItems.length - 1);
      scrollSelectedIntoView();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      cursorMoved = true;
      selectedIdx = Math.max(selectedIdx - 1, 0);
      scrollSelectedIntoView();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const newTab = e.metaKey || e.ctrlKey;
      if (shouldAwaitReference()) {
        enterWhenSettled = { newTab };
        flushRemote?.();
        return;
      }
      const it = flatItems[selectedIdx];
      if (it) pickItem(it, newTab);
    } else if (e.key === "Backspace" && !query && (mode.type === "submenu" || mode.type === "item")) {
      e.preventDefault();
      stepBack();
    }
  }

  function scrollSelectedIntoView() {
    requestAnimationFrame(() => {
      listEl
        ?.querySelector(`[data-flat-idx="${selectedIdx}"]`)
        ?.scrollIntoView({ block: "nearest" });
    });
  }
</script>

<svelte:window onkeydown={onWindowKeydown} bind:innerWidth />

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <div
    class="palette-scrim fixed inset-0 z-[100] bg-black/25 flex items-start justify-center
           sm:pt-[14dvh] sm:px-4 sm:pb-4"
    style={visibleBox ? `top: ${visibleBox.top}px; bottom: auto; height: ${visibleBox.height}px` : undefined}
    onclick={() => hide(true)}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
    <!-- LIF-227: full-screen on phones rather than a bottom sheet. The sheet
         shape is wrong for anything whose first act is to focus a text field:
         `position: fixed` is anchored to the layout viewport, so the software
         keyboard slides straight over a bottom-anchored panel and hides the
         results the user is typing to filter. Taking the whole screen puts
         the input at the top, above the keyboard, with the results between
         them — which is also what every native search surface does. -->
    <div
      data-command-palette
      class="command-palette palette-panel w-full h-full flex flex-col bg-[var(--surface)]
             border-[var(--border)] shadow-[0_16px_48px_rgba(0,0,0,0.28)] overflow-hidden outline-none
             sm:h-auto sm:max-h-full sm:border sm:rounded-xl
             {wide && mode.type !== 'prompt' ? 'sm:max-w-[880px]' : 'sm:max-w-[640px]'}"
      role="dialog"
      aria-modal="true"
      aria-label="Search and commands"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <!-- Input row -->
      <div
        class="shrink-0 flex items-center gap-2.5 px-4 py-3 border-b border-[var(--border)]
               pt-[max(0.75rem,env(safe-area-inset-top))] sm:pt-3"
      >
        {#if mode.type === "root"}
          <Search size={15} class="shrink-0 text-[var(--text-faint)]" />
        {:else}
          <Zap size={15} class="shrink-0 text-[var(--palette-accent)]" />
          <!-- Breadcrumb chip: which item, submenu or prompt this is. -->
          <span class="palette-crumb shrink-0 max-w-[60%] truncate">{crumb}</span>
        {/if}
        <input
          bind:this={inputEl}
          bind:value={query}
          type="text"
          class="flex-1 min-w-0 bg-transparent border-0 outline-none text-body-lg
                 text-[var(--text)] placeholder:text-[var(--text-faint)]"
          placeholder={mode.type === "prompt"
            ? (mode.action.prompt?.placeholder ?? "Type a value…")
            : mode.type === "submenu" || mode.type === "item"
              ? "Filter…"
              : "Search or jump to…"}
          oninput={onInput}
          onkeydown={onInputKeydown}
        />
        {#if mode.type === "root"}
          <button
            type="button"
            data-palette-scope
            class="palette-scope shrink-0"
            title="Change scope (Tab)"
            aria-label="Scope: {scopeLabel}. Change with Tab"
            onclick={() => cycleScope(1)}
          >
            {scopeLabel}<ChevronsUpDown size={12} aria-hidden="true" />
          </button>
        {/if}
        <!-- Esc is in the footer legend; phones have no keyboard, so they get
             a real close control instead (LIF-227). -->
        <button
          class="sm:hidden size-11 -mr-2 shrink-0 grid place-items-center rounded-lg
                 text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Close search"
          onclick={() => hide(true)}
        >
          <X size={20} />
        </button>
      </div>

      <!-- Results -->
      {#if mode.type !== "prompt"}
      <!-- On wider screens the list keeps its 420px cap but may shrink
           when the window (or the space above a keyboard) is shorter. -->
      <div class="flex-1 min-h-0 flex sm:flex-initial">
      <div
        class="flex-1 min-w-0 min-h-0 overflow-y-auto overscroll-contain py-1
               pb-[env(safe-area-inset-bottom)] sm:pb-1 sm:max-h-[420px]"
        role="listbox"
        aria-label="Results"
        bind:this={listEl}
      >
        {#if mode.type === "root" && !query}
          <!-- Syntax tips live here rather than in the placeholder: they are
               only useful before the first keystroke. -->
          <p
            data-palette-hint
            class="px-4 pt-1.5 pb-1 text-caption text-[var(--text-faint)] truncate"
          >
            <code class="palette-code">34</code>{#if !narrow && hintPrefix} or <code class="palette-code">{hintPrefix}-156</code>{/if}
            jumps to an issue, <code class="palette-code">doc 3</code> to a page{#if !narrow},
              <kbd class="palette-code">Tab</kbd> changes scope{/if}
          </p>
        {/if}
        {#if flatItems.length === 0}
          <p class="px-4 py-6 text-center text-body-sm text-[var(--text-faint)]">
            {searching
              ? "Searching…"
              : query.trim() && searchFailed && mode.type === "root"
                ? "Couldn't search. Check your connection and type again."
              : query.trim()
                ? `Nothing matches “${query.trim()}”`
                : "Nothing here"}
          </p>
        {:else}
          {#each sections as section, si (section.label + si)}
            {#if section.label}
              <div class="palette-section">{section.label}</div>
            {/if}
            {#each section.entries as { it, flatIdx } (flatKey(it))}
              {@render row(it, flatIdx)}
            {/each}
          {/each}
        {/if}
      </div>
      {#if showPreview}
        {@render previewPane()}
      {/if}
      </div>
      {/if}
      {#if mode.type === "prompt" || flatItems.length > 0}
        <!-- Keyboard legend; phones have no keyboard to hint at. -->
        <div
          data-palette-footer
          class="hidden sm:flex shrink-0 items-center gap-4 px-3 py-2 border-t border-[var(--border)]
                 text-caption text-[var(--text-faint)]"
        >
          {#if mode.type === "prompt"}
            <span class="palette-legend"><kbd class="palette-key">↵</kbd> Save</span>
          {:else}
            <span class="palette-legend">
              <kbd class="palette-key" aria-label="Up">↑</kbd><kbd class="palette-key" aria-label="Down">↓</kbd>
              Navigate
            </span>
            <span class="palette-legend">
              <kbd class="palette-key">↵</kbd> {mode.type === "root" ? "Open" : "Select"}
            </span>
            {#if mode.type === "root"}
              <span class="palette-legend">
                <kbd class="palette-key">{modKey} ↵</kbd> New tab
              </span>
              {#if selectedItem?.t === "nav"}
                <span class="palette-legend">
                  <kbd class="palette-key">{modKey} .</kbd> Actions
                </span>
              {/if}
              {#if wide}
                <span class="palette-legend">
                  <kbd class="palette-key">Tab</kbd> Scope
                </span>
              {/if}
            {/if}
          {/if}
          <span class="palette-legend ml-auto">
            <kbd class="palette-key">Esc</kbd>
            {mode.type === "root" ? "Close" : mode.type === "prompt" ? "Cancel" : "Back"}
          </span>
        </div>
      {/if}
    </div>
  </div>
{/if}

{#snippet row(it: FlatItem, flatIdx: number)}
  <!-- Phones have no preview pane to disclose a cut title, so rows there
       wrap to two lines and keep a full touch target. -->
  <button
    class="palette-row mx-1.5 w-[calc(100%-0.75rem)] min-h-11 py-1.5 sm:min-h-0 sm:h-9 sm:py-0
           flex items-center gap-2.5 px-2.5 rounded-md text-left"
    role="option"
    aria-selected={flatIdx === selectedIdx}
    data-flat-idx={flatIdx}
    data-kind={it.t === "nav" ? it.r.kind : it.t}
    onclick={(e) => pickItem(it, opensPage(it) && (e.metaKey || e.ctrlKey))}
    onmousedown={(e) => { if (e.button === 1 && opensPage(it)) e.preventDefault(); }}
    onauxclick={(e) => {
      if (e.button !== 1 || !opensPage(it)) return;
      e.preventDefault();
      pickItem(it, true);
    }}
    onmouseenter={() => { selectedIdx = flatIdx; }}
  >
    {#if it.t === "child"}
      {@const c = it.c}
      <span class="size-4 grid place-items-center shrink-0 text-[var(--text-faint)]">
        {#if c.status !== undefined}
          <StatusIcon status={c.status} size={14} />
        {:else if c.priority !== undefined}
          <PriorityIcon priority={c.priority} size={14} />
        {:else if c.color}
          <span class="size-2.5 rounded-full" style="background: {safeLabelColor(c.color)}"></span>
        {:else if c.emoji !== undefined}
          {#if c.emoji}<ProjectIcon value={c.emoji} size={15} />{:else}<Box size={14} />{/if}
        {/if}
      </span>
      <span
        class="palette-title flex-1 min-w-0 text-body text-[var(--text)]
               {c.status !== undefined || c.priority !== undefined ? 'capitalize' : ''}"
      >
        {@render marked(c.title)}
      </span>
      {#if c.hint}
        <span class="shrink-0 max-w-[12rem] truncate text-caption text-[var(--text-faint)]">
          {c.hint}
        </span>
      {/if}
    {:else if it.t === "action"}
      {@const a = it.a}
      {@const Icon = a.view?.icon ?? ACTION_ICONS[a.id] ?? Zap}
      <span class="size-4 grid place-items-center shrink-0 text-[var(--text-faint)]">
        <Icon size={14} />
      </span>
      <span class="palette-title flex-1 min-w-0 text-body text-[var(--text)]">
        {@render marked(a.title)}
      </span>
      {#if a.hint}
        <span class="shrink-0 max-w-[12rem] truncate text-caption text-[var(--text-faint)] capitalize">
          {a.hint}
        </span>
      {/if}
      {#if a.keys}
        <span class="palette-legend shrink-0">
          {#each a.keys as key}<kbd class="palette-key">{key}</kbd>{/each}
        </span>
      {/if}
      {#if a.children}
        <ChevronRight size={14} class="shrink-0 text-[var(--text-faint)]" />
      {/if}
    {:else}
      {@const r = it.r}
      <!-- Kind icon (project/module emoji wins when set) -->
      <span class="size-4 grid place-items-center shrink-0 text-[var(--text-faint)]">
        {#if r.emoji}
          <ProjectIcon value={r.emoji} size={15} />
        {:else if r.kind === "issue" && r.status}
          <StatusIcon status={r.status} size={14} />
        {:else if r.kind === "issue"}
          <CircleDot size={14} />
        {:else if r.kind === "page"}
          <FileText size={14} />
        {:else if r.kind === "plan"}
          <ListChecks size={14} />
        {:else if r.kind === "feature"}
          <FeatureMark size={14} />
        {:else if r.kind === "milestone"}
          <MilestoneMark size={14} />
        {:else if r.kind === "module"}
          <Layers size={14} />
        {:else if r.kind === "folder"}
          <FolderClosed size={14} />
        {:else if r.kind === "comment"}
          <MessageSquare size={14} />
        {:else if r.kind === "attachment"}
          <Paperclip size={14} />
        {:else}
          <Box size={14} />
        {/if}
      </span>
      {#if r.identifier && r.kind !== "project"}
        <span class="shrink-0 min-w-[4.5rem] font-mono text-caption text-[var(--text-faint)]">
          {r.identifier}
        </span>
      {/if}
      <span
        class="palette-title min-w-0 text-body text-[var(--text)]
               {r.snippet ? 'shrink max-sm:flex-1' : 'flex-1'}"
      >
        {@render marked(r.title)}
      </span>
      {#if r.snippet}
        <!-- Phones are too narrow for both; the title wins. -->
        <span class="hidden sm:block flex-1 min-w-0 truncate text-caption text-[var(--text-faint)]">
          {#each snippetSegments(r.snippet) as segment}
            {#if segment.highlighted}
              <span class="font-medium text-[var(--text-muted)]">{segment.text}</span>
            {:else}
              {segment.text}
            {/if}
          {/each}
        </span>
      {/if}
      {#if r.kind === "project" && r.identifier}
        {@const listed = catalog.projects.find((p) => p.identifier === r.identifier)}
        {#if listed}<OpenCountChip projectId={listed.id} />{/if}
        <span class="shrink-0 font-mono text-caption text-[var(--text-faint)]">{r.identifier}</span>
      {:else if r.project}
        <span class="hidden sm:block shrink-0 max-w-[9rem] truncate text-caption text-[var(--text-faint)]">
          {r.project}
        </span>
      {/if}
      {#if r.priority && r.priority !== "none"}
        <span class="shrink-0 grid place-items-center" title="{r.priority} priority">
          <PriorityIcon priority={r.priority} size={13} />
        </span>
      {/if}
    {/if}
  </button>
{/snippet}

{#snippet marked(title: string)}
  {#each titleSegments(title) as seg}{#if seg.hit}<mark class="palette-mark">{seg.text}</mark>{:else}{seg.text}{/if}{/each}
{/snippet}

{#snippet previewPane()}
  <aside
    data-palette-preview
    aria-label="Preview"
    class="w-[300px] shrink-0 border-l border-[var(--border)] px-5 py-4
           overflow-y-auto sm:max-h-[420px] flex flex-col gap-3"
  >
    {#if preview}
      {@const r = preview.r}
      {@const d = preview.detail}
      <div class="flex items-center gap-2 text-caption text-[var(--text-faint)]">
        {#if r.kind === "project" && r.emoji}
          <ProjectIcon value={r.emoji} size={14} />
        {/if}
        {#if r.kind === "comment" || r.kind === "attachment"}
          <span>{KIND_NOUN[r.kind]}{r.identifier ? " in" : ""}</span>
          {#if r.identifier}<span class="font-mono">{r.identifier}</span>{/if}
        {:else}
          <span class="font-mono">{r.identifier ?? KIND_NOUN[r.kind]}</span>
          {#if r.identifier}<span>· {KIND_NOUN[r.kind]}</span>{/if}
        {/if}
      </div>
      <h2 class="font-display text-heading font-semibold leading-snug text-[var(--text)] break-words line-clamp-4">
        {r.title}
      </h2>
      {#if d?.status || d?.priority || r.status}
        <div class="flex flex-wrap gap-1.5">
          {#if d?.status ?? r.status}
            {@const st = d?.status ?? r.status ?? ""}
            <span class="palette-pill"><StatusIcon status={st} size={13} />{capitalize(st)}</span>
          {/if}
          {#if (d?.priority ?? r.priority) && (d?.priority ?? r.priority) !== "none"}
            {@const pr = d?.priority ?? r.priority ?? ""}
            <span class="palette-pill"><PriorityIcon priority={pr} size={13} />{capitalize(pr)}</span>
          {/if}
        </div>
      {/if}
      <dl class="grid grid-cols-[5rem_1fr] gap-x-3 gap-y-1.5 text-body-sm">
        {#if preview.projectName}
          <dt class="text-[var(--text-faint)]">Project</dt>
          <dd class="text-[var(--text)] truncate">{preview.projectName}</dd>
        {/if}
        {#if r.kind === "issue" && d}
          <dt class="text-[var(--text-faint)]">For</dt>
          <dd class="text-[var(--text)] truncate">{assigneeText(d)}</dd>
        {/if}
        {#if d?.labels && d.labels.length > 0}
          <dt class="text-[var(--text-faint)]">Labels</dt>
          <dd class="text-[var(--text)] truncate">{d.labels.join(", ")}</dd>
        {/if}
      </dl>
      {#if d?.text || preview.description}
        <p class="text-body-sm leading-relaxed text-[var(--text-muted)] line-clamp-6 break-words">
          {d?.text || preview.description}
        </p>
      {:else if preview.pending}
        <p class="text-body-sm text-[var(--text-faint)]">{previewFailed === r.route ? "Couldn't load a preview." : "Loading…"}</p>
      {/if}
    {:else if selectedItem?.t === "action"}
      {@const a = selectedItem.a}
      <div class="text-caption text-[var(--text-faint)]">Action</div>
      <h2 class="font-display text-heading font-semibold leading-snug text-[var(--text)]">
        {a.title}
      </h2>
      {#if a.hint}
        <p class="text-body-sm text-[var(--text-muted)] capitalize">{a.hint}</p>
      {/if}
      <p class="text-body-sm text-[var(--text-faint)]">
        {a.children ? "Opens a list to choose from." : a.prompt ? "Asks for a value." : "Runs right away."}
      </p>
    {/if}
  </aside>
{/snippet}

<style>
  /* One line beside the preview pane; two on phones, where the row is the
     only place the title can be read. Long unbroken names break anywhere. */
  .palette-title {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  @media (width < 40rem) {
    .palette-title {
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      white-space: normal;
      overflow-wrap: anywhere;
    }
  }

  /* Entrance only: closing is immediate so nothing lingers over the page
     and input is never held up. html[data-motion="reduced"] (app.css)
     shortens both to nothing. */
  .palette-scrim {
    animation: palette-fade 120ms var(--ease-out-expo);
  }
  .palette-panel {
    animation: palette-rise 160ms var(--ease-out-expo);
  }
  @media (width < 40rem) {
    /* Full screen on phones: a fade, no movement under the keyboard. */
    .palette-panel {
      animation-name: palette-fade;
    }
  }
  @keyframes palette-fade {
    from { opacity: 0; }
  }
  @keyframes palette-rise {
    from { opacity: 0; transform: translateY(-6px) scale(0.985); }
  }
</style>
