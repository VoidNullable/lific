<script lang="ts">
  // The picture at the start of a row. The box has one fixed size whether it
  // holds a preview, an icon or an image still loading, so rows never move.
  import { File, FileArchive, FileText, FileType, Image, Music, Video } from "lucide-svelte";
  import { attachmentThumbnailUrl, attachmentUrl, type MimeClass, type ProjectAttachment } from "../api";
  import { rowPreview } from "./files";

  let { file }: { file: ProjectAttachment } = $props();

  const ICONS: Record<MimeClass, typeof File> = {
    image: Image, video: Video, audio: Music, text: FileText, pdf: FileType, archive: FileArchive, other: File,
  };
  const Icon = $derived(ICONS[file.mime_class] ?? File);
  const preview = $derived(rowPreview(file));
  const src = $derived(preview && (preview === "thumbnail" ? attachmentThumbnailUrl : attachmentUrl)(file.id));
  let failed = $state<string | null>(null);
</script>

<span class="thumb" data-kind={file.mime_class}>
  {#if src && failed !== src}
    <img {src} alt="" width="56" height="42" loading="lazy" decoding="async" draggable="false"
      onerror={() => (failed = src)} />
  {:else}
    <Icon size={20} strokeWidth={1.75} aria-hidden="true" />
  {/if}
</span>

<style>
  .thumb {
    display: grid;
    place-items: center;
    flex: none;
    width: 3.5rem;
    height: 2.625rem;
    overflow: hidden;
    color: var(--text-muted);
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    border-radius: 0.375rem;
  }
  /* Screenshots are recognized by their top edge. */
  img { width: 100%; height: 100%; object-fit: cover; object-position: top; }
</style>
