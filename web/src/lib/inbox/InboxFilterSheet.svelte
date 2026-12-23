<script lang="ts">
  // Project, sort, grouping and the Inbox's switches in one sheet, for
  // widths where the toolbar has no room for them. Looks and closes like
  // the issue list's FilterModal.
  import { Ban, Check, CircleAlert, Flame, X } from "lucide-svelte";
  import { untrack, type Snippet } from "svelte";
  import { portal } from "../actions/portal";
  import { sheetDrag } from "../actions/sheetdrag";
  import ProjectIcon from "../ProjectIcon.svelte";
  import type { InboxFilterState } from "./filters";

  let {
    state: filters,
    activeCount,
    onClearAll,
    onClose,
  }: {
    state: InboxFilterState;
    activeCount: number;
    onClearAll: () => void;
    onClose: () => void;
  } = $props();

  let panel: HTMLDivElement;
  $effect(() => panel.focus({ preventScroll: true }));

  // Nothing here moves under the thumb when a switch changes the list: the
  // sheet keeps its height, and a project stays offered while it is open.
  function holdHeight() {
    panel.style.height = `${panel.getBoundingClientRect().height}px`;
  }
  let projects = $state.raw(untrack(() => filters.projects));
  $effect(() => {
    const current = filters.projects;
    const offered = untrack(() => projects);
    projects = [
      ...offered.map((o) => current.find((c) => c.value === o.value) ?? o),
      ...current.filter((c) => !offered.some((o) => o.value === c.value)),
    ];
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "Tab") {
      const controls = [...panel.querySelectorAll<HTMLElement>("button:enabled")];
      const first = controls[0], last = controls.at(-1);
      if (e.shiftKey && (e.target === first || e.target === panel)) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && e.target === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }

  const heading = "px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]";
  const choice = (on: boolean) =>
    `min-h-11 px-3.5 rounded-md border text-body-sm transition-colors ${
      on
        ? "border-[var(--accent)] text-[var(--text)] bg-[var(--accent-subtle)] font-medium"
        : "border-[var(--border)] text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]"
    }`;
</script>

{#snippet switchRow(label: string, count: string, detail: string, on: boolean, change: () => void, icon: Snippet)}
  <button
    type="button"
    role="switch"
    aria-checked={on}
    class="w-full min-h-11 flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left hover:bg-[var(--bg-subtle)] transition-colors"
    onclick={() => {
      holdHeight();
      change();
    }}
  >
    <span class="shrink-0 flex">{@render icon()}</span>
    <span class="flex-1 min-w-0">
      <span class="block text-body-sm font-medium text-[var(--text)] whitespace-nowrap">
        {label}
        {#if count}<span class="ml-1 text-caption leading-none font-normal tabular-nums text-[var(--text-muted)]">{count}</span>{/if}
      </span>
      {#if detail}<span class="block text-caption text-[var(--text-muted)]">{detail}</span>{/if}
    </span>
    <span class="track {on ? 'track-on' : ''}" aria-hidden="true"><span></span></span>
  </button>
{/snippet}

{#snippet banIcon()}<Ban size={16} class="text-[var(--text-muted)]" />{/snippet}
{#snippet flameIcon()}<Flame size={16} class="text-[var(--error)]" />{/snippet}
{#snippet overdueIcon()}<CircleAlert size={16} class="text-[var(--error)]" />{/snippet}

<svelte:window onresize={() => (panel.style.height = "")} />

<!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
<div
  use:portal
  class="fixed inset-0 z-[100] bg-black/25 flex items-end justify-center"
  onclick={(e) => {
    e.stopPropagation();
    if (e.target === e.currentTarget) onClose();
  }}
  onkeydown={onKeydown}
>
  <div
    bind:this={panel}
    tabindex="-1"
    role="dialog"
    aria-modal="true"
    aria-label="Inbox filters"
    class="w-full sm:max-w-[640px] max-h-[85dvh] flex flex-col outline-none overflow-hidden
           bg-[var(--surface)] border-t border-[var(--border)]
           rounded-t-2xl shadow-[0_-8px_48px_rgba(0,0,0,0.28)]"
  >
    <!-- The handle and title row drag the sheet down to close it, on the
         widths where sheetDrag works; wider panes have no handle. -->
    <div class="shrink-0" use:sheetDrag={{ sheet: () => panel, onDismiss: onClose }}>
    <div class="md:hidden flex justify-center pt-2 pb-0.5">
      <div class="h-1 w-9 rounded-full bg-[var(--border)]"></div>
    </div>
    <div class="flex items-center gap-1 pl-5 pr-2 py-1.5 border-b border-[var(--border)]">
      <h2 class="text-body-lg font-semibold text-[var(--text)]">Filter</h2>
      {#if activeCount > 0}
        <button
          type="button"
          class="min-h-11 px-3 text-caption text-[var(--text-muted)] hover:text-[var(--text)] transition-colors"
          onclick={() => {
            holdHeight();
            onClearAll();
            panel.focus({ preventScroll: true });
          }}
        >
          Clear all
        </button>
      {/if}
      <button
        type="button"
        class="ml-auto size-11 grid place-items-center rounded-md text-[var(--text-muted)]
               hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
        aria-label="Close filters"
        onclick={onClose}
      >
        <X size={16} />
      </button>
    </div>
    </div>

    <div
      class="flex-1 min-h-0 overflow-y-auto overscroll-contain px-4 pt-3 flex flex-col gap-4
             pb-[max(1rem,env(safe-area-inset-bottom))]"
    >
      <div class="flex flex-col">
        {@render switchRow(
          "Hide blocked",
          filters.hideBlocked && filters.hidden > 0 ? `${filters.hidden} hidden` : "",
          "Leaves out issues another issue blocks. Issues waiting on you stay.",
          filters.hideBlocked,
          () => (filters.hideBlocked = !filters.hideBlocked),
          banIcon,
        )}
        {@render switchRow("Only urgent or high", String(filters.pressingCount), "", filters.pressing, () => (filters.pressing = !filters.pressing), flameIcon)}
        {@render switchRow("Only overdue", String(filters.overdueCount), "", filters.overdue, () => (filters.overdue = !filters.overdue), overdueIcon)}
      </div>
      <div role="group" aria-label="Sort by">
        <h3 class={heading}>Sort by</h3>
        <div class="flex flex-wrap gap-1.5">
          {#each filters.sorts as o (o.value)}
            <button type="button" class={choice(filters.sort === o.value)} aria-pressed={filters.sort === o.value} onclick={() => (filters.sort = o.value)}>{o.label}</button>
          {/each}
        </div>
      </div>
      <div role="group" aria-label="Group by">
        <h3 class={heading}>Group by</h3>
        <div class="flex flex-wrap gap-1.5">
          {#each filters.groups as o (o.value)}
            <button type="button" class={choice(filters.group === o.value)} aria-pressed={filters.group === o.value} onclick={() => (filters.group = o.value)}>{o.label}</button>
          {/each}
        </div>
      </div>
      <!-- Last, because it is the one list with no fixed length. -->
      <div role="group" aria-label="Project">
        <h3 class={heading}>Project</h3>
        {#each projects as o (o.value)}
          {@const on = filters.project === o.value}
          <button
            type="button"
            aria-pressed={on}
            class="w-full min-h-11 flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                   {on ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
            onclick={() => (filters.project = o.value)}
          >
            <span class="w-4 shrink-0 flex justify-center">
              {#if o.value !== null}<ProjectIcon value={o.emoji ?? null} size={16} />{/if}
            </span>
            <span class="flex-1 min-w-0 text-body-sm font-medium text-[var(--text)] [overflow-wrap:anywhere]">{o.label}</span>
            {#if on}<Check size={14} class="shrink-0 text-[var(--accent)]" />{/if}
          </button>
        {/each}
      </div>
    </div>
  </div>
</div>

<style>
  .track {
    flex: none;
    display: flex;
    width: 2.125rem;
    padding: 3px;
    border-radius: 1rem;
    background: var(--text-faint);
  }
  .track span {
    width: 0.9rem;
    height: 0.9rem;
    border-radius: 100%;
    background: var(--surface);
  }
  .track-on {
    background: var(--accent);
    justify-content: flex-end;
  }
</style>
