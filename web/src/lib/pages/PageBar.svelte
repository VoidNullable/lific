<script lang="ts">
  import { getContext, tick, type Snippet } from "svelte";
  import { ChevronLeft, ChevronRight, Ellipsis, Inbox, Lock, MessageSquare, Search, Settings, Trash2 } from "lucide-svelte";
  import type { Comment, Project } from "../api";
  import type { Crumb } from "../Breadcrumbs.svelte";
  import type { MenuItem } from "../DeleteMenu.svelte";
  import type EditableMarkdown from "../EditableMarkdown.svelte";
  import { isSignedOut } from "../signedOut";
  import { navLink } from "../navLink";
  import { loadSeen, saveSeen, withSeen } from "../seenStore";
  import SignInButton from "../SignInButton.svelte";
  import PageOutline from "./PageOutline.svelte";

  let {
    navigate, ready, segments, title, body, scroller, editor, pageId, userId,
    readOnlyNote, saving, exportError, comments, hasOlder, filtered,
    discussing, toggleDiscussion, trigger = $bindable(null),
    status, properties, files, actions, onDelete,
  }: {
    navigate: (route: string) => void;
    /** False until the page has loaded, and when it can't. */
    ready: boolean;
    segments: Crumb[];
    title: string;
    body: string;
    pageId: number | null;
    userId?: number;
    scroller: HTMLElement | null;
    editor: EditableMarkdown | null;
    readOnlyNote: string | null;
    saving: boolean;
    exportError: string;
    comments: Comment[];
    hasOlder: boolean;
    filtered: boolean;
    discussing: boolean;
    toggleDiscussion: () => void;
    trigger?: HTMLButtonElement | null;
    status?: Snippet;
    properties?: Snippet;
    files: Snippet;
    actions: MenuItem[];
    onDelete?: () => Promise<boolean>;
  } = $props();

  const shell = getContext<{ project: Project | null; search: () => void } | undefined>("lific:page-navigation");
  let options = $state<HTMLElement>();
  let more = $state<HTMLButtonElement>();
  let opened = $state(false);
  let deleting = $state(false);
  let width = $state(0);
  let pastTitle = $state(false);

  $effect(() => {
    const el = scroller;
    if (!el) return;
    const measure = () => { width = el.clientWidth; };
    const scroll = () => { pastTitle = el.scrollTop > 124; };
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    el.addEventListener("scroll", scroll, { passive: true });
    measure();
    scroll();
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", scroll);
    };
  });

  // The thread keeps its oldest-to-newest order internally. A first
  // visit establishes a baseline. A filtered window cannot mark other
  // comments as read or replace the total with the number of decisions.
  let total = $state(0);
  let moreComments = $state(false);
  let unread = $state(false);
  $effect(() => {
    if (filtered) return;
    total = comments.length;
    moreComments = hasOlder;
    if (userId == null || pageId == null) return;
    const key = `page-comments:${userId}`;
    const seen = loadSeen(key) ?? {};
    const newest = comments.at(-1);
    const stamp = newest ? `${newest.created_at}:${String(newest.id).padStart(16, "0")}` : "";
    const previous = seen[String(pageId)];
    unread = !discussing && previous !== undefined && stamp > previous && newest?.user_id !== userId;
    if (previous === undefined || (discussing && stamp > previous)) {
      saveSeen(key, withSeen(seen, { id: pageId, updated_at: stamp }));
    }
  });

  function dismiss(restore = false) {
    opened = false;
    if (restore) more?.focus({ preventScroll: true });
  }

  function outside(e: Event) {
    if (!options?.contains(e.target as Node)) dismiss();
  }
  // Listening only while open. Svelte attaches a pointer listener a moment
  // after mounting, and the bar can already be gone: it would keep the page.
  $effect(() => {
    if (!opened) return;
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("focusin", outside);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("focusin", outside);
    };
  });

  function closeOnEscape(e: KeyboardEvent) {
    if (!opened || e.key !== "Escape" || e.defaultPrevented) return;
    e.preventDefault();
    e.stopPropagation();
    dismiss(true);
  }

  async function toggle() {
    if (opened) return dismiss(true);
    opened = true;
    await tick();
    options?.querySelector<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
  }

  async function remove() {
    if (deleting || !onDelete) return;
    deleting = true;
    dismiss(true);
    try { await onDelete(); } finally { deleting = false; }
  }
</script>

<div class="page-bar" data-page-bar style:--reader-width="{width}px">
  <nav aria-label="Breadcrumb" class="trail">
    {#each segments as segment, i}
      <span class:phone-back={i === 1} class="part">
        {#if i > 0}<ChevronRight size={13} class="forward" />{/if}
        {#if segment.href}
          <a href={segment.href} use:navLink={navigate} title={segment.label}>
            {#if i === 1}<ChevronLeft size={18} class="back" />{/if}
            <span>{i === 0 ? shell?.project?.name ?? segment.label : segment.label}</span>
          </a>
        {:else}
          <span>{segment.label}</span>
        {/if}
      </span>
    {/each}
    {#if pastTitle}
      <span class="part"><ChevronRight size={13} /><span>{title}</span></span>
    {/if}
  </nav>
  {#if exportError}<span class="failure" role="alert">{exportError}</span>{/if}
  {#if saving}<span class="saving" role="status">Saving…</span>{/if}
  {#if ready}
    <!-- The file count arrives last, so it fills in at the left. -->
    {@render files()}
    {#if readOnlyNote}
      <span class="readonly" title={readOnlyNote}><Lock size={13} /><span>Read-only</span></span>
    {:else if status}
      {@render status()}
    {/if}
    <PageOutline {body} {editor} {scroller} compact={width < 768 || discussing} />
  {/if}
  <button type="button" class="action" class:unread class:invisible={!ready} bind:this={trigger}
    aria-label={`Comments${total ? `, ${total}${moreComments ? "+" : ""}` : ""}${unread ? ", new comments" : ""}`}
    aria-expanded={discussing} aria-controls="page-discussion" title="Comments and activity"
    onclick={toggleDiscussion}>
    <MessageSquare size={17} />
    {#if total}{total}{moreComments ? "+" : ""}{/if}
  </button>
  {#if isSignedOut()}<SignInButton />{/if}
  <div class="options" class:invisible={!ready} bind:this={options}>
    <button type="button" bind:this={more} class="action" title="Page details and actions"
      aria-label="More actions" aria-haspopup="dialog" aria-expanded={opened} onclick={toggle}>
      <Ellipsis size={20} />
    </button>
    {#if opened}
      <div class="popover" role="dialog" aria-label="Page details" tabindex="-1" onkeydown={closeOnEscape}>
        {#if readOnlyNote}<p class="note">{readOnlyNote}</p>{/if}
        {@render properties?.()}
        <div role="menu" aria-label="Page actions">
          {#each actions as item (item.label)}
            <button type="button" role="menuitem" onclick={() => { dismiss(true); item.run(); }}>
              {#if item.icon}<item.icon size={15} />{/if}
              {item.label}
            </button>
          {/each}
          {#if onDelete}
            <button type="button" class="danger" role="menuitem" onclick={remove} disabled={deleting}>
              <Trash2 size={15} /> Delete page
            </button>
          {/if}
        </div>
        {#if !isSignedOut() && shell}
          <div class="phone-actions">
            <button type="button" onclick={() => { dismiss(true); shell?.search(); }}><Search size={15} /> Search</button>
            <a href="#/inbox" use:navLink={navigate}><Inbox size={15} /> Inbox</a>
            {#if shell.project}
              <a href={`#/${shell.project.identifier}/settings`} use:navLink={navigate}><Settings size={15} /> Project settings</a>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .page-bar {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.375rem;
    width: 100%;
    min-width: 0;
    min-height: 3.25rem;
    padding: 0.25rem 1.125rem 0.25rem 1.5rem;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
    background: var(--page-paper);
  }
  .trail, .part, .part a, .action { display: flex; align-items: center; gap: 0.4rem; min-width: 0; }
  .trail { flex: 1; }
  .part { max-width: 17rem; }
  /* Only the last crumb gives way when the actions arrive. */
  .part:not(:last-child) { flex: none; }
  .part span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .trail :global(svg) { flex: none; }
  .trail :global(.back), .phone-actions { display: none; }
  .part a { color: inherit; text-decoration: none; padding: 0.375rem 0.25rem; }
  .part:last-child, .part a:hover { color: var(--text); }
  .action {
    flex: none;
    justify-content: center;
    position: relative;
    padding: 0 0.5rem;
    min-width: 2.25rem;
    min-height: 2.25rem;
    border-radius: 0.375rem;
    font-variant-numeric: tabular-nums;
  }
  .action[aria-expanded="true"], .action:hover { background: var(--bg-subtle); color: var(--text); }
  .unread::after {
    content: "";
    position: absolute;
    top: 0.4rem;
    left: 1.25rem;
    width: 0.45rem;
    height: 0.45rem;
    background: var(--accent);
    border-radius: 50%;
  }
  .readonly, .saving, .note { font-size: var(--text-caption); }
  .readonly { display: inline-flex; flex: none; align-items: center; gap: 0.25rem; white-space: nowrap; }
  .note { margin: 0 0 0.625rem; color: var(--text-muted); }
  .failure { color: var(--error); overflow-wrap: anywhere; max-width: 25%; }
  .options { position: relative; }
  .popover {
    position: absolute;
    z-index: 40;
    right: 0;
    top: calc(100% + 0.25rem);
    width: min(19rem, calc(100vw - 1.5rem));
    max-height: calc(var(--visible-height, 100dvh) - 4rem - var(--dock-bottom, 0px) - env(safe-area-inset-top));
    overflow: auto;
    overscroll-behavior: contain;
    color: var(--text);
    background: var(--chrome);
    border: 1px solid var(--border);
    border-radius: 0.625rem;
    padding: 0.75rem;
    box-shadow: 0 10px 32px rgb(0 0 0 / 0.16);
    outline: none;
  }
  [role="menu"], .phone-actions { margin-top: 0.5rem; padding-top: 0.5rem; border-top: 1px solid var(--border); }
  [role="menuitem"], .phone-actions > * {
    display: flex;
    align-items: center;
    width: 100%;
    gap: 0.625rem;
    padding: 0.5rem;
    text-align: left;
    color: inherit;
    border-radius: 0.375rem;
  }
  [role="menuitem"]:hover, .phone-actions > *:hover { background: var(--bg-subtle); }
  .danger { color: var(--error); }
  @media (pointer: coarse) {
    .action, [role="menuitem"], .phone-actions > * { min-height: 2.75rem; }
  }
  @media (max-width: 1023px) {
    .part:first-child { max-width: 9rem; }
  }
  @media (max-width: 767px) {
    .page-bar { padding: calc(0.1875rem + env(safe-area-inset-top)) 0.5625rem 0.1875rem; min-height: 3.125rem; gap: 0; }
    .part:not(.phone-back), .part :global(.forward), .saving { display: none; }
    .part :global(.back) { display: inline-block; }
    .phone-back a { font-size: var(--text-body); min-height: 2.75rem; }
    .phone-actions { display: block; }
    .page-bar :global([data-sign-in]) { padding-inline: 0.5rem; white-space: nowrap; }
    .page-bar :global([data-sign-in] svg) { display: none; }
  }
  @media (max-width: 449px) {
    .readonly { padding-inline: 0.25rem; }
    .readonly span { position: absolute; clip-path: inset(50%); width: 1px; height: 1px; overflow: hidden; }
    .action { padding-inline: 0.3125rem; }
  }
</style>
