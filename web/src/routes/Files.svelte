<script lang="ts">
  // The project Files page: find a file by name, recognize it, open it, or go
  // to the issue, page or comment that uses it.
  //
  // The server searches, filters and sorts before paging, so a match shows up
  // however many rows are loaded. The wording and preview rules live in
  // lib/files/files.ts, where they are unit tested.

  import {
    listProjects,
    listProjectAttachments,
    listProjectOrphans,
    getAttachmentLinks,
    deleteAttachment,
    downloadAttachment,
    attachmentUrl,
    formatBytes,
    me,
    type PendingOrphan,
    type Project,
    type ProjectAttachment,
    type ProjectAttachmentPage,
  } from "../lib/api";
  import {
    canDeleteAttachment,
    deleteConfirmMessage,
    emptyResult,
    formatSweepCountdown,
    isNarrowed,
    type FileQuery,
  } from "../lib/files/files";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { shortcutsSuppressed } from "../lib/shortcuts";
  import { openContextMenu, type ContextMenuItem } from "../lib/contextMenuState.svelte";
  import { viewerKindFor } from "../lib/attachments/viewers/kind";
  import ImageLightbox from "../lib/attachments/ImageLightbox.svelte";
  import FilesTopbar from "../lib/files/FilesTopbar.svelte";
  import FileRow from "../lib/files/FileRow.svelte";
  import FileDialog from "../lib/files/FileDialog.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { ChevronDown, Download, Info, Maximize2, Trash2 } from "lucide-svelte";
  import { getContext, onDestroy, tick, untrack } from "svelte";

  const PAGE_SIZE = 50;
  /** The most rows the server returns at once. */
  const MAX_PAGE = 500;
  const SEARCH_DELAY_MS = 150;

  let {
    navigate: _navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  const ALL_FILES: FileQuery = { search: "", mime: null, uploader: "", sort: "created_at" };

  let project = $state<Project | null>(null);
  let query = $state<FileQuery>({ ...ALL_FILES });
  let items = $state<ProjectAttachment[]>([]);
  /** The answer on screen and the query it answers, which trails what is
   *  being typed. */
  let shown = $state<{ query: FileQuery; page: Omit<ProjectAttachmentPage, "items"> } | null>(null);
  let loadingMore = $state(false);
  let error = $state("");
  let popover = $state(false);
  let searchInputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);

  const narrowed = $derived(!!shown && isNarrowed(shown.query));
  /** Nothing in the project at all, as opposed to nothing that matches. */
  const bare = $derived(!!shown && !narrowed && shown.page.total_count === 0 && !isNarrowed(query));
  const empty = $derived(shown ? emptyResult(shown.query) : null);

  let orphans = $state<PendingOrphan[]>([]);
  let orphanBytes = $state(0);
  let orphansOpen = $state(false);

  let viewerId = $state<number | null>(null);
  const canEdit = $derived(projectRole.canEdit);
  const isAdmin = $derived(projectRole.isAdmin);

  // ── Loading ────────────────────────────────────────────────────
  // Only the newest list request may land; an older answer is dropped. Load
  // more adds to the list on screen, so it never outdates a list request.
  let seq = 0;
  let latest: Promise<void> = Promise.resolve();
  let asked = "";
  let searchTimer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    const ident = projectIdentifier;
    untrack(() => {
      query = { ...ALL_FILES };
      popover = false;
      orphans = [];
      orphansOpen = false;
      lightboxAt = null;
      detail = null;
      confirming = null;
      void loadProject(ident);
    });
  });

  async function loadProject(ident: string) {
    seq++;
    project = null;
    items = [];
    shown = null;
    loadingMore = false;
    error = "";
    const projects = await listProjects();
    if (ident !== projectIdentifier) return;
    if (!projects.ok) {
      error = projects.error;
      return;
    }
    const found = projects.data.find((p) => p.identifier.toLowerCase() === ident.toLowerCase());
    if (!found) {
      error = `Project ${ident} not found`;
      return;
    }
    project = found;
    void loadProjectRole(found.id);
    if (viewerId === null && !isSignedOut()) {
      void me().then((who) => { if (who.ok) viewerId = who.data.id; });
    }
    void loadOrphans(found.id);
    await load();
  }

  function wanted(): FileQuery {
    return { ...query, search: query.search.trim() };
  }

  const keyOf = (q: FileQuery) => JSON.stringify([q.search, q.mime, q.uploader, q.sort]);

  // Typing waits for a pause. A type, uploader or sort change does not.
  $effect(() => {
    const next = wanted();
    if (!project) return;
    untrack(() => {
      if (searchTimer) clearTimeout(searchTimer);
      searchTimer = null;
      if (keyOf(next) === asked) return;
      const typed = shown !== null && next.search !== "" && next.search !== shown.query.search;
      searchTimer = setTimeout(() => void load(), typed ? SEARCH_DELAY_MS : 0);
    });
  });
  onDestroy(() => {
    seq++;
    if (searchTimer) clearTimeout(searchTimer);
  });

  function fetchPage(projectId: number, q: FileQuery, limit: number, offset: number) {
    return listProjectAttachments(projectId, {
      search: q.search,
      mime_class: q.mime,
      uploader: q.uploader,
      sort: q.sort,
      limit,
      offset,
    });
  }

  /** Load the first page of the current query. A `refresh` keeps every row
   *  already loaded, and keeps them on screen if it fails. */
  function load(refresh = false): Promise<void> {
    return (latest = loadList(refresh));
  }

  /** Wait until no list request is on its way. */
  async function settled() {
    let seen;
    do await (seen = latest);
    while (seen !== latest);
  }

  async function loadList(refresh: boolean) {
    if (!project) return;
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = null;
    const mine = ++seq;
    const q = wanted();
    asked = keyOf(q);
    const same = shown !== null && keyOf(shown.query) === asked;
    // A refresh takes over a Load more it interrupts.
    const rowsWanted = items.length + (loadingMore ? PAGE_SIZE : 0);
    const limit = refresh && same ? Math.min(MAX_PAGE, Math.max(PAGE_SIZE, rowsWanted)) : PAGE_SIZE;
    loadingMore = false;
    const res = await fetchPage(project.id, q, limit, 0);
    if (mine !== seq) return;
    if (!res.ok) {
      if (!refresh || !same) error = res.error;
      return;
    }
    const moved = shown !== null && !same;
    const { items: rows, ...page } = res.data;
    items = rows;
    shown = { query: q, page };
    error = "";
    if (confirming && !rows.some((row) => row.id === confirming?.id) && !orphans.some((o) => o.id === confirming?.id)) {
      confirming = null;
    }
    if (moved) listEl?.scrollTo(0, 0);
  }

  async function loadMore() {
    // With a new query pending, the rows this button belongs to are leaving.
    const leaving = () => !shown || keyOf(wanted()) !== keyOf(shown.query);
    if (leaving()) return;
    // A refresh on its way may change which rows come next.
    await settled();
    if (!project || !shown || loadingMore || leaving()) return;
    const mine = seq;
    loadingMore = true;
    const res = await fetchPage(project.id, shown.query, PAGE_SIZE, items.length);
    if (mine !== seq) return;
    loadingMore = false;
    if (!res.ok) {
      toast(`Couldn't load more files: ${res.error}`, { kind: "error" });
      return;
    }
    // An upload since the last page shifts the offset, so a row can repeat.
    const have = new Set(items.map((row) => row.id));
    const { items: rows, ...page } = res.data;
    items = [...items, ...rows.filter((row) => !have.has(row.id))];
    shown = { query: shown.query, page };
  }

  async function loadOrphans(projectId: number) {
    if (isSignedOut()) return;
    const res = await listProjectOrphans(projectId);
    if (!res.ok || project?.id !== projectId) return;
    orphans = res.data.items;
    orphanBytes = res.data.total_bytes;
  }

  $effect(() =>
    startAutoRefresh({
      refresh: async () => {
        if (project) await Promise.all([load(true), loadOrphans(project.id)]);
      },
      isBusy: () => !shown || loadingMore || searchTimer !== null || keyOf(wanted()) !== keyOf(shown.query) || deleting,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.project_id === "number" && event.project_id === project?.id),
    }),
  );

  function clearAll() {
    query = { ...ALL_FILES, sort: query.sort };
    searchInputEl?.focus();
  }

  // ── Keyboard ───────────────────────────────────────────────────

  function onKeydown(e: KeyboardEvent) {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || bare) return;
    if (shortcutsSuppressed() || detail || lightboxAt !== null) return;
    if (e.key === "/") {
      e.preventDefault();
      popover = false;
      searchInputEl?.focus();
    } else if (e.key.toLowerCase() === "f") {
      e.preventDefault();
      popover = true;
    }
  }

  /** Enter or Down in the search box: go to the first match for what is
   *  typed, not for the answer still on screen. */
  async function toFirstRow() {
    const from = document.activeElement;
    if (keyOf(wanted()) !== asked) void load();
    await settled();
    await tick();
    if (document.activeElement !== from) return;
    listEl?.querySelector<HTMLElement>("[data-file-open]")?.focus();
  }

  // ── Opening ────────────────────────────────────────────────────

  let lightboxAt = $state<number | null>(null);
  let lightboxImages = $state<ProjectAttachment[]>([]);
  let detail = $state<ProjectAttachment | null>(null);
  let opener: HTMLElement | null = null;

  const isImage = (file: ProjectAttachment) => viewerKindFor(file) === "image";

  function openFile(file: ProjectAttachment, trigger: HTMLElement) {
    if (!isImage(file)) return openDetails(file, trigger);
    opener = trigger;
    // A copy, so a refresh behind the lightbox can't change its place.
    lightboxImages = items.filter(isImage);
    lightboxAt = lightboxImages.findIndex((image) => image.id === file.id);
  }

  function openDetails(file: ProjectAttachment, trigger: HTMLElement) {
    opener = trigger;
    detail = file;
  }

  function closeViewer(navigated = false) {
    lightboxAt = null;
    detail = null;
    const back = opener;
    opener = null;
    if (!navigated) void tick().then(() => { if (back?.isConnected) back.focus(); });
  }

  function openMenu(file: ProjectAttachment, e: MouseEvent, trigger: HTMLElement) {
    e.preventDefault();
    e.stopPropagation();
    const items: ContextMenuItem[] = [{ label: "Open", icon: Maximize2, action: () => openFile(file, trigger) }];
    if (isImage(file)) items.push({ label: "Details", icon: Info, action: () => openDetails(file, trigger) });
    items.push({ label: "Download", icon: Download, action: () => void downloadAttachment(file.id, file.filename) });
    if (mayDelete(file.uploader_id)) {
      items.push({ label: "Delete", icon: Trash2, action: () => void startDelete(file.id, file.filename, trigger) });
    }
    const box = trigger.getBoundingClientRect();
    const byPointer = e.type === "contextmenu" && e.clientX > 0;
    openContextMenu(byPointer ? e.clientX : box.right, byPointer ? e.clientY : box.bottom, items, trigger);
  }

  // ── Deleting ───────────────────────────────────────────────────

  /** `references` is null while the server counts them. */
  let confirming = $state<{ id: number; filename: string; references: number | null } | null>(null);
  let confirmFrom: HTMLElement | null = null;
  let deleting = $state(false);

  function mayDelete(uploaderId: number | null): boolean {
    // LIF-583: the check fails open on an unknown viewer; a signed-out
    // reader is unknown by definition.
    if (isSignedOut()) return false;
    return canDeleteAttachment({ uploaderId, viewerId, isAdmin, canEdit });
  }

  async function startDelete(id: number, filename: string, trigger: HTMLElement) {
    confirming = { id, filename, references: null };
    confirmFrom = trigger;
    await tick();
    listEl?.querySelector<HTMLElement>("[data-confirm-cancel]")?.focus();
    const res = await getAttachmentLinks(id);
    if (confirming?.id !== id) return;
    if (res.ok) {
      confirming = { id, filename, references: res.data.entities.length };
      return;
    }
    cancelDelete();
    toast(`Couldn't check where ${filename} is used: ${res.error}`, { kind: "error" });
  }

  function cancelDelete() {
    confirming = null;
    if (confirmFrom?.isConnected) confirmFrom.focus();
    confirmFrom = null;
  }

  async function confirmDelete() {
    if (!confirming || confirming.references === null || deleting) return;
    const { id, references } = confirming;
    deleting = true;
    const res = await deleteAttachment(id);
    deleting = false;
    if (!res.ok) {
      cancelDelete();
      toast(`Couldn't delete the file: ${res.error}`, { kind: "error" });
      return;
    }
    confirming = null;
    toast(
      references > 0
        ? `File deleted, along with ${references} reference${references === 1 ? "" : "s"}.`
        : "File deleted.",
      { kind: "success" },
    );
    if (project) await Promise.all([load(true), loadOrphans(project.id)]);
    await tick();
    if (document.activeElement === document.body) listEl?.focus({ preventScroll: true });
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet topbarContent()}
  <FilesTopbar bind:query bind:popover bind:searchInputEl
    totals={shown && !error ? { count: shown.page.total_count, bytes: shown.page.total_bytes } : null}
    uploaders={shown?.page.uploaders ?? []} {bare} onSearchDone={() => void toFirstRow()} />
{/snippet}

{#snippet emptyState(title: string, body: string, action: { label: string; run: () => void } | null = null)}
  <div class="flex flex-col items-center py-16 gap-3 px-6 max-w-[440px] mx-auto text-center" data-testid="files-empty">
    <Mascot src="/LizzyReading.png" nativeW={527} nativeH={674} scale={0.16} />
    <p class="text-heading font-medium text-[var(--text)] max-w-full [overflow-wrap:anywhere]">{title}</p>
    {#if body}<p class="text-body-sm text-[var(--text-muted)] leading-relaxed">{body}</p>{/if}
    {#if action}
      <button
        class="mt-1 text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
               px-3 py-1.5 pointer-coarse:min-h-11 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
        onclick={action.run}
      >
        {action.label}
      </button>
    {/if}
  </div>
{/snippet}

<!-- Inline, not a modal: the row stays in view, so it is clear which file is
     about to go. -->
{#snippet confirm(id: number)}
  {#if confirming?.id === id}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="confirm" role="group" aria-label="Delete {confirming.filename}?"
      onkeydown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); cancelDelete(); } }}>
      <span>{confirming.references === null ? "Checking where it is used..." : deleteConfirmMessage(confirming.references)}</span>
      <button class="danger" disabled={deleting || confirming.references === null} onclick={() => void confirmDelete()}>
        {deleting ? "Deleting..." : "Delete"}
      </button>
      <button data-confirm-cancel disabled={deleting} onclick={cancelDelete}>Cancel</button>
    </div>
  {/if}
{/snippet}

<div class="h-full min-w-0">
  <div class="files-pane h-full overflow-y-auto @container outline-none" tabindex="-1" bind:this={listEl}>
    {#if error}
      <ErrorState title="Couldn't load files" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                 px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => void (project ? load() : loadProject(projectIdentifier))}
        >
          Try again
        </button>
      </ErrorState>
    {:else if !shown}
      {#each Array(6) as _, i (i)}
        <div class="skeleton">
          <Skeleton variant="block" class="w-14 h-[2.625rem] shrink-0" />
          <div class="flex-1 flex flex-col gap-2">
            <Skeleton variant="bar" class="h-3.5 w-full max-w-[280px]" />
            <Skeleton variant="bar" class="h-2.5 w-3/5 max-w-[180px]" />
          </div>
        </div>
      {/each}
    {:else}
      {#if items.length === 0}
        {#if narrowed && empty}
          {@render emptyState(empty.title, shown.query.search ? "Search looks at file names." : "", { label: empty.clear, run: clearAll })}
        {:else}
          {@render emptyState("No files here yet", "Files appear once they are attached to an issue, page or comment in this project.")}
        {/if}
      {:else}
        {#each items as file (file.id)}
          <div class="file-item">
            <FileRow {file} {projectIdentifier} onOpen={openFile} onDetails={openDetails} onMenu={openMenu} />
            {@render confirm(file.id)}
          </div>
        {/each}
        {#if shown.page.has_more}
          <div class="flex justify-center py-4">
            <button
              class="text-body-sm text-[var(--text-muted)] border border-[var(--border)]
                     px-3 py-1.5 pointer-coarse:min-h-11 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
              disabled={loadingMore}
              onclick={() => void loadMore()}
            >
              {loadingMore ? "Loading..." : "Load more"}
            </button>
          </div>
        {/if}
      {/if}

      {#if orphans.length > 0 && !narrowed}
        <section class="cleanup" data-testid="files-cleanup">
          <button class="cleanup-head" aria-expanded={orphansOpen} onclick={() => (orphansOpen = !orphansOpen)}>
            <ChevronDown size={15} class={orphansOpen ? "" : "-rotate-90"} />
            <span class="font-medium text-[var(--text)]">Pending cleanup</span>
            <span class="tabular-nums">{orphans.length} · {formatBytes(orphanBytes)}</span>
          </button>
          {#if orphansOpen}
            <p>
              Uploads by this project's members that were never attached to anything. The server deletes them
              when their time runs out.
            </p>
            {#each orphans as orphan (orphan.id)}
              <div class="orphan">
                <div class="min-w-0 flex-1">
                  <span class="block text-body-sm text-[var(--text)] [overflow-wrap:anywhere]">{orphan.filename}</span>
                  <span class="block">
                    {formatBytes(orphan.size_bytes)}{orphan.uploader ? ` · ${orphan.uploader}` : ""} · {formatSweepCountdown(orphan.seconds_until_sweep)}
                  </span>
                </div>
                {#if mayDelete(orphan.uploader_id)}
                  <button class="orphan-delete" aria-label="Delete {orphan.filename}" title="Delete now"
                    onclick={(e) => void startDelete(orphan.id, orphan.filename, e.currentTarget)}><Trash2 size={15} /></button>
                {/if}
              </div>
              {@render confirm(orphan.id)}
            {/each}
          {/if}
        </section>
      {/if}
    {/if}
  </div>
</div>

{#if lightboxAt !== null && lightboxAt >= 0}
  <ImageLightbox start={lightboxAt} onClose={() => closeViewer()}
    images={lightboxImages.map((file) => ({ src: attachmentUrl(file.id), alt: file.filename, name: file.filename }))} />
{/if}
{#if detail}
  {#key detail.id}<FileDialog file={detail} onClose={closeViewer} />{/key}
{/if}

<style>
  .files-pane { padding-block: 0.35rem 1.5rem; }
  .skeleton { display: flex; align-items: center; gap: 0.9rem; padding: 0.6rem 1.7rem; }
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem 0.5rem;
    padding: 0.1rem 1.7rem 0.75rem 6.1rem;
    color: var(--text-muted);
    font-size: var(--text-caption);
  }
  .confirm button { min-height: 1.9rem; padding-inline: 0.7rem; font-weight: 500; border-radius: 0.375rem; }
  .confirm button:disabled { opacity: 0.55; }
  .confirm .danger { color: var(--error-text); background: var(--error); }
  .cleanup { margin-top: 2rem; padding: 0.5rem 1.7rem 0; color: var(--text-muted); font-size: var(--text-caption); border-top: 1px solid var(--border); }
  .cleanup-head { display: flex; align-items: center; gap: 0.5rem; min-height: 2.25rem; font-size: var(--text-body-sm); }
  .cleanup p { max-width: 35rem; margin: 0.15rem 0 0.5rem; line-height: 1.5; }
  .orphan { display: flex; align-items: center; gap: 0.75rem; padding-block: 0.45rem; }
  .cleanup .confirm { padding-inline: 0; }
  .orphan-delete { display: grid; flex: none; place-items: center; width: 2rem; height: 2rem; border-radius: 0.35rem; }
  @media (hover: hover) {
    .confirm button:not(.danger):hover, .orphan-delete:hover { color: var(--text); background: var(--bg-subtle); }
    .confirm .danger:hover { opacity: 0.9; }
  }
  @media (pointer: coarse) {
    .confirm button, .cleanup-head { min-height: 44px; }
    .orphan-delete { width: 44px; height: 44px; }
  }
  @container (width < 44rem) {
    .skeleton { padding-inline: 1rem; }
    .confirm { padding-inline: 1rem; }
    .cleanup { padding-inline: 1rem; }
  }
</style>
