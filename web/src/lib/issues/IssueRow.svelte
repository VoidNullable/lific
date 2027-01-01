<script lang="ts">
  // List-view issue row. Extracted from IssueList.svelte (LIF-99).
  //
  // The row is deliberately "dumb": it reads the current selection / focus /
  // open-dropdown state as plain props and emits every mutation as a
  // callback. The parent owns the shared state machine (selection set,
  // focused index, which dropdown is open, optimistic issue updates).
  //
  // The title comes first and keeps the width. Metadata sits after it, quiet:
  // on a narrow list a line under the title (identifier, module, labels),
  // on a wide one fixed columns (labels, module, age). What needs attention
  // stays visible on every row: urgent and high priority, waits, and work a
  // person has to do. Status shows only where the group heading doesn't
  // already say it.
  //
  // Editing lives where it is asked for. With a pointer or keyboard the
  // active row (hovered or focused) shows status, priority, module and
  // Preview over the metadata columns, without moving anything. On touch,
  // a tap opens the issue and the always-visible "…" (or a long press)
  // opens the preview, which edits the same fields and starts a selection.
  import type { Issue, Module } from "../api";
  import { Check, Signal, Layers, PanelRight, ExternalLink, Copy, Ellipsis, SquareCheckBig } from "lucide-svelte";
  import { longpress } from "../actions/longpress"; // press-and-hold peek on touch
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import ProjectIcon from "../ProjectIcon.svelte";
  import Tooltip from "../Tooltip.svelte";
  import { STATUSES, PRIORITIES, descriptionPreview } from "./grouping";
  import { openContextMenu } from "../contextMenuState.svelte"; // LIF-248
  import { copyToClipboard } from "../clipboard";
  import { projectCodeOf } from "../references"; // LIF-248
  import { formatDate } from "../format";
  import { ageLabel } from "./importance";
  import { now } from "../now.svelte";
  import { capitalize } from "./state.svelte";
  import WaitChip from "./WaitChip.svelte"; // LIF-485
  import AssigneeMarker from "./AssigneeMarker.svelte"; // LIF-147

  let {
    issue,
    idx,
    isLast = false,
    modules,
    density,
    showStatus = true,
    isFocused,
    isSelected,
    isChanged = false,
    isFlashing = false,
    selecting = false,
    selectionActive = false,
    hitSnippet,
    statusOpen,
    priorityOpen,
    moduleOpen,
    statusPickerIdx,
    priorityPickerIdx,
    modulePickerIdx,
    onOpen,
    onPeek,
    onRangeSelect,
    onToggleSelect,
    onMouseEnterRow,
    onToggleStatusDropdown,
    onTogglePriorityDropdown,
    onToggleModuleDropdown,
    onPickStatus,
    onPickPriority,
    onPickModule,
    onHoverStatusOption,
    onHoverPriorityOption,
    onHoverModuleOption,
    editable = true,
    idWidth,
  }: {
    issue: Issue;
    idx: number;
    /** Last row in its group/list: no divider under it. Explicit because
     *  each row sits in its own animate:flip wrapper. */
    isLast?: boolean;
    modules: Module[];
    density: "compact" | "comfortable";
    /** Show the row's status. Off inside a status group, whose heading
     *  already says it. */
    showStatus?: boolean;
    /** Keyboard-focused row. */
    isFocused: boolean;
    /** Row is in the multi-select set. */
    isSelected: boolean;
    /** LIF-153: show the "updated since you last looked" dot. The parent
     *  leaves it off when the whole group changed and its heading says so. */
    isChanged?: boolean;
    /** The row just changed and glows once so the eye can find it. */
    isFlashing?: boolean;
    /** Selection mode: a tap toggles the row instead of opening it. */
    selecting?: boolean;
    /** Something is selected, so every row shows its checkbox. */
    selectionActive?: boolean;
    /** Search snippet to show under the title, if this row matched on body. */
    hitSnippet: string | null;
    statusOpen: boolean;
    priorityOpen: boolean;
    moduleOpen: boolean;
    statusPickerIdx: number;
    priorityPickerIdx: number;
    /** 0 is "No module", n+1 is `modules[n]` (LIF-245). */
    modulePickerIdx: number;
    onOpen: (issue: Issue) => void;
    /** LIF-244: opens the preview on this issue. */
    onPeek: (issue: Issue) => void;
    onRangeSelect: (idx: number) => void;
    onToggleSelect: (id: number, idx: number) => void;
    onMouseEnterRow: (e: MouseEvent, idx: number) => void;
    onToggleStatusDropdown: (issue: Issue) => void;
    onTogglePriorityDropdown: (issue: Issue) => void;
    onToggleModuleDropdown: (issue: Issue) => void;
    onPickStatus: (issue: Issue, status: string) => void;
    onPickPriority: (issue: Issue, priority: string) => void;
    onPickModule: (issue: Issue, moduleId: number | null) => void;
    onHoverStatusOption: (si: number) => void;
    onHoverPriorityOption: (pi: number) => void;
    onHoverModuleOption: (mi: number) => void;
    /** LIF-234: when false (a viewer), the row is read-only: no checkbox and
     *  no pickers. Opening the issue and previewing still work. */
    editable?: boolean;
    /** Width of the identifier column, shared by every row of the list so
     *  the titles line up: the list's longest identifier (`idColumnWidth`). */
    idWidth: string;
  } = $props();

  const mod = $derived(
    issue.module_id == null
      ? undefined
      : modules.find((m) => m.id === issue.module_id),
  );
  const closed = $derived(issue.status === "done" || issue.status === "cancelled");
  const pickerOpen = $derived(statusOpen || priorityOpen || moduleOpen);
  const showCheckbox = $derived(editable && (selecting || selectionActive));
  const priorityName = $derived(issue.priority === "none" ? "No priority" : capitalize(issue.priority));

  // LIF-248: right-click: preview, new tab, copy, select. A separate event
  // from the row's own click, so it can't touch selection or navigation.
  function handleContextMenu(e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    openContextMenu(e.clientX, e.clientY, [
      { label: "Open preview", icon: PanelRight, action: () => onPeek(issue) },
      {
        label: "Open in new tab",
        icon: ExternalLink,
        action: () =>
          window.open(
            `${location.origin}/#/${projectCodeOf(issue.identifier)}/issues/${issue.identifier}`,
            "_blank",
            "noopener",
          ),
      },
      {
        label: "Copy identifier",
        icon: Copy,
        action: () => copyToClipboard(issue.identifier),
      },
      ...(editable
        ? [{
            label: isSelected ? "Deselect" : "Select",
            icon: SquareCheckBig,
            action: () => onToggleSelect(issue.id, idx),
          }]
        : []),
    ]);
  }

  /** Title and identifier open on desktop. Touch gets the full row. */
  function rowClick(e: MouseEvent) {
    if (e.shiftKey) {
      e.preventDefault();
      if (editable) onRangeSelect(idx);
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      if (editable) onToggleSelect(issue.id, idx);
      return;
    }
    if (selecting && editable) {
      onToggleSelect(issue.id, idx);
      return;
    }
    if (e instanceof PointerEvent && e.pointerType === "touch") onOpen(issue);
  }

  // Pickers open downward unless the row sits too close to the bottom of
  // the scrolling list (the last row, or one just above the bulk bar).
  let rowEl = $state<HTMLDivElement | null>(null);
  let openUp = $state(false);
  const PICKER_ROOM = 280;
  $effect(() => {
    if (!pickerOpen || !rowEl) return;
    const scroller = rowEl.closest<HTMLElement>("[data-issue-scroller]");
    const row = rowEl.getBoundingClientRect();
    const box = scroller?.getBoundingClientRect();
    const reserve = Number(scroller?.dataset.bottomReserve ?? 0);
    const bottom = (box?.bottom ?? window.innerHeight) - reserve;
    const top = box?.top ?? 0;
    openUp = row.bottom + PICKER_ROOM > bottom && row.top - PICKER_ROOM > top;
  });
  const popover = $derived(
    `popover-in absolute right-3 @lg:right-6 z-30 bg-[var(--surface)] border border-[var(--border)] rounded-xl shadow-lg p-1
     ${openUp ? "bottom-full mb-1 origin-bottom-right" : "top-full -mt-1 origin-top-right"}`,
  );
  const option = (on: boolean) =>
    `w-full flex items-center gap-2 px-2.5 h-8 pointer-coarse:h-10 rounded-md text-left text-body-sm transition-colors ${
      on ? "text-[var(--accent)] bg-[var(--accent-subtle)] font-medium" : "text-[var(--text)] hover:bg-[var(--bg-subtle)]"
    }`;
  const tool =
    "h-7 min-w-0 flex items-center gap-1.5 px-1.5 rounded-md text-caption text-[var(--text-muted)] transition-colors";
</script>

<!-- What a person must notice: urgent or high priority, waits and human
     assignments. Lower priorities live in the preview and priority groups. -->
{#snippet flags()}
  {#if issue.priority === "urgent" || issue.priority === "high"}
    <span
      class="inline-flex items-center gap-1 shrink-0 text-caption font-medium leading-4 whitespace-nowrap
             {issue.priority === 'urgent' ? 'text-[var(--error)]' : 'text-[var(--warn-text)]'}"
      data-priority-flag={issue.priority}
    >
      <PriorityIcon priority={issue.priority} size={13} />
      {priorityName}
    </span>
  {/if}
  <WaitChip waits={issue.waits} />
  <AssigneeMarker {issue} />
{/snippet}

{#snippet statusText()}
  <span class="inline-flex items-center gap-1 min-w-0 capitalize" data-row-status>
    <StatusIcon status={issue.status} size={12} />
    <span class="truncate">{issue.status}</span>
  </span>
{/snippet}

<!-- The row is a click target for pointers; keyboard users reach the same
     actions through the title button and the list's shortcuts. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={rowEl}
  class="issue-row group relative w-full flex items-center text-left {selecting ? 'cursor-pointer' : ''}
         pl-4 @2xl:gap-3 @2xl:pl-6 @2xl:pr-6
         {showCheckbox ? 'gap-3 pr-4' : 'gap-1 pr-0.5'}
         {density === 'comfortable' ? 'min-h-[4.25rem] py-2.5 @2xl:min-h-[3.75rem]' : 'min-h-[3.625rem] py-[0.4375rem] @2xl:min-h-[3.0625rem] @2xl:py-2'}
         transition-colors duration-100
         {isSelected
    ? '[--row-bg:color-mix(in_srgb,var(--accent)_13%,var(--bg))]'
    : isFocused || pickerOpen
      ? '[--row-bg:var(--bg-subtle)]'
      : '[--row-bg:var(--bg)] [@media(hover:hover)]:hover:[--row-bg:var(--bg-subtle)]'}
         {isFlashing ? 'row-flash' : ''}"
  style:background="var(--row-bg)"
  data-issue-index={idx}
  data-issue-id={issue.id}
  data-active={isFocused || pickerOpen ? "true" : undefined}
  data-selected={isSelected ? "true" : undefined}
  role="group"
  aria-label={issue.identifier}
  tabindex="-1"
  use:longpress={{ onLongPress: () => onPeek(issue) }}
  onclick={rowClick}
  onmousedown={(e) => {
    // Shift-click means "extend selection": no native text-selection sweep.
    if (e.shiftKey) e.preventDefault();
  }}
  onpointerenter={(e) => { if (e.pointerType !== "touch") onMouseEnterRow(e, idx); }}
  oncontextmenu={handleContextMenu}
  onkeydown={(e) => {
    if ((e.key === "Enter" || e.key === " ") && (e.target as HTMLElement).closest("button")) e.stopPropagation();
  }}
>
  {#if !isLast}
    <span class="row-rule pointer-events-none absolute bottom-0 left-4 right-4 @2xl:left-6 @2xl:right-6 h-px" aria-hidden="true"></span>
  {/if}
  {#if isFocused}
    <span class="pointer-events-none absolute left-0 inset-y-0 w-0.5 bg-[var(--accent)]" aria-hidden="true"></span>
  {/if}

  <!-- LIF-153: changed since the last visit. In the gutter, so a row gaining
       or losing it never moves the title. -->
  {#if isChanged}
    <span
      class="pointer-events-none absolute left-1.5 top-[1.125rem] size-[5px] rounded-full bg-[var(--accent)]
              @2xl:left-[0.5625rem] @2xl:top-1/2 @2xl:-translate-y-1/2 @2xl:size-1.5"
      title="Updated since you last looked"
      data-changed-dot
    ></span>
    <span class="sr-only">Updated since you last looked.</span>
  {/if}

  <!-- Selection. In selection mode every row shows it in place; otherwise a
       pointer reveals it in the gutter on the active row, and touch keeps it
       out of the way. -->
  {#if editable}
    <button
      class="{showCheckbox
        ? 'shrink-0 grid touch-target'
        : `hidden @2xl:grid absolute left-[0.3125rem] top-1/2 -translate-y-1/2 pointer-coarse:!hidden
           ${isFocused ? '' : 'opacity-0 [@media(hover:hover)]:group-hover:opacity-100 focus-visible:opacity-100'}`}
             size-[18px] place-items-center rounded-[5px] border-[1.5px]
             transition-[background,border-color,color,opacity] duration-150 motion-safe:active:scale-90
             {isSelected
        ? 'bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-text)]'
        : 'bg-[var(--row-bg)] border-[var(--text-faint)] text-transparent hover:border-[var(--text)]'}"
      title={isSelected ? "Deselect" : "Select  ·  X"}
      role="checkbox"
      aria-checked={isSelected}
      aria-label={`Select ${issue.identifier}`}
      data-row-checkbox
      onclick={(e) => {
        e.stopPropagation();
        if (e.shiftKey) onRangeSelect(idx);
        else onToggleSelect(issue.id, idx);
      }}
    >
      <Check size={12} strokeWidth={3} />
    </button>
  {/if}

  <!-- Identifier column (wide lists). Never truncated: every row takes the
       list's `idWidth`. -->
  <button
    class="hidden @2xl:block shrink-0 font-mono text-caption tabular-nums text-left whitespace-nowrap
           text-[var(--text-faint)] hover:text-[var(--accent)] transition-colors"
    style:width={idWidth}
    tabindex="-1"
    onclick={(e) => {
      if (e.shiftKey || e.ctrlKey || e.metaKey || selecting) return;
      e.stopPropagation();
      onOpen(issue);
    }}
  >
    {issue.identifier}
  </button>

  <!-- Title, then (narrow) the metadata line or (wide) the flags. -->
  <div class="flex-1 min-w-0 flex flex-col gap-[3px] @2xl:gap-0.5">
    <div class="flex flex-wrap items-center gap-x-[7px] gap-y-[3px] @2xl:gap-x-2.5 min-w-0">
      <button
        data-row-title
        onclick={(e) => {
          if (e.shiftKey || e.ctrlKey || e.metaKey || selecting) return;
          e.stopPropagation();
          onOpen(issue);
        }}
        class="min-w-0 w-full @2xl:w-auto @2xl:flex-[1_1_16rem] text-left text-body leading-[1.35] @2xl:leading-5 font-[460] [overflow-wrap:anywhere] [text-wrap:pretty]
               cursor-pointer decoration-[var(--text-faint)] underline-offset-[3px]
               [@media(hover:hover)]:hover:underline
               {closed ? 'line-through text-[var(--text-muted)]' : 'text-[var(--text)]'}"
      >
        {issue.title}
      </button>

      <!-- The same flags follow the title on wide lists and the metadata
           line on narrow ones. They can wrap without squeezing the title. -->
      <span class="contents @2xl:hidden text-caption leading-4 text-[var(--text-faint)]">
        <span class="font-mono text-[0.71875rem] tabular-nums shrink-0">{issue.identifier}</span>
        {#if mod}
          <span class="min-w-0 max-w-full truncate text-[var(--text-muted)]" title={mod.name}><span aria-hidden="true" class="mr-[7px] text-[var(--text-faint)]">·</span>{mod.name}</span>
        {/if}
        {#if issue.labels.length > 0}
          <span class="min-w-0 max-w-full truncate" title={issue.labels.join(", ")}><span aria-hidden="true" class="mr-[7px]">·</span>{issue.labels.join(", ")}</span>
        {/if}
        {#if showStatus}
          <span class="inline-flex items-center min-w-0 text-[var(--text-muted)]"><span aria-hidden="true" class="mr-[7px] text-[var(--text-faint)]">·</span>{@render statusText()}</span>
        {/if}
      </span>
      {@render flags()}
    </div>

    {#if hitSnippet}
      <span class="text-caption text-[var(--text-muted)] truncate">{hitSnippet}</span>
    {:else if density === "comfortable"}
      {@const prev = descriptionPreview(issue.description)}
      {#if prev}
        <span class="text-caption text-[var(--text-faint)] truncate">{prev}</span>
      {/if}
    {/if}
  </div>

  <!-- Wide: metadata columns. Fixed widths, so the columns line up down
       the list. On the active row the tools take exactly their box, so
       nothing moves and the title is never covered. -->
  <div class="hidden @2xl:block relative shrink-0 self-stretch">
  <div class="row-meta h-full flex items-center gap-3 text-caption">
    <span
      class="w-[4.5rem] @4xl:w-[6.25rem] truncate text-right text-[var(--text-faint)]"
      title={issue.labels.length ? issue.labels.join(", ") : undefined}
      data-column="labels"
    >{issue.labels.join(", ")}</span>
    {#if showStatus}
      <span class="w-[5.25rem] flex text-[var(--text-muted)]">{@render statusText()}</span>
    {/if}
    <span class="w-[5.5rem] @4xl:w-[7.75rem] flex items-center gap-1 min-w-0 text-[var(--text-muted)]" data-column="module">
      {#if mod}
        {#if mod.emoji}<ProjectIcon value={mod.emoji} size={12} class="shrink-0" />{/if}
        <span class="truncate" title={mod.name}>{mod.name}</span>
      {/if}
    </span>
    <span
      class="hidden @4xl:block w-9 text-right tabular-nums text-[var(--text-faint)]"
      title="Updated {formatDate(issue.updated_at)}"
    >{ageLabel(issue.updated_at, now())}</span>
  </div>

  <!-- Status groups omit the status column. Keep status and Preview as
       icons in that smaller space so the module name stays readable. -->
  <div
    class="row-tools absolute inset-0 flex items-center justify-end gap-0.5 @3xl:gap-1"
    data-row-tools
  >
    {#if editable}
      <button
        class="{tool} shrink-0 hover:text-[var(--text)] hover:bg-[var(--surface)] {statusOpen ? 'bg-[var(--surface)] text-[var(--text)]' : ''}"
        aria-label={`Status: ${issue.status}`}
        title={`Status: ${capitalize(issue.status)}`}
        aria-haspopup="menu"
        aria-expanded={statusOpen}
        onclick={(e) => { e.stopPropagation(); onToggleStatusDropdown(issue); }}
      >
        <StatusIcon status={issue.status} size={14} />
        {#if showStatus}
          <span class="hidden @4xl:inline truncate capitalize">{issue.status}</span>
        {/if}
      </button>
      <button
        class="{tool} shrink-0 hover:text-[var(--text)] hover:bg-[var(--surface)] {priorityOpen ? 'bg-[var(--surface)] text-[var(--text)]' : ''}"
        aria-label={`Priority: ${issue.priority}`}
        aria-haspopup="menu"
        aria-expanded={priorityOpen}
        onclick={(e) => { e.stopPropagation(); onTogglePriorityDropdown(issue); }}
      >
        {#if issue.priority === "none"}
          <Signal size={13} class="text-[var(--text-faint)]" />
        {:else}
          <PriorityIcon priority={issue.priority} size={14} />
        {/if}
        <span class="hidden @4xl:inline truncate">{issue.priority === "none" ? "Priority" : priorityName}</span>
      </button>
      <button
        class="{tool} min-w-0 hover:text-[var(--text)] hover:bg-[var(--surface)] {moduleOpen ? 'bg-[var(--surface)] text-[var(--text)]' : ''}"
        aria-label={`Module: ${mod ? mod.name : "none"}`}
        title={mod?.name}
        aria-haspopup="menu"
        aria-expanded={moduleOpen}
        onclick={(e) => { e.stopPropagation(); onToggleModuleDropdown(issue); }}
      >
        {#if mod?.emoji}<ProjectIcon value={mod.emoji} size={13} class="shrink-0" />{:else}<Layers size={13} class="shrink-0 text-[var(--text-faint)]" />{/if}
        <span class="hidden @4xl:inline truncate">{mod ? mod.name : "Module"}</span>
      </button>
    {/if}
    <button
      class="{tool} shrink-0 px-2 @2xl:px-2.5 ml-0.5 bg-[var(--surface)] text-[var(--text)] shadow-[inset_0_0_0_1px_var(--border)]"
      aria-label={`Preview ${issue.identifier}`}
      title="Preview  ·  Space"
      onclick={(e) => { e.stopPropagation(); onPeek(issue); }}
    >
      <PanelRight size={14} />
      {#if showStatus || !editable}
        <span class="hidden @4xl:inline">Preview</span>
      {/if}
    </button>
  </div>
  </div>

  <!-- Touch: one always-visible action, the preview (status, priority,
       module, Select). Narrow lists show it on every pointer. -->
  {#if !showCheckbox}
    <button
      class="@2xl:hidden @2xl:pointer-coarse:grid grid shrink-0 size-11 place-items-center rounded-md
             text-[var(--text-faint)] hover:text-[var(--text)] active:bg-[var(--bg-subtle)]"
      aria-label={`Preview ${issue.identifier}`}
      data-row-more
      onclick={(e) => { e.stopPropagation(); onPeek(issue); }}
    >
      <Ellipsis size={18} />
    </button>
  {/if}

  {#if statusOpen && editable}
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
    <div class="{popover} w-[176px]" role="menu" tabindex="-1" aria-label="Status" onclick={(e) => e.stopPropagation()}>
      {#each STATUSES as s, si (s)}
        <button
          role="menuitemradio"
          aria-checked={s === issue.status}
          class="{option(si === statusPickerIdx)} capitalize"
          onclick={() => onPickStatus(issue, s)}
          onmouseenter={() => onHoverStatusOption(si)}
        >
          <StatusIcon status={s} size={14} />
          <span class="flex-1">{s}</span>
          {#if s === issue.status}<Check size={13} class="text-[var(--accent)]" />{/if}
        </button>
      {/each}
    </div>
  {/if}
  {#if priorityOpen && editable}
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
    <div class="{popover} w-[168px]" role="menu" tabindex="-1" aria-label="Priority" onclick={(e) => e.stopPropagation()}>
      {#each PRIORITIES as p, pi (p)}
        <button
          role="menuitemradio"
          aria-checked={p === issue.priority}
          class="{option(pi === priorityPickerIdx)} capitalize"
          onclick={() => onPickPriority(issue, p)}
          onmouseenter={() => onHoverPriorityOption(pi)}
        >
          <span class="w-4 flex justify-center"><PriorityIcon priority={p} size={15} /></span>
          <span class="flex-1">{p}</span>
          {#if p === issue.priority}<Check size={13} class="text-[var(--accent)]" />{/if}
        </button>
      {/each}
    </div>
  {/if}
  {#if moduleOpen && editable}
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
    <div class="{popover} w-[196px] max-h-[260px] overflow-y-auto" role="menu" tabindex="-1" aria-label="Module" onclick={(e) => e.stopPropagation()}>
      <button
        role="menuitemradio"
        aria-checked={issue.module_id == null}
        class={option(modulePickerIdx === 0)}
        onclick={() => onPickModule(issue, null)}
        onmouseenter={() => onHoverModuleOption(0)}
      >
        <Layers size={13} class="text-[var(--text-faint)]" />
        No module
      </button>
      {#each modules as m, mi (m.id)}
        <button
          role="menuitemradio"
          aria-checked={issue.module_id === m.id}
          class={option(mi + 1 === modulePickerIdx)}
          onclick={() => onPickModule(issue, m.id)}
          onmouseenter={() => onHoverModuleOption(mi + 1)}
        >
          {#if m.emoji}<ProjectIcon value={m.emoji} size={13} class="shrink-0" />{:else}<Layers size={13} class="shrink-0 text-[var(--text-faint)]" />{/if}
          <span class="truncate">{m.name}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .row-rule {
    background: color-mix(in srgb, var(--border) 60%, transparent);
  }
  /* The tools take the metadata columns' place on the active row. */
  .row-tools {
    visibility: hidden;
  }
  @media (hover: hover) {
    .issue-row:hover .row-tools {
      visibility: visible;
    }
    .issue-row:hover .row-meta {
      visibility: hidden;
    }
  }
  .issue-row[data-active="true"] .row-tools,
  .issue-row:focus-within .row-tools {
    visibility: visible;
  }
  .issue-row[data-active="true"] .row-meta,
  .issue-row:focus-within .row-meta {
    visibility: hidden;
  }
  /* Touch has no hover: the "…" is its way to the same tools, so the active
     row keeps its columns. */
  @media (pointer: coarse) {
    .issue-row[data-active="true"]:not(:focus-within) .row-tools {
      visibility: hidden;
    }
    .issue-row[data-active="true"]:not(:focus-within) .row-meta {
      visibility: visible;
    }
  }
</style>
