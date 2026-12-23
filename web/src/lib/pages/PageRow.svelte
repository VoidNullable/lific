<script lang="ts">
  import type { Snippet } from "svelte";
  import { Check, Ellipsis, Eye, Link2, Pin } from "lucide-svelte";
  import type { PageMeta } from "../api";
  import TimeAgo from "../TimeAgo.svelte";
  import { longpress } from "../actions/longpress";
  import { describeLinks, excerptOf, linkTotal, STATUS_LABEL, type ListPage } from "./list";

  let {
    page, meta, href, folderLabel, excerpts, snippet, note,
    focused, selected, selecting, changed, flashing, dragging,
    canEdit, showStatus, showLinks, onActivate, onPreview, onFocus,
    onToggleSelect, onTogglePin, onContextMenu, onLongPress, onDragStart, onDragEnd,
  }: {
    page: ListPage;
    meta?: PageMeta;
    href: string;
    folderLabel: string | null;
    excerpts: boolean;
    snippet: string | null;
    note?: Snippet;
    focused: boolean;
    selected: boolean;
    selecting: boolean;
    changed: boolean;
    flashing: boolean;
    dragging: boolean;
    canEdit: boolean;
    showStatus: boolean;
    showLinks: boolean;
    onActivate: (page: ListPage) => void;
    onPreview: (page: ListPage) => void;
    onFocus: (id: number) => void;
    onToggleSelect: (page: ListPage) => void;
    onTogglePin: (page: ListPage) => void;
    onContextMenu: (page: ListPage, event: MouseEvent) => void;
    onLongPress: (page: ListPage, event: PointerEvent) => void;
    onDragStart: (page: ListPage, event: DragEvent) => void;
    onDragEnd: () => void;
  } = $props();

  const excerpt = $derived(snippet ?? (excerpts ? excerptOf(page, meta) : ""));
  const links = $derived(linkTotal(meta));

  function click(e: MouseEvent) {
    if (e.defaultPrevented || (e.target as Element).closest("button")) return;
    if (e.metaKey || e.ctrlKey || e.altKey || e.button !== 0) return;
    e.preventDefault();
    if (e.shiftKey && canEdit) onToggleSelect(page);
    else onActivate(page);
  }
</script>

<!-- The title link handles keyboard activation. The row extends its pointer target. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<div
  class="page-row"
  class:row-flash={flashing}
  class:focused
  class:selected
  class:selecting
  class:dragging
  role="group"
  aria-label={page.title || page.identifier}
  data-page-id={page.id}
  data-testid="page-row"
  draggable={canEdit && !selecting}
  ondragstart={(e) => onDragStart(page, e)}
  ondragend={onDragEnd}
  onclick={click}
  oncontextmenu={(e) => onContextMenu(page, e)}
  use:longpress={{ onLongPress: (e) => onLongPress(page, e), enabled: !selecting }}
>
  {#if canEdit}
    <button class="select" role="checkbox" aria-checked={selected} aria-label="Select {page.identifier}"
      onclick={() => onToggleSelect(page)}>
      <span>{#if selected}<Check size={13} strokeWidth={3} />{/if}</span>
    </button>
  {/if}
  <div class="description">
    {#if changed}
      <span class="changed" data-testid="page-changed" title="Updated since your last visit">
        <span class="sr-only">Updated since your last visit</span>
      </span>
    {/if}
    <a {href} data-page-title draggable="false" onfocus={() => onFocus(page.id)}>
      {page.title || "Untitled"}
    </a>
    {#if excerpt}
      <p class:match={!!snippet} data-testid="page-excerpt">{excerpt}</p>
    {/if}
  </div>
  <div class="details">
    {@render note?.()}
    <div class="meta">
      {#if page.pinned}<Pin size={12} aria-label="Pinned" class="shrink-0 text-[var(--accent)]" />{/if}
      {#if folderLabel}<span class="folder truncate" title={folderLabel}>{folderLabel}</span>{/if}
      {#if showLinks && links > 0}
        <span class="links" data-testid="page-links" title={describeLinks(meta)} aria-label={describeLinks(meta)}>
          <Link2 size={13} /> {links}
        </span>
      {/if}
      <span class="when">
        {#if showStatus && page.status !== "active"}
          <span data-status={page.status}>{STATUS_LABEL[page.status] ?? page.status}</span>
        {/if}
        <TimeAgo date={page.updated_at} />
      </span>
    </div>
  </div>
  {#if !selecting}
    <div class="tools">
      <button aria-label="Preview {page.title}" title="Preview · Space" onclick={() => onPreview(page)}>
        <Eye size={16} />
      </button>
      {#if canEdit}
        <button aria-label="{page.pinned ? 'Unpin' : 'Pin'} {page.identifier}" title="{page.pinned ? 'Unpin' : 'Pin'} · P"
          onclick={() => onTogglePin(page)}>
          <Pin size={15} class={page.pinned ? "fill-current text-[var(--accent)]" : ""} />
        </button>
      {/if}
      <button aria-label="Actions for {page.title}" title="Page actions" aria-haspopup="menu"
        onclick={(e) => onContextMenu(page, e)}><Ellipsis size={18} /></button>
    </div>
  {/if}
</div>

<style>
  .page-row {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    column-gap: 1.2rem;
    min-height: 2.875rem;
    padding: 0.565rem 1.7rem 0.565rem var(--title-x);
    cursor: pointer;
    user-select: none;
    color: var(--text);
  }
  :global(.page-row) + .page-row::before {
    content: "";
    position: absolute;
    inset: 0 1.7rem auto var(--title-x);
    height: 1px;
    background: color-mix(in srgb, var(--border) 56%, transparent);
  }
  .focused { box-shadow: inset 2px 0 var(--accent); }
  .selected { background: var(--accent-subtle); }
  .dragging { opacity: 0.45; }
  .description { position: relative; min-width: 0; }
  .description a {
    display: block;
    color: inherit;
    font-size: var(--text-body);
    line-height: 1.34;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .description p {
    margin-top: 0.16rem;
    font-size: var(--text-body-sm);
    line-height: 1.34;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 74ch;
  }
  .match { font-style: italic; }
  .details, .meta, .tools, .links { display: flex; align-items: center; }
  .details { gap: 0.7rem; min-width: 0; }
  .meta, .when {
    min-width: 7rem;
    justify-content: flex-end;
    font-size: var(--text-caption);
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    gap: 1.5rem;
  }
  .when { display: flex; align-items: center; }
  .meta :global(time) { text-align: right; min-width: 3.8rem; color: var(--text-faint); }
  .folder { max-width: min(12cqi, 10rem); }
  .links { gap: 0.25rem; }
  .changed {
    position: absolute;
    left: calc(var(--gutter-mid) - var(--title-x) - 0.175rem);
    top: calc(var(--text-body) * 0.67 - 0.175rem);
    width: 0.35rem;
    height: 0.35rem;
    border-radius: 50%;
    background: var(--accent);
  }
  .select, .tools button { display: grid; place-items: center; width: 2rem; height: 2rem; }
  .select, .tools { position: absolute; top: 50%; transform: translateY(-50%); }
  .select { left: calc(var(--gutter-mid) - 0.875rem); width: 1.75rem; }
  .select span {
    display: grid;
    place-items: center;
    width: 1rem;
    height: 1rem;
    border: 1px solid var(--text-faint);
    border-radius: 4px;
  }
  .selected .select span { background: var(--accent); color: var(--accent-text); border-color: var(--accent); }
  .tools { right: 1.35rem; color: var(--text-muted); }
  .tools button { border-radius: 0.35rem; }
  .tools, .select { opacity: 0; pointer-events: none; }
  .selecting .select, .select:focus-visible, .tools:focus-within { opacity: 1; pointer-events: auto; }
  .selecting .changed, .page-row:has(.select:focus-visible) .changed { visibility: hidden; }
  @media (hover: hover) {
    .page-row:not(.selected):hover { background: var(--bg-subtle); }
    .page-row:hover .tools, .page-row:hover .select { opacity: 1; pointer-events: auto; }
    .tools button:hover { background: var(--surface); color: var(--text); }
    .page-row:hover:has(.select) .changed { visibility: hidden; }
  }
  /* On wide pointer layouts the controls take the date's place. Keep
     the grid track so a hover can never move or cover the title. */
  @container (min-width: 40rem) {
    .page-row:has(.tools:focus-within) .when { visibility: hidden; }
    @media (hover: hover) {
      .page-row:has(.tools):hover .when { visibility: hidden; }
    }
  }
  @container (width < 40rem) {
    .page-row { padding: 0.45rem 3.1rem 0.45rem var(--title-x); grid-template-columns: minmax(0, 1fr); row-gap: 0.1rem; }
    :global(.page-row) + .page-row::before { right: 1rem; }
    .details { flex-wrap: wrap; row-gap: 0.3rem; }
    .meta { min-width: 0; justify-content: flex-start; flex-wrap: wrap; gap: 0.4rem; line-height: 1.35; }
    .when { display: contents; }
    .meta :global(time) { text-align: left; min-width: 0; }
    .meta [data-status]::after { content: "·"; margin-left: 0.4rem; color: var(--text-faint); }
    .folder { max-width: min(100%, 12rem); }
    .tools { right: 0.32rem; top: 0; transform: none; opacity: 1; pointer-events: auto; }
    .tools button:not(:last-child), .page-row:not(.selecting) .select { display: none; }
    .tools button, .select { width: 44px; height: 44px; }
    .select { left: calc(var(--gutter-mid) - 22px); }
    .selecting { padding-right: 1rem; }
  }
  @media (hover: none) {
    .page-row:not(.selecting) .select, .tools button:not(:last-child) { display: none; }
    .tools { opacity: 1; pointer-events: auto; }
    .tools button { width: 44px; height: 44px; }
    @container (min-width: 40rem) {
      .page-row:not(.selecting) { padding-right: 4rem; }
      .tools { right: 0.5rem; }
    }
  }
</style>
