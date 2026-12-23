<script lang="ts">
  // One file on its own: the shared viewer for its type, everything that uses
  // it, and other uploads with the same bytes.
  import { untrack } from "svelte";
  import { Download, X } from "lucide-svelte";
  import {
    downloadAttachment, formatBytes, getAttachmentLinks,
    type AttachmentLinks, type LinkedEntity, type ProjectAttachment,
  } from "../api";
  import AttachmentView from "../attachments/viewers/AttachmentView.svelte";
  import { viewerKindFor } from "../attachments/viewers/kind";
  import { projectCodeOf } from "../references";
  import TimeAgo from "../TimeAgo.svelte";
  import { entityChipLabel, sourceHref } from "./files";

  let { file, onClose }: {
    file: ProjectAttachment;
    /** `navigated` is true when a link in here took the reader elsewhere. */
    onClose: (navigated: boolean) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  let links = $state<AttachmentLinks | null>(null);
  // The listing resolves this project's uses in full; the where-used answer
  // adds the ones in other projects the reader can see.
  const uses = $derived([
    ...file.entities,
    ...(links?.entities ?? []).filter((l) => !file.entities.some((e) => e.entity_type === l.entity_type && e.entity_id === l.entity_id)),
  ]);
  // The viewers carry their own download button; a picture does not.
  const isImage = $derived(viewerKindFor(file) === "image");

  $effect(() => {
    untrack(() => {
      dialog.showModal();
      const id = file.id;
      void getAttachmentLinks(id).then((res) => { if (res.ok && file.id === id) links = res.data; });
    });
  });

  function href(entity: LinkedEntity): string | null {
    return entity.identifier ? sourceHref(projectCodeOf(entity.identifier), entity) : null;
  }

  function follow(e: MouseEvent) {
    if (!e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey) onClose(true);
  }
</script>

{#snippet place(entity: LinkedEntity)}
  <span class="id">{entity.identifier ? entityChipLabel(entity) : "Comment"}</span>
  <span class="title">{entity.title}</span>
{/snippet}

{#snippet places(entities: LinkedEntity[])}
  <ul>
    {#each entities as entity (entity.entity_type + entity.entity_id)}
      <li>
        {#if href(entity)}
          <a class="place" href={href(entity)} onclick={follow}>{@render place(entity)}</a>
        {:else}
          <span class="place">{@render place(entity)}</span>
        {/if}
      </li>
    {/each}
  </ul>
{/snippet}

<!-- The page's own shortcuts listen on window; keys pressed here stay here. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<dialog bind:this={dialog} aria-label={file.filename} data-testid="file-dialog"
  oncancel={(e) => { e.preventDefault(); onClose(false); }}
  onclick={(e) => { if (e.target === dialog) onClose(false); }}
  onkeydown={(e) => e.stopPropagation()}>
  <div class="frame">
    <header>
      <div class="heading">
        <h2>{file.filename}</h2>
        <p>{formatBytes(file.size_bytes)}{file.uploader ? ` · ${file.uploader}` : ""} · <TimeAgo date={file.created_at} /></p>
      </div>
      {#if isImage}
        <button class="icon" aria-label="Download {file.filename}" title="Download"
          onclick={() => void downloadAttachment(file.id, file.filename)}><Download size={17} /></button>
      {/if}
      <button class="icon" aria-label="Close" title="Close" onclick={() => onClose(false)}><X size={18} /></button>
    </header>
    <div class="body">
      <AttachmentView id={file.id} filename={file.filename} mime={file.mime} sizeBytes={file.size_bytes} hasThumbnail={file.has_thumbnail} />
      {#if uses.length}
        <section>
          <h3>Used in</h3>
          {@render places(uses)}
        </section>
      {/if}
      {#if links?.duplicates.length}
        <section>
          <h3>Same file, uploaded again</h3>
          {#each links.duplicates as copy (copy.attachment_id)}
            <p class="copy">{copy.filename}</p>
            {@render places(copy.entities)}
          {/each}
        </section>
      {/if}
    </div>
  </div>
</dialog>

<style>
  dialog {
    width: min(52rem, calc(100vw - 2rem));
    max-width: none;
    max-height: 88dvh;
    margin: auto;
    padding: 0;
    overflow: hidden;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.875rem;
    box-shadow: 0 16px 48px rgb(0 0 0 / 0.28);
  }
  dialog[open] { display: flex; animation: file-in 0.18s var(--ease-out-expo); }
  dialog::backdrop { background: rgb(0 0 0 / 0.45); }
  @keyframes file-in { from { opacity: 0; transform: translateY(0.5rem); } }
  .frame { display: flex; flex: 1; flex-direction: column; min-width: 0; min-height: 0; }
  header { display: flex; align-items: flex-start; gap: 0.25rem; padding: 1rem 1rem 0.9rem 1.5rem; border-bottom: 1px solid var(--border); }
  .heading { flex: 1; min-width: 0; }
  h2 { font-size: var(--text-body-lg); font-weight: 600; line-height: 1.35; overflow-wrap: anywhere; }
  .heading p { margin-top: 0.1rem; color: var(--text-muted); font-size: var(--text-caption); }
  .icon { display: grid; flex: none; place-items: center; width: 2.25rem; height: 2.25rem; color: var(--text-muted); border-radius: 0.44rem; }
  .body { flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain; padding: 0.75rem 1.5rem 1.25rem; scrollbar-width: thin; }
  section { margin-top: 1rem; }
  h3 { margin-bottom: 0.15rem; color: var(--text-muted); font-size: var(--text-caption); font-weight: 500; }
  .place { display: flex; align-items: center; gap: 0.6rem; min-width: 0; min-height: 2rem; font-size: var(--text-body-sm); }
  .id { flex: none; color: var(--accent); font-family: var(--font-mono); font-size: var(--text-caption); }
  .title { min-width: 0; overflow: hidden; color: var(--text); text-overflow: ellipsis; white-space: nowrap; }
  .copy { margin-top: 0.35rem; color: var(--text-muted); font-size: var(--text-body-sm); overflow-wrap: anywhere; }
  @media (hover: hover) {
    .icon:hover { color: var(--text); background: var(--bg-subtle); }
    a.place:hover .title { text-decoration: underline; }
  }
  @media (pointer: coarse) {
    .icon { width: 44px; height: 44px; }
    .place { min-height: 44px; }
  }
  @media (width < 40rem) {
    dialog { width: 100%; margin: auto 0 0; border-width: 1px 0 0; border-radius: 1rem 1rem 0 0; }
    header { padding: 0.75rem 0.5rem 0.75rem 1rem; }
    .body { padding: 0.5rem 1rem calc(1rem + env(safe-area-inset-bottom)); }
  }
  @media (prefers-reduced-motion: reduce) { dialog[open] { animation: none; } }
</style>
