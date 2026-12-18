<script lang="ts">
  /*
   * LIF-349 — the phone's navigation surface.
   *
   * This is deliberately NOT the docked sidebar with a `md:` prefix on it.
   * Until now mobile got `Layout.svelte`'s sidebar squeezed into a 230px
   * off-canvas panel: half the screen, 13px rows, ~28px tap targets, and an
   * accordion sub-nav that shoved the project list around while the route
   * you were leaving stayed half-visible behind a scrim. It read as a peek
   * at the desktop UI rather than a place you had gone.
   *
   * So the phone gets its own structure:
   *
   *   - Full-viewport surface. No scrim, nothing of the old route showing.
   *   - Two levels, pushed horizontally the way a native master/detail
   *     navigator does. Root lists projects; tapping one PUSHES to that
   *     project's destinations instead of unfolding them in place. The
   *     push (plus the root pane's parallax drift and dim) is the whole
   *     point: it is what makes picking a project feel like arriving
   *     somewhere in an app that never actually changes documents.
   *   - Swipe to go back a level, or to dismiss from the root.
   *
   * Because the drilldown gives a project's sub-nav its own pane, LIF-272's
   * "first tap expands, second tap navigates" workaround is gone from the
   * docked sidebar too — that compromise only existed because the accordion
   * had nowhere to put a second level.
   */
  import GitHubLink from "./GitHubLink.svelte";
  import ProjectIcon from "./ProjectIcon.svelte";
  import { onMount, tick, untrack } from "svelte";
  import { mobileNavState } from "./mobileNavState.svelte";
  import { createMobileNavHistory, type MobileNavEntry } from "./mobileNavHistory";
  import { contextMenuState, closeContextMenu } from "./contextMenuState.svelte";
  import {
    Search,
    TextSearch,
    Home,
    ChevronRight,
    ChevronLeft,
    X,
    Plus,
    Settings,
    Sun,
    Moon,
    Monitor,
    Ellipsis,
    Folder,
    FolderOpen,
    Inbox,
    UserCheck,
    Bot,
    LogIn,
  } from "lucide-svelte";
  import { signInRoute } from "./signedOut";
  import { ensurePresence } from "./planning/shared/presence.svelte";
  import { projectViews, type ProjectView } from "./dock/views";
  import { fuzzyMatch } from "./fuzzy";
  import type { AuthUser, Project, ProjectGroup } from "./api";
  import { NEW_GROUP } from "./projectGroups";
  import { keyOf, newFolderSlot, type FolderNode, type TreeNode } from "./sidebarTree";
  import type { ThemePreference } from "./theme";

  let {
    open = $bindable(false),
    route,
    navigate,
    user,
    signedOut = false,
    projects,
    tree,
    newFolderParent = null,
    collapsedGroups,
    onToggleGroup,
    onOpenPalette,
    onOpenCreateMenu,
    onProjectMenu,
    onGroupMenu,
    editingGroupId = $bindable(),
    draftGroupName = $bindable(),
    onCommitGroupName,
    onCancelGroupEdit,
    groupEditError = "",
    orderError = "",
    themePref,
    themeResolved,
    onCycleTheme,
    inboxCount = null,
    assignedCount = null,
    shortcuts = undefined,
    projectHref = (project: Project) => `/${project.identifier}/overview`,
    activeProject = undefined,
  }: {
    open?: boolean;
    route: string;
    navigate: (path: string) => void;
    user: AuthUser | null;
    /** LIF-583: no account features, a Sign in row in the footer. */
    signedOut?: boolean;
    projects: Project[];
    /** The sidebar tree, shared with the docked sidebar. */
    tree: TreeNode[];
    /** Where a folder being created will appear; null is the top level. */
    newFolderParent?: number | null;
    collapsedGroups: Set<number>;
    onToggleGroup: (id: number) => void;
    onOpenPalette: () => void;
    onOpenCreateMenu: (e: MouseEvent) => void;
    onProjectMenu: (e: MouseEvent, project: Project) => void;
    onGroupMenu: (e: MouseEvent, group: ProjectGroup) => void;
    editingGroupId?: number | null;
    draftGroupName?: string;
    onCommitGroupName: () => void | boolean | Promise<void | boolean>;
    onCancelGroupEdit: () => void;
    groupEditError?: string;
    orderError?: string;
    themePref: ThemePreference;
    themeResolved: "light" | "dark";
    onCycleTheme: (event: MouseEvent) => void;
    inboxCount?: number | null;
    assignedCount?: number | null;
    /** Pinned projects for the thumb row, in the user's order. The first
     *  four are shown; omitted means the row offers only Back. */
    shortcuts?: Project[];
    /** Where switching to a project lands, e.g. the last record visited. */
    projectHref?: (project: Project) => string;
    /** The project the current route belongs to, when the parent knows it.
     *  Omitted falls back to the route's first segment. */
    activeProject?: Project | null;
  } = $props();

  // ── Mount / visibility ──────────────────────────────────────
  // Mounted lazily on first open so desktop sessions never pay for a second
  // copy of the project tree, then kept mounted (parked off-canvas) so
  // reopening is a transform rather than a re-render. `shown` trails `open`
  // by a frame on that first open, which is what gives the initial slide
  // something to animate from.
  let mounted = $state(false);
  let shown = $state(false);
  let panelEl = $state<HTMLElement | null>(null);
  let panelWidth = $state(0);
  let restoreFocusTo: HTMLElement | null = null;
  let projectTrigger: HTMLElement | null = null;
  let rootEl = $state<HTMLDivElement>(null!);
  let projectEl = $state<HTMLDivElement>(null!);
  let controller: ReturnType<typeof createMobileNavHistory> | undefined;
  let desktop: MediaQueryList;
  let historyOpen = false;
  let lastRoute: string;
  let presentation = 0;

  // Opening at a level other than the one we closed at has to LAND there,
  // not animate there: otherwise the outgoing pane visibly slides away while
  // the panel is still sliding in. `paneSnap` freezes the pane transition for
  // exactly one painted frame so the new level is already in place by the
  // time the panel becomes visible. It needs two frames to be reliable —
  // one to paint the snapped position, one to re-arm the transition — since
  // a single style recalc that both moves the pane and re-enables its
  // transition would still start one.
  let paneSnap = $state(false);

  $effect(() => {
    if (!open) {
      shown = false;
      return;
    }
    mounted = true;
    let inner = 0;
    const outer = requestAnimationFrame(() => {
      inner = requestAnimationFrame(() => {
        paneSnap = false;
        shown = true;
      });
    });
    return () => {
      cancelAnimationFrame(outer);
      cancelAnimationFrame(inner);
    };
  });

  /** Focus the pane's first control, skipping links that leave the menu, and
   *  without scrolling: the pane is still sliding in, and a focus scroll would
   *  jump it into place. */
  function focusPane() {
    const pane = level === 1 ? projectEl : rootEl;
    pane?.querySelector<HTMLElement>("button, a[href]:not([data-mobile-brand], [target='_blank'])")?.focus({ preventScroll: true });
  }

  function present(entry: MobileNavEntry | null) {
    const revision = ++presentation;
    const wasOpen = historyOpen;
    const oldLevel = level;
    if (entry && desktop?.matches) { controller?.close(); return; }
    if (entry && !wasOpen) {
      const active = document.activeElement;
      // A restored drawer has no click trigger. Return to the existing
      // mobile header control rather than attempting to focus <body>.
      restoreFocusTo = active instanceof HTMLElement && active !== document.body && active !== document.documentElement
        ? active : document.querySelector<HTMLElement>("[data-open-navigation]");
      paneSnap = true;
    }
    settling = false;
    // Closing keeps the level, so the panel slides out with the pane it shows.
    if (entry) {
      if (entry.project) viewIdentifier = entry.project;
      level = entry.depth === 2 ? 1 : 0;
    }
    historyOpen = !!entry;
    open = !!entry;
    mobileNavState.open = open;
    if (!open) {
      closeContextMenu();
      query = "";
    }
    void tick().then(() => {
      if (revision !== presentation) return;
      if (open) {
        if (contextMenuState.open) return;
        const row = projectTrigger?.isConnected ? projectTrigger :
          [...(rootEl?.querySelectorAll<HTMLElement>("[data-mobile-project-trigger]") ?? [])]
            .find((element) => element.dataset.mobileProjectTrigger === viewProject?.identifier);
        if (wasOpen && oldLevel === 1 && level === 0 && row && !row.closest("[inert]")) {
          row.focus();
        } else focusPane();
      } else if (restoreFocusTo) {
        const target = restoreFocusTo;
        restoreFocusTo = null;
        if (target.isConnected && !target.closest("[inert]") && target.getClientRects().length) target.focus();
      }
    });
  }

  onMount(() => {
    desktop = matchMedia("(min-width: 768px)");
    controller = createMobileNavHistory(present);
    if (!controller.restore() && open) controller.open(null);
    const resize = () => { if (desktop.matches) close(); };
    desktop.addEventListener("change", resize);
    return () => {
      controller?.destroy();
      mobileNavState.open = false;
      desktop.removeEventListener("change", resize);
    };
  });

  // Keep bind:open compatible, but all closures still unwind owned entries.
  $effect(() => {
    const requested = open;
    untrack(() => {
      if (requested !== historyOpen) {
        if (requested) controller?.open(null);
        else controller?.close();
      }
    });
  });
  $effect(() => {
    const next = route;
    untrack(() => {
      if (lastRoute !== undefined && lastRoute !== next) controller?.routeChanged();
      lastRoute = next;
    });
  });

  // Inert the background, not the context menu mounted beside this dialog.
  // Observe sibling insertion too, since the menu mounts lazily.
  $effect(() => {
    if (!open || !panelEl) return;
    const saved = new Map<HTMLElement, boolean>();
    const modal = panelEl;
    function isolate() {
      let child: HTMLElement = modal;
      while (child.parentElement) {
        for (const sibling of child.parentElement.children) {
          if (!(sibling instanceof HTMLElement) || sibling === child || sibling.matches('[role="menu"], script, style')) continue;
          if (!saved.has(sibling)) saved.set(sibling, sibling.inert);
          sibling.inert = true;
        }
        child = child.parentElement;
        if (child === document.body) break;
      }
    }
    isolate();
    const observer = new MutationObserver(isolate);
    observer.observe(document.body, { childList: true, subtree: true });
    return () => {
      observer.disconnect();
      for (const [element, inert] of saved) element.inert = inert;
    };
  });

  // ── Levels ──────────────────────────────────────────────────
  // 0 = project list, 1 = one project's destinations. `viewProject` is kept
  // populated after popping back so the outgoing pane still has content to
  // animate with; at level 0 it is inert and unreachable.
  let level = $state(0);
  let viewIdentifier = $state<string | null>(null);
  let viewProject = $derived(projects.find((p) => p.identifier === viewIdentifier) ?? null);

  /** Open the nav, optionally landing straight on a project's pane. */
  export function openAt(project: Project | null) {
    projectTrigger = null;
    controller?.open(project?.identifier ?? null);
  }

  export function close() {
    controller?.close();
  }

  /** Use for destinations supplied by parent-owned menus as well. */
  export function navigateTo(path: string) {
    controller?.close(() => { if (route !== path) navigate(path); });
  }

  function push(project: Project) {
    projectTrigger = document.activeElement as HTMLElement | null;
    controller?.open(project.identifier);
  }

  function pop() {
    controller?.back();
  }

  function go(event: MouseEvent, path: string) {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    navigateTo(path);
  }

  // ── Swipe ───────────────────────────────────────────────────
  // One gesture, two meanings, each matching the direction the surface
  // arrived from: on a project pane a rightward drag pops back, on the root
  // a leftward drag dismisses. Nothing is claimed until horizontal movement
  // clearly beats vertical, so flicking through a long project list still
  // scrolls (the panes are `touch-action: pan-y`, so the browser keeps
  // vertical panning and only hands us the horizontal component).
  let dragging = $state(false);
  // After a committed swipe back, show the root until the history step lands.
  let settling = $state(false);
  let dragProgress = $state(0); // level position while dragging, 0..1
  let dragShift = $state(0); // px the whole panel is pulled left by
  let pending = false;
  let startX = 0;
  let startY = 0;
  let startTime = 0;
  let activePointer: number | null = null;

  const CLAIM_SLOP = 12; // px of travel before a gesture is ours
  const COMMIT_RATIO = 0.28; // fraction of the width that counts as "far enough"
  const COMMIT_VELOCITY = 0.45; // px/ms that counts as a flick

  function onPointerDown(e: PointerEvent) {
    if (e.pointerType === "mouse" || !open) return;
    settling = false;
    pending = true;
    activePointer = e.pointerId;
    startX = e.clientX;
    startY = e.clientY;
    startTime = e.timeStamp;
  }

  function onPointerMove(e: PointerEvent) {
    if (activePointer !== e.pointerId) return;
    const dx = e.clientX - startX;
    const dy = e.clientY - startY;

    if (pending) {
      if (Math.abs(dy) > CLAIM_SLOP && Math.abs(dy) > Math.abs(dx)) {
        // Settled into a vertical scroll — leave it to the browser.
        activePointer = null;
        pending = false;
        return;
      }
      if (Math.abs(dx) < CLAIM_SLOP || Math.abs(dx) <= Math.abs(dy) * 1.2) return;
      // Only the direction that means "back" for the current level counts.
      if (level === 1 ? dx <= 0 : dx >= 0) {
        activePointer = null;
        pending = false;
        return;
      }
      pending = false;
      dragging = true;
      dragProgress = level;
      dragShift = 0;
      panelEl?.setPointerCapture(e.pointerId);
    }

    if (!dragging) return;
    const width = panelWidth || window.innerWidth;
    if (level === 1) {
      dragProgress = Math.min(1, Math.max(0, 1 - dx / width));
    } else {
      dragShift = Math.min(width, Math.max(0, -dx));
    }
  }

  function onPointerUp(e: PointerEvent) {
    if (activePointer !== e.pointerId) return;
    activePointer = null;
    pending = false;
    if (!dragging) return;

    const width = panelWidth || window.innerWidth;
    const dx = e.clientX - startX;
    const elapsed = Math.max(1, e.timeStamp - startTime);
    const velocity = Math.abs(dx) / elapsed;
    const travelled = Math.abs(dx) / width;
    const commit = travelled > COMMIT_RATIO || velocity > COMMIT_VELOCITY;

    dragging = false;
    dragProgress = 0;
    dragShift = 0;
    if (!commit) return;
    if (level === 1) {
      settling = true;
      pop();
    } else close();
  }

  function onPointerCancel(e: PointerEvent) {
    if (activePointer !== e.pointerId) return;
    activePointer = null;
    pending = false;
    dragging = false;
    dragProgress = 0;
    dragShift = 0;
  }

  // ── Derived presentation ────────────────────────────────────
  let progress = $derived(dragging || settling ? dragProgress : level);
  // The root pane drifts a quarter-width left and dims as the project pane
  // covers it; that depth cue is what reads as "pushed" rather than "swapped".
  let rootStyle = $derived(
    `transform: translateX(${(-25 * progress).toFixed(3)}%); opacity: ${(1 - 0.45 * progress).toFixed(3)}`,
  );
  let projectStyle = $derived(
    `transform: translateX(${(100 * (1 - progress)).toFixed(3)}%)`,
  );
  // Open/closed and drag-to-dismiss both live in this one `transform`, in a
  // single calc(). Tailwind's `-translate-x-full` would have written the
  // `translate` property instead, and a swipe that commits to a close would
  // then have snapped the panel back to 0 (transform reset) before animating
  // out (translate 0 → -100%) — a visible bounce right at the moment the
  // gesture is supposed to feel continuous.
  let panelStyle = $derived(
    `transform: translateX(calc(${shown ? "0%" : "-100%"} - ${dragShift}px))`,
  );

  function isActive(path: string): boolean {
    return route === path || route.startsWith(path + "/");
  }

  // Which project the current route belongs to, so its row and its pinned
  // shortcut read as current. Matched case-insensitively, mirroring the route
  // matcher; the parent's record wins when it supplies one.
  let activeIdentifier = $derived(
    activeProject !== undefined
      ? (activeProject?.identifier.toLowerCase() ?? null)
      : (route.match(/^\/([A-Za-z][A-Za-z0-9_-]*)\//)?.[1]?.toLowerCase() ?? null),
  );
  const isCurrent = (project: Project) => project.identifier.toLowerCase() === activeIdentifier;

  // ── Pinned projects ─────────────────────────────────────────
  // The thumb row mirrors the dock's five slots: Back sits where Projects
  // was, so the same thumb returns you to the page, and up to four pinned
  // projects switch in one tap to wherever you last were in them.
  let pins = $derived.by(() => {
    const seen = new Set<number>();
    return (shortcuts ?? []).filter((p) => !seen.has(p.id) && seen.add(p.id)).slice(0, 4);
  });

  // ── Find a project ──────────────────────────────────────────
  // Filters by name or code. Matches drop the folder structure so a project
  // inside a collapsed folder is still found.
  let query = $state("");
  let searchInput = $state<HTMLInputElement>(null!);
  let matches = $derived.by(() => {
    const q = query.trim();
    if (!q) return null;
    return projects
      .map((project) => ({
        project,
        score: Math.max(fuzzyMatch(q, project.name)?.score ?? 0, fuzzyMatch(q, project.identifier)?.score ?? 0),
      }))
      .filter((m) => m.score >= 0.3)
      .sort((a, b) => b.score - a.score)
      .map((m) => m.project);
  });
  function onSearchKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && query) {
      e.preventDefault();
      e.stopPropagation();
      query = "";
    } else if (e.key === "Enter" && matches?.length) {
      e.preventDefault();
      navigateTo(projectHref(matches[0]));
    }
  }
  function clearSearch() {
    query = "";
    searchInput?.focus();
  }

  // Escape steps back one level before it dismisses, so a mis-tapped project
  // costs one key rather than the whole navigation.
  function onKeydown(e: KeyboardEvent) {
    if (!open || contextMenuState.open || e.defaultPrevented) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (editingGroupId != null) cancelEdit();
      else if (level === 1) pop();
      else close();
    } else if (e.key === "Tab") {
      const pane = level === 1 ? projectEl : rootEl;
      const items = [...pane.querySelectorAll<HTMLElement>('button:not(:disabled), a[href], input:not(:disabled), [tabindex="0"]')]
        .filter((el) => !el.closest("[inert]") && el.getClientRects().length);
      const first = items[0], last = items.at(-1);
      if (!first) { e.preventDefault(); panelEl?.focus(); return; }
      if (e.shiftKey ? document.activeElement === first || !pane.contains(document.activeElement) : document.activeElement === last || !pane.contains(document.activeElement)) {
        e.preventDefault();
        (e.shiftKey ? last : first)?.focus();
      }
    }
  }

  function onFocusin(e: FocusEvent) {
    if (!open || contextMenuState.open) return;
    const pane = level === 1 ? projectEl : rootEl;
    if (e.target instanceof Node && !pane?.contains(e.target)) focusPane();
  }

  let editInput = $state<HTMLInputElement>(null!);
  let editReturn: HTMLElement | null = null;
  let editReturnLabel: string | null = null;
  let editReturnGroup: number | null = null;
  let editBusy = $state(false);
  let editError = $state("");
  $effect(() => {
    if (!open || editingGroupId == null) return;
    untrack(() => {
      editError = "";
      // The folder being named lives in the tree, not in search results.
      query = "";
      editReturn = document.activeElement instanceof HTMLElement && document.activeElement.closest("[data-mobile-nav]")
        ? document.activeElement : editReturn;
      void tick().then(() => { editInput?.focus(); editInput?.select(); });
    });
  });
  function restoreEditFocus() {
    void tick().then(() => {
      if (editReturn?.isConnected && !editReturn.closest("[inert]")) editReturn.focus();
      else {
        const replacement = (editReturnGroup != null ? rootEl?.querySelector<HTMLElement>(`[data-mobile-group-actions="${editReturnGroup}"]`) : null) ?? [...(rootEl?.querySelectorAll<HTMLElement>("button[aria-label]") ?? [])]
          .find((button) => button.getAttribute("aria-label") === editReturnLabel);
        if (replacement) replacement.focus();
        else focusPane();
      }
    });
  }
  function cancelEdit() {
    if (editBusy) return;
    onCancelGroupEdit();
    editError = "";
    restoreEditFocus();
  }
  async function saveEdit() {
    if (editBusy) return;
    if (!draftGroupName?.trim()) { editError = "Enter a folder name."; editInput?.focus(); return; }
    editBusy = true;
    editError = "";
    try {
      const result = await onCommitGroupName();
      if (result === false || editingGroupId != null) {
        editError = groupEditError || "Couldn't save the folder. Try again.";
        void tick().then(() => editInput?.focus());
      } else restoreEditFocus();
    } catch (error) {
      editError = error instanceof Error ? error.message : "Couldn't save the folder. Try again.";
      void tick().then(() => editInput?.focus());
    } finally { editBusy = false; }
  }

  function projectMenu(e: MouseEvent, project: Project) {
    editReturn = e.currentTarget as HTMLElement;
    editReturnLabel = editReturn.getAttribute("aria-label");
    editReturnGroup = null;
    onProjectMenu(e, project);
    anchorMenu(e);
  }
  function groupMenu(e: MouseEvent, group: ProjectGroup) {
    editReturn = e.currentTarget as HTMLElement;
    editReturnLabel = editReturn.getAttribute("aria-label");
    editReturnGroup = group.id;
    onGroupMenu(e, group);
    anchorMenu(e);
  }

  function anchorMenu(e: MouseEvent) {
    if (e.type !== "click") return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenuState.x = rect.left;
    contextMenuState.y = rect.bottom;
  }

  function createMenu(e: MouseEvent) {
    editReturn = e.currentTarget as HTMLElement;
    editReturnLabel = editReturn.getAttribute("aria-label");
    editReturnGroup = null;
    onOpenCreateMenu(e);
  }

  function initials(name: string): string {
    return name
      .split(/[\s_-]+/)
      .slice(0, 2)
      .map((w) => w[0]?.toUpperCase() ?? "")
      .join("");
  }

  // A project's views, grouped the way the docked project column groups
  // them. Overview, Issues and Plans are also tabs on the phone dock; this
  // pane still lists every view so nothing depends on the dock alone.
  // Features and Milestones appear once the project has one. Learn that for
  // the current project before More opens, so the Planning group does not
  // grow under the reader's thumb.
  $effect(() => {
    if (viewProject) void ensurePresence(viewProject.id);
  });
  $effect(() => {
    const current = projects.find(isCurrent);
    if (current) void ensurePresence(current.id);
  });
  const groupLabels: Record<ProjectView["group"], string> = {
    work: "Work",
    planning: "Planning",
    library: "Library",
    activity: "Activity",
  };
  let viewGroups = $derived.by(() => {
    if (!viewProject) return [];
    const views = projectViews(viewProject);
    return (Object.keys(groupLabels) as ProjectView["group"][])
      .map((group) => ({ group, label: groupLabels[group], views: views.filter((v) => v.group === group) }))
      .filter((g) => g.views.length > 0);
  });
</script>

<svelte:window onkeydown={onKeydown} onfocusin={onFocusin} />

{#if mounted}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={panelEl}
    bind:clientWidth={panelWidth}
    data-mobile-nav
    class="sidebar-theme mobile-sidebar md:hidden fixed inset-0 z-[60] flex flex-col overflow-clip bg-[var(--chrome)]
           ease-[var(--ease-out-expo)] focus:outline-none
           {dragging ? 'transition-none' : 'transition-transform duration-200'}
           {open ? '' : 'pointer-events-none'}"
    style={panelStyle}
    role="dialog"
    aria-modal={!contextMenuState.open}
    aria-label="Navigation"
    aria-hidden={!open}
    inert={!open}
    tabindex="-1"
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerCancel}
  >
    <!-- ── Level 0: everything you can navigate to ───────────── -->
    <div
      bind:this={rootEl}
      data-mobile-root
      class="absolute inset-0 flex flex-col
             {dragging || paneSnap ? 'transition-none' : 'transition-[transform,opacity] duration-200'}
             ease-[var(--ease-out-expo)]
             {level === 1 && !dragging ? 'pointer-events-none' : ''}"
      style={rootStyle}
      aria-hidden={!open || level === 1}
      inert={!open || level === 1}
    >
      <div
        class="shrink-0 flex items-center gap-2 px-3 pt-[max(0.75rem,env(safe-area-inset-top))] pb-2"
      >
        <a
          data-mobile-brand
          class="flex flex-1 min-w-0 items-center gap-2 rounded-lg"
          href="#/"
          aria-label="Lific home"
          onclick={(e) => go(e, "/")}
        >
          <img src="/logo.webp" alt="" width="28" height="28" class="rounded-md shrink-0" />
          <span class="font-display text-heading tracking-tight text-[var(--text)] leading-none">
            Lific
          </span>
        </a>
        <GitHubLink size={18} class="size-11 min-w-[44px] -mr-2 rounded-lg active:bg-[var(--bg-subtle)]" />
        <span
          class="text-micro text-[var(--text-faint)] shrink-0"
        >
          v{__APP_VERSION__}
        </span>
        <button
          class="size-11 -mr-2 shrink-0 grid place-items-center rounded-lg
                 text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Close navigation"
          onclick={close}
        >
          <X size={20} />
        </button>
      </div>

      <div class="shrink-0 flex items-center gap-1 px-3 pb-3">
        <!-- 16px input text on purpose: anything smaller and iOS Safari
             zooms the viewport on focus (LIF-271). -->
        <div class="mobile-find sidebar-launcher flex-1 min-w-0 h-11 flex items-center gap-2.5 pl-3 pr-1 rounded-lg">
          <Search size={16} class="shrink-0" />
          <input
            bind:this={searchInput}
            bind:value={query}
            type="search"
            class="flex-1 min-w-0 h-full bg-transparent text-[16px] text-[var(--text)] placeholder:text-[var(--text-faint)] outline-none"
            placeholder="Find a project"
            aria-label="Find a project"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            enterkeyhint="go"
            onkeydown={onSearchKeydown}
          />
          {#if query}
            <button
              class="size-9 shrink-0 grid place-items-center rounded-md text-[var(--text-faint)] active:bg-[var(--bg-subtle)]"
              aria-label="Clear project search"
              onclick={clearSearch}
            >
              <X size={16} />
            </button>
          {/if}
        </div>
        {#if !signedOut}
          <button
            class="size-11 -mr-1 shrink-0 grid place-items-center rounded-lg
                   text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
            aria-label="Search issues, pages, projects"
            title="Search issues, pages, projects"
            onclick={() => controller?.close(onOpenPalette)}
          >
            <TextSearch size={19} />
          </button>
        {/if}
      </div>

      <nav class="flex-1 min-h-0 overflow-y-auto overscroll-contain px-2 pb-3" aria-label="Projects and workspace">
        {#if !signedOut && !matches}
        <!-- Keep project names above the fold, even at 320px with large type. -->
        {#snippet workspaceRow(href: string, label: string, Icon: typeof Home, count: number | null, tone: "accent" | "plain")}
          <a
            class="sidebar-destination mobile-main-row flex items-center gap-1.5 px-2 rounded-lg text-left text-body-sm transition-colors"
            href={`#${href}`}
            aria-current={route === href ? "page" : undefined}
            onclick={(e) => go(e, href)}
          >
            <Icon size={16} class="shrink-0" />
            <span class="min-w-0 wrap-anywhere">{label}</span>
            {#if count}
              <span class="sidebar-count" data-tone={tone}>{count >= 50 ? "50+" : count}</span>
            {/if}
          </a>
        {/snippet}
        <div class="grid grid-cols-2 gap-1 border-b border-[var(--border)] pb-2">
          {@render workspaceRow("/", "Home", Home, null, "plain")}
          {@render workspaceRow("/inbox", "Inbox", Inbox, inboxCount, "accent")}
          {@render workspaceRow("/assigned", "Assigned", UserCheck, assignedCount, "plain")}
          {@render workspaceRow("/agents", "Agents", Bot, null, "plain")}
        </div>
        {/if}

        <div class="flex items-center justify-between pl-3 pr-1 pt-2 pb-1">
          <span class="sidebar-section-label text-micro font-semibold uppercase text-[var(--text-faint)]">
            Projects
          </span>
          {#if !signedOut}
          <button
            class="size-11 -mr-1 grid place-items-center rounded-lg
                   text-[var(--text-faint)] active:bg-[var(--bg-subtle)] transition-colors"
            aria-label="New project or folder"
            onclick={createMenu}
          >
            <Plus size={18} />
          </button>
          {/if}
        </div>

        {#if orderError}
          <p role="alert" class="px-3 py-2 text-body-sm text-[var(--error)] break-words">{orderError}</p>
        {/if}

        <!-- One project row. The name goes to the project, landing where
             you last were in it; the chevron pushes its views, matching the
             pane it opens. Long-press still raises the project context menu,
             same as right-click on the desktop sidebar. -->
        {#snippet projectRow(project: Project)}
          {@const href = projectHref(project)}
          {@const current = isCurrent(project)}
          <div class="mobile-project-item flex items-center" data-current-project={current || undefined}>
          <a
            class="mobile-project-row flex-1 min-w-0 min-h-[52px] flex items-center gap-3 pl-3 pr-2 rounded-lg text-left transition-colors"
            href={"#" + href}
            aria-current={current ? "true" : undefined}
            onclick={(e) => go(e, href)}
            oncontextmenu={signedOut ? undefined : (e) => projectMenu(e, project)}
          >
            {#if project.emoji}
              <span class="mobile-project-icon grid place-items-center shrink-0" aria-hidden="true">
                <ProjectIcon value={project.emoji} size={20} />
              </span>
            {:else}
              <span
                aria-hidden="true"
                class="mobile-project-icon sidebar-initials rounded
                       grid place-items-center text-micro font-medium tracking-tight shrink-0"
              >
                {project.identifier.slice(0, 2)}
              </span>
            {/if}
            <span class="flex-1 min-w-0 py-1.5">
              <span class="mobile-project-name block text-body-lg text-[var(--text)] font-medium">{project.name}</span>
              <span class="block font-mono text-micro text-[var(--text-faint)] break-all">
                {project.identifier}
              </span>
            </span>
          </a>
          <button
            class="size-11 shrink-0 grid place-items-center rounded-lg text-[var(--text-faint)] active:bg-[var(--bg-subtle)] transition-colors"
            data-mobile-project-trigger={project.identifier}
            aria-label="Open {project.name} navigation"
            title="{project.name} views"
            onclick={() => push(project)}
          >
            <ChevronRight size={18} class="mobile-project-chevron" />
          </button>
          {#if !signedOut}
          <button class="size-11 shrink-0 grid place-items-center rounded-lg text-[var(--text-muted)] active:bg-[var(--bg-subtle)]" aria-label="Actions for {project.name}" aria-haspopup="menu" onclick={(e) => projectMenu(e, project)}><Ellipsis size={18} /></button>
          {/if}
          </div>
        {/snippet}

        {#snippet groupNameInput()}
          <!-- 16px on purpose: anything smaller and iOS Safari zooms the
               viewport on focus (LIF-271). -->
          <input
            bind:this={editInput}
            class="w-full h-11 px-3 my-1 rounded-lg text-[16px] bg-[var(--bg)]
                   border border-[var(--border)] text-[var(--text)]"
            placeholder="Folder name"
            aria-label="Folder name"
            maxlength="80"
            aria-invalid={!!(editError || groupEditError)}
            aria-describedby={editError || groupEditError ? "mobile-group-error" : undefined}
            disabled={editBusy}
            bind:value={draftGroupName}
            onkeydown={(e) => {
              if (e.key !== "Enter" && e.key !== "Escape") return;
              e.preventDefault();
              e.stopPropagation();
              if (e.key === "Enter") void saveEdit();
              else cancelEdit();
            }}
          />
          {#if editError || groupEditError}<p id="mobile-group-error" role="alert" class="px-3 text-body-sm text-[var(--error)]">{editError || groupEditError}</p>{/if}
          <div class="flex gap-2 px-3 pb-2">
            <button class="min-h-11 px-3 rounded-lg bg-[var(--accent)] text-[var(--accent-text)]" disabled={editBusy} onclick={saveEdit}>{editBusy ? "Saving…" : "Save"}</button>
            <button class="min-h-11 px-3 rounded-lg active:bg-[var(--bg-subtle)]" disabled={editBusy} onclick={cancelEdit}>Cancel</button>
          </div>
        {/snippet}

        {#snippet folderRow(node: FolderNode)}
          {@const group = node.folder}
          {@const collapsed = collapsedGroups.has(group.id)}
          {#if editingGroupId === group.id}
            {@render groupNameInput()}
          {:else}
            <div class="mobile-group-heading flex items-center">
            <button
              class="flex-1 min-w-0 min-h-11 flex items-center gap-2 px-3 rounded-lg text-left
                     text-caption font-semibold
                     text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
              aria-expanded={!collapsed}
              onclick={() => onToggleGroup(group.id)}
              oncontextmenu={signedOut ? undefined : (e) => groupMenu(e, group)}
            >
              <ChevronRight
                size={15}
                class="shrink-0 transition-transform text-[var(--text-faint)]
                       {collapsed ? '' : 'rotate-90'}"
              />
              {#if collapsed}<Folder size={15} class="shrink-0" />{:else}<FolderOpen size={15} class="shrink-0" />{/if}
              <span class="truncate flex-1">{group.name}</span>
              <span class="shrink-0 text-micro tabular-nums text-[var(--text-faint)]" aria-hidden="true">{node.projectCount}</span>
            </button>
            <button data-mobile-group-actions={group.id} class="size-11 shrink-0 grid place-items-center rounded-lg text-[var(--text-muted)] active:bg-[var(--bg-subtle)]" aria-label="Actions for folder {group.name}" aria-haspopup="menu" onclick={(e) => groupMenu(e, group)}><Ellipsis size={18} /></button>
            </div>
          {/if}
          {#if !collapsed}
            <div class="mobile-group-projects">
              {@render treeNodes(node.children, group.id)}
              {#if node.children.length === 0 && !(editingGroupId === NEW_GROUP && newFolderParent === group.id)}
                <p class="px-3 py-2 text-body-sm text-[var(--text-faint)]">Empty</p>
              {/if}
            </div>
          {/if}
        {/snippet}

        {#snippet treeNodes(nodes: TreeNode[], parent: number | null)}
          {@const slot = editingGroupId === NEW_GROUP && newFolderParent === parent ? newFolderSlot(nodes) : -1}
          {#each nodes as node, i (keyOf(node))}
            {#if i === slot}{@render groupNameInput()}{/if}
            {#if node.kind === "folder"}
              {@render folderRow(node)}
            {:else}
              {@render projectRow(node.project)}
            {/if}
          {/each}
          {#if slot === nodes.length}{@render groupNameInput()}{/if}
        {/snippet}

        {#if matches}
          {#each matches as project (project.id)}
            {@render projectRow(project)}
          {:else}
            <div class="px-3 py-6">
              <p class="text-body text-[var(--text-muted)] break-words">No project matches “{query.trim()}”.</p>
              <div class="mt-2 flex flex-wrap gap-2">
                <button class="min-h-11 px-3 rounded-lg text-body text-[var(--text)] border border-[var(--border)] active:bg-[var(--bg-subtle)]" onclick={clearSearch}>Clear search</button>
                {#if !signedOut}
                  <button class="min-h-11 px-3 rounded-lg text-body text-[var(--text)] border border-[var(--border)] active:bg-[var(--bg-subtle)]" onclick={() => controller?.close(onOpenPalette)}>Search issues and pages</button>
                {/if}
              </div>
            </div>
          {/each}
        {:else}
          {@render treeNodes(tree, null)}
        {/if}

        {#if matches}
          <!-- The search result states its own empty case above. -->
        {:else if signedOut && projects.length === 0}
          <p class="px-3 py-8 text-body text-[var(--text-faint)]">No published projects.</p>
        {:else if tree.length === 0 && editingGroupId !== NEW_GROUP}
          <div class="px-3 py-8">
            <p class="text-body text-[var(--text-faint)] mb-3">No projects yet.</p>
            <a
              class="inline-flex items-center min-h-11 px-4 rounded-lg bg-[var(--accent)] text-[var(--accent-text)] text-body-lg font-medium"
              href="#/projects/new"
              onclick={(e) => go(e, "/projects/new")}
            >
              Create a project
            </a>
          </div>
        {/if}
      </nav>

      <div
        class="sidebar-footer shrink-0 flex items-center gap-1 p-2"
      >
        {#if signedOut || !user}
        <!-- LIF-583: the way in, where the account row would be. -->
        <a
          class="mobile-main-row flex-1 min-w-0 min-h-12 flex items-center justify-center gap-2 px-3 rounded-lg
                 text-body-lg font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]"
          href="#/login"
          data-sign-in
          onclick={(e) => go(e, signInRoute())}
        >
          <LogIn size={18} class="shrink-0" />
          Sign in
        </a>
        {:else}
        <a
          class="sidebar-destination mobile-main-row flex-1 min-w-0 min-h-12 flex items-center gap-3 px-2 rounded-lg text-left transition-colors"
          href="#/settings"
          aria-current={isActive("/settings") ? "page" : undefined}
          onclick={(e) => go(e, "/settings")}
        >
          <div
            class="sidebar-avatar size-9 rounded-full
                   grid place-items-center text-caption font-semibold tracking-wide
                   select-none shrink-0"
          >
            {initials(user.display_name || user.username)}
          </div>
          <div class="flex-1 min-w-0">
            <div class="text-body-lg text-[var(--text)] truncate leading-tight">
              {user.display_name || user.username}
            </div>
            <div class="text-micro text-[var(--text-faint)] flex items-center gap-1 leading-tight mt-0.5">
              <Settings size={10} /> Settings
            </div>
          </div>
        </a>
        {/if}
        <button
          class="size-11 shrink-0 grid place-items-center rounded-lg
                 text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
          onclick={onCycleTheme}
          aria-label="Choose theme, current: {themePref}"
          title="Choose theme, current: {themePref}"
          aria-haspopup="menu"
        >
          {#if themePref === "system"}
            <Monitor size={18} />
          {:else if themeResolved === "dark"}
            <Moon size={18} />
          {:else}
            <Sun size={18} />
          {/if}
        </button>
      </div>

      <!-- The thumb row. It takes the dock's place and shape: Back where
           Projects was, then up to four pinned projects, each switching to
           where you last were in it. -->
      <nav class="mobile-pins shrink-0" aria-label="Pinned projects">
        <button class="mobile-pin" onclick={close}>
          <span class="mobile-pin-icon"><ChevronLeft size={22} /></span>
          <span class="mobile-pin-label">Back</span>
        </button>
        {#each pins as project (project.id)}
          {@const href = projectHref(project)}
          <a
            class="mobile-pin"
            href={"#" + href}
            aria-current={isCurrent(project) ? "true" : undefined}
            aria-label="{project.name} ({project.identifier})"
            title={project.name}
            onclick={(e) => go(e, href)}
          >
            <span class="mobile-pin-icon">
              {#if project.emoji}
                <ProjectIcon value={project.emoji} size={20} />
              {:else}
                <span class="sidebar-initials size-6 rounded grid place-items-center text-micro font-medium tracking-tight">
                  {project.identifier.slice(0, 2)}
                </span>
              {/if}
            </span>
            <span class="mobile-pin-label font-mono">{project.identifier}</span>
          </a>
        {/each}
        {#if shortcuts && pins.length === 0 && !signedOut}
          <p class="mobile-pin-hint">Pin projects from their <Ellipsis size={13} class="inline align-[-2px]" aria-hidden="true" /><span class="sr-only">actions</span> menu to keep them here.</p>
        {/if}
      </nav>
    </div>

    <!-- ── Level 1: one project's destinations ───────────────── -->
    <div
      bind:this={projectEl}
      data-mobile-project
      class="absolute inset-0 flex flex-col bg-[var(--chrome)]
             {dragging || paneSnap ? 'transition-none' : 'transition-transform duration-200'}
             ease-[var(--ease-out-expo)]
             {level === 0 && !dragging ? 'pointer-events-none' : ''}"
      style={projectStyle}
      aria-hidden={!open || level === 0}
      inert={!open || level === 0}
    >
      {#if viewProject}
        {@const project = viewProject}
        <div
          class="shrink-0 pt-[max(0.5rem,env(safe-area-inset-top))] border-b border-[var(--border)]"
        >
          <div class="flex items-center gap-1 px-1">
            <button
              class="min-h-11 pl-1 pr-3 flex items-center gap-0.5 rounded-lg
                     text-body text-[var(--accent)] active:bg-[var(--bg-subtle)] transition-colors"
              onclick={pop}
            >
              <ChevronLeft size={20} class="shrink-0" />
              Projects
            </button>
            <div class="flex-1"></div>
            <button
              class="size-11 shrink-0 grid place-items-center rounded-lg
                     text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
              aria-label="Close navigation"
              onclick={close}
            >
              <X size={20} />
            </button>
          </div>
          <div class="flex items-center gap-3 px-4 pt-1 pb-4">
            {#if project.emoji}
              <span class="size-11 grid place-items-center shrink-0">
                <ProjectIcon value={project.emoji} size={32} />
              </span>
            {:else}
              <span
                class="sidebar-initials size-11 rounded-lg
                       grid place-items-center text-body-lg font-medium tracking-tight shrink-0"
              >
                {project.identifier.slice(0, 2)}
              </span>
            {/if}
            <div class="min-w-0 flex-1">
              <h2 class="mobile-project-name font-display text-title tracking-tight text-[var(--text)] leading-tight">
                {project.name}
              </h2>
              <p class="font-mono text-caption text-[var(--text-faint)] leading-tight mt-0.5 break-all">
                {project.identifier}
              </p>
            </div>
          </div>
        </div>

        <nav
          class="mobile-destinations flex-1 min-h-0 overflow-y-auto overscroll-contain px-2 pt-2
                 pb-[max(0.75rem,env(safe-area-inset-bottom))]"
        >
          {#each viewGroups as section (section.group)}
            <section class="mobile-view-group" aria-labelledby="mobile-views-{section.group}">
              <h3
                id="mobile-views-{section.group}"
                class="sidebar-section-label px-3 pt-3 pb-1 text-micro font-semibold uppercase text-[var(--text-faint)]"
              >
                {section.label}
              </h3>
              {#each section.views as dest (dest.slug)}
                {@const href = `/${project.identifier}/${dest.slug}`}
                {@const active = isActive(href)}
                <a
                  class="sidebar-destination w-full min-h-[52px] flex items-center gap-3 px-3 rounded-lg text-left text-body-lg transition-colors"
                  href={"#" + href}
                  aria-current={active ? "page" : undefined}
                  onclick={(e) => go(e, href)}
                >
                  <dest.icon size={18} class="shrink-0" />
                  <span class="flex-1">{dest.label}</span>
                </a>
              {/each}
            </section>
          {/each}
        </nav>
      {:else if level === 1}
        <div class="shrink-0 flex items-center justify-between px-2 pt-[max(0.5rem,env(safe-area-inset-top))] border-b border-[var(--border)]">
          <button class="min-h-11 flex items-center gap-0.5 px-2 rounded-lg text-body text-[var(--accent)] active:bg-[var(--bg-subtle)]" onclick={pop}>
            <ChevronLeft size={20} /> Projects
          </button>
          <button class="size-11 grid place-items-center rounded-lg text-[var(--text-muted)] active:bg-[var(--bg-subtle)]" aria-label="Close navigation" onclick={close}><X size={20} /></button>
        </div>
        <div class="p-4">
          <h2 class="font-display text-title text-[var(--text)]">Project unavailable</h2>
          <p class="mt-2 text-body text-[var(--text-muted)]">This project is no longer in your project list.</p>
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  /* The field, not the bare input, carries focus, and our Clear button
     replaces the browser's own. */
  .mobile-find input:focus-visible {
    outline: none;
  }
  .mobile-find input::-webkit-search-cancel-button {
    appearance: none;
  }
  .mobile-find:focus-within {
    border-color: color-mix(in oklab, var(--sidebar-accent) 55%, var(--border));
    color: var(--text);
  }
  .mobile-find:focus-within > :global(svg) {
    color: var(--sidebar-accent);
  }
  .mobile-project-name {
    overflow-wrap: anywhere;
  }
  .mobile-project-item[data-current-project] .mobile-project-row {
    background: var(--sidebar-selected);
    --text-faint: var(--text-muted);
  }

  /* Same footprint as the phone dock it covers: 66px plus the bottom safe
     area, five equal slots. The panel is viewport-fixed above the dock, so
     the safe area is applied here once and --dock-bottom is not used. */
  .mobile-pins {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    align-items: stretch;
    min-height: calc(66px + env(safe-area-inset-bottom));
    padding: 0.25rem 0.25rem env(safe-area-inset-bottom);
    border-top: 1px solid var(--sidebar-guide, var(--border));
    background: var(--chrome);
  }
  .mobile-pin {
    position: relative;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.1875rem;
    padding: 0.25rem 0.125rem;
    border-radius: 0.625rem;
    color: var(--text-muted);
    text-decoration: none;
    transition:
      transform 120ms var(--ease-out-expo),
      color 120ms var(--ease-out-expo);
  }
  .mobile-pin:active {
    transform: scale(0.94);
  }
  .mobile-pin-icon {
    width: 2rem;
    height: 2rem;
    display: grid;
    place-items: center;
    border-radius: 0.5rem;
    transition: background-color 120ms var(--ease-out-expo);
  }
  .mobile-pin-label {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-micro);
    line-height: 1.2;
  }
  .mobile-pin[aria-current] {
    color: var(--text);
  }
  .mobile-pin[aria-current] .mobile-pin-icon {
    background: var(--sidebar-selected);
    box-shadow: inset 0 0 0 1px color-mix(in oklab, var(--sidebar-accent) 40%, transparent);
  }
  .mobile-pin[aria-current] .mobile-pin-label {
    color: var(--sidebar-accent);
    font-weight: 600;
  }
  .mobile-pin[aria-current]::before {
    content: "";
    position: absolute;
    top: -0.25rem;
    left: 50%;
    width: 1.25rem;
    height: 3px;
    translate: -50% 0;
    border-radius: 0 0 3px 3px;
    background: var(--sidebar-accent);
  }
  @media (hover: hover) {
    .mobile-pin:hover .mobile-pin-icon {
      background: var(--sidebar-hover);
    }
  }
  .mobile-pin-hint {
    grid-column: 2 / -1;
    align-self: center;
    padding: 0 0.75rem;
    font-size: var(--text-caption, 0.8125rem);
    line-height: 1.35;
    color: var(--text-faint);
  }
  @media (prefers-reduced-motion: reduce) {
    .mobile-pin,
    .mobile-pin-icon {
      transition: none;
    }
    .mobile-pin:active {
      transform: none;
    }
  }
</style>
