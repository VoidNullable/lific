<script module lang="ts">
  // Exported from the module context so the parent can import the type
  // (instance-script exports aren't visible as module exports in Svelte 5).
  export type BulkMenu =
    | "status"
    | "priority"
    | "module"
    | "label"
    | "assign"
    | "delete"
    | null;
</script>

<script lang="ts">
  // LIF-149 floating bulk-action bar. Extracted from IssueList.svelte
  // (LIF-99). Appears while issues are selected; menus open upward.
  //
  // `bulkMenu` is bindable because the parent also mutates it (Escape key,
  // outside-click on window), so the open menu must stay in sync both ways.
  // All the actual mutations live in the parent and arrive as callbacks.
  import type { Module, Label } from "../api";
  import { safeLabelColor } from "../labelColors";
  import { fly } from "svelte/transition";
  import { Trash2, X } from "lucide-svelte";
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import { STATUSES, PRIORITIES } from "./grouping";
  import AssigneePicker from "./AssigneePicker.svelte";
  import type { Person } from "./assignees";

  let {
    selectedCount,
    bulkBusy,
    bulkMenu = $bindable(),
    modules,
    labels,
    projectId = null,
    selectedAssignment = null,
    onAssign,
    onUpdate,
    onAddLabel,
    onDelete,
    onClear,
    onExport,
    error = "",
    height = $bindable(0),
  }: {
    selectedCount: number;
    bulkBusy: boolean;
    bulkMenu: BulkMenu;
    modules: Module[];
    labels: Label[];
    /** LIF-147: the project the selection belongs to; null hides Assign. */
    projectId?: number | null;
    /** The selection's shared assignment, or null when it is mixed. */
    selectedAssignment?: string[] | null;
    /** Give every selected issue this assignment. */
    onAssign?: (names: string[], people: Person[]) => void;
    /** Apply a field update to every selected issue. */
    onUpdate: (input: Record<string, unknown>) => void;
    /** Add one label (by name) to every selected issue. */
    onAddLabel: (name: string) => void;
    /** Delete every selected issue. */
    onDelete: () => void;
    /** Clear the selection. */
    onClear: () => void;
    onExport: () => void;
    error?: string;
    /** The bar's rendered height, so the list can keep room for it. */
    height?: number;
  } = $props();
</script>

<!-- The outer div owns centering; the inner div owns the entrance fly so
     the two transforms don't fight. It is positioned in the list column
     (the parent's `relative @container`), not the viewport, so it centres
     over the rows and always sits above whatever the shell puts below the
     content, a phone's bottom navigation included, without knowing its
     height. The safe-area term only counts when nothing below the content
     already covers the home indicator.
     LIF-276: on a narrow list the bar pins to both edges (inset-x-3)
     instead of centering a min-content row; six inline controls exceed a
     360px phone. The row wraps if it still can't fit. -->
<div
  class="bulk-bar absolute z-40 inset-x-3
         @xl:inset-x-auto @xl:left-1/2 @xl:-translate-x-1/2"
  bind:clientHeight={height}
>
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <div
    class="relative flex flex-wrap items-center justify-center gap-0.5 gap-y-1 pl-3 pr-1.5 py-1.5
           bg-[var(--surface)] border border-[var(--border)]
           rounded-xl shadow-[0_8px_28px_rgba(0,0,0,0.18)]"
    in:fly={{ y: 8, duration: matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 180 }}
    onclick={(e) => e.stopPropagation()}
  >
    <!-- On a narrow list the bar reads as two parts: the count with Delete
         and Clear on the first line, the actions below it. On a wide one
         everything sits on one line in DOM order (`@xl:contents`). -->
    <span class="@max-xl:order-1 @max-xl:flex-1 text-body-sm font-medium text-[var(--text)] tabular-nums pr-1">
      {selectedCount} selected
    </span>
    {#if bulkBusy}
      <span class="@max-xl:order-1 text-caption text-[var(--text-faint)] animate-pulse pr-1">
        Working...
      </span>
    {/if}
    <div class="@max-xl:hidden w-px h-4 bg-[var(--border)] mx-1"></div>

    <div class="@max-xl:order-3 @max-xl:w-full @max-xl:pr-1.5 @max-xl:border-t @max-xl:border-[var(--border)] @max-xl:pt-1
                flex flex-wrap items-center justify-center gap-0.5 gap-y-1 @xl:contents">
    <button class="text-body-sm px-2 py-1 pointer-coarse:min-h-9 rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] disabled:opacity-50"
      disabled={bulkBusy} onclick={onExport}>Export</button>

    {#snippet bulkTrigger(menu: "status" | "priority" | "module" | "label" | "assign", label: string)}
      <button
        class="text-body-sm px-2 py-1 pointer-coarse:min-h-9 rounded-md transition-colors
               disabled:opacity-50 disabled:cursor-not-allowed
               {bulkMenu === menu
          ? 'text-[var(--text)] bg-[var(--bg-subtle)]'
          : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
        disabled={bulkBusy}
        onclick={(e) => {
          e.stopPropagation();
          bulkMenu = bulkMenu === menu ? null : menu;
        }}
      >
        {label}
      </button>
    {/snippet}

    <!-- Status -->
    <div class="@xl:relative">
      {@render bulkTrigger("status", "Status")}
      {#if bulkMenu === "status"}
        <div
          class="absolute bottom-full mb-1.5 inset-x-0 @xl:inset-x-auto @xl:left-0 @xl:w-[160px]
                 bg-[var(--surface)] border border-[var(--border)]
                 rounded-lg shadow-lg py-1.5"
        >
          {#each STATUSES as s}
            <button
              class="w-full flex items-center gap-2 px-3 py-1.5 pointer-coarse:py-2.5 text-left
                     text-body-sm text-[var(--text)] capitalize
                     hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={() => onUpdate({ status: s })}
            >
              <StatusIcon status={s} size={14} />
              {s}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Priority -->
    <div class="@xl:relative">
      {@render bulkTrigger("priority", "Priority")}
      {#if bulkMenu === "priority"}
        <div
          class="absolute bottom-full mb-1.5 inset-x-0 @xl:inset-x-auto @xl:left-0 @xl:w-[160px]
                 bg-[var(--surface)] border border-[var(--border)]
                 rounded-lg shadow-lg py-1.5"
        >
          {#each PRIORITIES as p}
            <button
              class="w-full flex items-center gap-2 px-3 py-1.5 pointer-coarse:py-2.5 text-left
                     text-body-sm text-[var(--text)] capitalize
                     hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={() => onUpdate({ priority: p })}
            >
              <PriorityIcon priority={p} size={14} />
              {p}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Module (only when the project has modules) -->
    {#if modules.length > 0}
      <div class="@xl:relative">
        {@render bulkTrigger("module", "Module")}
        {#if bulkMenu === "module"}
          <div
            class="absolute bottom-full mb-1.5 inset-x-0 @xl:inset-x-auto @xl:left-0 @xl:w-[180px]
                   bg-[var(--surface)] border border-[var(--border)]
                   rounded-lg shadow-lg py-1.5 max-h-[40vh] overflow-y-auto"
          >
            <button
              class="w-full px-3 py-1.5 pointer-coarse:py-2.5 text-left text-body-sm
                     text-[var(--text-faint)] hover:bg-[var(--bg-subtle)]
                     transition-colors"
              onclick={() => onUpdate({ module_id: null })}
            >
              None
            </button>
            {#each modules as mod (mod.id)}
              <button
                class="w-full px-3 py-1.5 pointer-coarse:py-2.5 text-left text-body-sm
                       text-[var(--text)] hover:bg-[var(--bg-subtle)]
                       transition-colors truncate"
                onclick={() => onUpdate({ module_id: mod.id })}
              >
                {mod.name}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Add label (only when the project has labels) -->
    {#if labels.length > 0}
      <div class="@xl:relative">
        {@render bulkTrigger("label", "Label")}
        {#if bulkMenu === "label"}
          <div
            class="absolute bottom-full mb-1.5 inset-x-0 @xl:inset-x-auto @xl:left-0 @xl:w-[180px]
                   bg-[var(--surface)] border border-[var(--border)]
                   rounded-lg shadow-lg py-1.5 max-h-[40vh] overflow-y-auto"
          >
            {#each labels as lbl (lbl.id)}
              <button
                class="w-full flex items-center gap-2 px-3 py-1.5 pointer-coarse:py-2.5 text-left
                       text-body-sm text-[var(--text)]
                       hover:bg-[var(--bg-subtle)] transition-colors"
                onclick={() => onAddLabel(lbl.name)}
              >
                <span
                  class="size-2.5 rounded-full shrink-0"
                  style="background: {safeLabelColor(lbl.color)}"
                ></span>
                <span class="truncate">{lbl.name}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Assign (LIF-147). Opens the same picker as the issue view. -->
    {#if projectId !== null && onAssign}
      {@render bulkTrigger("assign", "Assign")}
    {/if}
    </div>

    <div class="@max-xl:hidden w-px h-4 bg-[var(--border)] mx-1"></div>

    <!-- Delete (confirm popover) -->
    <div class="@max-xl:order-2 @xl:relative">
      <button
        class="size-7 pointer-coarse:size-9 flex items-center justify-center rounded-md
               text-[var(--error)] hover:bg-[var(--error-bg)]
               transition-colors disabled:opacity-50"
        title="Delete selected"
        aria-label="Delete selected"
        disabled={bulkBusy}
        onclick={(e) => {
          e.stopPropagation();
          bulkMenu = bulkMenu === "delete" ? null : "delete";
        }}
      >
        <Trash2 size={14} />
      </button>
      {#if bulkMenu === "delete"}
        <div
          class="absolute bottom-full mb-1.5 inset-x-0 @xl:inset-x-auto @xl:right-0 @xl:w-[240px]
                 bg-[var(--surface)] border border-[var(--border)]
                 rounded-lg shadow-lg p-3"
        >
          <p class="text-body-sm font-medium text-[var(--text)] mb-1">
            Delete {selectedCount} issue{selectedCount === 1 ? "" : "s"}?
          </p>
          <p class="text-caption text-[var(--text-muted)] mb-3">
            This can't be undone.
          </p>
          <div class="flex items-center gap-2">
            <button
              class="text-body-sm font-medium text-[var(--error-text)]
                     bg-[var(--error)] px-3 py-1.5 rounded-md
                     hover:opacity-90 transition-opacity
                     disabled:opacity-50 disabled:cursor-not-allowed"
              disabled={bulkBusy}
              onclick={onDelete}
            >
              {bulkBusy ? "Deleting..." : "Delete"}
            </button>
            <button
              class="text-body-sm text-[var(--text-muted)] px-3 py-1.5
                     rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={() => { bulkMenu = null; }}
            >
              Cancel
            </button>
          </div>
        </div>
      {/if}
    </div>

    <!-- Clear -->
    <button
      class="@max-xl:order-2 size-7 pointer-coarse:size-9 flex items-center justify-center rounded-md
             text-[var(--text-muted)] hover:text-[var(--text)]
             hover:bg-[var(--bg-subtle)] transition-colors"
      title="Clear selection  ·  Esc"
      aria-label="Clear selection"
      disabled={bulkBusy}
      onclick={onClear}
    >
      <X size={14} />
    </button>
    {#if error}
      <p role="alert" class="@max-xl:order-4 w-full max-w-lg px-2 text-caption text-[var(--error)]">{error}</p>
    {/if}
  </div>
</div>

{#if projectId !== null && onAssign}
  <AssigneePicker
    bind:open={() => bulkMenu === "assign", (next) => (bulkMenu = next ? "assign" : null)}
    {projectId}
    subject="{selectedCount} issue{selectedCount === 1 ? '' : 's'}"
    current={selectedAssignment}
    onApply={onAssign}
  />
{/if}


<style>
  /* Above the bottom of the list column. --dock-bottom (the phone's bottom
     navigation, safe area included, 0 when it is not shown) is subtracted
     only from the safe-area term, so the inset is never counted twice. */
  .bulk-bar {
    bottom: max(1rem, calc(env(safe-area-inset-bottom, 0px) - var(--dock-bottom, 0px) + 1rem));
  }
  @container (min-width: 36rem) {
    .bulk-bar {
      bottom: max(1.5rem, calc(env(safe-area-inset-bottom, 0px) - var(--dock-bottom, 0px) + 1rem));
    }
  }
</style>
