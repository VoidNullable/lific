<script lang="ts">
  // Issue list, board and graph toolbar. One row: the scope picker (All,
  // Recent, Open or Closed issues, with counts), the view switch where
  // there is room, then search, Filter, View and New. Below that, a board
  // keeps its column strip, and active filters spell themselves out as
  // removable chips.
  //
  // On a phone the row keeps the scope picker, Filter (which carries issue
  // search, since the header's magnifier searches the workspace), an
  // options menu and one New button. List, Board and Graph live in the
  // dock's Issues menu there. While issues are selected the row becomes
  // the selection header: exit, count and Select all.
  //
  // Takes the shared IssueListState (`view`) so filters / sort / display /
  // popover state are read and mutated directly on it. Data-derived inputs
  // (option lists, tallies, count label) and the few component-owned bits
  // (navigate, searchInputEl, inline-create trigger) come in as props.
  import type { IssueAssignee, Label, Module } from "../api";
  import {
    Plus, Search, ChevronDown, Signal, SlidersHorizontal, ListFilter,
    ArrowDown, ArrowUp, Hash, Clock, History, Check, PenLine,
    Rows3, Layers, Ellipsis, X, SquareCheckBig, Keyboard,
  } from "lucide-svelte";
  import { tick } from "svelte";
  import Tooltip from "../Tooltip.svelte";
  import SignInButton from "../SignInButton.svelte";
  import { isSignedOut } from "../signedOut";
  import StatusIcon from "../StatusIcon.svelte";
  import FilterModal from "./FilterModal.svelte";
  import FilterChips from "./FilterChips.svelte";
  import SavedViews from "./SavedViews.svelte";
  import type { SortField } from "./sort";
  import { STATUSES, statusLabel, type GroupBy, type Density, type LaneBy } from "./grouping";
  import type { IssueListState } from "./state.svelte";
  import { toggleShortcutHelp } from "../shortcutHelpState.svelte";
  import { menuItems } from "../dock/views";
  import { scopeCounts } from "./scope";

  /** List, Board and Graph, labelled and marked as in the dock's Issues menu. */
  const issueViews = menuItems("issues");

  let {
    view,
    projectIdentifier,
    layout,
    navigate,
    statusCounts,
    countsLoading = false,
    countLabel,
    changedCount = 0,
    onCycleChanged = () => {},
    labels,
    modules,
    assignees = [],
    priorityCssColor,
    searchInputEl = $bindable(),
    onOpenSearch,
    onQuickCreate,
    canEdit = true,
    selectableCount = 0,
    selectedCount = 0,
    selectionBusy = false,
    onSelectAll = () => {},
    onClearSelection = () => {},
    boardLeading,
  }: {
    view: IssueListState;
    projectIdentifier: string;
    layout: "list" | "board" | "graph";
    navigate: (path: string) => void;
    statusCounts: { status: string; count: number }[];
    /** True until the tallies are known: the scope menu omits its numbers
     *  rather than showing a misleading zero. */
    countsLoading?: boolean;
    countLabel: string;
    /** LIF-153: changed rows the list can step through from the toolbar.
     *  A grouped list puts this on each group's header instead and passes
     *  0; 0 hides the chip. */
    changedCount?: number;
    /** Moves keyboard focus to the next changed row (and marks it seen). */
    onCycleChanged?: () => void;
    /** Label + module lists feed the filter modal's Label / Module sections. */
    labels: Label[];
    modules: Module[];
    /** LIF-147: people named on this project's issues, for the filter. */
    assignees?: IssueAssignee[];
    priorityCssColor: (p: string) => string;
    /** The search <input> DOM ref the parent focuses on `/` and openSearch. */
    searchInputEl: HTMLInputElement | null;
    onOpenSearch: () => void;
    onQuickCreate: () => void;
    /** LIF-234: when false (a viewer on this project), creation and
     *  selection are hidden. */
    canEdit?: boolean;
    /** LIF-149: how many rows the list shows (what Select all selects), how
     *  many are selected, and whether a bulk action is in flight. */
    selectableCount?: number;
    selectedCount?: number;
    selectionBusy?: boolean;
    onSelectAll?: () => void;
    /** Clear the selection and leave selection mode. */
    onClearSelection?: () => void;
    /** Board only: the column strip under the toolbar. It hides and shows
     *  columns, or jumps between them on a phone. */
    boardLeading?: import("svelte").Snippet;
  } = $props();

  // ── Scope ──
  const SCOPES = [
    { id: "all", label: "All" },
    { id: "recent", label: "Recent" },
    { id: "open", label: "Open" },
    { id: "closed", label: "Closed" },
  ] as const;
  let counts = $derived(countsLoading ? null : scopeCounts(statusCounts));
  function scopeCount(id: typeof SCOPES[number]["id"]): number | null {
    if (!counts || id === "recent") return null;
    return counts[id];
  }
  let scopeLabel = $derived(SCOPES.find((s) => s.id === view.issueSubTab)?.label ?? "All");

  // ── Width ──
  // The toolbar's own width, so a tablet with the sidebar open folds like a
  // phone. Phone-width rows move issue search into Filter, so the search
  // chip has to say when a query is narrowing the list.
  // Measure the field's visibility so the chips follow the same container
  // breakpoint even when the reader changes the font size.
  let searchWidth = $state(0);
  let searchInBar = $derived(searchWidth > 0);

  let filterCount = $derived(
    view.activeFilterCount() + (!searchInBar && view.searchQuery.trim() ? 1 : 0),
  );
  let showChips = $derived(view.hasActiveFilters() || (!searchInBar && !!view.searchQuery.trim()));
  let narrowed = $derived(view.hasActiveFilters() || !!view.searchQuery.trim());
  let compactScope = $derived(changedCount > 0 || view.issueSubTab !== "all" || narrowed || (!canEdit && isSignedOut()));

  // The board's column strip has a hidden scrollbar. Fade only the edges
  // that still have controls beyond them.
  let columns = $state<HTMLDivElement | null>(null);
  let fadeStart = $state(false);
  let fadeEnd = $state(false);
  function measureColumns() {
    if (!columns) return;
    fadeStart = columns.scrollLeft > 1;
    fadeEnd = columns.scrollLeft + columns.clientWidth < columns.scrollWidth - 1;
  }
  $effect(() => {
    if (!columns) return;
    const observer = new ResizeObserver(measureColumns);
    observer.observe(columns);
    if (columns.firstElementChild) observer.observe(columns.firstElementChild);
    return () => observer.disconnect();
  });

  // LIF-153: capped so the chip has a known maximum width on a phone.
  let changedLabel = $derived(changedCount > 99 ? "99+" : String(changedCount));

  // ── Selection header ──
  let selecting = $derived(layout === "list" && canEdit && (view.selectMode || selectedCount > 0));
  let allSelected = $derived(selectableCount > 0 && selectedCount >= selectableCount);

  let sortLabel = $derived(
    view.sortField === "age"
      ? "Age"
      : view.sortField === "updated"
        ? "Updated"
        : view.sortField === "number"
          ? "Issue number"
          : "Priority",
  );

  /** The View menu has something to offer on this layout. The graph has no
   *  sort, display or saved views (its layout is the relations). */
  let hasViewMenu = $derived(layout !== "graph");

  function closeAll() {
    view.closePopovers();
  }

  // ── Menu focus ──
  // Both menus take focus when they open and hand it back to their trigger
  // when they close, unless the person already moved it somewhere else.
  const FOCUSABLE =
    'a[href], button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])';
  let scopeTrigger = $state<HTMLButtonElement | null>(null);
  let scopeMenu = $state<HTMLDivElement | null>(null);
  let viewTrigger = $state<HTMLButtonElement | null>(null);
  let viewPanel = $state<HTMLDivElement | null>(null);
  const VIEW_PANEL_ID = "issue-view-options";

  function followFocus(
    open: boolean,
    panel: () => HTMLElement | null,
    trigger: () => HTMLElement | null,
    first: (p: HTMLElement) => HTMLElement | null,
  ) {
    if (open) {
      tick().then(() => {
        const p = panel();
        if (p) first(p)?.focus({ preventScroll: true });
      });
      return;
    }
    const active = document.activeElement;
    const p = panel();
    if (active === null || active === document.body || (active instanceof Node && !!p?.contains(active))) {
      trigger()?.focus({ preventScroll: true });
    }
  }

  let scopeWasOpen = false;
  $effect(() => {
    const open = view.scopeOpen;
    if (open === scopeWasOpen) return;
    scopeWasOpen = open;
    followFocus(open, () => scopeMenu, () => scopeTrigger, (p) =>
      p.querySelector<HTMLElement>('[aria-checked="true"]') ?? p.querySelector<HTMLElement>(FOCUSABLE));
  });

  let viewWasOpen = false;
  $effect(() => {
    const open = view.overflowOpen;
    if (open === viewWasOpen) return;
    viewWasOpen = open;
    followFocus(open, () => viewPanel, () => viewTrigger, (p) => {
      p.scrollTop = 0;
      return [...p.querySelectorAll<HTMLElement>(FOCUSABLE)].find((el) => el.getClientRects().length) ?? null;
    });
  });

  function scopeKeydown(e: KeyboardEvent) {
    const items = [...(scopeMenu?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      const step = e.key === "ArrowDown" ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      (e.key === "Home" ? items[0] : items[items.length - 1])?.focus();
    } else if (e.key === "Escape" || e.key === "Tab") {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
      }
      view.scopeOpen = false;
    }
  }

  function panelKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !e.defaultPrevented) {
      e.preventDefault();
      e.stopPropagation();
      view.overflowOpen = false;
    }
  }

  const toolBtn =
    "touch-target h-9 flex items-center justify-center gap-1.5 rounded-md text-body-sm font-medium transition-colors";
  const menuRow =
    "w-full flex items-center gap-2.5 px-2.5 h-8 pointer-coarse:h-10 rounded-md text-left text-body-sm transition-colors";
  const menuHead =
    "px-2.5 pt-2 pb-1 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]";
  const choice = (on: boolean) =>
    `h-8 pointer-coarse:h-9 flex items-center justify-center gap-1.5 rounded-md border text-body-sm transition-colors ${
      on
        ? "border-[var(--accent)] text-[var(--text)] bg-[var(--accent-subtle)] font-medium"
        : "border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]"
    }`;
</script>

{#snippet sortRow(field: SortField, label: string, Icon: typeof Hash)}
  {@const active = view.sortField === field}
  <button
    class="{menuRow} justify-between
           {active
      ? 'text-[var(--text)] bg-[var(--bg-subtle)] font-medium'
      : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
    aria-pressed={active}
    onclick={() => view.selectSort(field)}
  >
    <span class="flex items-center gap-2.5">
      <Icon size={14} class="shrink-0" />
      {label}
    </span>
    {#if active}
      <span class="text-[var(--accent)] flex items-center gap-1 text-micro font-medium">
        {view.sortDir === "asc" ? "Asc" : "Desc"}
        {#if view.sortDir === "asc"}<ArrowUp size={13} />{:else}<ArrowDown size={13} />{/if}
      </span>
    {/if}
  </button>
{/snippet}

{#snippet laneRow(val: LaneBy, label: string, Icon: typeof Layers | null)}
  {@const active = view.laneBy === val}
  <button
    class="{menuRow} justify-between
           {active
      ? 'text-[var(--text)] bg-[var(--bg-subtle)] font-medium'
      : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
    aria-pressed={active}
    onclick={() => view.setLaneBy(projectIdentifier, val)}
  >
    <span class="flex items-center gap-2.5">
      {#if Icon}<Icon size={14} class="shrink-0" />{:else}<span class="size-[14px] shrink-0"></span>{/if}
      {label}
    </span>
    {#if active}<Check size={13} class="text-[var(--accent)]" />{/if}
  </button>
{/snippet}

<div class="@container relative w-full flex flex-col" data-issue-toolbar>
  {#if selecting}
    <!-- ── Selection header ── -->
    <div class="flex items-center gap-2 pl-2 pr-3 @xl:pl-4 @xl:pr-6 h-[3.25rem] md:h-16" data-selection-header>
      <Tooltip content="Clear selection  ·  Esc" placement="bottom">
        <button
          class="touch-target size-9 grid place-items-center rounded-md text-[var(--text-muted)]
                 hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Exit selection"
          disabled={selectionBusy}
          onclick={(e) => { e.stopPropagation(); onClearSelection(); }}
        >
          <X size={18} />
        </button>
      </Tooltip>
      <h1 class="text-body-lg font-semibold text-[var(--text)] tabular-nums" aria-live="polite">
        {selectedCount > 0 ? `${selectedCount} selected` : "Select issues"}
      </h1>
      <div class="flex-1"></div>
      {#if selectableCount > 0}
        <Tooltip content={allSelected ? null : "Select all  ·  Ctrl+A"} placement="bottom">
          <button
            class="touch-target h-9 px-2 rounded-md text-body-sm font-medium text-[var(--accent)]
                   hover:bg-[var(--accent-subtle)] transition-colors disabled:opacity-50"
            disabled={selectionBusy}
            onclick={(e) => {
              e.stopPropagation();
              if (allSelected) {
                view.selectedIds = new Set();
                view.lastSelectedIdx = -1;
                view.selectMode = true;
              } else {
                view.selectMode = true;
                onSelectAll();
              }
            }}
          >
            {allSelected ? "Deselect all" : "Select all"}
          </button>
        </Tooltip>
      {/if}
    </div>
  {/if}
  <!-- Keep SavedViews mounted even when the menu is closed. Its first
       load applies the user's default view without opening the menu. -->
  <div class="relative {selecting ? 'hidden' : 'flex'} items-center gap-0.5 @xl:gap-2 pl-3 pr-2 @xl:px-6 h-[3.25rem] md:h-16">
    <h1 class="sr-only">{layout === "board" ? "Board" : layout === "graph" ? "Graph" : "Issues"}</h1>

    <!-- Scope: which issues every view shows. Shared by List, Board and
         Graph, so switching views keeps the set. -->
    <div class="relative min-w-0 @xl:shrink-0">
      <button
        bind:this={scopeTrigger}
        class="touch-target min-w-0 max-w-full h-9 flex items-center gap-1.5 pl-1.5 pr-1 rounded-md
               font-display text-[1.125rem] md:text-[1.1875rem] font-semibold tracking-tight text-[var(--text)]
               {compactScope ? '@max-[23rem]:text-body-lg @max-[23rem]:gap-1 @max-[23rem]:pr-0' : ''}
               hover:bg-[var(--bg-subtle)] transition-colors"
        aria-haspopup="menu"
        aria-label="{scopeLabel} issues"
        aria-expanded={view.scopeOpen}
        data-issue-scope={view.issueSubTab}
        onclick={(e) => {
          e.stopPropagation();
          const open = !view.scopeOpen;
          closeAll();
          view.scopeOpen = open;
        }}
      >
        <span class="truncate">{scopeLabel}<span class={compactScope ? 'hidden @[23rem]:inline' : ''}>{" issues"}</span></span>
        <ChevronDown
          size={16}
          class="shrink-0 text-[var(--text-muted)] motion-safe:transition-transform {view.scopeOpen ? 'rotate-180' : ''}"
        />
      </button>
      {#if view.scopeOpen}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          bind:this={scopeMenu}
          role="menu"
          tabindex="-1"
          aria-label="Show issues"
          class="popover-in origin-top-left absolute left-0 top-full mt-1 z-30 w-[220px]
                 bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-lg p-1"
          onclick={(e) => e.stopPropagation()}
          onkeydown={scopeKeydown}
        >
          {#each SCOPES as scope (scope.id)}
            {@const on = view.issueSubTab === scope.id}
            {@const n = scopeCount(scope.id)}
            <button
              role="menuitemradio"
              aria-checked={on}
              tabindex={on ? 0 : -1}
              data-scope-option={scope.id}
              class="{menuRow} {on ? 'text-[var(--text)] font-medium bg-[var(--bg-subtle)]' : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
              onclick={() => {
                view.selectIssueSubTab(scope.id);
                view.scopeOpen = false;
              }}
            >
              <span class="flex-1">{scope.label} issues</span>
              {#if n !== null}
                <span class="tabular-nums text-caption text-[var(--text-faint)]">{n}</span>
              {/if}
              <span class="w-[13px] shrink-0">{#if on}<Check size={13} class="text-[var(--accent)]" />{/if}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
    {#if narrowed && countLabel}
      <span class="hidden @xl:inline shrink-0 text-caption tabular-nums text-[var(--text-faint)]" data-issue-count>{countLabel}</span>
    {/if}

    <!-- View switch: the same three views as the dock's Issues menu. Real
         links, so a modified click opens a tab. Where it doesn't fit, the
         dock (phones) or the sidebar's Issues menu offers them. -->
    <nav
      class="hidden @[60rem]:flex items-center gap-0.5 ml-3 pl-4 border-l border-[var(--border)] h-5"
      aria-label="Issue views"
    >
      {#each issueViews as item (item.slug)}
        {@const mode = item.slug === "issues" ? "list" : item.slug}
        {@const path = `/${projectIdentifier}/${item.slug}`}
        <a
          href="#{path}"
          data-issue-view={mode}
          class="flex items-center gap-1.5 h-8 px-2.5 rounded-md text-body-sm font-medium transition-colors
                 {layout === mode
            ? 'bg-[var(--surface)] text-[var(--text)]'
            : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
          aria-current={layout === mode ? "page" : undefined}
          onclick={(e) => {
            if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
            e.preventDefault();
            if (layout !== mode) navigate(path);
          }}
        >
          <item.icon size={14} class="shrink-0" />
          {item.label}
        </a>
      {/each}
    </nav>

    <div class="flex-1"></div>

    <!-- LIF-153: step through what changed since the last visit. A grouped
         list puts this on each group's header instead. -->
    {#if layout === "list" && changedCount > 0}
      <Tooltip content={`${changedCount} updated since you last looked  ·  click to step through`} placement="bottom">
        <button
          class="shrink-0 h-7 flex items-center gap-1.5 px-2 @xl:px-2.5 mr-1 rounded-full
                 text-caption font-medium tabular-nums
                 text-[var(--accent)] bg-[var(--accent-subtle)]
                 hover:bg-[var(--accent)] hover:text-[var(--accent-text)] transition-colors"
          aria-label={`${changedCount} updated since you last looked. Focus the next one.`}
          data-changed-chip
          onclick={(e) => {
            e.stopPropagation();
            closeAll();
            onCycleChanged();
          }}
        >
          <span class="relative flex size-1.5 shrink-0" aria-hidden="true">
            <span class="changed-ping absolute inset-0 rounded-full bg-current"></span>
            <span class="relative size-1.5 rounded-full bg-current"></span>
          </span>
          <span>{changedLabel}</span>
          <span class="hidden @[72rem]:inline">updated</span>
        </button>
      </Tooltip>
    {/if}

    <!-- Search. A field once the toolbar is wide enough; narrower, an icon
         that opens the field over the row. Phones search from Filter. -->
    {#if !view.searchExpanded}
      <button
        aria-label="Search issues"
        class="max-md:hidden @3xl:hidden {toolBtn} w-9 text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]"
        onclick={(e) => { e.stopPropagation(); closeAll(); onOpenSearch(); }}
      >
        <Search size={17} />
      </button>
    {/if}
    <div
      bind:clientWidth={searchWidth}
      class="{view.searchExpanded ? '@max-3xl:flex' : '@max-3xl:hidden'}
             @max-3xl:absolute @max-3xl:inset-0 @max-3xl:z-20 @max-3xl:bg-[var(--chrome)]
             @max-3xl:items-center @max-3xl:px-3 @3xl:mr-1
             min-w-0 @3xl:w-[180px] @5xl:w-[200px] @7xl:focus-within:w-[280px]
             {view.searchQuery ? '@7xl:w-[280px]' : ''}
             motion-safe:transition-[width] motion-safe:duration-200"
    >
      <div class="relative w-full group/search">
        <div class="absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none text-[var(--text-faint)]
                    group-focus-within/search:text-[var(--accent)] transition-colors">
          <Search size={14} />
        </div>
        <input
          type="text"
          placeholder="Search issues"
          enterkeyhint="search"
          aria-label="Search issues"
          bind:this={searchInputEl}
          bind:value={view.searchQuery}
          onblur={() => (view.searchExpanded = false)}
          onkeydown={(e) => {
            if (e.key === "Escape" || (e.key === "Enter" && view.searchExpanded)) {
              e.preventDefault();
              if (e.key === "Escape") view.searchQuery = "";
              view.searchExpanded = false;
              (e.currentTarget as HTMLInputElement).blur();
            }
          }}
          class="peer w-full h-9 pl-8 pr-8 text-body-sm rounded-lg
                 border border-[var(--border)] bg-[var(--bg)]
                 text-[var(--text)] placeholder:text-[var(--text-faint)]
                 hover:border-[var(--text-faint)]
                 focus:border-[var(--accent)] focus:bg-[var(--surface)]
                 focus:shadow-[0_0_0_3px_var(--accent-subtle)]
                 outline-none transition-[border-color,box-shadow,background] duration-200"
        />
        {#if view.searchQuery}
          <button
            class="absolute right-1.5 top-1/2 -translate-y-1/2 size-6 grid place-items-center rounded
                   text-[var(--text-faint)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]"
            aria-label="Clear search"
            onmousedown={(e) => e.preventDefault()}
            onclick={(e) => { e.stopPropagation(); view.searchQuery = ""; searchInputEl?.focus(); }}
          >
            <X size={12} />
          </button>
        {:else}
          <kbd
            class="hidden @3xl:grid absolute right-2 top-1/2 -translate-y-1/2 pointer-events-none
                   place-items-center min-w-[1.15rem] h-[1.15rem] px-1 rounded
                   font-mono text-micro text-[var(--text-faint)]
                   peer-focus:opacity-0 transition-opacity"
          >/</kbd>
        {/if}
      </div>
    </div>

    <!-- Unified filter (LIF-222). The chips below say what's on. -->
    <Tooltip content={view.filterOpen ? null : "Filter  ·  F"} placement="bottom">
      <button
        class="{toolBtn} min-w-9 @[52rem]:px-2.5
               {view.filterOpen || filterCount > 0
          ? 'text-[var(--text)] bg-[var(--bg-subtle)]'
          : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
        aria-label={filterCount > 0 ? `Filter, ${filterCount} active` : "Filter"}
        aria-haspopup="dialog"
        aria-expanded={view.filterOpen}
        data-filter-trigger
        onclick={(e) => {
          e.stopPropagation();
          const open = !view.filterOpen;
          closeAll();
          view.filterOpen = open;
        }}
      >
        <ListFilter size={17} class="shrink-0" />
        <span class="hidden @[52rem]:inline">Filter</span>
        {#if filterCount > 0}
          <span
            class="grid place-items-center min-w-[1.05rem] h-[1.05rem] px-1
                   rounded-full bg-[var(--accent)] text-[var(--accent-text)]
                   font-mono text-micro leading-none tabular-nums"
            aria-hidden="true"
          >
            {filterCount}
          </span>
        {/if}
      </button>
    </Tooltip>

    <FilterModal {view} {labels} {modules} {assignees} {priorityCssColor} />

    <!-- View: display, sort, saved views, selection and creation options. -->
    {#if hasViewMenu}
      <div class="@xl:relative">
        <button
          bind:this={viewTrigger}
          class="{toolBtn} min-w-9 @[52rem]:px-2.5
                 {view.overflowOpen
            ? 'text-[var(--text)] bg-[var(--bg-subtle)]'
            : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
          aria-label="View options"
          aria-expanded={view.overflowOpen}
          aria-controls={VIEW_PANEL_ID}
          onclick={(e) => {
            e.stopPropagation();
            const open = !view.overflowOpen;
            closeAll();
            view.overflowOpen = open;
          }}
        >
          <span class="@xl:hidden"><Ellipsis size={18} /></span>
          <span class="hidden @xl:flex"><SlidersHorizontal size={16} /></span>
          <span class="hidden @[52rem]:inline">View</span>
        </button>
          <!-- Saved views and option groups have their own keyboard controls. -->
          <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <div
            id={VIEW_PANEL_ID}
            bind:this={viewPanel}
            role="region"
            aria-label="View options"
            class="{view.overflowOpen ? 'popover-in' : 'hidden'} origin-top-right absolute right-2 @xl:right-0 top-full @xl:mt-1.5 z-30
                   w-[280px] max-w-[calc(100vw-1rem)]
                   max-h-[calc(100dvh-8rem-var(--dock-bottom,0px))] md:max-h-[calc(100dvh-5rem)] overflow-y-auto overscroll-contain
                   bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-lg p-1.5"
            onclick={(e) => e.stopPropagation()}
            onkeydown={panelKeydown}
          >
            {#if canEdit && layout === "list" && selectableCount > 0}
              <button
                class="{menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
                data-enter-selection
                onclick={() => { closeAll(); view.selectMode = true; }}
              >
                <SquareCheckBig size={14} class="text-[var(--text-muted)]" />
                <span class="flex-1">Select issues</span>
                <kbd aria-hidden="true" class="hidden [@media(hover:hover)]:inline text-micro font-mono text-[var(--text-faint)]">X</kbd>
              </button>
            {/if}

            <SavedViews {view} {projectIdentifier} layout={layout === "board" ? "board" : "list"} {navigate} />

            {#if layout === "list"}
              <div class={menuHead}>Group by</div>
              <div class="grid grid-cols-2 gap-1 px-1 pb-1">
                {#each [["status", "Status"], ["priority", "Priority"], ["module", "Module"], ["none", "None"]] as [val, label] (val)}
                  <button
                    class={choice(view.groupBy === val)}
                    aria-pressed={view.groupBy === val}
                    onclick={() => { view.groupBy = val as GroupBy; }}
                  >
                    {label}
                  </button>
                {/each}
              </div>
              <div class={menuHead}>Density</div>
              <div class="grid grid-cols-2 gap-1 px-1 pb-1">
                {#each [["compact", "Compact"], ["comfortable", "Comfortable"]] as [val, label] (val)}
                  <button
                    class={choice(view.density === val)}
                    aria-pressed={view.density === val}
                    onclick={() => { view.density = val as Density; }}
                  >
                    {label}
                  </button>
                {/each}
              </div>
            {/if}

            {#if layout === "board"}
              <!-- The phone's strip jumps to a column, so hiding one is here. -->
              <div class="md:hidden" role="group" aria-label="Show columns" data-column-visibility>
                <div class={menuHead}>Show columns</div>
                {#each STATUSES as status (status)}
                  {@const shown = !view.hiddenStatuses.has(status)}
                  <button
                    class="{menuRow} hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]
                           {shown ? 'text-[var(--text)]' : 'text-[var(--text-muted)]'}"
                    role="checkbox"
                    aria-checked={shown}
                    onclick={() => view.toggleStatusVisibility(projectIdentifier, status)}
                  >
                    <StatusIcon {status} size={14} />
                    <span class="flex-1">{statusLabel(status)}</span>
                    {#if shown}<Check size={13} class="text-[var(--accent)]" />{/if}
                  </button>
                {/each}
              </div>
              <div class={menuHead}>Swimlanes</div>
              {@render laneRow("none", "None", null)}
              {@render laneRow("module", "Module", Layers)}
              {@render laneRow("priority", "Priority", Signal)}
            {/if}

            <div class="{menuHead} flex items-center justify-between">
              <span>Sort by</span>
              <span class="normal-case tracking-normal font-normal">{sortLabel}</span>
            </div>
            {@render sortRow("priority", "Priority", Signal)}
            {@render sortRow("age", "Age", Clock)}
            {@render sortRow("updated", "Updated", History)}
            {@render sortRow("number", "Issue number", Hash)}
            <p class="px-2.5 pt-1 pb-1.5 text-micro text-[var(--text-faint)] leading-snug">
              Pick the active sort again to flip its direction.
            </p>

            {#if canEdit && layout === "list"}
              <div class="my-1.5 mx-1 h-px bg-[var(--border)]"></div>
              <div class={menuHead}>Create</div>
              <button
                class="{menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
                onclick={() => { closeAll(); navigate(`/${projectIdentifier}/issues/new`); }}
              >
                <PenLine size={14} class="text-[var(--text-muted)]" />
                Open full editor
              </button>
              {#each ["backlog", "todo", "active"] as s (s)}
                <button
                  class="{menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
                  onclick={() => { closeAll(); navigate(`/${projectIdentifier}/issues/new?status=${s}`); }}
                >
                  <StatusIcon status={s} size={14} />
                  {`New in ${s[0].toUpperCase()}${s.slice(1)}`}
                </button>
              {/each}
              <div class="my-1.5 mx-1 h-px bg-[var(--border)]"></div>
            {/if}
            <button
              class="hidden [@media(hover:hover)]:flex {menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
              onclick={() => { closeAll(); toggleShortcutHelp(); }}
            >
              <Keyboard size={14} class="text-[var(--text-muted)]" />
              <span class="flex-1">Keyboard shortcuts</span>
              <kbd class="text-micro font-mono text-[var(--text-faint)]">?</kbd>
            </button>
          </div>
      </div>
    {/if}

    <!-- The list has one New button. Board and Graph keep the status
         shortcuts beside New, since both open the full editor directly. -->
    {#if canEdit}
      <div class="relative ml-0.5 @xl:ml-1">
        {#if layout === "list"}
        <!-- Phone: a 44px target around a 36px button. -->
        <button
          class="group h-11 w-11 @xl:w-auto grid place-items-center focus:outline-none"
          aria-label="New issue"
          data-new-issue
          onclick={(e) => {
            e.stopPropagation();
            closeAll();
            onQuickCreate();
          }}
        >
          <span
            class="size-9 @xl:w-auto @xl:px-3.5 flex items-center justify-center gap-1.5 rounded-lg text-body-sm font-semibold
                   text-[var(--btn-success-text)] bg-[var(--btn-success)] group-hover:bg-[var(--btn-success-hover)]
                   group-focus-visible:ring-2 group-focus-visible:ring-[var(--btn-success)] group-focus-visible:ring-offset-1
                   group-focus-visible:ring-offset-[var(--chrome)] motion-safe:group-active:scale-[0.96]"
          >
            <Plus size={19} strokeWidth={2.1} />
            <span class="hidden @xl:inline whitespace-nowrap">New issue</span>
          </span>
        </button>
        {:else}
        <div
          class="flex items-stretch h-9 rounded-lg overflow-hidden
                 shadow-[0_1px_2px_rgba(0,0,0,0.18),inset_0_1px_0_rgba(255,255,255,0.18)]
                 focus-within:ring-2 focus-within:ring-[var(--btn-success)]
                 focus-within:ring-offset-1 focus-within:ring-offset-[var(--chrome)]"
        >
          <button
            class="group flex items-center gap-1.5 pl-3 pr-2.5
                   text-body-sm font-semibold text-[var(--btn-success-text)]
                   bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]
                   transition-colors focus:outline-none motion-safe:active:scale-[0.97]"
            aria-label="New issue"
            title="New issue  ·  C"
            onclick={(e) => {
              e.stopPropagation();
              closeAll();
              onQuickCreate();
            }}
          >
            <Plus
              size={16}
              class="motion-safe:transition-transform motion-safe:duration-300 motion-safe:group-hover:rotate-90"
            />
            <span class="hidden @xl:inline">New issue</span>
          </button>
          <div class="w-px bg-black/15"></div>
          <button
            class="flex items-center justify-center px-1.5
                   text-[var(--btn-success-text)] bg-[var(--btn-success)]
                   hover:bg-[var(--btn-success-hover)] transition-colors
                   focus:outline-none motion-safe:active:scale-[0.97]"
            aria-label="More create options"
            aria-haspopup="menu"
            aria-expanded={view.newMenuOpen}
            onclick={(e) => {
              e.stopPropagation();
              const open = !view.newMenuOpen;
              closeAll();
              view.newMenuOpen = open;
            }}
          >
            <ChevronDown size={14} class="motion-safe:transition-transform {view.newMenuOpen ? 'rotate-180' : ''}" />
          </button>
        </div>

        {#if view.newMenuOpen}
          <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <div
            role="menu"
            tabindex="-1"
            class="popover-in origin-top-right absolute right-0 top-full mt-1.5 z-30 w-[220px]
                   bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-lg p-1"
            onclick={(e) => e.stopPropagation()}
          >
            <button
              role="menuitem"
              class="{menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
              onclick={() => { view.newMenuOpen = false; onQuickCreate(); }}
            >
              <Plus size={14} class="text-[var(--success)]" />
              <span class="flex-1">Quick create</span>
              <kbd class="px-1.5 py-0.5 rounded border border-[var(--border)] bg-[var(--bg-subtle)] text-[var(--text)] font-mono text-micro leading-none shrink-0">C</kbd>
            </button>
            <button
              role="menuitem"
              class="{menuRow} text-[var(--text)] hover:bg-[var(--bg-subtle)]"
              onclick={() => { view.newMenuOpen = false; navigate(`/${projectIdentifier}/issues/new`); }}
            >
              <PenLine size={14} class="text-[var(--text-muted)]" />
              <span class="flex-1">Open full editor</span>
            </button>
            <div class="my-1 mx-1 h-px bg-[var(--border)]"></div>
            <div class="px-2.5 pb-1 pt-1 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
              New in status
            </div>
            {#each ["backlog", "todo", "active"] as s (s)}
              <button
                role="menuitem"
                class="{menuRow} capitalize text-[var(--text)] hover:bg-[var(--bg-subtle)]"
                onclick={() => { view.newMenuOpen = false; navigate(`/${projectIdentifier}/issues/new?status=${s}`); }}
              >
                <StatusIcon status={s} size={14} />
                <span class="flex-1">{s}</span>
              </button>
            {/each}
          </div>
        {/if}
        {/if}
      </div>
    {:else if isSignedOut()}
      <!-- LIF-583: where New issue would be, for a signed-out reader. -->
      <SignInButton class="shrink-0 whitespace-nowrap" />
    {/if}
  </div>

  <!-- The board's columns. The strip pans sideways on a narrow board. -->
  {#if boardLeading}
    <div
      bind:this={columns}
      onscroll={measureColumns}
      data-fade-start={fadeStart || undefined}
      data-fade-end={fadeEnd || undefined}
      style:mask-image={fadeStart || fadeEnd
        ? `linear-gradient(to right, ${fadeStart ? 'transparent, #000 2rem' : '#000'}, ${fadeEnd ? '#000 calc(100% - 2rem), transparent' : '#000'})`
        : undefined}
      class="flex items-center px-3 @xl:px-6 h-11 overflow-x-auto overscroll-x-contain
             [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
      data-board-columns
    >
      <div class="shrink-0">{@render boardLeading()}</div>
    </div>
  {/if}

  <!-- What the filters are doing, only while they do something. -->
  {#if showChips}
    <div class="tier-in px-3 @xl:px-6 py-2 border-t border-[var(--border)]" data-filter-chips>
      <FilterChips {view} {labels} {modules} includeSearch={!searchInBar} />
    </div>
  {/if}
</div>

<style>
  @keyframes ping {
    75%,
    100% {
      transform: scale(2.4);
      opacity: 0;
    }
  }
  .changed-ping {
    animation: ping 1.6s cubic-bezier(0, 0, 0.2, 1) 3;
  }
</style>
