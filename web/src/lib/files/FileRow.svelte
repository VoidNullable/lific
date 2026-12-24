<script lang="ts">
  import { Ellipsis } from "lucide-svelte";
  import { formatBytes, type ProjectAttachment } from "../api";
  import TimeAgo from "../TimeAgo.svelte";
  import FileThumb from "./FileThumb.svelte";
  import { entityChipLabel, sourceHref } from "./files";

  let {
    file, projectIdentifier, onOpen, onDetails, onMenu,
  }: {
    file: ProjectAttachment;
    projectIdentifier: string;
    onOpen: (file: ProjectAttachment, trigger: HTMLElement) => void;
    onDetails: (file: ProjectAttachment, trigger: HTMLElement) => void;
    onMenu: (file: ProjectAttachment, event: MouseEvent, trigger: HTMLElement) => void;
  } = $props();

  const source = $derived(file.entities[0]);
  const href = $derived(source ? sourceHref(projectIdentifier, source) : null);
  const more = $derived(file.entities.length - 1);
  let menuButton: HTMLButtonElement;
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="file-row" data-file-row data-file-id={file.id}
  oncontextmenu={(e) => { if (!(e.target as Element).closest("a")) onMenu(file, e, menuButton); }}>
  <button class="open" title={file.filename} aria-label="Open {file.filename}" data-file-open
    onclick={(e) => onOpen(file, e.currentTarget)}>
    <FileThumb {file} />
    <span class="text">
      <span class="name">{file.filename}</span>
      <span class="meta">
        <span>{formatBytes(file.size_bytes)}</span>
        {#if file.uploader}<span class="who">{file.uploader}</span>{/if}
        <TimeAgo date={file.created_at} />
      </span>
    </span>
  </button>
  <div class="uses">
    {#if source}
      <a class="source" {href} title={source.title}>
        <span class="id">{entityChipLabel(source)}</span>
        <span class="title">{source.title}</span>
      </a>
    {/if}
    {#if more > 0}
      <button class="more" aria-label="{more} more {more === 1 ? 'place uses' : 'places use'} {file.filename}"
        onclick={(e) => onDetails(file, e.currentTarget)}>+{more} more</button>
    {/if}
  </div>
  <button class="menu" bind:this={menuButton} aria-label="Actions for {file.filename}" title="File actions" aria-haspopup="menu"
    onclick={(e) => onMenu(file, e, menuButton)}><Ellipsis size={18} /></button>
</div>

<style>
  .file-row {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 20rem) auto;
    align-items: center;
    column-gap: 1.5rem;
    padding-inline: 1.7rem 1.2rem;
  }
  :global(.file-item) + :global(.file-item) .file-row::before {
    content: "";
    position: absolute;
    inset: 0 1.7rem auto;
    height: 1px;
    background: color-mix(in srgb, var(--border) 56%, transparent);
  }
  .open {
    display: flex;
    align-items: center;
    gap: 0.9rem;
    min-width: 0;
    padding-block: 0.6rem;
    text-align: left;
    border-radius: 0.375rem;
    outline-offset: -2px;
  }
  .text { display: block; min-width: 0; }
  .name {
    display: block;
    overflow: hidden;
    color: var(--text);
    font-size: var(--text-body);
    font-weight: 500;
    line-height: 1.34;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    display: flex;
    min-width: 0;
    margin-top: 0.1rem;
    color: var(--text-muted);
    font-size: var(--text-caption);
    font-variant-numeric: tabular-nums;
    line-height: 1.4;
    white-space: nowrap;
  }
  .meta > :global(* + *)::before { content: "·"; margin-inline: 0.4rem; color: var(--text-faint); }
  .who { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .uses { display: flex; align-items: center; gap: 0.75rem; min-width: 0; font-size: var(--text-caption); }
  .source { display: flex; align-items: center; gap: 0.5rem; min-width: 0; min-height: 2rem; color: var(--text-muted); border-radius: 0.25rem; }
  .id { flex: none; font-family: var(--font-mono); color: var(--accent); }
  .title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .more { flex: none; min-height: 2rem; color: var(--text-muted); white-space: nowrap; }
  .menu { display: grid; place-items: center; width: 2rem; height: 2rem; color: var(--text-muted); border-radius: 0.35rem; }
  @media (hover: hover) {
    .file-row:hover { background: var(--bg-subtle); }
    .source:hover .title, .more:hover { color: var(--text); text-decoration: underline; }
    .menu:hover { color: var(--text); background: var(--surface); }
  }
  @media (pointer: coarse) {
    .menu { width: 44px; height: 44px; }
    .source, .more { min-height: 44px; }
  }
  /* The name gets the full width, and the source link sits under it. */
  @container (width < 44rem) {
    .file-row { grid-template-columns: minmax(0, 1fr) auto; column-gap: 0.25rem; padding-inline: 1rem 0.3rem; }
    :global(.file-item) + :global(.file-item) .file-row::before { inset-inline: 1rem; }
    .open { align-items: flex-start; padding-block: 0.75rem 0.15rem; }
    .name {
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      overflow-wrap: anywhere;
      white-space: normal;
    }
    .uses { grid-row: 2; grid-column: 1; margin-left: 4.4rem; padding-bottom: 0.3rem; }
    .menu { align-self: start; margin-top: 0.55rem; }
    /* A finger-sized link would leave a gap above it, so it reaches up over
       the row's own button. */
    @media (pointer: coarse) {
      .uses { position: relative; margin-top: -0.6rem; padding-bottom: 0; }
    }
  }
</style>
