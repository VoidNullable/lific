<script lang="ts">
  // The Inbox toolbar on phones and other narrow panes: Filter, Mark all
  // read and Search on one row, then what is set on one line that scrolls.
  // Neither row changes height when counts arrive.
  import { flushSync, tick } from "svelte";
  import { CheckCheck, ListFilter, Search, X } from "lucide-svelte";
  import InboxFilterSheet from "./InboxFilterSheet.svelte";
  import { edgeFade } from "./edgeFade";
  import { activeFilters, type InboxFilterState } from "./filters";

  let {
    state: filters,
    canMarkRead,
    onMarkAllRead,
    onSearchDone,
    sheetOpen = $bindable(false),
  }: {
    state: InboxFilterState;
    canMarkRead: boolean;
    onMarkAllRead: () => void;
    /** Enter or Down in the search field: go to the first match. */
    onSearchDone: () => void;
    sheetOpen?: boolean;
  } = $props();

  let searchOpen = $state(false);
  let searchEl = $state<HTMLInputElement | null>(null);
  let searchButton = $state<HTMLButtonElement | null>(null);
  let filterButton: HTMLButtonElement;
  const searching = $derived(searchOpen || filters.query !== "");
  const active = $derived(activeFilters(filters));

  // Synchronous, so a phone raises its keyboard for the tap that asked.
  export function openSearch() {
    flushSync(() => (searchOpen = true));
    searchEl?.focus();
  }

  function closeSearch() {
    filters.query = "";
    searchOpen = false;
    void tick().then(() => searchButton?.focus({ preventScroll: true }));
  }

  function closeSheet() {
    sheetOpen = false;
    filterButton.focus({ preventScroll: true });
  }

  function clearAll() {
    for (const f of active) f.clear();
  }
</script>

<div class="shrink-0 border-b border-[var(--border)]" data-testid="inbox-bar">
  <div class="h-12 px-4 flex items-center gap-1">
    <button
      bind:this={filterButton}
      type="button"
      class="tool touch-target -ml-2 {active.length > 0 ? 'text-[var(--text)]' : 'text-[var(--text-muted)]'}"
      aria-label={active.length > 0 ? `Filter, ${active.length} active` : "Filter"}
      aria-haspopup="dialog"
      aria-expanded={sheetOpen}
      onclick={() => (sheetOpen = true)}
    >
      <ListFilter size={17} class="shrink-0" />
      Filter
      {#if active.length > 0}
        <span
          class="grid place-items-center min-w-[1.05rem] h-[1.05rem] px-1 rounded-full bg-[var(--accent)]
                 text-[var(--accent-text)] font-mono text-micro leading-none tabular-nums"
          aria-hidden="true"
        >
          {active.length}
        </span>
      {/if}
    </button>
    {#if searching}
      <div class="relative flex-1 min-w-0">
        <Search size={14} class="absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--text-faint)] pointer-events-none" />
        <input
          bind:this={searchEl}
          bind:value={filters.query}
          type="text"
          enterkeyhint="search"
          placeholder="Search the inbox"
          aria-label="Search the inbox"
          class="w-full h-9 pl-8 pr-10 rounded-lg text-body-sm bg-[var(--surface)] border border-[var(--border)]
                 text-[var(--text)] outline-none focus:border-[var(--accent)] placeholder:text-[var(--text-faint)]"
          onblur={() => (searchOpen = false)}
          onkeydown={(e) => {
            if (e.isComposing) return;
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              closeSearch();
            } else if (e.key === "Enter" || e.key === "ArrowDown") {
              // Once blurred, the same key would open or skip that first match.
              e.preventDefault();
              e.stopPropagation();
              e.currentTarget.blur();
              onSearchDone();
            }
          }}
        />
        <button
          type="button"
          class="touch-target absolute right-0 top-0 size-9 grid place-items-center text-[var(--text-muted)]"
          style="position: absolute"
          aria-label="Clear search"
          onmousedown={(e) => e.preventDefault()}
          onclick={closeSearch}
        >
          <X size={15} />
        </button>
      </div>
    {:else}
      <span class="flex-1"></span>
      {#if canMarkRead}
        <button type="button" class="tool touch-target text-[var(--text-muted)]" onclick={onMarkAllRead}>
          <CheckCheck size={16} class="shrink-0" />
          Mark all read
        </button>
      {/if}
      <button
        bind:this={searchButton}
        type="button"
        class="tool touch-target -mr-2 text-[var(--text-muted)]"
        aria-label="Search the inbox"
        onclick={openSearch}
      >
        <Search size={17} />
      </button>
    {/if}
  </div>

  {#if active.length > 0}
    <div class="strip overflow-x-auto overscroll-x-contain" use:edgeFade data-testid="inbox-active-filters">
      <div class="w-max h-11 px-4 pb-2 flex items-center gap-1.5">
        {#each active as f (f.key)}
          <span class="chip">
            <button type="button" class="pl-3" title={`Edit filter: ${f.name} ${f.value}`.trim()} onclick={() => (sheetOpen = true)}>
              <span class={f.value ? "text-[var(--text-muted)]" : "font-medium"}>{f.name}</span>
              {#if f.value}<span class="font-medium max-w-[11rem] truncate">{f.value}</span>{/if}
            </button>
            <button
              type="button"
              class="w-9 justify-center text-[var(--text-muted)]"
              aria-label={f.clearLabel}
              onclick={() => {
                f.clear();
                filterButton.focus({ preventScroll: true });
              }}
            >
              <X size={13} />
            </button>
          </span>
        {/each}
      </div>
    </div>
  {/if}
</div>

{#if sheetOpen}
  <InboxFilterSheet state={filters} activeCount={active.length} onClearAll={clearAll} onClose={closeSheet} />
{/if}

<style>
  .tool {
    display: flex;
    flex: none;
    align-items: center;
    gap: 0.4rem;
    height: 2.25rem;
    padding: 0 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    white-space: nowrap;
    transition: background-color 120ms, color 120ms;
  }
  .strip {
    scrollbar-width: none;
  }
  .chip {
    display: inline-flex;
    height: 2rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-caption);
    white-space: nowrap;
  }
  .chip button {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.35rem;
    border-radius: 999px;
  }
  /* The whole height of the line takes the tap, and the last button also
     takes the gap after it. */
  .chip button::after {
    content: "";
    position: absolute;
    inset: -0.375rem 0;
  }
  .chip button:last-child::after {
    right: -0.375rem;
  }
  @media (hover: hover) {
    .tool:hover,
    .chip button:hover {
      background: var(--bg-subtle);
      color: var(--text);
    }
  }
</style>
