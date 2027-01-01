<script lang="ts">
  // One issue in a cross-project workspace list (Inbox, Assigned to me).
  // A real link, so new-tab clicks keep working; a plain click navigates,
  // shift-click previews in the peek panel, press-and-hold previews on touch.
  import type { Issue } from "../api";
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import TimeAgo from "../TimeAgo.svelte";
  import WaitChip from "../issues/WaitChip.svelte";
  import { openPeek } from "../issues/peek.svelte";
  import { longpress } from "../actions/longpress";
  import { projectCodeOf } from "../references";

  let {
    issue,
    projectName,
    isNew = false,
    idWidth,
    navigate,
  }: {
    issue: Issue;
    /** Shown on the right; falls back to the identifier's project code. */
    projectName?: string;
    /** Updated since the previous visit: draws the accent dot. */
    isNew?: boolean;
    /** The group's identifier column width (`idColumnWidth`), so titles line up. */
    idWidth: string;
    navigate: (path: string) => void;
  } = $props();

  const path = $derived(`/${projectCodeOf(issue.identifier)}/issues/${issue.identifier}`);

  function onclick(e: MouseEvent) {
    if (e.button !== 0) return;
    if (e.shiftKey) {
      e.preventDefault();
      openPeek(issue.identifier);
      return;
    }
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    navigate(path);
  }
</script>

<!-- The row is its own size container: narrow rows (phones, a squeezed
     column) stack the title over a meta line with the identifier, priority,
     project, time and any wait; wide rows keep the single aligned line. In
     between, a wait keeps the second line so the title keeps its room. -->
<a
  href={`#${path}`}
  class="@container block w-full text-left
         border-b border-[var(--border)] last:border-b-0
         hover:bg-[var(--bg-subtle)] hover:no-underline transition-colors
         focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:-outline-offset-2"
  data-identifier={issue.identifier}
  use:longpress={{ onLongPress: () => openPeek(issue.identifier) }}
  {onclick}
  onmousedown={(e) => {
    if (e.shiftKey) e.preventDefault();
  }}
>
  <span class="flex items-start @md:items-center gap-2.5 pl-2 pr-4 py-2">
    <span class="w-2 h-5 @md:h-auto shrink-0 flex items-center justify-center">
      {#if isNew}
        <span class="block size-2 rounded-full bg-[var(--accent)]" title="Updated since your last visit"></span>
        <span class="sr-only">Updated since your last visit</span>
      {/if}
    </span>
    <span class="shrink-0 flex h-5 @md:h-auto items-center" title={issue.status[0].toUpperCase() + issue.status.slice(1)}>
      <StatusIcon status={issue.status} size={14} />
    </span>
    <span class="hidden @md:block text-caption font-mono text-[var(--text-faint)] shrink-0 whitespace-nowrap" style:width={idWidth}>
      {issue.identifier}
    </span>
    <span class="flex-1 min-w-0 flex flex-col gap-0.5">
      <span class="ws-title text-body-sm text-[var(--text)] min-w-0" title={issue.title}>{issue.title}</span>
      <span class="{issue.waits?.length ? '@2xl:hidden' : '@md:hidden'} flex flex-wrap items-center gap-x-1.5 gap-y-0.5 min-w-0 text-micro text-[var(--text-faint)]" data-testid="workspace-row-meta">
        <span class="@md:hidden shrink-0 flex" title={`Priority: ${issue.priority}`}><PriorityIcon priority={issue.priority} size={12} /></span>
        <span class="@md:hidden font-mono shrink-0 text-caption">{issue.identifier}</span>
        <span class="@md:hidden min-w-0 max-w-[12rem] truncate" title={projectName ?? projectCodeOf(issue.identifier)}>· {projectName ?? projectCodeOf(issue.identifier)}</span>
        <span class="@md:hidden shrink-0 tabular-nums">· <TimeAgo date={issue.updated_at.replace(" ", "T")} /></span>
        {#if issue.waits?.length}
          <span class="ws-wait flex min-w-0"><WaitChip waits={issue.waits} fullDate /></span>
        {/if}
      </span>
    </span>
    {#if issue.waits?.length}
      <span class="hidden @2xl:flex shrink-0 -my-0.5"><WaitChip waits={issue.waits} fullDate /></span>
    {/if}
    <span class="hidden @md:block shrink-0 max-w-[6rem] @2xl:max-w-[160px] truncate text-caption text-[var(--text-faint)]" title={projectName ?? projectCodeOf(issue.identifier)}>
      {projectName ?? projectCodeOf(issue.identifier)}
    </span>
    <span class="hidden @md:flex shrink-0 w-[15px] justify-center" title={`Priority: ${issue.priority}`}>
      <PriorityIcon priority={issue.priority} size={15} />
    </span>
    <TimeAgo
      date={issue.updated_at.replace(" ", "T")}
      class="hidden @md:block shrink-0 w-[52px] text-right text-micro tabular-nums text-[var(--text-faint)]"
    />
  </span>
</a>

<style>
  /* Up to two lines on a narrow row; one truncated line (full title on
     hover) once the identifier column fits. */
  .ws-title {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  /* On the second line the chip can use the whole line. */
  .ws-wait :global(> *) {
    min-width: 0;
  }
  .ws-wait :global(.wait-chip) {
    max-width: 100%;
  }
  @container (min-width: 28rem) {
    .ws-title {
      display: block;
      overflow: hidden;
      white-space: nowrap;
      text-overflow: ellipsis;
    }
  }
</style>
