<script lang="ts">
  // Shared detail view for issues, pages, plans and features.
  //
  // Owns the chrome they share: loading / error states, the click-to-edit
  // title, the live Markdown body, attachments, activity, the comment
  // thread, the outline of a long body, and the topbar (breadcrumb, read-only
  // note, comment count, save state, the "more" menu with copy link, export,
  // the route's own actions and delete).
  //
  // What differs is injected by the route:
  //   - data + save callbacks (the API calls differ)
  //   - `sidebar`     snippet — the issue's properties
  //   - `belowTitle`  snippet — a property strip under the title; it gets a
  //                   function that opens the details drawer, and whether
  //                   the details are docked (show the strip only when not)
  //   - `metaFooter`  snippet — anything to close the main column with
  //
  // The body is always a live editor for people who can edit, and "E" puts
  // the caret in it.

  import Comments from "./Comments.svelte";
  import QuoteSelectionToolbar from "./QuoteSelectionToolbar.svelte";
  import EditableMarkdown from "./EditableMarkdown.svelte";
  import AttachmentSection from "./AttachmentSection.svelte";
  import { fileCountLabel } from "./attachments/fileIndex";
  import InlineTitle from "./InlineTitle.svelte";
  import DeleteMenu, { type MenuItem } from "./DeleteMenu.svelte";
  import ActivityTimeline from "./ActivityTimeline.svelte";
  import ErrorState from "./ErrorState.svelte";
  import Skeleton from "./Skeleton.svelte";
  import TimeAgo from "./TimeAgo.svelte";
  import Breadcrumbs, { type Crumb } from "./Breadcrumbs.svelte";
  import SignInButton from "./SignInButton.svelte";
  import { isSignedOut } from "./signedOut";
  import { Check, Download, Link2, ListTree, MessageSquare, PanelRight, Paperclip, X } from "lucide-svelte";
  import { getContext, type Snippet } from "svelte";
  import type { Activity, AuthUser, Comment } from "./api";
  import type { BodySaveResult } from "./editor/bodySync";
  import { isTypingContext } from "./shortcuts";
  import { peekState } from "./issues/peek.svelte"; // LIF-248
  import { contextMenuState } from "./contextMenuState.svelte"; // LIF-248
  import { copyToClipboard } from "./clipboard";
  import { outlineOf, tableOfContents } from "./detail/outline";
  import type { PaletteAction, PaletteContext } from "./palette";

  let {
    navigate,
    loading = false,
    error = "",
    onRetry,
    deleteNounLabel = "page",
    identifier,
    backRoute,
    backLabel,
    // LIF-286: the full breadcrumb trail (e.g. PROJ › Issues › LIF-42).
    breadcrumbSegments,
    editable = true,
    // LIF-234: commenting is Viewer-gated server-side, so a viewer who can't
    // edit can still comment. Defaults to `editable`.
    canComment,
    // Shown as a "Read-only" badge in the topbar, with this as its tooltip.
    readOnlyNote = null,
    // Title
    title,
    titleSize = "md",
    titleIcon,
    onSaveTitle,
    // Body
    body,
    // The body's write sequence and record id, for conflict-checked saves
    // (see EditableMarkdown).
    bodySeq = null,
    bodyDocId = null,
    bodyNoun = "This text",
    bodyPlaceholder = undefined,
    bodyEmptyReadText = "Nothing here yet",
    bodyProseMinHeight = "120px",
    onSaveBody,
    autofocusWhenEmpty = false,
    // Save state (route-owned): epoch ms of the last save, or null.
    saving = false,
    savedAt = null,
    // Export (optional): listed in the "more" menu.
    onExport,
    exportError = "",
    // Delete (optional): listed in the "more" menu. Deletes that can be
    // undone from their toast skip the confirm step.
    deleteNoun,
    deleteLabel = "",
    deleteConfirmBody,
    deleteUndoable = false,
    onDelete,
    // LIF-488: the route's own actions, listed above Delete.
    menuItems = [],
    // Comments (optional)
    comments,
    onNewComment,
    decisionsOnly = false,
    onFilterDecisions,
    currentUser = null,
    onUpdateComment,
    onDeleteComment,
    hasOlderComments = false,
    loadingOlderComments = false,
    onLoadOlderComments,
    // Route-scoped identity of whatever owns this thread, so the deep-link
    // walk in Comments cannot carry state across a navigation.
    commentParentKey = "",
    // LIF-263: project id for @mention candidates. Null for workspace pages.
    mentionProjectId = null,
    // Activity timeline (optional — LIF-157).
    activity,
    // LIF-159: route-specific palette actions.
    paletteActions = [],
    // Pages keep their prose measure and outline. Issues and pages open
    // properties on demand, while plans and features dock them by default.
    layout = "two-column",
    outline = false,
    sidebar,
    belowTitle,
    metaFooter,
    // LIF-177: replaces the EditableMarkdown body (PlanDetail's step tree).
    bodyContent,
    // Extra content after the breadcrumb (e.g. a feature's status).
    breadcrumbExtra,
    // LIF-262: link uploads to this entity and list its attachments.
    attachEntity = null,
    // Whether the properties sidebar sits beside the content (true) or is a
    // drawer (false). Decided by the width this view actually gets, so an
    // open app sidebar on a tablet folds it like a phone does. Read-only for
    // the route: bind it to follow along.
    detailsDocked = $bindable(true),
    // The drawer's open state, so a route's shortcut can open it.
    detailsOpen = $bindable(false),
  }: {
    navigate: (path: string) => void;
    loading?: boolean;
    error?: string;
    /** Re-run the route's load. If omitted, the error state hard-reloads. */
    onRetry?: () => void;
    /** Singular noun for the error title, e.g. "issue" / "page" / "plan". */
    deleteNounLabel?: string;
    identifier: string;
    backRoute: string;
    backLabel: string;
    breadcrumbSegments?: Crumb[];
    editable?: boolean;
    canComment?: boolean;
    readOnlyNote?: string | null;
    title: string;
    titleSize?: "md" | "lg";
    titleIcon?: Snippet;
    onSaveTitle: (next: string) => Promise<void> | void;
    body: string;
    bodySeq?: number | null;
    bodyDocId?: number | null;
    bodyNoun?: string;
    bodyPlaceholder?: string;
    bodyEmptyReadText?: string;
    bodyProseMinHeight?: string;
    /** Required unless `bodyContent` replaces the body. */
    onSaveBody?: (
      next: string,
      expectedSeq: number | null,
      docId: number | null,
    ) => Promise<BodySaveResult>;
    autofocusWhenEmpty?: boolean;
    saving?: boolean;
    savedAt?: number | null;
    onExport?: () => Promise<void> | void;
    exportError?: string;
    deleteNoun?: string;
    deleteLabel?: string;
    deleteConfirmBody?: string;
    deleteUndoable?: boolean;
    onDelete?: () => Promise<boolean>;
    menuItems?: MenuItem[];
    comments?: Comment[];
    onNewComment?: (content: string, kind?: "comment" | "decision") => Promise<Comment | null>;
    decisionsOnly?: boolean;
    onFilterDecisions?: (enabled: boolean) => void;
    currentUser?: AuthUser | null;
    onUpdateComment?: (id: number, content: string) => Promise<Comment | null>;
    onDeleteComment?: (id: number) => Promise<boolean>;
    hasOlderComments?: boolean;
    loadingOlderComments?: boolean;
    onLoadOlderComments?: (() => void) | undefined;
    commentParentKey?: string;
    mentionProjectId?: number | null;
    activity?: Activity[];
    paletteActions?: PaletteAction[];
    layout?: "two-column" | "issue" | "wide";
    /** Show the body's outline (wide layout). */
    outline?: boolean;
    sidebar?: Snippet;
    /** Gets a function that opens the details drawer, and whether the
     *  details are docked (a strip that opens the drawer is then redundant). */
    belowTitle?: Snippet<[() => void, boolean]>;
    metaFooter?: Snippet;
    breadcrumbExtra?: Snippet;
    bodyContent?: Snippet;
    attachEntity?: { entity_type: "issue" | "page"; entity_id: number } | null;
    detailsDocked?: boolean;
    detailsOpen?: boolean;
  } = $props();

  // ── Host width ─────────────────────────────────────────────────────
  // The view's own width, not the viewport's: the app sidebar takes 260px
  // of a tablet, which left the issue's main column about 320px wide beside
  // a docked properties column. 0 until measured; the viewport stands in.
  let hostWidth = $state(0);
  const DOCK_AT = 720; // main column keeps at least ~480px beside the aside
  const WIDE_ASIDE_AT = 1100;
  const OUTLINE_AT = 1000; // the reading column keeps its measure
  const measured = $derived(
    hostWidth || (typeof window === "undefined" ? 1280 : window.innerWidth),
  );
  const reading = $derived(layout !== "two-column");
  const docked = $derived(measured >= (reading ? 920 : DOCK_AT));
    detailsDocked = docked;
  $effect(() => {
    // Widening past the fold puts the drawer's contents back in place; it
    // must not spring open again on the next narrowing.
    if (docked && !reading) detailsOpen = false;
  });

  const commentsEnabled = $derived(canComment ?? editable);

  let filesOpen = $state(false);
  let fileCount = $state(0);
  // Include edits arriving through live refresh as well as local saves.
  // Use stable values: refreshing an unchanged thread should cost no file read.
  const attachmentRevision = $derived(attachEntity
    ? JSON.stringify([bodySeq, comments?.map((c) => [c.id, c.updated_at, c.content.match(/\/api\/attachments\/\d+/g)])])
    : "");

  // Comments already show in the thread, so their create and edit entries
  // would only repeat them in the history. Deletions stay: the thread can't
  // show what is gone.
  const history = $derived(
    (activity ?? []).filter(
      (a) => !(a.entity_type === "comment" && (a.action === "create" || a.action === "update")),
    ),
  );

  const commentCount = $derived(comments?.length ?? 0);

  const topbarCtx = getContext<{
    set: (s: Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbar);
    return () => topbarCtx?.set(undefined);
  });

  function copyLink() {
    void copyToClipboard(location.href.replace(/#comment-\d+$/, ""), { label: "link" });
  }

  // The "more" menu: copy and export for everyone, then the route's actions.
  const allMenuItems = $derived<MenuItem[]>([
    { label: "Copy link", icon: Link2, run: copyLink },
    ...(onExport ? [{ label: "Export as Markdown", icon: Download, run: () => void onExport?.() }] : []),
    ...(editable ? menuItems : []),
  ]);

  // LIF-159: palette actions — the route's specialized ones plus the shared
  // ones every document supports.
  const paletteCtx = getContext<PaletteContext | undefined>("lific:palette");

  $effect(() => {
    if (loading || error) {
      paletteCtx?.set(undefined);
      return;
    }
    const noun = deleteNoun ?? "document";
    const editActions: PaletteAction[] = editable
      ? [
          {
            id: "rename",
            title: `Rename ${noun}…`,
            hint: title,
            prompt: {
              placeholder: `New ${noun} title`,
              initial: title,
              submit: (v) => void onSaveTitle(v),
            },
          },
          ...(bodyContent
            ? []
            : [{ id: "edit-body", title: "Edit description", run: () => bodyRef?.focus() }]),
        ]
      : [];
    const commentActions: PaletteAction[] =
      commentsEnabled && onNewComment
        ? [{ id: "add-comment", title: "Add comment", run: () => commentsRef?.focusComposer() }]
        : [];
    const shared: PaletteAction[] = [
      { id: "copy-link", title: `Copy link to this ${noun}`, run: copyLink },
      ...(onExport ? [{ id: "export", title: "Export as Markdown", run: () => void onExport?.() }] : []),
    ];
    // Route-specific actions (status/priority/…) are edit affordances.
    const routeActions = editable ? paletteActions : [];
    paletteCtx?.set([...routeActions, ...editActions, ...commentActions, ...shared]);
    return () => paletteCtx?.set(undefined);
  });

  let bodyRef = $state<EditableMarkdown | null>(null);
  let scrollEl = $state<HTMLElement | null>(null);

  // LIF-111 — refs for the quote-in-comment selection helper.
  let contentEl = $state<HTMLElement | null>(null);
  let commentsRef = $state<Comments | null>(null);

  // Plans and features always show the sidebar when there is room.
  let propsOpen = $derived(detailsOpen && (reading || !docked));
  let sheetOpen = $derived(propsOpen && !docked);
  let drawerEl = $state<HTMLElement | null>(null);
  let drawerReturn: HTMLElement | null = null;
  let detailsTrigger = $state<HTMLButtonElement | null>(null);
  function openDetails() {
    if (!reading && docked) return;
    if (!detailsOpen) drawerReturn = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    detailsOpen = true;
  }
  function closeDetails() {
    detailsOpen = false;
  }

  $effect(() => {
    identifier; // track
    detailsOpen = false;
    filesOpen = false;
    fileCount = 0;
    pendingHeading = null;
  });

  // Focus moves into the drawer when it opens and back to what opened it
  // when it closes, so a keyboard or switch user is never left behind it.
  let wasOpen = false;
  $effect(() => {
    const open = propsOpen;
    if (open && !wasOpen) {
      if (!drawerReturn && document.activeElement instanceof HTMLElement) drawerReturn = document.activeElement;
      if (drawerEl) drawerEl.scrollTop = 0;
      requestAnimationFrame(() => {
        if (drawerEl && propsOpen && !drawerEl.contains(document.activeElement)) {
          drawerEl.querySelector<HTMLElement>("[data-drawer-close]")?.focus({ preventScroll: true });
        }
      });
    } else if (!open && wasOpen) {
      const back = drawerReturn;
      drawerReturn = null;
      // Making the drawer inert may already have dropped focus to the body.
      const lost = document.activeElement === document.body || !!drawerEl?.contains(document.activeElement);
      if (lost) (back?.isConnected && back !== document.body ? back : detailsTrigger)?.focus({ preventScroll: true });
    }
    wasOpen = open;
  });

  function keepSheetFocus(event: KeyboardEvent) {
    if (event.key !== "Tab" || !sheetOpen || !drawerEl || event.defaultPrevented) return;
    const controls = [...drawerEl.querySelectorAll<HTMLElement>(
      'a[href],button:enabled,input:enabled,textarea:enabled,select:enabled,[tabindex="0"]',
    )].filter((el) => el.tabIndex >= 0 && el.getClientRects().length);
    const first = controls[0], last = controls.at(-1);
    if (event.target === (event.shiftKey ? first : last)) {
      event.preventDefault();
      (event.shiftKey ? last : first)?.focus();
    }
  }

  // Auto-enter edit on an empty body, once per document.
  let autofocusedFor = $state<string | null>(null);
  $effect(() => {
    if (
      autofocusWhenEmpty &&
      !matchMedia("(pointer: coarse)").matches &&
      editable &&
      !loading &&
      !error &&
      identifier &&
      autofocusedFor !== identifier &&
      !body.trim()
    ) {
      autofocusedFor = identifier;
      requestAnimationFrame(() => bodyRef?.focus());
    }
  });

  // ── Outline ────────────────────────────────────────────────────────
  const toc = $derived(outline && !bodyContent ? tableOfContents(outlineOf(body)) : []);
  let activeHeading = $state<number | null>(null);
  let pendingHeading = $state<number | null>(null);
  let spyFrame = 0;

  function spy() {
    if (spyFrame || toc.length === 0) return;
    spyFrame = requestAnimationFrame(() => {
      spyFrame = 0;
      const tops = bodyRef?.headingTops() ?? [];
      const limit = (scrollEl?.getBoundingClientRect().top ?? 0) + 96;
      let current: number | null = null;
      for (const h of toc) {
        const top = tops[h.index];
        if (top !== undefined && top <= limit) current = h.index;
      }
      activeHeading = current ?? toc[0]?.index ?? null;
    });
  }

  $effect(() => {
    toc;
    spy();
  });

  // The outline appears as soon as the text arrives. A click can beat
  // the lazy editor import. headingTops reads its reactive handle, so the
  // request runs once the editor can measure lines on this document.
  $effect(() => {
    const index = pendingHeading;
    if (index === null) return;
    const top = bodyRef?.headingTops()[index];
    if (top === undefined || !scrollEl) return;
    const offset = top - scrollEl.getBoundingClientRect().top - 24;
    scrollEl.scrollBy({ top: offset, behavior: "smooth" });
    activeHeading = index;
    pendingHeading = null;
  });

  function handleKeydown(e: KeyboardEvent) {
    // LIF-248: the peek panel and the context menu own the keyboard.
    if (peekState.open || contextMenuState.open || filesOpen || e.defaultPrevented) return;
    if (sheetOpen && e.key !== "Escape") return;
    const inField = isTypingContext();
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;

    // "E" puts the caret in the body from anywhere outside a field.
    if ((e.key === "e" || e.key === "E") && plain) {
      if (inField || !editable || bodyContent) return;
      e.preventDefault();
      bodyRef?.focus();
      return;
    }

    // "C" goes to the comment box.
    if ((e.key === "c" || e.key === "C") && plain && !e.shiftKey) {
      if (inField || !commentsEnabled || !onNewComment) return;
      e.preventDefault();
      commentsRef?.focusComposer();
      return;
    }

    // Esc backs out to the list, unless a field or a panel has it.
    if (e.key === "Escape") {
      if (inField || e.defaultPrevented) return;
      if (propsOpen) {
        e.preventDefault();
        closeDetails();
        return;
      }
      e.preventDefault();
      navigate(backRoute);
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<!-- The host measures the width this view gets (see `docked`). No CSS
     containment: fixed-position popovers inside must stay viewport-relative. -->
<div class="h-full" bind:clientWidth={hostWidth}>
{#if loading}
  <!-- LIF-246: skeletons match the layout the document renders into, so
       nothing reflows once data lands. -->
  <div class="h-full flex flex-col">
    <div class="flex-1 overflow-y-auto">
      <div class="flex gap-0 min-h-full">
        <div
          class="flex-1 min-w-0 {layout === 'wide'
            ? 'doc-row px-4 py-6 sm:px-10 sm:py-8'
            : reading ? 'issue-measure' : 'px-4 py-5 sm:px-8 sm:py-6'}"
        >
          <div class={layout === "wide" ? "doc-measure" : ""}>
            <Skeleton variant="bar" class="h-7 w-2/3 mb-6" />
            <div class="flex flex-col gap-2.5 max-w-[640px]">
              <Skeleton variant="bar" class="h-3.5 w-full" />
              <Skeleton variant="bar" class="h-3.5 w-full" />
              <Skeleton variant="bar" class="h-3.5 w-5/6" />
              <Skeleton variant="bar" class="h-3.5 w-full mt-2" />
              <Skeleton variant="bar" class="h-3.5 w-3/4" />
            </div>
          </div>
        </div>
        {#if !reading && docked}
          <aside class="{measured >= WIDE_ASIDE_AT ? 'w-[280px]' : 'w-[240px]'} shrink-0 py-6 px-5 flex flex-col gap-5 border-l border-[var(--border)]">
            {#each [0, 1, 2, 3] as i (i)}
              <div class="flex flex-col gap-1.5">
                <Skeleton variant="bar" class="h-2.5 w-14" />
                <Skeleton variant="bar" class="h-3.5 w-24" />
              </div>
            {/each}
          </aside>
        {/if}
      </div>
    </div>
  </div>
{:else if error}
  <ErrorState title={`Couldn't load this ${deleteNounLabel}`} message={error}>
    <button
      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => (onRetry ? onRetry() : location.reload())}
    >
      Try again
    </button>
    <button
      class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => navigate(backRoute)}
    >
      Back to {backLabel.toLowerCase()}
    </button>
  </ErrorState>
{:else}
  <div class="h-full flex" data-document={deleteNounLabel}>
    <div class="flex-1 min-w-0 overflow-y-auto" bind:this={scrollEl} onscroll={spy} inert={reading && sheetOpen}>
      {#if layout === "issue"}
        <div bind:this={contentEl} class="issue-measure">
          {@render mainColumn()}
        </div>
      {:else if layout === "two-column"}
        <div class="flex gap-0 min-h-full">
          <div bind:this={contentEl} class="flex-1 min-w-0 px-4 py-5 sm:px-8 sm:py-6">
            {@render mainColumn()}
          </div>
          {#if sidebar}
            {#if propsOpen}
              <button
                class="fixed inset-0 z-40 bg-black/40 backdrop-blur-[1px] cursor-default"
                aria-label="Close details"
                tabindex="-1"
                onclick={closeDetails}
              ></button>
            {/if}
            <!-- Metadata sidebar: docked beside the content when the view is
                 wide enough, otherwise an off-canvas drawer (LIF-226). A
                 closed drawer is inert, so Tab never walks into it. -->
            <aside
              bind:this={drawerEl}
              class="shrink-0 border-l border-[var(--border)] bg-[var(--bg)] px-5
                     {docked
                ? `${measured >= WIDE_ASIDE_AT ? 'w-[280px]' : 'w-[240px]'} py-5`
                : `details-drawer fixed inset-y-0 right-0 z-50 overflow-y-auto overscroll-contain ${propsOpen ? 'translate-x-0 shadow-2xl' : 'translate-x-full'}`}"
              aria-label="Details"
              role={docked ? undefined : "dialog"}
              aria-modal={docked ? undefined : propsOpen}
              inert={!docked && !propsOpen}
            >
              {#if !docked}
                <!-- Sticky, so a long drawer can always be closed. -->
                <div class="sticky top-0 z-10 flex justify-end -mx-5 px-5 pb-1 mb-1 bg-[var(--bg)]">
                  <button
                    class="size-10 -mr-2 grid place-items-center rounded-md text-[var(--text-muted)]
                           hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
                    aria-label="Close details"
                    data-drawer-close
                    onclick={closeDetails}
                  >
                    <X size={18} />
                  </button>
                </div>
              {/if}
              {@render sidebar()}
            </aside>
          {/if}
        </div>
      {:else}
        <div class="doc-row px-4 py-6 sm:px-10 sm:py-8 flex gap-12 justify-center">
          <div class="doc-column flex-1 min-w-0">
            <div bind:this={contentEl} class="doc-measure">
              {@render mainColumn()}
            </div>
          </div>
          {#if toc.length && measured >= OUTLINE_AT && !propsOpen}
            <nav class="w-[220px] shrink-0" aria-label="On this page">
              <div class="sticky top-2">
                {@render outlineList()}
              </div>
            </nav>
          {/if}
        </div>
      {/if}
    </div>
    {#if reading && sidebar}
      {#if sheetOpen}
        <button type="button" aria-label="Dismiss details" tabindex="-1"
          class="fixed inset-0 z-[70] bg-black/45" onclick={closeDetails}></button>
      {/if}
      <!-- Keep the fields mounted: the issue summary also uses the links
           loaded here, and opening properties must leave the editor intact. -->
      <aside
        bind:this={drawerEl}
        class="reading-details"
        class:reading-sheet={!docked}
        hidden={!propsOpen}
        role={docked ? undefined : "dialog"}
        aria-modal={sheetOpen ? true : undefined}
        aria-label="Details"
        id="document-details"
        onkeydown={keepSheetFocus}
      >
        <header>
          <h2>Details</h2>
          <button type="button" data-drawer-close aria-label="Close details" onclick={closeDetails}>
            <X size={17} />
          </button>
        </header>
        <div class="reading-fields">
          {#if !editable && readOnlyNote}
            <p class="mb-3 text-body-sm text-[var(--text-muted)]">{readOnlyNote}</p>
          {/if}
          {@render sidebar()}
        </div>
      </aside>
    {/if}
  </div>

  <QuoteSelectionToolbar
    container={contentEl}
    canQuote={commentsEnabled && !!onNewComment}
    onQuote={(t) => commentsRef?.insertQuote(t)}
  />
{/if}
</div>

{#snippet outlineList()}
  <p class="flex items-center gap-1.5 mb-2 text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)]">
    <ListTree size={12} /> On this page
  </p>
  {@const top = Math.min(...toc.map((h) => h.level))}
  <ol class="m-0 p-0 list-none border-l border-[var(--border)]">
    {#each toc as h (h.index)}
      <li>
        <button
          type="button"
          class="outline-item {activeHeading === h.index ? 'outline-item-on' : ''}"
          style:padding-left="{0.75 + (h.level - top) * 0.75}rem"
          aria-current={activeHeading === h.index ? "location" : undefined}
          onclick={() => (pendingHeading = h.index)}
        >
          {h.text}
        </button>
      </li>
    {/each}
  </ol>
{/snippet}

{#snippet mainColumn()}
  {#if titleIcon}
    <div class="flex items-start gap-3">
      {@render titleIcon()}
      <div class="flex-1 min-w-0 [overflow-wrap:anywhere]">
        <InlineTitle value={title} {editable} size={titleSize} onSave={onSaveTitle} />
      </div>
    </div>
  {:else}
    <InlineTitle value={title} {editable} size={reading ? "document" : titleSize} onSave={onSaveTitle} />
  {/if}

  {#if belowTitle}{@render belowTitle(openDetails, docked)}{/if}

  {#if toc.length && (measured < OUTLINE_AT || propsOpen)}
    <!-- A narrow view folds the outline into the top of the page. -->
    <details class="mb-5 rounded-lg border border-[var(--border)] bg-[var(--surface)] px-3 py-2 group">
      <summary class="cursor-pointer list-none flex items-center gap-2 text-caption font-medium text-[var(--text-muted)]">
        <ListTree size={13} /> On this page
        <span class="text-micro text-[var(--text-faint)] tabular-nums">{toc.length}</span>
      </summary>
      <div class="mt-2">
        <ol class="m-0 p-0 list-none border-l border-[var(--border)]">
          {#each toc as h (h.index)}
            <li>
              <button
                type="button"
                class="outline-item"
                style:padding-left="{0.75 + (h.level - Math.min(...toc.map((x) => x.level))) * 0.75}rem"
                onclick={() => (pendingHeading = h.index)}
              >
                {h.text}
              </button>
            </li>
          {/each}
        </ol>
      </div>
    </details>
  {/if}

  {#if bodyContent}
    {@render bodyContent()}
  {:else}
    {#key identifier}
      <EditableMarkdown
        bind:this={bodyRef}
        value={body}
        seq={bodySeq}
        docId={bodyDocId}
        noun={bodyNoun}
        {editable}
        placeholder={bodyPlaceholder}
        emptyReadText={bodyEmptyReadText}
        proseMinHeight={bodyProseMinHeight}
        onSave={onSaveBody ?? (async () => ({ ok: false, error: "This body can't be saved here" }))}
        attachTo={attachEntity}
        onQuote={commentsEnabled && onNewComment ? (t) => commentsRef?.insertQuote(t) : undefined}
      />
    {/key}
  {/if}

  {#if attachEntity}
    <AttachmentSection
      entityType={attachEntity.entity_type}
      entityId={attachEntity.entity_id}
      {identifier}
      {body}
      bind:count={fileCount}
      bind:open={filesOpen}
      onJumpComment={(id) => commentsRef?.jumpToComment(id)}
      refreshKey={attachmentRevision}
      onInsert={editable && !bodyContent ? (snippet) => bodyRef?.insertMarkdown(snippet) : undefined}
    />
  {/if}

  {#if onNewComment && comments}
    <div id="detail-comments" class="scroll-mt-4">
      <Comments
        bind:this={commentsRef}
        {comments}
        {currentUser}
        editable={commentsEnabled}
        {decisionsOnly}
        {onFilterDecisions}
        activity={history}
        onSubmit={onNewComment}
        onUpdate={onUpdateComment}
        onDelete={onDeleteComment}
        projectId={mentionProjectId}
        hasOlder={hasOlderComments}
        loadingOlder={loadingOlderComments}
        onLoadOlder={onLoadOlderComments}
        parentKey={commentParentKey}
      />
    </div>
  {:else if history.length > 0}
    <ActivityTimeline items={history} />
  {/if}

  {#if metaFooter}{@render metaFooter()}{/if}
{/snippet}

{#snippet topbar()}
  {#if !loading && !error}
    <div class="flex flex-wrap sm:flex-nowrap items-center gap-y-1 gap-x-2 sm:gap-3 px-3 sm:px-6 py-2 w-full"
      class:reading-toolbar={reading}
      class:compact-actions={reading && (measured < 370 || (isSignedOut() && measured < 620))}>
      <div class="flex items-center gap-1.5 min-w-0" class:reading-trail={reading}>
        {#if breadcrumbSegments}
          <Breadcrumbs segments={breadcrumbSegments} />
        {:else}
          <span class="text-body-sm font-mono text-[var(--text-muted)] truncate">
            {identifier}
          </span>
        {/if}
        {#if breadcrumbExtra}{@render breadcrumbExtra()}{/if}
        {#if !editable && readOnlyNote && (!reading || measured >= (isSignedOut() ? 620 : 480))}
          <span
            class="shrink-0 text-micro font-medium px-1.5 py-0.5 rounded-full text-[var(--text-muted)] bg-[var(--bg-subtle)]"
            title={readOnlyNote}
          >
            Read-only
          </span>
        {/if}
      </div>

      <div class="ml-auto flex items-center gap-1 sm:gap-2 shrink-0">
        {#if exportError}
          <span class="hidden sm:inline text-caption text-[var(--error)]" role="alert">{exportError}</span>
        {/if}

        <span class="hidden sm:inline-flex items-center gap-1 text-caption text-[var(--text-faint)]" aria-live="polite">
          {#if saving}
            <span class="animate-pulse">Saving…</span>
          {:else if savedAt}
            <Check size={12} class="text-[var(--success)]" />
            Saved <TimeAgo date={new Date(savedAt)} />
          {/if}
        </span>

        {#if onNewComment && comments && commentCount > 0}
          <button
            type="button"
            class="touch-target h-7 px-2 inline-flex items-center gap-1.5 rounded-md text-caption tabular-nums
                   text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
            title="Go to comments"
            aria-label="{commentCount} {commentCount === 1 ? 'comment' : 'comments'}, go to them"
            onclick={() => commentsRef?.showThread()}
          >
            <MessageSquare size={14} />
            {commentCount}{hasOlderComments ? "+" : ""}
          </button>
        {/if}

        {#if attachEntity && fileCount !== 0}
          <button
            type="button"
            class="doc-action"
            data-document-files
            title={fileCount < 0 ? "Retry loading files" : "Files in this document and its comments"}
            aria-label={fileCount < 0 ? "Retry loading files" : fileCountLabel(fileCount)}
            aria-haspopup="dialog"
            aria-expanded={filesOpen}
            onclick={() => (filesOpen = true)}
          >
            <Paperclip size={15} />
            {#if fileCount > 0}
              <span>{fileCount}<span class="action-word">{fileCount === 1 ? " file" : " files"}</span></span>
            {:else}
              Files
            {/if}
          </button>
        {/if}
        {#if reading && sidebar}
          <button
            type="button"
            class="doc-action"
            bind:this={detailsTrigger}
            aria-label={propsOpen ? "Hide details" : "Show details"}
            aria-expanded={propsOpen}
            aria-controls="document-details"
            onclick={() => propsOpen ? closeDetails() : openDetails()}
          >
            <PanelRight size={16} /><span class="action-word">Details</span>
          </button>
        {/if}

        {#if isSignedOut()}
          <!-- LIF-583: a signed-out reader's way to the edit controls. -->
          <SignInButton />
        {/if}

        <DeleteMenu
          noun={deleteNoun ?? deleteNounLabel}
          label={deleteLabel}
          confirmBody={deleteConfirmBody}
          confirm={!deleteUndoable}
          onDelete={onDelete && deleteNoun && editable ? onDelete : undefined}
          items={allMenuItems}
          align="right"
        />

        {#if !reading && sidebar && !docked}
          <button
            class="size-9 grid place-items-center rounded-md
                   text-[var(--text-muted)] hover:text-[var(--text)]
                   hover:bg-[var(--bg-subtle)] transition-colors"
            aria-label="Show details"
            aria-expanded={propsOpen}
            onclick={openDetails}
          >
            <PanelRight size={16} />
          </button>
        {/if}
      </div>
    </div>
  {/if}
{/snippet}

<style>
  .reading-toolbar {
    min-height: 3rem;
    padding-block: 0.25rem;
    flex-wrap: nowrap;
    gap: 0.375rem;
  }
  .reading-trail { flex: 1; }
  .doc-action, .reading-details header button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    column-gap: 0.4rem;
    min-height: 2.25rem;
    min-width: 2.25rem;
    padding-inline: 0.5rem;
    border-radius: 0.375rem;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .doc-action[aria-expanded="true"] {
    color: var(--accent);
    background: var(--accent-subtle);
  }
  @media (hover: hover) {
    .doc-action:hover, .reading-details header button:hover {
      color: var(--text);
      background: var(--surface);
    }
  }
  @media (pointer: coarse) {
    .doc-action, .reading-details header button { min-height: 2.75rem; min-width: 2.75rem; }
  }
  @media (max-width: 639px) {
    .reading-toolbar { padding: 0 0.5rem 0 1rem; min-height: 2.75rem; }
    .doc-action { padding-inline: 0.375rem; }
    .reading-trail :global([aria-current="page"] span) { max-width: 100%; }
    .compact-actions :global([data-sign-in]) { padding-inline: 0.5rem; white-space: nowrap; }
    .compact-actions :global([data-sign-in] svg) { display: none; }
  }
  .compact-actions .action-word { display: none; }
  @media (max-width: 359px) {
    .compact-actions { padding-inline: 0.75rem 0.5rem; gap: 0.125rem; }
    .compact-actions .doc-action { padding-inline: 0.25rem; min-width: 40px; }
    .compact-actions :global([title="Go to comments"]) { padding-inline: 0.25rem; }
  }
  .issue-measure {
    width: 100%;
    max-width: 55.875rem;
    margin-inline: auto;
    padding: 1rem 1rem 3rem;
  }
  @media (min-width: 640px) {
    .issue-measure { padding: 1.75rem 2rem 4rem; }
  }
  .reading-details {
    flex: 0 0 18.875rem;
    min-width: 0;
    scroll-padding-block: 3.75rem 1rem;
    overflow-y: auto;
    overscroll-behavior: contain;
    border-left: 1px solid var(--border);
    background: color-mix(in srgb, var(--bg) 60%, var(--bg-subtle));
  }
  .reading-details[hidden] { display: none; }
  .reading-details header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    position: sticky;
    top: 0;
    z-index: 10;
    padding: 0.375rem 0.75rem 0.375rem 1.25rem;
    background: var(--chrome);
    border-bottom: 1px solid var(--border);
  }
  .reading-details h2 { font-size: var(--text-body); font-weight: 600; }
  .reading-fields { padding: 1.125rem 1.25rem 2rem; }
  .reading-sheet {
    position: fixed;
    z-index: 75;
    inset: auto 0 0;
    width: min(100%, 32rem);
    max-height: 88dvh;
    margin-inline: auto;
    background: var(--chrome);
    border: 1px solid var(--border);
    border-radius: 1.125rem 1.125rem 0 0;
    padding-bottom: env(safe-area-inset-bottom);
    box-shadow: 0 -6px 40px rgb(0 0 0 / 0.18);
  }
  .reading-sheet h2 {
    font: 570 var(--text-heading) var(--font-display);
    letter-spacing: -0.02em;
  }

  /* The drawer leaves a strip of the page visible to tap away on, keeps
     clear of notches and the home indicator, and slides on transform only. */
  .details-drawer {
    width: min(20rem, calc(100vw - 2.5rem));
    padding-top: max(0.75rem, env(safe-area-inset-top));
    padding-bottom: max(1.25rem, env(safe-area-inset-bottom));
    padding-right: max(1.25rem, env(safe-area-inset-right));
    transition: transform 200ms var(--ease-out-expo);
  }
  .details-drawer > :first-child {
    padding-top: max(0.75rem, env(safe-area-inset-top));
    margin-top: calc(-1 * max(0.75rem, env(safe-area-inset-top)));
  }
  @media (prefers-reduced-motion: reduce) {
    .details-drawer {
      transition: none;
    }
  }

  .outline-item {
    display: block;
    width: 100%;
    text-align: left;
    overflow-wrap: anywhere;
    margin-left: -1px;
    padding-top: 0.25rem;
    padding-bottom: 0.25rem;
    padding-right: 0.5rem;
    border-left: 2px solid transparent;
    font-size: var(--text-caption);
    line-height: 1.35;
    color: var(--text-muted);
    transition: color 120ms, border-color 120ms;
  }
  @media (hover: hover) {
    .outline-item:hover {
      color: var(--text);
    }
  }
  .outline-item-on {
    color: var(--accent);
    border-left-color: var(--accent);
  }
  details[open] summary {
    color: var(--text);
  }

  /* The wide (page) layout keeps prose at a reading measure of 75ch of the
     body text, while tables, code blocks and diagrams may run wider, up to
     the outline. The prose sits centered in the column; the wide blocks start
     at its left edge and use the room to its right (GitHub #109).
     Registered as a length so the `ch` value resolves where it is declared
     and keeps that size in headings and code, whose fonts differ. */
  @property --doc-measure {
    syntax: "<length>";
    inherits: true;
    initial-value: 0px;
  }
  .doc-row {
    /* 75ch of the 0.875rem body text, declared on a 1rem element. */
    --doc-measure: calc(75ch * 0.875);
  }
  .doc-column {
    max-width: calc(var(--doc-measure) * 2);
  }
  .doc-measure {
    padding-left: max(0px, calc((100% - var(--doc-measure)) / 2));
  }
  .doc-measure > :global(:not(.em-live, .em-rendered)),
  .doc-measure :global(.md-editor__footer),
  .doc-measure :global(.em-live .cm-line:not(.cm-md-codeblock)),
  .doc-measure :global(.prose > :not(table, pre, .code-block-wrapper, .mermaid-block)) {
    max-width: var(--doc-measure);
  }
</style>
