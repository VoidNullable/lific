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
    | "more"
    | null;
</script>

<script lang="ts">
  // LIF-149 bulk-action bar. Appears while issues are selected; menus open
  // upward. The toolbar above the list carries the count, Select all and
  // the way out, so this bar holds only the actions: Status, Priority and
  // Module, then More for labels, assignment, export and delete.
  //
  // A wide list floats it centred above the rows. A narrow one (a phone)
  // docks it full width at the bottom of the list, just above the dock.
  //
  // `bulkMenu` is bindable because the parent also mutates it (Escape key,
  // outside-click on window), so the open menu must stay in sync both ways.
  // All the actual mutations live in the parent and arrive as callbacks.
  import type { Module, Label } from "../api";
  import { safeLabelColor } from "../labelColors";
  import { fly } from "svelte/transition";
  import { CircleDashed, Download, Ellipsis, Flag, Layers, Tag, Trash2, UserPlus } from "lucide-svelte";
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import ProjectIcon from "../ProjectIcon.svelte";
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
    onExport: () => void;
    error?: string;
    /** The bar's rendered height, so the list can keep room for it. */
    height?: number;
  } = $props();

  const issuesWord = $derived(`${selectedCount} issue${selectedCount === 1 ? "" : "s"}`);

  function toggle(menu: Exclude<BulkMenu, null>) {
    bulkMenu = bulkMenu === menu ? null : menu;
  }

  const trigger = (on: boolean) =>
    `h-9 pointer-coarse:h-11 flex items-center justify-center gap-1.5 px-2 @xl:px-2.5 rounded-md text-body-sm font-medium
     transition-colors disabled:opacity-50 disabled:cursor-not-allowed ${
       on ? "text-[var(--text)] bg-[var(--bg-subtle)]" : "text-[var(--text)] hover:bg-[var(--bg-subtle)]"
     }`;
  /** Menus open upward: across the bar on a phone, from the trigger on a
   *  wide list. */
  const menu =
    "absolute bottom-full mb-1.5 left-2 right-2 @xl:left-auto @xl:right-auto z-10 bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-lg p-1";
  const item =
    "w-full flex items-center gap-2.5 px-2.5 h-9 pointer-coarse:h-11 rounded-md text-left text-body-sm text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors";
</script>

<!-- Positioned in the list column (the parent's `relative @container`), not
     the viewport, so it sits above whatever the shell puts below the
     content, a phone's bottom navigation included. -->
<div
  class="bulk-bar absolute z-40 inset-x-0 bottom-0
         @xl:inset-x-auto @xl:left-1/2 @xl:-translate-x-1/2"
  bind:clientHeight={height}
  data-bulk-bar
>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <div
    class="relative flex flex-wrap items-center justify-around @xl:justify-center gap-0.5 px-1.5 py-1
           bg-[var(--surface)] border-t border-[var(--border)]
           @xl:border @xl:rounded-xl @xl:px-2 @xl:py-1.5 @xl:gap-1 @xl:shadow-[0_8px_28px_rgba(0,0,0,0.18)]"
    in:fly={{ y: 8, duration: matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 180 }}
    onclick={(e) => e.stopPropagation()}
    role="group"
    aria-label="Change {issuesWord}"
  >
    {#if bulkBusy}
      <span class="sr-only" role="status">Working</span>
    {/if}

    <!-- Status -->
    <div class="@xl:relative">
      <button class={trigger(bulkMenu === "status")} disabled={bulkBusy} aria-expanded={bulkMenu === "status"} onclick={() => toggle("status")}>
        <CircleDashed size={16} class="hidden @[22rem]:block shrink-0 text-[var(--text-muted)]" />
        Status
      </button>
      {#if bulkMenu === "status"}
        <div class="{menu} @xl:left-0 @xl:w-[170px]" role="menu" aria-label="Set status">
          {#each STATUSES as s (s)}
            <button role="menuitem" class="{item} capitalize" onclick={() => onUpdate({ status: s })}>
              <StatusIcon status={s} size={14} />
              {s}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Priority -->
    <div class="@xl:relative">
      <button class={trigger(bulkMenu === "priority")} disabled={bulkBusy} aria-expanded={bulkMenu === "priority"} onclick={() => toggle("priority")}>
        <Flag size={16} class="hidden @[22rem]:block shrink-0 text-[var(--text-muted)]" />
        Priority
      </button>
      {#if bulkMenu === "priority"}
        <div class="{menu} @xl:left-0 @xl:w-[170px]" role="menu" aria-label="Set priority">
          {#each PRIORITIES as p (p)}
            <button role="menuitem" class="{item} capitalize" onclick={() => onUpdate({ priority: p })}>
              <span class="w-4 flex justify-center"><PriorityIcon priority={p} size={14} /></span>
              {p === "none" ? "No priority" : p}
            </button>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Module (only when the project has modules) -->
    {#if modules.length > 0}
      <div class="@xl:relative">
        <button class={trigger(bulkMenu === "module")} disabled={bulkBusy} aria-expanded={bulkMenu === "module"} onclick={() => toggle("module")}>
          <Layers size={16} class="hidden @[22rem]:block shrink-0 text-[var(--text-muted)]" />
          Module
        </button>
        {#if bulkMenu === "module"}
          <div class="{menu} @xl:left-0 @xl:w-[200px] max-h-[40vh] overflow-y-auto" role="menu" aria-label="Set module">
            <button role="menuitem" class="{item} text-[var(--text-muted)]" onclick={() => onUpdate({ module_id: null })}>
              <Layers size={14} class="text-[var(--text-faint)]" />
              No module
            </button>
            {#each modules as mod (mod.id)}
              <button role="menuitem" class={item} onclick={() => onUpdate({ module_id: mod.id })}>
                {#if mod.emoji}<ProjectIcon value={mod.emoji} size={14} class="shrink-0" />{:else}<Layers size={14} class="shrink-0 text-[var(--text-faint)]" />{/if}
                <span class="truncate">{mod.name}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- More: labels, assignment, export, delete. Label and Delete open
         their own menus from here. -->
    <div class="@xl:relative">
      <button
        class="{trigger(bulkMenu === 'more' || bulkMenu === 'label' || bulkMenu === 'delete')} w-11 @xl:w-9 px-0"
        disabled={bulkBusy}
        aria-label="More actions for {issuesWord}"
        aria-haspopup="menu"
        aria-expanded={bulkMenu === "more"}
        onclick={() => toggle("more")}
      >
        <Ellipsis size={18} />
      </button>
      {#if bulkMenu === "more"}
        <div class="{menu} @xl:right-0 @xl:w-[210px]" role="menu" aria-label="More actions">
          {#if labels.length > 0}
            <button role="menuitem" class={item} onclick={() => (bulkMenu = "label")}>
              <Tag size={14} class="text-[var(--text-muted)]" />
              Add label
            </button>
          {/if}
          {#if projectId !== null && onAssign}
            <button role="menuitem" class={item} onclick={() => (bulkMenu = "assign")}>
              <UserPlus size={14} class="text-[var(--text-muted)]" />
              Assign
            </button>
          {/if}
          <button role="menuitem" class={item} onclick={onExport}>
            <Download size={14} class="text-[var(--text-muted)]" />
            Export
          </button>
          <div class="my-1 mx-1 h-px bg-[var(--border)]"></div>
          <button role="menuitem" class="{item} text-[var(--error)] hover:bg-[var(--error-bg)]" onclick={() => (bulkMenu = "delete")}>
            <Trash2 size={14} />
            Delete
          </button>
        </div>
      {/if}
      {#if bulkMenu === "label"}
        <div class="{menu} @xl:right-0 @xl:w-[200px] max-h-[40vh] overflow-y-auto" role="menu" aria-label="Add label">
          {#each labels as lbl (lbl.id)}
            <button role="menuitem" class={item} onclick={() => onAddLabel(lbl.name)}>
              <span class="size-2.5 rounded-full shrink-0" style="background: {safeLabelColor(lbl.color)}"></span>
              <span class="truncate">{lbl.name}</span>
            </button>
          {/each}
        </div>
      {/if}
      {#if bulkMenu === "delete"}
        <div class="{menu} @xl:right-0 @xl:w-[250px] p-3" role="alertdialog" aria-label="Delete {issuesWord}">
          <p class="text-body-sm font-medium text-[var(--text)] mb-1">Delete {issuesWord}?</p>
          <p class="text-caption text-[var(--text-muted)] mb-3">This can't be undone.</p>
          <div class="flex items-center gap-2">
            <button
              class="text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)] px-3 h-9 rounded-md
                     hover:opacity-90 transition-opacity disabled:opacity-50 disabled:cursor-not-allowed"
              disabled={bulkBusy}
              onclick={onDelete}
            >
              {bulkBusy ? "Deleting..." : "Delete"}
            </button>
            <button
              class="text-body-sm text-[var(--text-muted)] px-3 h-9 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={() => { bulkMenu = null; }}
            >
              Cancel
            </button>
          </div>
        </div>
      {/if}
    </div>

    {#if error}
      <p role="alert" class="w-full max-w-lg px-2 pb-1 text-caption text-[var(--error)]">{error}</p>
    {/if}
  </div>
</div>

{#if projectId !== null && onAssign}
  <AssigneePicker
    bind:open={() => bulkMenu === "assign", (next) => (bulkMenu = next ? "assign" : null)}
    {projectId}
    subject={issuesWord}
    current={selectedAssignment}
    onApply={onAssign}
  />
{/if}

<style>
  /* Phones: flush with the bottom of the list column (above the dock). The
     safe-area inset counts only when nothing below already covers it. */
  .bulk-bar {
    padding-bottom: max(0px, calc(env(safe-area-inset-bottom, 0px) - var(--dock-bottom, 0px)));
  }
  @container (min-width: 36rem) {
    .bulk-bar {
      padding-bottom: 0;
      bottom: max(1.5rem, calc(env(safe-area-inset-bottom, 0px) - var(--dock-bottom, 0px) + 1rem));
    }
  }
</style>
