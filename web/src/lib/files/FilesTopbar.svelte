<script lang="ts">
  import { tick } from "svelte";
  import { ListFilter, Search, X } from "lucide-svelte";
  import { formatBytes } from "../api";
  import SignInButton from "../SignInButton.svelte";
  import { isSignedOut } from "../signedOut";
  import { MIME_FILTERS, SORT_OPTIONS, mimeClassLabel, type FileQuery } from "./files";

  let {
    query = $bindable(), popover = $bindable(), searchInputEl = $bindable(),
    totals, uploaders, bare, onSearchDone,
  }: {
    query: FileQuery;
    popover: boolean;
    searchInputEl?: HTMLInputElement | null;
    /** What the list is showing, or null until it has loaded. */
    totals: { count: number; bytes: number } | null;
    uploaders: string[];
    /** The project has no files, so there is nothing to find or narrow. */
    bare: boolean;
    onSearchDone: () => void;
  } = $props();

  const nFilters = $derived(Number(!!query.mime) + Number(!!query.uploader));
  let bar: HTMLDivElement;
  let trigger = $state<HTMLButtonElement>();
  let panel = $state<HTMLDivElement>();

  $effect(() => {
    if (!popover) return;
    void tick().then(() => panel?.focus({ preventScroll: true }));
  });

  function outside(e: Event) {
    if (popover && e.target instanceof Node && !bar?.contains(e.target)) popover = false;
  }

  function panelKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      popover = false;
      trigger?.focus();
      return;
    }
    if (!panel || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    e.preventDefault();
    const items = [...panel.querySelectorAll<HTMLButtonElement>("button")];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 :
      e.key === "ArrowDown" ? (i + 1) % items.length : (i <= 0 ? items.length : i) - 1;
    items[next].focus();
  }

  function searchKey(e: KeyboardEvent) {
    if (e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      query.search = "";
      searchInputEl?.blur();
    } else if (e.key === "ArrowDown" || e.key === "Enter") {
      e.preventDefault();
      onSearchDone();
    }
  }

  function clearFilters() {
    query.mime = null;
    query.uploader = "";
  }
</script>

<svelte:window onpointerdowncapture={outside} onfocusin={outside} />

{#snippet chip(label: string, remove: () => void)}
  <span class="chip">
    <button onclick={() => (popover = true)}><span class="truncate">{label}</span></button>
    <button aria-label="Remove filter: {label}" onclick={remove}><X size={12} /></button>
  </span>
{/snippet}

{#snippet choice(label: string, on: boolean, pick: () => void)}
  <button class="choice" aria-pressed={on} onclick={pick}>{label}</button>
{/snippet}

<div class="files-tools" bind:this={bar}>
  <div class="bar">
    <div class="heading">
      <h1>Files</h1>
      <span class="totals" aria-live="polite" data-testid="files-totals">
        {#if totals?.count}
          {totals.count.toLocaleString()} <span class="sr-only">{totals.count === 1 ? "file" : "files"}</span>
          <span class="size">{formatBytes(totals.bytes)}</span>
        {/if}
      </span>
    </div>
    {#if !bare}
      <div class="search">
        <Search size={14} class="shrink-0" />
        <input bind:this={searchInputEl} bind:value={query.search} enterkeyhint="search" maxlength="255" autocomplete="off"
          spellcheck="false" aria-label="Search files" placeholder="Search files" onkeydown={searchKey} />
        {#if query.search}
          <button aria-label="Clear search" onmousedown={(e) => e.preventDefault()}
            onclick={() => { query.search = ""; searchInputEl?.focus(); }}><X size={15} /></button>
        {:else}
          <kbd>/</kbd>
        {/if}
      </div>
      <button class="tool" bind:this={trigger} aria-label="Filter and sort" aria-haspopup="dialog" aria-expanded={popover}
        title="Filter and sort · F" onclick={() => (popover = !popover)}>
        <ListFilter size={17} /><span class="word">Filter and sort</span>
      </button>
    {/if}
    {#if isSignedOut()}<SignInButton />{/if}
    {#if popover && !bare}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="picker popover-in" role="dialog" tabindex="-1" aria-label="Filter and sort files" data-testid="files-filter"
        bind:this={panel} onkeydown={panelKey}>
        <section role="group" aria-label="Type">
          <h3>Type</h3>
          {#each MIME_FILTERS as option (option.label)}
            {@render choice(option.label, query.mime === option.value, () => (query.mime = option.value))}
          {/each}
        </section>
        {#if uploaders.length > 1 || query.uploader}
          <section role="group" aria-label="Uploaded by">
            <h3>Uploaded by</h3>
            <div class="people">
              {@render choice("Anyone", !query.uploader, () => (query.uploader = ""))}
              {#each uploaders as name (name)}
                {@render choice(name, query.uploader === name, () => (query.uploader = name))}
              {/each}
            </div>
          </section>
        {/if}
        <section role="group" aria-label="Sort by">
          <h3>Sort by</h3>
          {#each SORT_OPTIONS as option (option.value)}
            {@render choice(option.label, query.sort === option.value, () => (query.sort = option.value))}
          {/each}
        </section>
      </div>
    {/if}
  </div>

  {#if nFilters && !bare}
    <div class="chips" data-testid="files-filter-chips">
      {#if query.mime}{@render chip(mimeClassLabel(query.mime), () => (query.mime = null))}{/if}
      {#if query.uploader}{@render chip(`From ${query.uploader}`, () => (query.uploader = ""))}{/if}
      <button onclick={clearFilters}>Clear</button>
    </div>
  {/if}
</div>

<style>
  .files-tools { width: 100%; min-width: 0; container-type: inline-size; color: var(--text); }
  .bar, .tool, .search, .chips, .chip { display: flex; align-items: center; gap: 0.45rem; }
  .bar { position: relative; height: 4rem; padding-inline: 1.5rem; font-size: var(--text-body-sm); }
  button { border-radius: 0.44rem; }
  h1 { font: 600 1.1875rem var(--font-display); letter-spacing: -0.025em; padding-left: 0.2rem; }
  .heading { display: flex; flex: 1; align-items: baseline; gap: 0.6rem; min-width: 0; }
  .totals { color: var(--text-muted); font-size: var(--text-caption); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .size::before { content: "·"; margin-inline: 0.2rem 0.4rem; color: var(--text-faint); }
  .tool { flex: none; justify-content: center; height: 2.25rem; padding-inline: 0.65rem; color: var(--text-muted); font-weight: 500; white-space: nowrap; }
  .tool[aria-expanded="true"] { background: var(--bg-subtle); color: var(--text); }
  .search {
    flex: 0 1 20rem;
    min-width: 8rem;
    height: 2.25rem;
    color: var(--text-faint);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    padding-inline: 0.65rem 0.45rem;
  }
  .search:focus-within { border-color: var(--accent); }
  .search input { flex: 1; min-width: 0; height: 100%; color: var(--text); outline: 0; }
  .search button { display: grid; width: 2rem; height: 100%; place-items: center; }
  kbd { padding: 0.06rem 0.35rem; font-size: var(--text-micro); border: 1px solid var(--border); border-radius: 0.27rem; }
  .picker {
    position: absolute;
    z-index: 35;
    top: calc(100% - 0.5rem);
    right: 1.5rem;
    width: min(20rem, 100% - 1.5rem);
    max-height: min(34rem, calc(var(--visible-height, 100dvh) - 8rem - var(--dock-bottom, 0px) - env(safe-area-inset-top)));
    overflow: auto;
    overscroll-behavior: contain;
    padding: 0.4rem;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    box-shadow: 0 12px 42px #0003, 0 2px 6px #0001;
    outline: none;
  }
  .picker section, .people { display: flex; flex-wrap: wrap; gap: 0.375rem; }
  .picker section { padding: 0.45rem; }
  .people { width: 100%; max-height: 9rem; overflow-y: auto; }
  .picker h3 { width: 100%; color: var(--text-muted); font-size: var(--text-caption); font-weight: 500; }
  .choice { padding: 0.36rem 0.6rem; font-size: var(--text-caption); border: 1px solid var(--border); overflow-wrap: anywhere; }
  .choice[aria-pressed="true"] { border-color: var(--accent); background: var(--accent-subtle); }
  .chips { padding: 0 1.5rem 0.5rem; flex-wrap: wrap; color: var(--text-muted); font-size: var(--text-caption); }
  .chips > button { padding: 0.24rem 0.5rem; }
  .chip { max-width: 100%; gap: 0; color: var(--text); background: var(--surface); border: 1px solid var(--border); border-radius: 0.5rem; }
  .chip button { display: flex; align-items: center; min-width: 0; padding: 0.24rem 0.5rem; }
  @media (hover: hover) {
    button:not([aria-pressed="true"]):hover { background: var(--bg-subtle); color: var(--text); }
  }
  @media (pointer: coarse) {
    .choice, .chip button, .chips > button { min-height: 44px; }
    .chip button:last-child { min-width: 44px; justify-content: center; }
    .tool { min-width: 44px; min-height: 44px; }
    .search { height: 44px; }
    .search button { width: 44px; margin-right: -0.45rem; }
    kbd { display: none; }
  }
  @container (width < 52rem) {
    .bar, .chips { padding-inline: 0.95rem; }
    .word { display: none; }
    .picker { right: 0.65rem; }
  }
  /* Finding a file is the point of the page, so a phone gives search a row
     of its own instead of hiding it behind a button. */
  @container (width < 36rem) {
    .bar { flex-wrap: wrap; height: auto; min-height: 3.25rem; padding-block: 0.25rem 0.6rem; row-gap: 0.15rem; }
    h1 { font-size: 1.125rem; padding-left: 0; }
    .tool { padding-inline: 0; margin-right: -0.6rem; }
    .search { order: 1; flex: 1 0 100%; }
    .search input { font-size: 1rem; }
    .picker { top: 3.1rem; }
  }
</style>
