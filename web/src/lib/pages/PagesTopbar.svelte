<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import { Check, ChevronDown, Ellipsis, ListFilter, Plus, Search, SlidersHorizontal, SquareCheck, X } from "lucide-svelte";
  import type { Label, PageMetaPerson } from "../api";
  import SignInButton from "../SignInButton.svelte";
  import { isSignedOut } from "../signedOut";
  import { safeLabelColor } from "../labelColors";
  import EditorMark from "./EditorMark.svelte";
  import {
    filterCount, hasFixedStatus, LIVE_STATUSES, PAGE_GROUPS, PAGE_SORTS, personLabel, STATUS_LABEL,
    type EditorFilter, type FolderScope, type PageGroup, type PageSort,
  } from "./list";
  import type { PageListView } from "./state.svelte";

  let {
    view, count, scope, scopeLabel, labels, editors, changedCount, onCycleChanged,
    canEdit, onNewPage, onSelectAll, dragging, children, searchInputEl = $bindable(),
  }: {
    view: PageListView;
    count: number | null;
    scope: FolderScope;
    scopeLabel: string;
    labels: Label[];
    editors: PageMetaPerson[];
    changedCount: number;
    onCycleChanged: () => void;
    canEdit: boolean;
    onNewPage: () => void;
    onSelectAll: () => void;
    dragging: boolean;
    children: Snippet;
    searchInputEl?: HTMLInputElement | null;
  } = $props();

  const groups: Record<PageGroup, string> = {
    folder: "Folder", edited: "Day edited", label: "Label", status: "Status", none: "No grouping",
  };
  const sorts: Record<PageSort, string> = {
    updated: "Last edited", created: "Created", title: "Title", status: "Status", links: "Most linked",
  };
  const fixed = $derived(hasFixedStatus(scope));
  const nFilters = $derived(filterCount(fixed ? { ...view.filters, statuses: [] } : view.filters));
  const selecting = $derived(canEdit && view.selecting);

  // A narrow toolbar has no search field, so a query has to show as a chip.
  // Measure the field, so the chip follows the same container breakpoint.
  let searchWidth = $state(0);
  const query = $derived(searchWidth > 0 ? "" : view.search.trim());
  const narrowing = $derived(nFilters + (query ? 1 : 0));
  const allSelected = $derived(count && view.selected.size === count);

  function editorLabel(id: EditorFilter) {
    if (id === "people") return "People";
    if (id === "agents") return "Agents";
    const person = editors.find((p) => p.id === Number(id.slice(2)));
    return person ? personLabel(person) : "Someone";
  }

  type Menu = NonNullable<PageListView["popover"]>;
  let bar: HTMLDivElement;
  let panel = $state<HTMLDivElement>();
  let previous: HTMLButtonElement | null = null;

  function toggle(which: Menu) {
    view.popover = view.popover === which ? null : which;
  }

  function outside(e: Event) {
    if (view.popover && e.target instanceof Node && !bar?.contains(e.target)) view.popover = null;
  }

  // The same focus path serves pointer, keyboard and F. Opening the
  // folder picker during a drag must leave the source row alone.
  $effect(() => {
    const which = view.popover;
    if (!which) {
      if (previous && document.activeElement === document.body) previous.focus({ preventScroll: true });
      previous = null;
      return;
    }
    if (untrack(() => dragging)) return;
    previous = bar.querySelector<HTMLButtonElement>(`[data-trigger="${which}"]`);
    void tick().then(() => {
      if (!panel || view.popover !== which) return;
      panel.scrollTop = 0;
      const current = panel.querySelector<HTMLElement>('[aria-current="true"]');
      (current ?? panel).focus({ preventScroll: true });
      current?.scrollIntoView({ block: "nearest" });
    });
  });

  function panelKey(e: KeyboardEvent) {
    if (e.defaultPrevented) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      view.popover = null;
      previous?.focus();
      return;
    }
    if (e.target instanceof HTMLInputElement || !panel) return;
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const items = [...panel.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")].filter((el) => el.offsetWidth);
    if (!items.length) return;
    e.preventDefault();
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 :
      e.key === "ArrowDown" ? (i + 1) % items.length : (i <= 0 ? items.length : i) - 1;
    items[next].focus();
  }

  function search() {
    view.popover = null;
    view.searchOpen = true;
    void tick().then(() => searchInputEl?.focus());
  }

  function searchKey(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      view.search = "";
      view.searchOpen = false;
      searchInputEl?.blur();
    } else if (e.key === "ArrowDown" || e.key === "Enter") {
      e.preventDefault();
      searchInputEl?.blur();
      window.dispatchEvent(new CustomEvent("lific:pages-search-done", { detail: e.key }));
    }
  }
</script>

<svelte:window onpointerdowncapture={outside} onfocusin={outside} />

{#snippet chip(label: string, remove: () => void, color?: string, edit = () => { view.popover = "filter"; })}
  <span class="chip">
    <button onclick={edit}>
      {#if color}<span class="dot" style:background={color}></span>{/if}
      <span class="truncate">{label}</span>
    </button>
    <button aria-label="Remove filter: {label}" onclick={remove}><X size={12} /></button>
  </span>
{/snippet}

{#snippet switchRow(label: string, checked: boolean, change: () => void)}
  <button class="menu-row" role="switch" aria-checked={checked} onclick={change}>
    {label} <span class="switch"><span></span></span>
  </button>
{/snippet}

<div class="pages-tools" bind:this={bar}>
  <div class="bar">
    <h1 class="sr-only">Pages</h1>
    {#if selecting}
      <button class="tool" aria-label="Exit selection" onclick={() => view.clearSelection()}><X size={17} /></button>
      <span class="text-body-sm font-medium text-[var(--text)]" aria-live="polite">
        {view.selected.size ? `${view.selected.size} selected` : "Select pages"}
      </span>
      <button class="tool ml-auto" onclick={() => {
        if (allSelected) {
          view.selectMode = true;
          view.selected = new Set();
        } else onSelectAll();
      }}>{allSelected ? "Deselect all" : "Select all"}</button>
    {:else}
      <button class="scope" data-testid="pages-scope" data-trigger="folders"
        aria-label="Folders: {scopeLabel}" aria-expanded={view.popover === "folders"} aria-haspopup="dialog"
        title={scopeLabel} onclick={() => toggle("folders")}
        ondragenter={() => { if (dragging) view.popover = "folders"; }}
        ondragover={(e) => { if (dragging) e.preventDefault(); }}>
        <span class="truncate">{scopeLabel}</span><ChevronDown size={16} class="shrink-0 text-[var(--text-muted)]" />
      </button>
      <span class="sr-only" data-testid="pages-count">{count ?? ""}</span>
      <span class="flex-1"></span>
      {#if changedCount}
        <button class="updated" data-testid="pages-changed-chip" onclick={onCycleChanged}
          aria-label="{changedCount} updated since you last looked. Focus the next one." title="Next updated page">
          <span class="dot"></span>{changedCount > 99 ? "99+" : changedCount}<span>updated</span>
        </button>
      {/if}
      <button class="tool find" aria-label="Search pages" title="Search pages · /" onclick={search}>
        <Search size={17} />
      </button>
      <div class="search" class:expanded={view.searchOpen} bind:clientWidth={searchWidth}>
        <Search size={14} class="shrink-0" />
        <input bind:this={searchInputEl} bind:value={view.search} enterkeyhint="search" aria-label="Search pages"
          placeholder="Search pages" onkeydown={searchKey}
          onfocus={() => (view.popover = null)} onblur={() => (view.searchOpen = false)} />
        {#if view.searchOpen || view.search}
          <button aria-label="Clear search" onmousedown={(e) => e.preventDefault()}
            onclick={() => { view.search = ""; view.searchOpen = false; searchInputEl?.blur(); }}><X size={15} /></button>
        {:else}
          <kbd>/</kbd>
        {/if}
      </div>
      <button class="tool" data-trigger="filter" aria-label="Filter" aria-haspopup="dialog"
        aria-expanded={view.popover === "filter"} title="Filter · F" onclick={() => toggle("filter")}>
        <ListFilter size={17} /><span class="word">Filter</span>
        {#if narrowing}<span class="count">{narrowing}</span>{/if}
      </button>
      <button class="tool" data-trigger="view" aria-label="View options" aria-haspopup="dialog"
        aria-expanded={view.popover === "view"} title="View options" onclick={() => toggle("view")}>
        <span class="wide"><SlidersHorizontal size={16} /></span><span class="word">View</span>
        <span class="compact"><Ellipsis size={18} /></span>
      </button>
      {#if canEdit}
        <button class="tool create" aria-label="New page" title="New page · C" onclick={onNewPage}>
          <Plus size={17} /><span class="wide">New page</span>
        </button>
      {:else if isSignedOut()}
        <SignInButton />
      {/if}
    {/if}
    {#if view.popover}
      {@const folders = view.popover === "folders"}
      {@const filter = view.popover === "filter"}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="picker popover-in" class:folders class:filter role="dialog" tabindex="-1"
        aria-label={folders ? "Page folders" : filter ? "Filter pages" : "View options"}
        data-testid={folders ? "pages-folders" : filter ? "pages-filter" : "pages-display"}
        bind:this={panel} onkeydown={panelKey}>
        {#if folders}
          {@render children()}
        {:else if filter}
          <!-- Phones search from Filter, as the issue list does: the
               header's magnifier searches the whole workspace. -->
          <label class="field">
            <Search size={15} class="shrink-0" />
            <input type="search" enterkeyhint="search" aria-label="Search pages" placeholder="Search pages"
              bind:value={view.search}
              onkeydown={(e) => {
                if (e.key !== "Enter" || e.isComposing) return;
                e.preventDefault();
                view.popover = null;
              }} />
          </label>
          {#if !fixed}
            <section>
              <h3>Status</h3>
              {#each LIVE_STATUSES as status}
                <button aria-pressed={view.filters.statuses.includes(status)} onclick={() => view.toggleStatus(status)}>
                  {STATUS_LABEL[status]}
                </button>
              {/each}
            </section>
          {/if}
          {#if labels.length}
            <section>
              <h3>Label</h3>
              {#each labels as label (label.id)}
                {@const on = view.filters.label === label.name}
                <button aria-pressed={on} onclick={() => (view.filters = { ...view.filters, label: on ? "" : label.name })}>
                  <span class="dot" style:background={safeLabelColor(label.color)}></span>{label.name}
                </button>
              {/each}
            </section>
          {/if}
          <section>
            <h3>Last edited by</h3>
            {#each ["", "people", "agents"] as const as value}
              <button aria-pressed={view.filters.editor === value}
                onclick={() => (view.filters = { ...view.filters, editor: value })}>
                {value ? editorLabel(value) : "Anyone"}
              </button>
            {/each}
            {#if editors.length}
              <div class="w-full max-h-36 overflow-y-auto">
                {#each editors as person (person.id)}
                  {@const value = `u:${person.id}` as const}
                  {@const on = view.filters.editor === value}
                  <button class="menu-row" aria-pressed={on}
                    onclick={() => (view.filters = { ...view.filters, editor: on ? "" : value })}>
                    <EditorMark {person} /><span class="truncate">{personLabel(person)}</span>
                    {#if on}<Check size={13} class="ml-auto text-[var(--accent)]" />{/if}
                  </button>
                {/each}
              </div>
            {/if}
          </section>
          {@render switchRow("Only pages nothing links to", view.filters.unlinked,
            () => (view.filters = { ...view.filters, unlinked: !view.filters.unlinked }))}
          {#if nFilters}<button class="menu-row" onclick={() => view.clearFilters()}>Clear filters</button>{/if}
        {:else}
          {#if canEdit && count}
            <button class="menu-row" onclick={() => { view.popover = null; view.selectMode = true; }}>
              <SquareCheck size={15} /> Select pages
            </button>
          {/if}
          <section>
            <h3>Group by</h3>
            {#each PAGE_GROUPS as group}
              <button aria-pressed={view.group === group} onclick={() => (view.group = group)}>{groups[group]}</button>
            {/each}
          </section>
          {#if view.group !== "edited"}
            <section>
              <h3>Sort by</h3>
              {#each PAGE_SORTS as sort}
                <button aria-pressed={view.sort === sort} onclick={() => (view.sort = sort)}>{sorts[sort]}</button>
              {/each}
            </section>
          {/if}
          {@render switchRow("Show excerpts", view.excerpts, () => (view.excerpts = !view.excerpts))}
        {/if}
      </div>
    {/if}
  </div>

  {#if narrowing && !selecting}
    <div class="chips" data-testid="pages-filter-chips">
      {#if query}
        {@render chip(`Matches “${query}”`, () => (view.search = ""), undefined, search)}
      {/if}
      {#if !fixed && view.filters.statuses.length}
        {@render chip(view.filters.statuses.map((s) => STATUS_LABEL[s]).join(" or "), () => (view.filters = { ...view.filters, statuses: [] }))}
      {/if}
      {#if view.filters.label}
        {@const label = labels.find((l) => l.name === view.filters.label)}
        {@render chip(view.filters.label, () => (view.filters = { ...view.filters, label: "" }), label && safeLabelColor(label.color))}
      {/if}
      {#if view.filters.editor}
        {@render chip(`Edited by ${editorLabel(view.filters.editor)}`, () => (view.filters = { ...view.filters, editor: "" }))}
      {/if}
      {#if view.filters.unlinked}
        {@render chip("Nothing links here", () => (view.filters = { ...view.filters, unlinked: false }))}
      {/if}
      <button onclick={() => { view.clearFilters(); if (query) view.search = ""; }}>Clear</button>
    </div>
  {/if}
</div>

<style>
  .pages-tools { width: 100%; min-width: 0; container-type: inline-size; color: var(--text); }
  .bar, .tool, .scope, .updated, .search, .menu-row, .chips, .chip, .chip button {
    display: flex;
    align-items: center;
    gap: 0.45rem;
  }
  .bar { position: relative; height: 4rem; padding-inline: 1.5rem; font-size: var(--text-body-sm); }
  button { border-radius: 0.44rem; }
  .tool, .scope, .updated { height: 2.25rem; font-weight: 500; white-space: nowrap; }
  .scope {
    min-width: 0;
    max-width: 36%;
    padding-inline: 0.2rem 0.38rem;
    font: 600 1.1875rem var(--font-display);
    letter-spacing: -0.025em;
  }
  .tool { flex: none; justify-content: center; padding-inline: 0.65rem; color: var(--text-muted); }
  button[aria-expanded="true"], .menu-row[aria-pressed="true"] { background: var(--bg-subtle); color: var(--text); }
  .updated, .count { color: var(--accent); font-size: var(--text-caption); }
  .updated { padding-inline: 0.4rem; }
  .dot { width: 0.375rem; height: 0.375rem; border-radius: 100%; background: currentColor; flex: none; }
  .tool.create {
    background: var(--btn-success);
    color: var(--btn-success-text);
    padding-inline: 0.75rem 0.88rem;
    box-shadow: 0 1px 2px #0002, inset 0 1px 0 #fff2;
  }
  .search {
    flex: 0 1 12rem;
    min-width: 8rem;
    height: 2.25rem;
    color: var(--text-faint);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    padding-inline: 0.65rem 0.45rem;
  }
  .search:focus-within { border-color: var(--accent); }
  .search input { flex: 1; min-width: 0; color: var(--text); outline: 0; }
  .search button { display: grid; width: 2rem; height: 100%; place-items: center; }
  kbd { padding: 0.06rem 0.35rem; font-size: var(--text-micro); border: 1px solid var(--border); border-radius: 0.27rem; }
  .picker {
    position: absolute;
    z-index: 35;
    top: calc(100% - 0.5rem);
    right: 1.5rem;
    width: min(18.75rem, 100% - 1.5rem);
    max-height: min(34rem, calc(var(--visible-height, 100dvh) - 8rem - var(--dock-bottom, 0px) - env(safe-area-inset-top)));
    overflow: auto;
    overscroll-behavior: contain;
    padding: 0.4rem;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 12px 42px #0003, 0 2px 6px #0001;
    outline: none;
  }
  .picker.folders { left: 1.4rem; right: auto; width: min(17rem, 100% - 1.5rem); }
  .picker.filter { width: min(20rem, 100% - 1.5rem); }
  .picker section { display: flex; flex-wrap: wrap; gap: 0.375rem; padding: 0.45rem; }
  .picker h3 { width: 100%; color: var(--text-muted); font-size: var(--text-caption); font-weight: 500; }
  .picker section > button {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    padding: 0.36rem 0.6rem;
    font-size: var(--text-caption);
    border: 1px solid var(--border);
    overflow-wrap: anywhere;
  }
  .picker section > button[aria-pressed="true"] { border-color: var(--accent); background: var(--accent-subtle); }
  .menu-row { padding: 0.48rem 0.65rem; width: 100%; text-align: left; }
  .switch { flex: none; display: flex; margin-left: auto; padding: 3px; width: 2.125rem; background: var(--border); border-radius: 1rem; }
  .switch span { background: var(--surface); width: 0.9rem; height: 0.9rem; border-radius: 100%; }
  [aria-checked="true"] .switch { background: var(--accent); justify-content: flex-end; }
  .chips { padding: 0 1.5rem 0.5rem; flex-wrap: wrap; color: var(--text-muted); font-size: var(--text-caption); }
  .chip { max-width: 100%; gap: 0; color: var(--text); background: var(--surface); border: 1px solid var(--border); border-radius: 0.5rem; }
  .chip button { min-width: 0; padding: 0.24rem 0.5rem; }
  .field {
    align-items: center;
    gap: 0.6rem;
    margin: 0.45rem;
    height: 2.75rem;
    padding-inline: 0.75rem;
    color: var(--text-faint);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
  }
  .field:focus-within { border-color: var(--accent); }
  .field input { flex: 1; min-width: 0; height: 100%; color: var(--text); font-size: 1rem; outline: 0; }
  .compact, .field, .find { display: none; }
  @media (hover: hover) {
    button:hover { background: var(--bg-subtle); color: var(--text); }
    .create:hover { background: var(--btn-success-hover); }
  }
  @media (pointer: coarse) {
    .picker button { min-height: 40px; }
    .menu-row { min-height: 44px; }
    .tool, .updated, .scope { min-height: 42px; min-width: 40px; }
  }
  @container (width < 52rem) {
    .word, .updated span:last-child { display: none; }
    .bar { gap: 0.16rem; padding-inline: 0.95rem; }
    .tool { padding-inline: 0.45rem; }
    .chips { padding-inline: 0.95rem; }
    .picker { right: 0.65rem; }
    .picker.folders { left: 0.65rem; }
  }
  @container (width < 42rem) {
    .wide, .search { display: none; }
    .compact, .field { display: flex; }
    @media (width >= 48rem) {
      .field { display: none; }
      .find { display: flex; }
    }
    .scope { padding: 0; font-size: 1.125rem; max-width: none; }
    .tool.create { min-width: 0; width: 2.15rem; height: 2.15rem; min-height: 0; padding: 0; margin-left: 0.27rem; }
    .search.expanded { display: flex; position: absolute; inset: 0 0.85rem; margin-block: auto; z-index: 2; height: 2.6rem; box-shadow: 0 0 0 1rem var(--chrome); }
    .search input { font-size: 1rem; }
  }
  @container (width < 21rem) {
    .bar { padding-inline: 0.65rem; }
    .scope { font-size: var(--text-body-lg); gap: 0.2rem; }
    .updated { padding-inline: 0.15rem; min-width: 1.75rem; }
    .bar :global([data-sign-in]) { white-space: nowrap; padding-inline: 0.45rem; }
    .bar :global([data-sign-in] svg) { display: none; }
  }
  @media (width < 48rem) { .bar { height: 3.25rem; } }
</style>
