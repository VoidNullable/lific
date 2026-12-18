<script lang="ts">
  // List-view issue row. Extracted from IssueList.svelte (LIF-99) — the
  // single biggest chunk of the monolith.
  //
  // The row is deliberately "dumb": it reads the current selection / focus /
  // open-dropdown state as plain props and emits every mutation as a
  // callback. The parent owns the shared state machine (selection set,
  // focused index, which dropdown is open, optimistic issue updates). A
  // later refactor (LIF-99 Phase 3b) collapses these props into a shared
  // state instance; keeping them explicit here first makes the seam
  // reviewable and build-verifiable.
  import type { Issue, Label, Module } from "../api";
  import { safeLabelColor } from "../labelColors";
  import { Check, Signal, Layers, PanelRight, ExternalLink, Copy } from "lucide-svelte";
  import { longpress } from "../actions/longpress"; // press-and-hold peek on touch
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import ProjectIcon from "../ProjectIcon.svelte";
  import Tooltip from "../Tooltip.svelte";
  import TimeAgo from "../TimeAgo.svelte";
  import { STATUSES, PRIORITIES, descriptionPreview } from "./grouping";
  import { openContextMenu } from "../contextMenuState.svelte"; // LIF-248
  import { copyToClipboard } from "../clipboard";
  import { projectCodeOf } from "../references"; // LIF-248
  import WaitChip from "./WaitChip.svelte"; // LIF-485
  import AssigneeMarker from "./AssigneeMarker.svelte"; // LIF-147

  let {
    issue,
    idx,
    isLast = false,
    labels,
    modules,
    density,
    groupBy,
    isFocused,
    isSelected,
    isChanged = false,
    isFlashing = false,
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
    /** LIF-246: last row in its group/list — drives the border like the
     *  old `last:border-b-0` did. Explicit now (not CSS `:last-child`)
     *  because each row is wrapped in its own animate:flip div for the
     *  reorder glide, which would make `:last-child` match every row
     *  (each is the sole child of its own wrapper). */
    isLast?: boolean;
    labels: Label[];
    modules: Module[];
    density: "compact" | "comfortable";
    groupBy: "status" | "priority" | "module" | "none";
    /** Keyboard-focused row. */
    isFocused: boolean;
    /** Row is in the multi-select set. */
    isSelected: boolean;
    /** LIF-153: this issue has been updated (or created) since the snapshot
     *  taken the last time the user looked at this project's list. Renders
     *  the accent dot in the identifier gutter. */
    isChanged?: boolean;
    /** The row just changed (a mutation here, a create, or a realtime
     *  update) and glows once so the eye can find it. */
    isFlashing?: boolean;
    /** Search snippet to show under the title, if this row matched on body. */
    hitSnippet: string | null;
    /** This row's inline status dropdown is open. */
    statusOpen: boolean;
    /** This row's inline priority dropdown is open. */
    priorityOpen: boolean;
    /** This row's inline module dropdown is open (LIF-245). */
    moduleOpen: boolean;
    /** Highlighted index within the open status picker. */
    statusPickerIdx: number;
    /** Highlighted index within the open priority picker (LIF-245). */
    priorityPickerIdx: number;
    /** Highlighted index within the open module picker — 0 is "No module",
     *  n+1 is `modules[n]` (LIF-245). */
    modulePickerIdx: number;
    onOpen: (issue: Issue) => void;
    /** LIF-244: opens the peek panel on this issue (hover affordance —
     *  mod-click stays reserved for ctrl/cmd-toggle-select on rows, see
     *  the row's own onclick below). */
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
    /** LIF-234: when false (a viewer), the row is read-only:
     *  the selection checkbox is hidden and the inline status/priority/module
     *  pickers render as static icons (no dropdown). Opening the issue and
     *  peeking still work. */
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

  // LIF-248: right-click → preview / open-in-new-tab. A separate event
  // from the row's own `onclick` below, so it can't touch selection
  // (shift-click stays range-select, ctrl/cmd-click stays multi-select —
  // both untouched here) or navigation.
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
        // The row's identifier column is exactly as wide as the list's
        // longest identifier and butts against the title, so a
        // hover-revealed button there would squeeze one or shove the
        // other on every row the pointer crosses. The menu that already
        // exists costs no pixels. Toasts rather than flipping a
        // checkmark: the menu closes on action.
        label: "Copy identifier",
        icon: Copy,
        action: () => copyToClipboard(issue.identifier),
      },
    ]);
  }

  // Inline pickers open downward unless the row sits too close to the
  // bottom of the scrolling list (the last row, or a row just above the
  // bulk bar), where they would open into clipped space. Measured once as a
  // picker opens; the rows never move while one is open.
  let rowEl = $state<HTMLDivElement | null>(null);
  let openUp = $state(false);
  const PICKER_ROOM = 280;
  $effect(() => {
    if (!(statusOpen || priorityOpen || moduleOpen) || !rowEl) return;
    const scroller = rowEl.closest<HTMLElement>("[data-issue-scroller]");
    const row = rowEl.getBoundingClientRect();
    const box = scroller?.getBoundingClientRect();
    const reserve = Number(scroller?.dataset.bottomReserve ?? 0);
    const bottom = (box?.bottom ?? window.innerHeight) - reserve;
    const top = box?.top ?? 0;
    openUp = row.bottom + PICKER_ROOM > bottom && row.top - PICKER_ROOM > top;
  });
  const below = $derived(openUp ? "bottom-full mb-2" : "top-full mt-2");
</script>

<div
  bind:this={rowEl}
  class="relative w-full flex items-center gap-2 @lg:gap-3 px-3 @lg:px-6 text-left
         {density === 'comfortable' ? 'min-h-[3.75rem] py-2.5' : 'min-h-[2.875rem] py-1.5'}
         {isLast ? '' : 'border-b border-[color-mix(in_srgb,var(--border)_65%,transparent)]'}
         border-l-2 transition-colors duration-100 group
         {isFocused ? 'border-l-[var(--accent)]' : 'border-l-transparent'}
         {isSelected
    ? 'bg-[var(--accent-subtle)]'
    : isFocused
      ? 'bg-[color-mix(in_srgb,var(--accent-subtle)_70%,transparent)]'
      : 'hover:bg-[var(--bg-subtle)]'}
         {isFlashing ? 'row-flash' : ''}"
  data-issue-index={idx}
  data-issue-id={issue.id}
  role="group"
  aria-label={issue.identifier}
  tabindex="-1"
  use:longpress={{ onLongPress: () => onPeek(issue) }}
  onclick={(e) => {
    // Modifier clicks select; only the identifier and title navigate.
    if (e.shiftKey) {
      e.preventDefault();
      onRangeSelect(idx);
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      onToggleSelect(issue.id, idx);
      return;
    }
  }}
  onmousedown={(e) => {
    // Shift-click means "extend selection" — suppress the native
    // text-selection sweep it would otherwise trigger.
    if (e.shiftKey) e.preventDefault();
  }}
  onpointerenter={(e) => { if (e.pointerType !== "touch") onMouseEnterRow(e, idx); }}
  oncontextmenu={handleContextMenu}
  onkeydown={(e) => {
    if ((e.key === "Enter" || e.key === " ") && (e.target as HTMLElement).closest("button")) e.stopPropagation();
  }}
>
  <!-- Keep selection visible and distinct from the circular status icon. -->
  {#if editable}
  <button
    class="size-4 pointer-coarse:size-[24px] shrink-0 rounded-[5px] border-[1.5px] flex items-center justify-center
           transition-[background,border-color,color,transform] duration-150
           motion-safe:active:scale-90
           {isSelected
      ? 'bg-[var(--accent)] border-[var(--accent)] text-[var(--accent-text)]'
      : 'border-[var(--text-faint)] text-transparent hover:border-[var(--text)] hover:text-[var(--text-faint)]'}
           cursor-pointer"
    title={isSelected ? "Deselect" : "Select  ·  X"}
    role="checkbox"
    aria-checked={isSelected}
    aria-label={`Select ${issue.identifier}`}
    onclick={(e) => {
      e.stopPropagation();
      if (e.shiftKey) onRangeSelect(idx);
      else onToggleSelect(issue.id, idx);
    }}
  >
    <Check size={11} strokeWidth={3} />
  </button>
  {:else}
    <!-- Keep the row's leading alignment identical to editable rows. -->
    <span class="size-4 shrink-0" aria-hidden="true"></span>
  {/if}

  <!-- Status indicator (clickable to pick). Tooltip suppressed while the
       status picker is open for this row, otherwise it'd hover-fight with
       the dropdown. -->
  <div class="relative shrink-0 flex">
    <Tooltip
      content={statusOpen
        ? null
        : issue.status[0].toUpperCase() + issue.status.slice(1)}
    >
      <button
        class="size-6 -m-1 flex items-center justify-center rounded-full transition-[background,transform]
               {editable ? 'hover:bg-[var(--bg-subtle)] motion-safe:hover:scale-110' : 'cursor-default'}
               {isFlashing ? 'status-pop' : ''}"
        aria-label={`Status: ${issue.status}`}
        onclick={(e) => {
          e.stopPropagation();
          if (!editable) return;
          onToggleStatusDropdown(issue);
        }}
      >
        <StatusIcon status={issue.status} size={16} />
      </button>
    </Tooltip>
    {#if statusOpen && editable}
      <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
      <div
        class="popover-in {openUp ? 'origin-bottom-left' : 'origin-top-left'} absolute left-0 {below} z-30 w-[176px]
               bg-[var(--surface)] border border-[var(--border)]
               rounded-xl shadow-lg p-1"
        onclick={(e) => e.stopPropagation()}
      >
        {#each STATUSES as s, si}
          <button
            class="w-full flex items-center gap-2 px-2.5 h-8 rounded-md text-left
                   text-body-sm transition-colors capitalize
                   {si === statusPickerIdx
              ? 'text-[var(--accent)] bg-[var(--accent-subtle)] font-medium'
              : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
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
  </div>

  <!-- Identifier. Hidden on a narrow list so the title gets the room; once
       the list is wide enough it is never truncated: every row takes the
       list's `idWidth`.

       LIF-153: the changed-since-last-visit dot sits in a gutter to its
       left, inside this wrapper rather than as another row-level flex
       child, because the row's `gap-2 sm:gap-3` would otherwise charge a
       full 8/12px gap for a 6px dot. The gutter is ALWAYS rendered at
       `w-1.5`, whether or not the dot is in it, so a row gaining or losing
       its dot (on a poll tick, or the moment it's marked seen) never nudges
       the identifier or the title beside it. It reuses the accent of the
       row's focus rail: one "this one, right here" color across the list. -->
  <div class="flex items-center gap-1 @2xl:gap-1.5 shrink-0">
    <span class="w-1.5 shrink-0 flex items-center justify-center">
      {#if isChanged}
        <Tooltip content="Updated since you last looked">
          <span class="block size-1.5 rounded-full bg-[var(--accent)]"></span>
        </Tooltip>
        <!-- The tooltip is hover/focus-only and this row isn't focusable,
             so the dot needs its own text for a screen reader. `sr-only`
             is absolutely positioned, so it costs no width. -->
        <span class="sr-only">Updated since you last looked</span>
      {/if}
    </span>
    <button class="hidden @2xl:block text-caption tabular-nums text-left text-[var(--text-faint)] hover:text-[var(--accent)] cursor-pointer font-mono whitespace-nowrap transition-colors"
      style:width={idWidth}
      onclick={(e) => {
        if (e.shiftKey || e.ctrlKey || e.metaKey) return;
        e.stopPropagation();
        onOpen(issue);
      }}>
      {issue.identifier}
    </button>
  </div>

  <!-- Title (and, in search mode, an optional content snippet below it when
       the description was the reason this issue surfaced). The column flexes
       vertically to stack the two lines while the outer row stays
       items-center, so icons remain aligned to the title column as a whole. -->
  <div class="flex-1 min-w-0 flex flex-col gap-0.5">
    <!-- The wait chip and assignee marker follow the title rather than the
         row's fixed label and module columns: only some rows have them, so
         in front of those columns they would push them out of line. -->
    <div class="flex items-center gap-2 min-w-0">
      <!-- One line on a wide list, two on a narrow one; `title` discloses
           the rest wherever it is cut. -->
      <button
        title={issue.title}
        onclick={(e) => {
          if (e.shiftKey || e.ctrlKey || e.metaKey) return;
          e.stopPropagation();
          onOpen(issue);
        }}
        class="text-body text-left min-w-0 cursor-pointer truncate [overflow-wrap:anywhere]
               @max-2xl:whitespace-normal @max-2xl:line-clamp-2 @max-2xl:leading-snug
               hover:underline underline-offset-[3px] decoration-[var(--text-faint)]
               {issue.status === 'done' || issue.status === 'cancelled'
          ? 'line-through decoration-[var(--text-faint)] text-[var(--text-muted)]'
          : 'text-[var(--text)]'}"
      >
        {issue.title}
      </button>

      <!-- LIF-485: who or when this issue waits on. Shown at every width:
           unlike labels, an overdue wait is something to act on. -->
      <WaitChip waits={issue.waits} />

      <!-- LIF-147: who must do it, when a person must. Small and fixed-width,
           so it stays at every width like the wait chip. -->
      <AssigneeMarker {issue} />

      <!-- Between the narrow layout (labels on the line below) and the
           width that fits the labels column, labels shrink to their colors
           beside the title, named in the tooltip, so a mid-width list never
           drops them altogether. -->
      {#if issue.labels.length > 0}
        <span
          class="hidden @2xl:@max-[55rem]:flex shrink-0 items-center gap-0.5"
          title={issue.labels.join(", ")}
          role="img"
          aria-label="Labels: {issue.labels.join(', ')}"
        >
          {#each issue.labels.slice(0, 3) as lbl (lbl)}
            {@const labelObj = labels.find((l) => l.name === lbl)}
            <span
              class="size-2 rounded-full"
              style="background: {labelObj ? safeLabelColor(labelObj.color) : 'var(--text-faint)'}"
            ></span>
          {/each}
        </span>
      {/if}
    </div>
    <!-- Narrow lists: the identifier, module and labels move under the
         title, which gets the whole width and two lines instead of a sliver
         of one. The line wraps rather than cutting each part to a letter;
         the separator travels with the part it introduces, so a wrapped
         line never starts or ends on a stray dot. -->
    <span class="@2xl:hidden flex flex-wrap items-center gap-x-1.5 min-w-0 text-micro leading-snug text-[var(--text-faint)]">
      <span class="font-mono tabular-nums shrink-0">{issue.identifier}</span>
      {#if mod}
        <span class="max-w-full truncate" title={mod.name}><span aria-hidden="true" class="mr-1.5">·</span>{mod.name}</span>
      {/if}
      {#if issue.labels.length > 0}
        <span class="max-w-full truncate" title={issue.labels.join(", ")}><span aria-hidden="true" class="mr-1.5">·</span>{issue.labels.join(", ")}</span>
      {/if}
    </span>
    {#if hitSnippet}
      <span class="text-caption text-[var(--text-muted)] truncate">
        {hitSnippet}
      </span>
    {:else if density === "comfortable"}
      {@const prev = descriptionPreview(issue.description)}
      {#if prev}
        <span class="text-caption text-[var(--text-faint)] truncate">{prev}</span>
      {/if}
    {/if}
  </div>

  <!-- Labels. A fixed-width column, reserved on rows without labels too, so
       the label and module columns line up down the list; a long label
       name truncates inside its chip. Shown only when the list (its
       @container) leaves the title room beside it: secondary metadata that
       would otherwise crush the title (LIF-229). -->
  <div class="hidden @min-[55rem]:flex w-[11.5rem] items-center gap-1 shrink-0 overflow-hidden" data-column="labels">
    {#each issue.labels.slice(0, 2) as lbl}
      {@const labelObj = labels.find((l) => l.name === lbl)}
      {@const c = labelObj ? safeLabelColor(labelObj.color) : "var(--text-faint)"}
      <span
        class="inline-flex items-center gap-1.5 h-5 pl-1.5 pr-2 rounded-full min-w-0 max-w-[5rem]
               text-micro font-medium text-[var(--text-muted)]"
        style="background: color-mix(in srgb, {c} 13%, transparent)"
        title={lbl}
      >
        <span class="size-1.5 rounded-full shrink-0" style="background: {c}"></span>
        <span class="truncate">{lbl}</span>
      </span>
    {/each}
    {#if issue.labels.length > 2}
      <span class="shrink-0 text-micro text-[var(--text-faint)]">
        +{issue.labels.length - 2}
      </span>
    {/if}
  </div>

  <!-- M opens the picker even when the column is hidden. On narrow lists
       `contents` lets it anchor to the row without taking space from the title. -->
  <div class="contents @2xl:block @2xl:relative shrink-0">
    <div class="hidden @2xl:block w-[140px]" data-column="module">
      {#if editable}
        <Tooltip content={moduleOpen ? null : mod ? mod.name : "Set module"}>
          <button
            class="max-w-[140px] h-5 flex items-center gap-1 px-1.5 rounded-md text-micro
                   text-[var(--text-muted)] transition-[opacity,background,color] hover:text-[var(--text)]
                   hover:bg-[var(--bg-subtle)]
                   {mod ? '' : 'opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100'}"
            onclick={(e) => {
              e.stopPropagation();
              onToggleModuleDropdown(issue);
            }}
          >
            {#if mod?.emoji}
              <ProjectIcon value={mod.emoji} size={12} />
            {:else}
              <Layers size={11} class="text-[var(--text-faint)]" />
            {/if}
            <span class="truncate">{mod ? mod.name : "Module"}</span>
          </button>
        </Tooltip>
      {:else if mod}
        <span class="max-w-[130px] flex items-center gap-1 text-micro text-[var(--text-muted)]">
          {#if mod.emoji}
            <ProjectIcon value={mod.emoji} size={12} />
          {:else}
            <Layers size={11} class="text-[var(--text-faint)]" />
          {/if}
          <span class="truncate">{mod.name}</span>
        </span>
      {/if}
    </div>
    {#if editable && moduleOpen}
      <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
      <div
        class="popover-in absolute {openUp ? 'bottom-full mb-1.5' : 'top-full @2xl:mt-1.5'} @max-2xl:right-3 @2xl:left-0
               {openUp ? 'origin-bottom-right @2xl:origin-bottom-left' : 'origin-top-right @2xl:origin-top-left'}
               z-30 w-[196px] max-h-[260px]
               overflow-y-auto bg-[var(--surface)] border border-[var(--border)]
               rounded-xl shadow-lg p-1"
        onclick={(e) => e.stopPropagation()}
      >
        <button
          class="w-full flex items-center gap-2 px-2.5 h-8 rounded-md text-left
                 text-body-sm transition-colors
                 {modulePickerIdx === 0
            ? 'text-[var(--accent)] bg-[var(--accent-subtle)] font-medium'
            : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
          onclick={() => onPickModule(issue, null)}
          onmouseenter={() => onHoverModuleOption(0)}
        >
          <Layers size={13} class="text-[var(--text-faint)]" />
          No module
        </button>
        {#each modules as m, mi}
          <button
            class="w-full flex items-center gap-2 px-2.5 h-8 rounded-md text-left
                   text-body-sm transition-colors truncate
                   {mi + 1 === modulePickerIdx
              ? 'text-[var(--accent)] bg-[var(--accent-subtle)] font-medium'
              : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
            onclick={() => onPickModule(issue, m.id)}
            onmouseenter={() => onHoverModuleOption(mi + 1)}
          >
            {#if m.emoji}
              <ProjectIcon value={m.emoji} size={13} />
            {:else}
              <Layers size={13} class="text-[var(--text-faint)]" />
            {/if}
            <span class="truncate">{m.name}</span>
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <!-- LIF-191: priority — click to pick in place (mirrors the status
       picker). When 'none', a faint affordance appears on row hover.
       LIF-234: read-only for viewers — only shown when set, as a static icon
       (the 'none' hover affordance is an edit control). -->
  <div class="relative shrink-0 w-7 @lg:w-9 flex items-center justify-end">
    {#if !editable}
      {#if issue.priority !== "none"}
        <span class="size-6 flex items-center justify-end">
          <PriorityIcon priority={issue.priority} size={21} />
        </span>
      {/if}
    {:else}
    <Tooltip
      content={priorityOpen
        ? null
        : issue.priority === "none"
          ? "Set priority"
          : issue.priority[0].toUpperCase() + issue.priority.slice(1)}
    >
      <button
        class="size-7 flex items-center justify-center rounded-md transition-[opacity,background] hover:opacity-100
               hover:bg-[var(--bg-subtle)]
               {issue.priority === 'none' ? 'opacity-0 group-hover:opacity-100 pointer-coarse:opacity-100' : ''}"
        onclick={(e) => {
          e.stopPropagation();
          onTogglePriorityDropdown(issue);
        }}
      >
        {#if issue.priority !== "none"}
          <PriorityIcon priority={issue.priority} size={21} />
        {:else}
          <Signal size={15} class="text-[var(--text-faint)]" />
        {/if}
      </button>
    </Tooltip>
    {#if priorityOpen}
      <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
      <div
        class="popover-in {openUp ? 'origin-bottom-right bottom-full mb-1.5' : 'origin-top-right top-full mt-1.5'} absolute right-0 z-30 w-[168px]
               bg-[var(--surface)] border border-[var(--border)]
               rounded-xl shadow-lg p-1"
        onclick={(e) => e.stopPropagation()}
      >
        {#each PRIORITIES as p, pi}
          <button
            class="w-full flex items-center gap-2 px-2.5 h-8 rounded-md text-left
                   text-body-sm capitalize transition-colors
                   {pi === priorityPickerIdx
              ? 'text-[var(--accent)] bg-[var(--accent-subtle)] font-medium'
              : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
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
    {/if}
  </div>

  <!-- LIF-244: peek affordance. Hover-revealed on pointer devices. On touch
       (LIF-275) it's ALWAYS visible instead of removed — the peek panel is
       the mobile bottom sheet with full status/priority/module editing, so
       hiding its only trigger made that whole surface unreachable. -->
  <Tooltip content="Peek">
    <button
      class="hidden shrink-0 size-6 items-center justify-center rounded
             text-[var(--text-faint)] hover:text-[var(--accent)]
             hover:bg-[var(--bg-subtle)] transition-colors
             [@media(hover:hover)]:flex [@media(hover:hover)]:opacity-0
             [@media(hover:hover)]:group-hover:opacity-100
             pointer-coarse:flex pointer-coarse:opacity-100 pointer-coarse:size-8"
      onclick={(e) => {
        e.stopPropagation();
        onPeek(issue);
      }}
    >
      <PanelRight size={13} />
    </button>
  </Tooltip>

  <!-- Updated time. Hidden on a narrow list to give the title room (LIF-229). -->
  <span class="hidden @2xl:block text-caption tabular-nums text-[var(--text-faint)] shrink-0 w-[64px] text-right">
    <TimeAgo date={issue.updated_at} />
  </span>
</div>
