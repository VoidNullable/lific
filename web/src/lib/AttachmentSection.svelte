<script lang="ts">
  // The Files index for issue and page detail.
  //
  // Two pieces. Under the text, one compact line points at files nothing on
  // the page shows (uploaded straight to the document, or taken out of its
  // text); everything else is already visible where it is used. The detail
  // view's Files button opens the index: a modal sheet with every file the
  // document and its comments use, once each, grouped by where it is used,
  // with a jump to the comment that carries it.
  //
  // The index keeps the panel's old management: the lightbox, details with
  // alt text and Where used, download, insert into the body, and delete
  // behind the uploader/maintainer/admin gate with an inline confirm that
  // states how many references go with the file.

  import { tick, untrack } from "svelte";
  import {
    listParentAttachments,
    downloadAttachment,
    deleteAttachment,
    getAttachmentLinks,
    updateAttachmentAlt,
    attachmentThumbnailUrl,
    attachmentUrl,
    formatBytes,
    me,
    type AttachmentLinks,
    type LinkedEntity,
    type ParentAttachment,
  } from "./api";
  import { isSignedOut } from "./signedOut"; // LIF-583
  import {
    canDeleteAttachment,
    deleteConfirmMessage,
    entityChipLabel,
    entityHref,
  } from "./files/files";
  import {
    fileBadge,
    fileCaption,
    fileCountLabel,
    groupFiles,
    isImageFile,
    otherFilesSummary,
    type FileGroup,
  } from "./attachments/fileIndex";
  import { projectCodeOf } from "./references";
  import { projectRole } from "./projectRole.svelte";
  import { ArrowUpRight, Download, FileText, Info, Paperclip, TextCursorInput, Trash2, X } from "lucide-svelte";
  import { markdownFor } from "./attachments/compose";
  import AttachmentView from "./attachments/viewers/AttachmentView.svelte";
  import { lineTargetFromHash } from "./attachments/viewers/deepLink";
  import { viewerKindFor } from "./attachments/viewers/kind";
  import ImageLightbox from "./attachments/ImageLightbox.svelte";

  let {
    entityType,
    entityId,
    // Bump this to force a re-fetch after the body/comments change (a new
    // markdown reference may have just been linked server-side).
    refreshKey = 0,
    // When set, each file offers Insert, which hands its Markdown to the
    // body editor (opening it if needed). The index closes first.
    onInsert,
    // The document's current text: a file it shows belongs to it.
    body = "",
    // Scroll to and focus a comment. Called after the index has closed.
    onJumpComment,
    // Distinct files: 0 for none (or not loaded yet), -1 when the list could
    // not be loaded, so the host can still offer the index to retry.
    count = $bindable(0),
    // Whether the index is open. The host owns the button that opens it.
    open = $bindable(false),
    // Shown beside the heading, e.g. "LIF-599".
    identifier = "",
  }: {
    entityType: "issue" | "page";
    entityId: number;
    refreshKey?: number | string;
    onInsert?: (snippet: string) => void;
    body?: string;
    onJumpComment?: (id: number) => void;
    count?: number;
    open?: boolean;
    identifier?: string;
  } = $props();

  const noun = $derived(entityType === "page" ? "page" : "issue");

  // ── Loading ────────────────────────────────────────────────────
  // Each request carries a sequence number; only the latest may land, and a
  // switch to another document drops the old list before anything renders.
  let files = $state<ParentAttachment[]>([]);
  let status = $state<"loading" | "ready" | "error">("loading");
  let loadError = $state("");
  let refreshFailed = $state(false);
  let loadedFor = "";
  let seq = 0;

  async function load() {
    const type = entityType;
    const id = entityId;
    const key = `${type}:${id}`;
    const mine = ++seq;
    if (loadedFor !== key) {
      loadedFor = key;
      files = [];
      status = "loading";
      refreshFailed = false;
      detailId = null;
      confirmingId = null;
      lightboxStart = null;
    } else if (status === "error") {
      status = "loading";
    }
    const res = await listParentAttachments(type, id);
    if (mine !== seq) return;
    if (res.ok) {
      files = res.data;
      status = "ready";
      loadError = "";
      refreshFailed = false;
      if (detailId !== null && !files.some((f) => f.id === detailId)) detailId = null;
      if (confirmingId !== null && !files.some((f) => f.id === confirmingId)) confirmingId = null;
    } else {
      loadError = res.error;
      if (files.length > 0) {
        status = "ready";
        refreshFailed = true;
      } else {
        status = "error";
      }
    }
  }

  $effect(() => {
    // Re-run on document change or refreshKey bump.
    entityType;
    entityId;
    refreshKey;
    untrack(() => void load());
  });

  $effect(() => {
    const next = status === "error" ? -1 : files.length;
    if (untrack(() => count) !== next) count = next;
  });

  let viewerId = $state<number | null>(null);
  $effect(() => {
    if (open && viewerId === null && !isSignedOut()) {
      void me().then((res) => {
        if (res.ok) viewerId = res.data.id;
      });
    }
  });

  // ── Grouping ───────────────────────────────────────────────────
  const groups = $derived(groupFiles(files, body, entityType === "page" ? "Page" : "Description"));
  const otherGroup = $derived(groups.find((g) => g.kind === "other") ?? null);
  // The lightbox steps through every image in the order the index shows.
  const images = $derived(groups.flatMap((g) => g.files.filter(isImageFile)));

  function mayDelete(a: ParentAttachment): boolean {
    // LIF-471: `canDeleteAttachment` fails open while the viewer is unknown,
    // which is right for a signed-in page still loading `me()` and wrong for
    // a signed-out reader, who has no account to be (LIF-583).
    if (isSignedOut()) return false;
    return canDeleteAttachment({
      uploaderId: a.uploader_id,
      viewerId,
      isAdmin: projectRole.isAdmin,
      canEdit: projectRole.canEdit,
    });
  }

  const canInsert = $derived(!!onInsert && !isSignedOut());

  // ── The dialog ─────────────────────────────────────────────────
  let dialogEl = $state<HTMLDialogElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let opener: HTMLElement | null = null;
  // Set when closing hands focus somewhere on purpose (a comment, the editor).
  let keepFocus = false;
  let scrollTo: string | null = null;
  let notice = $state("");

  $effect(() => {
    const el = dialogEl;
    if (!el) return;
    if (open && !el.open) {
      untrack(() => {
        const active = document.activeElement;
        if (!opener) opener = active instanceof HTMLElement && active !== document.body ? active : null;
        notice = "";
        el.showModal();
        if (status !== "loading") void load();
        void tick().then(() => {
          const target = scrollTo ? listEl?.querySelector<HTMLElement>(`[data-group="${scrollTo}"]`) : null;
          scrollTo = null;
          if (target) target.scrollIntoView({ block: "start" });
          else if (detailId === null) listEl?.scrollTo(0, 0);
        });
      });
    } else if (!open && el.open) {
      el.close();
    }
  });

  /** Open the index at one section (the "Also attached" line). */
  function openAt(key: string, from: HTMLElement) {
    scrollTo = key;
    opener = from;
    open = true;
  }

  function closeIndex() {
    open = false;
  }

  /** Close now, leaving focus to whoever runs next. */
  function closeAndHandOff() {
    keepFocus = true;
    dialogEl?.close();
    open = false;
  }

  function onClose() {
    open = false;
    lightboxStart = null;
    confirmingId = null;
    detailId = null;
    const back = keepFocus ? null : opener;
    keepFocus = false;
    opener = null;
    if (back?.isConnected) back.focus();
  }

  // Esc: the lightbox has its own capture listener and stops the key there,
  // so this only runs when the index itself is on top.
  function onCancel(e: Event) {
    e.preventDefault();
    if (lightboxStart !== null) {
      closeLightbox();
      return;
    }
    closeIndex();
  }

  function onBackdropClick(e: MouseEvent) {
    if (e.target === dialogEl) closeIndex();
  }

  // The document view's shortcuts (E to edit, Esc back to the list) listen on
  // window; keys pressed in here stop at the dialog.
  function onKeydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Tab") trapTab(e);
  }

  function trapTab(e: KeyboardEvent) {
    if (!dialogEl) return;
    const focusable = [
      ...dialogEl.querySelectorAll<HTMLElement>(
        'button:not([disabled]), a[href], input:not([disabled]), select, textarea, [tabindex]:not([tabindex="-1"])',
      ),
    ].filter((el) => el.getClientRects().length > 0);
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    const outside = !dialogEl.contains(active);
    if (e.shiftKey && (active === first || outside)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || outside)) {
      e.preventDefault();
      first.focus();
    }
  }

  function jump(id: number) {
    closeAndHandOff();
    onJumpComment?.(id);
  }

  function insert(a: ParentAttachment) {
    closeAndHandOff();
    onInsert?.(
      markdownFor({ mime: a.mime, filename: a.filename, url: `/api/attachments/${a.id}` }, a.alt_text),
    );
  }

  // ── Lightbox ───────────────────────────────────────────────────
  let lightboxStart = $state<number | null>(null);
  let lightboxOpener: HTMLElement | null = null;

  function openImage(a: ParentAttachment, e: MouseEvent) {
    lightboxOpener = e.currentTarget as HTMLElement;
    lightboxStart = images.findIndex((img) => img.id === a.id);
  }

  function closeLightbox() {
    lightboxStart = null;
    const back = lightboxOpener;
    lightboxOpener = null;
    void tick().then(() => {
      if (back?.isConnected) back.focus();
    });
  }

  /** Thumbnail src for a tile, with the full asset as the error fallback. */
  function onThumbError(event: Event, a: ParentAttachment) {
    const img = event.currentTarget as HTMLImageElement;
    if (img.dataset.fullSrc === "true") return;
    img.dataset.fullSrc = "true";
    img.src = attachmentUrl(a.id);
  }

  // ── Details ────────────────────────────────────────────────────
  // Alt text (editable under the delete gate) and where the file is used.
  // `undefined` links means still loading, `null` failed.
  let detailId = $state<number | null>(null);
  let detailLinks = $state<AttachmentLinks | null | undefined>(undefined);
  let altDraft = $state("");
  let savingAlt = $state(false);

  // A link to a line of an attached file can arrive before the index.
  // Mount the viewer so it can expand and scroll to the requested lines.
  let lineTarget = $state(lineTargetFromHash(window.location.hash));
  $effect(() => {
    const id = lineTarget?.attachmentId;
    if (id == null || status !== "ready") return;
    const file = files.find((a) => a.id === id);
    if (!file || viewerKindFor(file) !== "text") return;
    lineTarget = null;
    open = true;
    if (detailId !== id) untrack(() => void toggleDetail(file));
  });

  async function toggleDetail(a: ParentAttachment) {
    if (detailId === a.id) {
      detailId = null;
      return;
    }
    detailId = a.id;
    confirmingId = null;
    detailLinks = undefined;
    altDraft = a.alt_text ?? "";
    void tick().then(() => {
      const detail = listEl?.querySelector<HTMLElement>(".files__detail");
      detail?.focus({ preventScroll: true });
      detail?.scrollIntoView({ block: "nearest" });
    });
    const res = await getAttachmentLinks(a.id);
    if (detailId === a.id) detailLinks = res.ok ? res.data : null;
  }

  async function saveAlt(a: ParentAttachment) {
    const next = altDraft.trim();
    if (next === (a.alt_text ?? "")) return;
    savingAlt = true;
    const res = await updateAttachmentAlt(a.id, next === "" ? null : next);
    savingAlt = false;
    if (!res.ok) {
      notice = `Couldn't save the alt text: ${res.error}`;
      return;
    }
    files = files.map((row) => (row.id === a.id ? { ...row, ...res.data } : row));
    if (detailId === a.id) {
      altDraft = res.data.alt_text ?? "";
      notice = "Alt text saved.";
    }
  }

  function onAltKeydown(e: KeyboardEvent, a: ParentAttachment) {
    if (e.key === "Enter") {
      e.preventDefault();
      void saveAlt(a);
    } else if (e.key === "Escape") {
      // Reset the draft; the index stays open.
      e.preventDefault();
      altDraft = a.alt_text ?? "";
    }
  }

  /** Hash route for a referencing entity, in whichever project it lives. */
  function linkedHref(entity: LinkedEntity): string | null {
    if (!entity.identifier) return null;
    const href = entityHref(projectCodeOf(entity.identifier), entity);
    return href ? `#${href}` : null;
  }

  // ── Delete ─────────────────────────────────────────────────────
  let confirmingId = $state<number | null>(null);
  let confirmingRefs = $state<number | null>(null);
  let deletingId = $state<number | null>(null);

  /** Wait for a fresh reference count before offering deletion. */
  async function startDelete(a: ParentAttachment) {
    if (confirmingId === a.id) {
      confirmingId = null;
      return;
    }
    confirmingId = a.id;
    confirmingRefs = null;
    const res = await getAttachmentLinks(a.id);
    if (confirmingId !== a.id) return;
    if (res.ok) confirmingRefs = res.data.entities.length;
    else {
      confirmingId = null;
      notice = `Couldn't check where ${a.filename} is used: ${res.error}`;
    }
  }

  async function confirmDelete(a: ParentAttachment) {
    deletingId = a.id;
    const res = await deleteAttachment(a.id);
    deletingId = null;
    confirmingId = null;
    if (!res.ok) {
      notice = `Couldn't delete ${a.filename}: ${res.error}`;
      return;
    }
    notice = `Deleted ${a.filename}.`;
    if (detailId === a.id) detailId = null;
    await load();
  }

  function onOtherClick(e: MouseEvent) {
    openAt("other", e.currentTarget as HTMLElement);
  }

  function groupCountLabel(g: FileGroup): string {
    return fileCountLabel(g.files.length);
  }

  const heading = $derived(
    status !== "ready" && files.length === 0 ? "Files" : fileCountLabel(files.length),
  );
</script>

<svelte:window onhashchange={() => (lineTarget = lineTargetFromHash(window.location.hash))} />

{#if otherGroup}
  <button type="button" class="files-other" onclick={onOtherClick} title="Show in Files">
    <Paperclip size={13} aria-hidden="true" />
    <span class="files-other__text">{otherFilesSummary(otherGroup.files.map((f) => f.filename))}</span>
  </button>
{/if}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions a11y_click_events_have_key_events -->
<dialog
  bind:this={dialogEl}
  class="files"
  aria-label="Files"
  data-testid="files-dialog"
  oncancel={onCancel}
  onclose={onClose}
  onclick={onBackdropClick}
  onkeydown={onKeydown}
>
  {#if open}
    <div class="files__frame">
      <header class="files__bar">
        <Paperclip size={18} aria-hidden="true" />
        <h2 class="files__heading">{heading}</h2>
        {#if identifier}<span class="files__id">{identifier}</span>{/if}
        <button type="button" class="files__close" aria-label="Close files" onclick={closeIndex}>
          <X size={18} />
        </button>
      </header>

      <div class="files__list" bind:this={listEl}>
        {#if notice}
          <p class="files__notice" role="status">{notice}</p>
        {/if}
        {#if refreshFailed}
          <p class="files__notice files__notice--error" role="alert">
            Couldn't refresh the files: {loadError}.
            <button type="button" class="files__retry" onclick={() => void load()}>Try again</button>
          </p>
        {/if}

        {#if status === "loading" && files.length === 0}
          <p class="files__empty">Loading files...</p>
        {:else if status === "error"}
          <p class="files__empty" role="alert">
            Couldn't load the files: {loadError}.
            <button type="button" class="files__retry" onclick={() => void load()}>Try again</button>
          </p>
        {:else if files.length === 0}
          <p class="files__empty">Nothing is attached to this {noun} yet.</p>
        {:else}
          {#each groups as group (group.key)}
            <section class="files__group" data-group={group.key} aria-labelledby="files-group-{group.key}">
              <div class="files__group-head">
                <h3 class="files__group-label" id="files-group-{group.key}">{group.label}</h3>
                <span class="files__group-count">{groupCountLabel(group)}</span>
                {#if group.commentId !== null && onJumpComment}
                  {@const commentId = group.commentId}
                  <button type="button" class="files__jump" onclick={() => jump(commentId)}>
                    Go to comment #{commentId}
                    <ArrowUpRight size={13} aria-hidden="true" />
                  </button>
                {:else if group.commentId !== null}
                  <span class="files__group-count">Comment #{group.commentId}</span>
                {/if}
              </div>

              <div class="files__grid" class:files__grid--wide={group.files.length <= 2}>
                {#each group.files as a (a.id)}
                  {@const caption = fileCaption(a)}
                  <div class="files__tile">
                    {#if isImageFile(a)}
                      <button
                        type="button"
                        class="files__thumb"
                        title={a.filename}
                        onclick={(e) => openImage(a, e)}
                      >
                        <span class="files__media">
                          <img
                            src={attachmentThumbnailUrl(a.id)}
                            alt={a.alt_text ?? a.filename}
                            loading="lazy"
                            decoding="async"
                            onerror={(e) => onThumbError(e, a)}
                          />
                        </span>
                        <span class="files__cap" aria-hidden="true">{caption}</span>
                      </button>
                      <button
                        type="button"
                        class="files__info"
                        title="Details for {a.filename}"
                        aria-label="Details for {a.filename}"
                        aria-expanded={detailId === a.id}
                        onclick={() => void toggleDetail(a)}
                      >
                        <Info size={13} />
                      </button>
                    {:else}
                      <button
                        type="button"
                        class="files__thumb"
                        title={a.filename}
                        aria-label="Details for {a.filename}"
                        aria-expanded={detailId === a.id}
                        onclick={() => void toggleDetail(a)}
                      >
                        <span class="files__media files__media--file">
                          <FileText size={22} aria-hidden="true" />
                          <span class="files__badge">{fileBadge(a)}</span>
                        </span>
                        <span class="files__cap">{a.filename}</span>
                        <span class="files__size">{formatBytes(a.size_bytes)}</span>
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>

              {#if detailId !== null}
                {@const d = group.files.find((f) => f.id === detailId)}
                {#if d}
                  <div class="files__detail" role="region" tabindex="-1" aria-label="Details for {d.filename}">
                    <div class="files__detail-head">
                      <span class="files__detail-name" title={d.filename}>{d.filename}</span>
                      <span class="files__detail-meta">{formatBytes(d.size_bytes)}</span>
                      <button
                        type="button"
                        class="files__detail-close"
                        aria-label="Close details"
                        onclick={() => (detailId = null)}
                      >
                        <X size={13} />
                      </button>
                    </div>

                    {#if !isImageFile(d)}
                      <div class="files__viewer">
                        {#key d.id}
                          <AttachmentView
                            id={d.id}
                            filename={d.filename}
                            mime={d.mime}
                            sizeBytes={d.size_bytes}
                            altText={d.alt_text ?? null}
                            hasThumbnail={d.has_thumbnail ?? false}
                          />
                        {/key}
                      </div>
                    {/if}

                    {#if isImageFile(d)}
                      <div class="files__detail-row">
                        <span class="files__detail-label">Alt text</span>
                        {#if mayDelete(d)}
                          <span class="files__detail-alt">
                            <input
                              class="files__detail-input"
                              type="text"
                              maxlength="1000"
                              placeholder="Describe this image"
                              aria-label="Alt text for {d.filename}"
                              bind:value={altDraft}
                              onkeydown={(e) => onAltKeydown(e, d)}
                            />
                            <button
                              type="button"
                              class="files__detail-save"
                              disabled={savingAlt || altDraft.trim() === (d.alt_text ?? "")}
                              onclick={() => void saveAlt(d)}
                            >
                              {savingAlt ? "Saving..." : "Save"}
                            </button>
                          </span>
                        {:else}
                          <span class="files__detail-value">{d.alt_text ?? "None"}</span>
                        {/if}
                      </div>
                    {/if}

                    <div class="files__detail-row">
                      <span class="files__detail-label">Used in</span>
                      {#if detailLinks === undefined}
                        <span class="files__detail-value">Loading...</span>
                      {:else if detailLinks === null}
                        <span class="files__detail-value">Couldn't load where this file is used.</span>
                      {:else if detailLinks.entities.length === 0}
                        <span class="files__detail-value">Nothing you can see references it.</span>
                      {:else}
                        <ul class="files__detail-uses">
                          {#each detailLinks.entities as entity (entity.entity_type + entity.entity_id)}
                            {@const href = linkedHref(entity)}
                            <li>
                              {#if href}
                                <a {href} class="files__detail-link" onclick={(e) => {
                                  if (!e.ctrlKey && !e.metaKey && !e.shiftKey) closeIndex();
                                }}>{entityChipLabel(entity)}</a>
                              {:else}
                                <span class="files__detail-link">{entityChipLabel(entity)}</span>
                              {/if}
                              <span class="files__detail-title">{entity.title}</span>
                            </li>
                          {/each}
                        </ul>
                      {/if}
                    </div>

                    <div class="files__actions">
                      <button
                        type="button"
                        class="files__action"
                        onclick={() => void downloadAttachment(d.id, d.filename)}
                      >
                        <Download size={13} aria-hidden="true" /> Download
                      </button>
                      {#if canInsert}
                        <button
                          type="button"
                          class="files__action"
                          aria-label="Insert {d.filename} into the body"
                          onclick={() => insert(d)}
                        >
                          <TextCursorInput size={13} aria-hidden="true" /> Insert into {noun === "page" ? "page" : "description"}
                        </button>
                      {/if}
                      {#if mayDelete(d)}
                        <button
                          type="button"
                          class="files__action files__action--danger"
                          aria-label="Delete {d.filename}"
                          aria-expanded={confirmingId === d.id}
                          disabled={deletingId === d.id}
                          onclick={() => void startDelete(d)}
                        >
                          <Trash2 size={13} aria-hidden="true" /> Delete
                        </button>
                      {/if}
                    </div>

                    {#if confirmingId === d.id}
                      <div class="files__confirm">
                        <span class="files__confirm-text">
                          Delete {d.filename}? {confirmingRefs === null ? "Checking references…" : deleteConfirmMessage(confirmingRefs)}
                        </span>
                        <button
                          type="button"
                          class="files__confirm-go"
                          disabled={deletingId !== null || confirmingRefs === null}
                          onclick={() => void confirmDelete(d)}
                        >
                          {deletingId === d.id ? "Deleting..." : "Delete"}
                        </button>
                        <button type="button" class="files__confirm-cancel" onclick={() => (confirmingId = null)}>
                          Cancel
                        </button>
                      </div>
                    {/if}
                  </div>
                {/if}
              {/if}
            </section>
          {/each}
        {/if}
      </div>
    </div>

    <!-- Inside the dialog so it shares the top layer and sits above it. -->
    {#if lightboxStart !== null && lightboxStart >= 0 && images.length > 0}
      <ImageLightbox
        images={images.map((a) => ({ src: attachmentUrl(a.id), alt: a.alt_text ?? a.filename, name: a.filename }))}
        start={Math.min(lightboxStart, images.length - 1)}
        onClose={closeLightbox}
      />
    {/if}
  {/if}
</dialog>

<style>
  /* ── Pointer under the text ─────────────────────────────────── */
  .files-other {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    max-width: 100%;
    margin-top: 0.75rem;
    padding: 0.25rem 0.5rem 0.25rem 0.375rem;
    border-radius: 0.375rem;
    font-size: 0.75rem;
    color: var(--text-muted);
    text-align: left;
    transition: color 0.15s var(--ease-out-expo), background 0.15s var(--ease-out-expo);
  }
  .files-other__text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .files-other :global(svg) {
    flex-shrink: 0;
  }
  @media (hover: hover) {
    .files-other:hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }

  /* ── Dialog ─────────────────────────────────────────────────── */
  .files {
    width: min(52rem, calc(100vw - 2rem));
    max-width: none;
    max-height: 88dvh;
    margin: auto;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 0.875rem;
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.28);
    overflow: hidden;
  }
  .files[open] {
    display: flex;
    flex-direction: column;
    animation: files-in 0.18s var(--ease-out-expo);
  }
  .files::backdrop {
    background: rgb(0 0 0 / 0.45);
  }
  @keyframes files-in {
    from {
      opacity: 0;
      transform: translateY(0.5rem);
    }
  }
  .files__frame {
    display: flex;
    flex-direction: column;
    min-height: 0;
    flex: 1;
  }
  .files__bar {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    flex-shrink: 0;
    padding: 1rem 1rem 1rem 1.5rem;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
  }
  .files__heading {
    margin: 0;
    font-size: 1.125rem;
    font-weight: 600;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .files__id {
    font-family: var(--font-mono);
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  .files__close {
    display: grid;
    place-items: center;
    width: 2rem;
    height: 2rem;
    margin-left: auto;
    border-radius: 0.375rem;
    color: var(--text-muted);
  }
  @media (hover: hover) {
    .files__close:hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .files__list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 1.125rem 1.5rem 1.5rem;
    scrollbar-width: thin;
  }
  .files__notice {
    margin: 0 0 0.875rem;
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  .files__notice--error {
    color: var(--error);
  }
  .files__empty {
    margin: 1.5rem 0;
    font-size: 0.875rem;
    color: var(--text-muted);
    text-align: center;
  }
  .files__retry {
    color: var(--accent);
    font-weight: 500;
  }
  @media (hover: hover) {
    .files__retry:hover {
      text-decoration: underline;
    }
  }

  /* ── Sections ───────────────────────────────────────────────── */
  .files__group + .files__group {
    margin-top: 1.5rem;
  }
  .files__group {
    scroll-margin-top: 0.75rem;
  }
  .files__group-head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.25rem 0.625rem;
    margin-bottom: 0.625rem;
  }
  .files__group-label {
    margin: 0;
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--text);
  }
  .files__group-count {
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  .files__jump {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    margin-left: auto;
    font-size: 0.78125rem;
    color: var(--text-muted);
    white-space: nowrap;
  }
  .files__jump :global(svg) {
    color: var(--accent);
  }
  @media (hover: hover) {
    .files__jump:hover {
      color: var(--accent);
    }
  }

  .files__grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 8.25rem), 1fr));
    gap: 0.8125rem;
  }
  /* One or two files get bigger tiles: there is room, and a decision's
     before-and-after is the thing a reader opens the index for. */
  .files__grid--wide {
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 14rem), 1fr));
  }
  .files__grid--wide .files__media {
    aspect-ratio: 16 / 9;
  }

  .files__tile {
    position: relative;
    min-width: 0;
  }
  .files__thumb {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 0.3125rem;
    width: 100%;
    min-width: 0;
    padding: 0;
    text-align: left;
    color: var(--text-muted);
    border-radius: 0.5rem;
  }
  .files__media {
    position: relative;
    display: grid;
    place-items: center;
    aspect-ratio: 3 / 2;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    background: var(--bg-subtle);
    transition: border-color 0.15s var(--ease-out-expo);
  }
  .files__media img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .files__media--file {
    color: var(--text-muted);
    gap: 0.25rem;
    align-content: center;
  }
  .files__badge {
    font-family: var(--font-mono);
    font-size: 0.625rem;
    letter-spacing: 0.04em;
    color: var(--text-faint);
  }
  @media (hover: hover) {
    .files__thumb:hover .files__media {
      border-color: var(--accent);
    }
    .files__thumb:hover .files__cap {
      color: var(--text);
    }
  }
  .files__thumb:focus-visible {
    outline: none;
  }
  .files__thumb:focus-visible .files__media {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-subtle, transparent);
  }
  .files__cap {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
    font-size: 0.75rem;
    line-height: 1.35;
    color: var(--text-muted);
  }
  .files__size {
    margin-top: -0.1875rem;
    font-size: 0.6875rem;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }

  .files__info {
    position: absolute;
    top: 0.3125rem;
    right: 0.3125rem;
    display: grid;
    place-items: center;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: 0.3125rem;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-muted);
    opacity: 0;
    transition: opacity 0.15s var(--ease-out-expo);
  }
  .files__info:focus-visible,
  .files__info[aria-expanded="true"] {
    opacity: 1;
  }
  @media (hover: hover) {
    .files__tile:hover .files__info {
      opacity: 1;
    }
    .files__info:hover {
      color: var(--accent);
    }
  }
  /* Without hover there is nothing to reveal it, so it simply shows. */
  @media (hover: none) {
    .files__info {
      opacity: 1;
    }
  }

  /* ── Details ────────────────────────────────────────────────── */
  .files__detail {
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
    min-width: 0;
    margin-top: 0.875rem;
    padding: 0.75rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    background: var(--bg-subtle);
    font-size: 0.75rem;
    scroll-margin: 0.75rem;
  }
  .files__detail-head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }
  .files__detail-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
    color: var(--text);
  }
  .files__detail-meta {
    flex-shrink: 0;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .files__detail-close {
    display: inline-flex;
    padding: 0.125rem;
    border-radius: 0.25rem;
    color: var(--text-muted);
  }
  @media (hover: hover) {
    .files__detail-close:hover {
      color: var(--text);
    }
  }
  .files__viewer {
    min-width: 0;
  }
  .files__viewer > :global(*) {
    max-width: 100%;
  }
  .files__detail-row {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.25rem 0.75rem;
    min-width: 0;
  }
  .files__detail-label {
    width: 4.5rem;
    flex-shrink: 0;
    color: var(--text-faint);
  }
  .files__detail-value {
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--text-muted);
  }
  .files__detail-alt {
    display: flex;
    flex: 1;
    min-width: min(100%, 12rem);
    gap: 0.375rem;
  }
  .files__detail-input {
    flex: 1;
    min-width: 0;
    padding: 0.3125rem 0.4375rem;
    border: 1px solid var(--border);
    border-radius: 0.3125rem;
    background: var(--surface);
    color: var(--text);
    font-size: 0.8125rem;
    outline: none;
  }
  .files__detail-input:focus {
    border-color: var(--accent);
  }
  .files__detail-save {
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-weight: 500;
    background: var(--accent);
    color: var(--accent-text);
  }
  .files__detail-save:disabled {
    opacity: 0.5;
  }
  .files__detail-uses {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    flex: 1;
    min-width: min(100%, 12rem);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .files__detail-uses li {
    display: flex;
    gap: 0.5rem;
    min-width: 0;
  }
  .files__detail-link {
    flex-shrink: 0;
    font-family: var(--font-mono);
    color: var(--accent);
  }
  .files__detail-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }
  .files__actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
  }
  .files__action {
    display: inline-flex;
    align-items: center;
    gap: 0.3125rem;
    padding: 0.3125rem 0.5625rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: var(--surface);
    color: var(--text-muted);
    font-weight: 500;
  }
  .files__action:disabled {
    opacity: 0.5;
  }
  @media (hover: hover) {
    .files__action:hover {
      color: var(--text);
    }
    .files__action--danger:hover {
      color: var(--error);
    }
  }
  .files__confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    padding-left: 0.625rem;
    border-left: 2px solid var(--error);
  }
  .files__confirm-text {
    min-width: 0;
    overflow-wrap: anywhere;
    color: var(--text-muted);
  }
  .files__confirm-go {
    font-weight: 500;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    color: var(--error-text);
    background: var(--error);
  }
  .files__confirm-go:disabled {
    opacity: 0.5;
  }
  .files__confirm-cancel {
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    color: var(--text-muted);
  }
  @media (hover: hover) {
    .files__confirm-cancel:hover {
      background: var(--surface);
    }
  }

  /* ── Phones: a bottom sheet ─────────────────────────────────── */
  @media (max-width: 639px) {
    .files {
      width: 100%;
      height: 88dvh;
      max-height: 88dvh;
      margin: auto 0 0;
      border-width: 1px 0 0;
      border-radius: 1rem 1rem 0 0;
    }
    .files__bar {
      padding: 0.875rem 0.75rem 0.875rem 1rem;
    }
    .files__list {
      padding: 1rem 1rem calc(1rem + env(safe-area-inset-bottom));
    }
    .files__grid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 0.625rem;
    }
    .files__grid--wide .files__media {
      aspect-ratio: 3 / 2;
    }
    .files__jump {
      margin-left: auto;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .files[open] {
      animation: none;
    }
    .files__media,
    .files__info,
    .files-other {
      transition: none;
    }
  }
</style>
