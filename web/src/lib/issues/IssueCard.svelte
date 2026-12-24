<script lang="ts">
  // Board (kanban) card. Extracted from IssueList.svelte (LIF-99).
  // A pure leaf: it renders one issue and emits a click; all drag behavior
  // is owned by the dndzone in the parent, which wraps this component.
  import type { Issue, Label } from "../api";
  import { safeLabelColor } from "../labelColors";
  import PriorityIcon from "../PriorityIcon.svelte";
  import Tooltip from "../Tooltip.svelte";
  import TimeAgo from "../TimeAgo.svelte";
  import { PanelRight, ExternalLink, Copy } from "lucide-svelte";
  import { longpress } from "../actions/longpress"; // press-and-hold peek on touch
  import { holdToDrag, HOLD_RELEASE } from "../actions/holdtodrag";
  import { openContextMenu } from "../contextMenuState.svelte"; // LIF-248
  import { projectCodeOf } from "../references"; // LIF-248
  import { copyToClipboard } from "../clipboard";
  import CopyIdButton from "../CopyIdButton.svelte";
  import WaitChip from "./WaitChip.svelte"; // LIF-485
  import AssigneeMarker from "./AssigneeMarker.svelte"; // LIF-147

  let {
    issue,
    labels,
    draggable = false,
    onOpen,
    onPeek,
  }: {
    issue: Issue;
    /** Project labels, used to resolve each label chip's color. */
    labels: Label[];
    /** The parent zone accepts drags, so a resting touch may start one. */
    draggable?: boolean;
    /** Invoked when the card is clicked (parent navigates to the issue). */
    onOpen: (issue: Issue) => void;
    /** LIF-244: opens the peek panel on this issue — mod-click (cmd/ctrl),
     *  shift-click (LIF-248), or the hover affordance button. Unlike
     *  IssueRow, the board has no existing ctrl/cmd-click OR shift-click
     *  behavior to collide with (no range-select on the board), so both
     *  modifiers are safe to wire directly on the card body here. */
    onPeek: (issue: Issue) => void;
  } = $props();

  let card = $state<HTMLElement | null>(null);

  // LIF-248: right-click → preview / open-in-new-tab. Doesn't touch
  // selection or navigation — a separate event from `onclick` below, so
  // this can't interfere with drag-and-drop (which starts on mousedown,
  // not contextmenu) or the mod/shift-click peek handling.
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
        // Toasts rather than flipping a checkmark: the menu closes on
        // action, so there is nothing left on screen to confirm on.
        label: "Copy identifier",
        icon: Copy,
        action: () => copyToClipboard(issue.identifier),
      },
    ]);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions a11y_no_noninteractive_element_interactions a11y_click_events_have_key_events -->
<article
  bind:this={card}
  class="bg-[var(--surface)] border border-[var(--border)]
         rounded-md p-2.5 cursor-grab active:cursor-grabbing
         pointer-coarse:select-none data-held:border-[var(--accent)]
         hover:border-[var(--text-faint)]
         transition-colors group"
  tabindex="0"
  data-board-card={issue.identifier}
  use:holdToDrag={draggable}
  use:longpress={{
    onLongPress: () => {
      card?.dispatchEvent(new Event(HOLD_RELEASE));
      onPeek(issue);
    },
  }}
  onclick={(e) => {
    if (e.ctrlKey || e.metaKey || e.shiftKey) {
      e.preventDefault();
      onPeek(issue);
      return;
    }
    onOpen(issue);
  }}
  oncontextmenu={handleContextMenu}
>
  <!-- Top row: identifier + peek affordance + priority -->
  <div class="flex items-center gap-2 mb-1.5">
    <!-- Identifier and its copy button pair up in their own flex so the
         button stays close to the identifier it copies, while the row's
         gap-2 keeps separating the affordances on the right. The small gap
         is deliberate: at zero the button's hover background bleeds into
         the identifier text.
         Copying without opening the card costs no layout here: the flex-1
         spacer below absorbs the button's box, so the peek and priority
         affordances stay put. Pointer devices only — the touch path to an
         identifier is the peek sheet. focus-visible re-reveals it (as it
         does the peek trigger below): the hover-device rules would
         otherwise leave a keyboard-focused control at opacity 0. -->
    <div class="flex items-center gap-1">
      <span class="text-micro font-mono text-[var(--text-faint)]">
        {issue.identifier}
      </span>
      <CopyIdButton
        value={issue.identifier}
        label={issue.identifier}
        iconSize={11}
        class="hidden shrink-0 size-5 items-center justify-center rounded
               text-[var(--text-faint)] hover:text-[var(--accent)]
               hover:bg-[var(--bg-subtle)] transition-colors
               [@media(hover:hover)]:flex [@media(hover:hover)]:opacity-0
               [@media(hover:hover)]:group-hover:opacity-100
               focus-visible:opacity-100"
      />
    </div>
    <div class="flex-1"></div>
    <!-- LIF-244: hover-revealed peek trigger on pointer devices. On touch
         it's always visible (LIF-275) — with drag being the only other
         board interaction, this is the touch path to change status/
         priority/module via the peek bottom sheet. -->
    <Tooltip content="Peek">
      <button
        class="hidden shrink-0 size-5 items-center justify-center rounded
               text-[var(--text-faint)] hover:text-[var(--accent)]
               hover:bg-[var(--bg-subtle)] transition-colors
               [@media(hover:hover)]:flex [@media(hover:hover)]:opacity-0
               [@media(hover:hover)]:group-hover:opacity-100
               focus-visible:opacity-100
               pointer-coarse:flex pointer-coarse:opacity-100 pointer-coarse:size-7"
        aria-label={`Preview ${issue.identifier}`}
        onclick={(e) => {
          e.stopPropagation();
          onPeek(issue);
        }}
      >
        <PanelRight size={12} />
      </button>
    </Tooltip>
    {#if issue.priority !== "none"}
      <Tooltip content={issue.priority[0].toUpperCase() + issue.priority.slice(1)}>
        <PriorityIcon priority={issue.priority} size={14} />
      </Tooltip>
    {/if}
  </div>

  <!-- Title -->
  <h3
    title={issue.title}
    class="text-body-sm text-[var(--text)] leading-snug line-clamp-3 [overflow-wrap:anywhere]
           {issue.status === 'done' || issue.status === 'cancelled'
      ? 'line-through text-[var(--text-muted)]'
      : ''}"
  >
    {issue.title}
  </h3>

  <!-- Bottom: labels + updated time. Always rendered — updated_at always
       exists, so the time anchor keeps card heights consistent whether or
       not labels do. -->
  <div class="flex items-center gap-1.5 mt-2 flex-wrap">
    <WaitChip waits={issue.waits} />
    {#each issue.labels.slice(0, 3) as lbl}
      {@const labelObj = labels.find((l) => l.name === lbl)}
      <span
        class="max-w-full truncate text-micro font-medium px-1.5 py-0.5
               rounded-full border border-[var(--border)]"
        title={lbl}
        style={labelObj
          ? `color: ${safeLabelColor(labelObj.color)}; border-color: ${safeLabelColor(labelObj.color)}40;`
          : ""}
      >
        {lbl}
      </span>
    {/each}
    {#if issue.labels.length > 3}
      <span class="text-micro text-[var(--text-faint)]">
        +{issue.labels.length - 3}
      </span>
    {/if}
    <!-- One group, so it stays at the right when it wraps under the labels. -->
    <div class="ml-auto shrink-0 flex items-center gap-1.5">
      <AssigneeMarker {issue} />
      <span class="text-micro text-[var(--text-faint)] tabular-nums">
        <TimeAgo date={issue.updated_at} />
      </span>
    </div>
  </div>
</article>
