<script lang="ts">
  // The composer stays mounted when switching between the conversation
  // and its history so drafts, selections and uploads survive the switch.

  import Markdown from "./Markdown.svelte";
  import ActivityTimeline from "./ActivityTimeline.svelte";
  import { createMermaidBudget } from "./mermaidLimits";
  import TimeAgo from "./TimeAgo.svelte";
  import {
    listMentionCandidates,
    type Comment,
    type Activity,
    type MentionCandidate,
    type AttachmentEntity,
  } from "./api";
  import { fuzzyMatch } from "./fuzzy";
  import { ownedName } from "./agentName";
  import SignInButton from "./SignInButton.svelte";
  import { isSignedOut } from "./signedOut";
  import { MENTION_RE } from "./mentions";
  import { ArrowDownWideNarrow, ArrowUp, ArrowUpWideNarrow, BookmarkCheck, Bot, ChevronDown, CornerDownLeft, MoreHorizontal, ShieldCheck, X } from "lucide-svelte";
  import { fly } from "svelte/transition";
  import { tick, onDestroy, onMount, untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import {
    commentTargetFromHash,
    routeWithCommentTarget,
    splitResourcePath,
  } from "./commentLinks";
  import { createComposerAttachments } from "./attachments/composer.svelte";
  import AttachComposer from "./attachments/AttachComposer.svelte";
  import AttachTrigger from "./attachments/AttachTrigger.svelte";
  import {
    anchorNeedsOlderPage,
    canManageComment,
    commentKeyboardAction,
    commentThreadRevision,
    commentWasEdited,
    nextAnchorAttempt,
    type AnchorPageAttempt,
    type CommentKeyboardContext,
  } from "./commentState";

  let {
    comments,
    activity = [],
    panel,
    editable = true,
    onSubmit,
    decisionsOnly = false,
    onFilterDecisions,
    currentUser = null,
    onUpdate,
    onDelete,
    placeholder = "Write a comment\u2026",
    // LIF-263: project the comments belong to. When set, the composer
    // fetches @mention candidates and offers autocomplete. Null (workspace
    // pages) disables mentions entirely.
    projectId = null,
    // LIF-262: when set, pasted/dropped/attached files link straight to this
    // entity (comment threads always know their parent). New comments haven't
    // been created yet, so uploads stay unlinked until the comment is posted
    // and its body is re-scanned server-side — we pass no id here and let that
    // re-scan record the link.
    attachTo = null,
    // A long thread arrives one page at a time. `hasOlder` says the server
    // holds earlier comments and `onLoadOlder` fetches the next page back.
    hasOlder = false,
    loadingOlder = false,
    onLoadOlder = undefined,
    // Route-scoped identity of the thread's parent. The deep-link walk keys
    // its budget on it, because two issues can hold the same number of
    // comments and a walk abandoned on one route must not resume on the next.
    parentKey = "",
  }: {
    comments: Comment[];
    activity?: Activity[];
    /** Page discussion opens on demand. Issue discussions are always inline. */
    panel?: { visible: boolean; open: () => void; close: () => void };
    editable?: boolean;
    onSubmit: (content: string, kind?: "comment" | "decision") => Promise<Comment | null>;
    decisionsOnly?: boolean;
    onFilterDecisions?: (enabled: boolean) => void;
    currentUser?: { id: number } | null;
    onUpdate?: (id: number, content: string) => Promise<Comment | null>;
    onDelete?: (id: number) => Promise<boolean>;
    placeholder?: string;
    projectId?: number | null;
    attachTo?: { entity_type: AttachmentEntity; entity_id: number } | null;
    hasOlder?: boolean;
    loadingOlder?: boolean;
    onLoadOlder?: (() => void) | undefined;
    parentKey?: string;
  } = $props();

  // Only a partial thread may advertise itself as one.
  let showOlderControl = $derived(hasOlder && onLoadOlder !== undefined);
  let section = $state<HTMLElement>();
  let historyOpen = $state(false);
  let latestFirst = $state(true);
  // Keep the link listener available at first paint without rendering
  // hidden Markdown, diagrams and viewers. Retain drafts after first open.
  let visited = $state(false);
  const showContent = $derived(!panel || visited || panel.visible);
  $effect(() => {
    if (panel?.visible) visited = true;
  });
  // "C" reaches the composer from a keyboard. Touch has no such key, so a
  // latest-first thread starts with it, next to the newest comment.
  const coarsePointer = new MediaQuery("(pointer: coarse)");
  const composerFirst = $derived(!panel && editable && latestFirst && coarsePointer.current);
  // Paging and reconciliation always use the original chronological order.
  const displayed = $derived(latestFirst ? [...comments].reverse() : comments);

  function changeView(choice: string) {
    pendingCommentTarget = null;
    latestFirst = choice !== "oldest";
    const decisions = choice === "decisions";
    if (decisionsOnly !== decisions) onFilterDecisions?.(decisions);
  }

  export async function showThread() {
    panel?.open();
    historyOpen = false;
    if (panel) return;
    await tick();
    section?.scrollIntoView({ block: "start" });
  }

  export function showActivity() {
    panel?.open();
    historyOpen = true;
  }

  function reveal(target: string | null) {
    if (target) {
      panel?.open();
      historyOpen = false;
      if (decisionsOnly) onFilterDecisions?.(false);
    }
    pendingCommentTarget = target;
  }

  export function jumpToComment(id: number) {
    const target = `comment-${id}`;
    // App turns a comment fragment into the canonical hash route. The
    // explicit reveal also handles requesting the same target twice.
    reveal(target);
    window.location.hash = target;
  }

  let draft = $state("");
  let draftKind = $state<"comment" | "decision">("comment");
  let submitting = $state(false);
  let textareaEl = $state<HTMLTextAreaElement | null>(null);
  let editingId = $state<number | null>(null);
  let editDraft = $state("");
  let editTextareaEl = $state<HTMLTextAreaElement | null>(null);
  let updatingId = $state<number | null>(null);
  let deletingId = $state<number | null>(null);
  let menuId = $state<number | null>(null);
  let confirmDeleteId = $state<number | null>(null);

  let pendingCommentTarget = $state(commentTargetFromHash(window.location.hash));
  let pausedTarget = $state<string | null>(null);
  let scrollingTarget: string | null = null;

  onMount(() => {
    if (pendingCommentTarget) panel?.open();
    function onHashChange(event: HashChangeEvent) {
      reveal(commentTargetFromHash(new URL(event.newURL).hash));
    }
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  });

  // A deep link can point at a comment older than the newest page, which used
  // to resolve to nothing at all: the anchor was simply not in the DOM and the
  // reader was left on the newest page with no sign they were in the wrong
  // place. Walk back one bounded page at a time instead. The effect re-runs as
  // each page lands, so it stops the moment the comment appears or the thread
  // runs out; `loadingOlder` keeps it from stacking a second request on the
  // first, and `nextAnchorAttempt` owns the rest of the stopping conditions,
  // including the automatic page budget that keeps a link to a deleted comment
  // from walking an entire thread. A plain `let`, not `$state`: the effect
  // writes it, and reactivity here would mean the effect re-triggering itself.
  let lastAnchorAttempt: AnchorPageAttempt | null = null;
  $effect(() => {
    const attempt = nextAnchorAttempt(
      parentKey,
      pendingCommentTarget,
      comments,
      hasOlder,
      loadingOlder,
      lastAnchorAttempt,
    );
    if (attempt) {
      lastAnchorAttempt = attempt;
      onLoadOlder?.();
    }
    // Files can link much further back than the automatic paging budget.
    // Keep the next action in view instead of stranding the reader at the top.
    pausedTarget = !attempt && anchorNeedsOlderPage(pendingCommentTarget, comments, hasOlder, loadingOlder)
      ? pendingCommentTarget : null;
  });

  $effect(() => {
    if (!pausedTarget || historyOpen || panel?.visible === false) return;
    const button = section?.querySelector<HTMLButtonElement>(".cmt__older-button");
    button?.focus({ preventScroll: true });
    button?.scrollIntoView({ block: "center" });
  });

  $effect(() => {
    const target = pendingCommentTarget;
    if (!target || historyOpen || panel?.visible === false || scrollingTarget === target || comments.length === 0) return;
    scrollingTarget = target;
    void tick().then(() => {
      if (pendingCommentTarget !== target) {
        if (scrollingTarget === target) scrollingTarget = null;
        return;
      }
      const comment = section?.querySelector<HTMLElement>(`.cmt__item[id="${target}"]`);
      if (!comment) {
        scrollingTarget = null;
        return;
      }
      comment.focus({ preventScroll: true });
      comment.scrollIntoView({ block: "start" });
      const resourcePath = splitResourcePath(window.location.pathname);
      if (resourcePath && window.location.hash === `#${target}`) {
        const route = resourcePath.route + window.location.search;
        history.replaceState(
          null,
          "",
          resourcePath.basePath +
            "/#" +
            routeWithCommentTarget(route, target),
        );
      }
      pendingCommentTarget = null;
      scrollingTarget = null;
    });
  });

  // ── @mention autocomplete (LIF-263) ─────────────────────
  //
  // Candidates are fetched once when the project id is known; the popover
  // opens when the caret sits in an `@token` run, fuzzy-filters on username
  // + display name, and is keyboard-first (↑/↓/Enter/Tab select, Esc
  // dismisses). Selecting replaces the active `@token` with `@username `.

  let candidates = $state<MentionCandidate[]>([]);

  $effect(() => {
    if (!showContent) return;
    const pid = projectId;
    // LIF-583: the member list is not for signed-out readers.
    if (pid == null || isSignedOut()) {
      candidates = [];
      return;
    }
    let cancelled = false;
    listMentionCandidates(pid).then((r) => {
      if (!cancelled && r.ok) candidates = r.data;
    });
    return () => {
      cancelled = true;
    };
  });

  // One aggregate diagram budget for the whole thread on screen, rebuilt
  // whenever anything the bodies render from changes: the thread itself (post,
  // older page, edit, delete) and the mention roster above, which every body
  // is rendered with and which arrives asynchronously. The `{#key}` around
  // each body remounts every Markdown instance against the fresh object, so
  // previously drawn diagrams are charged again instead of riding for free
  // (letting each new comment claim the full MAX_BLOCKS /
  // MAX_TOTAL_SOURCE_BYTES allowance) or being charged a second time against a
  // budget they had already spent. Declared after `candidates` so it reads in
  // dependency order.
  let threadRevision = $derived(commentThreadRevision(comments, candidates));
  let mermaidBudget = $derived.by(() => {
    threadRevision;
    return createMermaidBudget();
  });

  // Active mention query: `@` + the partial token immediately left of the
  // caret. `null` when the caret isn't in a mention context.
  let mentionOpen = $state(false);
  let mentionQuery = $state("");
  // Character offset of the `@` that started the active token.
  let mentionStart = $state(0);
  let mentionIndex = $state(0);

  // Only match an `@run` that ends exactly at the caret and begins at a word
  // boundary — mirrors the render/extract rule so the composer and the
  // stored result agree on what a token is.
  const ACTIVE_MENTION_RE = /(^|[^\w@-])@([A-Za-z0-9_-]*)$/;

  let mentionMatches = $derived.by<MentionCandidate[]>(() => {
    if (!mentionOpen) return [];
    const q = mentionQuery.trim();
    if (q === "") return candidates.slice(0, 8);
    return candidates
      .map((c) => {
        const byUser = fuzzyMatch(q, c.username);
        const byName = fuzzyMatch(q, c.display_name);
        const score = Math.max(byUser?.score ?? 0, byName?.score ?? 0);
        return { c, score };
      })
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 8)
      .map((x) => x.c);
  });

  function updateMentionContext() {
    const el = editingId === null ? textareaEl : editTextareaEl;
    if (!el || candidates.length === 0) {
      mentionOpen = false;
      return;
    }
    const caret = el.selectionStart ?? 0;
    const activeDraft = editingId === null ? draft : editDraft;
    const before = activeDraft.slice(0, caret);
    const m = before.match(ACTIVE_MENTION_RE);
    if (m) {
      mentionOpen = true;
      mentionQuery = m[2];
      mentionStart = caret - m[2].length - 1; // index of the '@'
      mentionIndex = 0;
    } else {
      mentionOpen = false;
    }
  }

  function selectMention(cand: MentionCandidate) {
    const el = editingId === null ? textareaEl : editTextareaEl;
    if (!el) return;
    const activeDraft = editingId === null ? draft : editDraft;
    const caret = el.selectionStart ?? activeDraft.length;
    const before = activeDraft.slice(0, mentionStart);
    const after = activeDraft.slice(caret);
    const insert = `@${cand.username} `;
    if (editingId === null) draft = before + insert + after;
    else editDraft = before + insert + after;
    mentionOpen = false;
    // Restore caret just past the inserted token + trailing space.
    const nextCaret = before.length + insert.length;
    tick().then(() => {
      el.focus();
      el.setSelectionRange(nextCaret, nextCaret);
      resize();
    });
  }

  function onMentionKeydown(e: KeyboardEvent): boolean {
    if (!mentionOpen || mentionMatches.length === 0) return false;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      mentionIndex = (mentionIndex + 1) % mentionMatches.length;
      return true;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      mentionIndex =
        (mentionIndex - 1 + mentionMatches.length) % mentionMatches.length;
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      selectMention(mentionMatches[Math.min(mentionIndex, mentionMatches.length - 1)]);
      return true;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      mentionOpen = false;
      return true;
    }
    return false;
  }

  function initialsOf(name: string): string {
    return name
      .split(/[\s_-]+/)
      .slice(0, 2)
      .map((w) => w[0]?.toUpperCase() ?? "")
      .join("");
  }

  // Keep MENTION_RE referenced so tree-shaking + lint don't complain when
  // the composer path is the only consumer in this module.
  void MENTION_RE;

  // ⌘ on Mac, Ctrl elsewhere — match the platform the user expects.
  const isMac =
    typeof navigator !== "undefined" && /Mac|iP(hone|ad|od)/.test(navigator.platform);

  async function submit() {
    if (!canSend) return;
    // The posted text leaves the box now, so whatever is typed or attached
    // while it posts is already the next draft. A failure puts it back.
    const posted = { text: draft, kind: draftKind };
    const settled = attach.uploads.items.map((item) => ({ id: item.id, status: item.status }));
    submitting = true;
    draft = "";
    draftKind = "comment";
    mentionOpen = false;
    attach.handleEdit();
    // An alt-text offer points into the text that just left.
    for (const { id, status } of settled) if (status === "alt") attach.uploads.dismiss(id);
    requestAnimationFrame(resize);
    const created = await onSubmit(posted.text.trim(), posted.kind);
    submitting = false;
    if (!created) {
      await restorePosted(posted);
      return;
    }
    for (const { id, status } of settled) if (status === "error") attach.uploads.dismiss(id);
    // Someone already writing the next comment keeps their place.
    const writing = draft !== "" || attach.uploads.pending || attach.pendingPaste !== null;
    if (decisionsOnly && created.kind !== "decision") {
      if (writing) onFilterDecisions?.(false);
      else reveal(`comment-${created.id}`);
    } else if (latestFirst && !historyOpen && !writing) {
      await tick();
      section?.querySelector(`#comment-${created.id}`)?.scrollIntoView({ block: "nearest" });
    }
  }

  /** Put an unposted comment back, ahead of anything written since. */
  async function restorePosted(posted: { text: string; kind: "comment" | "decision" }) {
    const el = textareaEl;
    const prefix = draft === "" ? posted.text : posted.text.trimEnd() + "\n\n";
    const start = prefix.length + (el?.selectionStart ?? 0);
    const end = prefix.length + (el?.selectionEnd ?? 0);
    draft = prefix + draft;
    if (posted.kind === "decision") draftKind = "decision";
    await tick();
    if (!el) return;
    el.setSelectionRange(start, end);
    grow(el);
  }

  function onKeydown(e: KeyboardEvent, context: Exclude<CommentKeyboardContext, "menu">) {
    // The big-paste offer owns Enter and Escape while it is up, ahead of both
    // the mention popover and submit/cancel.
    if ((context === "edit" ? editAttach : attach).handleKeydown(e)) return;
    // The mention popover consumes ↑/↓/Enter/Tab/Esc while open.
    if (onMentionKeydown(e)) return;
    const action = commentKeyboardAction(context, e.key, e.metaKey || e.ctrlKey);
    if (!action) return;
    e.preventDefault();
    if (action === "submit") void submit();
    if (action === "save") void saveEdit();
    if (action === "cancel") {
      // The editor disappears synchronously, so DocumentDetail can no longer
      // detect a focused textarea when the event reaches its window handler.
      e.stopPropagation();
      cancelEdit();
    }
  }

  function onMenuKeydown(e: KeyboardEvent) {
    if (menuId === null || commentKeyboardAction("menu", e.key, e.metaKey || e.ctrlKey) !== "close-menu") return;
    e.preventDefault();
    e.stopPropagation();
    section?.querySelector<HTMLElement>(`#comment-${menuId} .cmt__menu-button`)?.focus();
    menuId = null;
    confirmDeleteId = null;
  }

  function onInput() {
    resize();
    updateMentionContext();
  }

  // Grow the textarea with its content; CSS min-height floors it.
  function resize() {
    grow(editingId === null ? textareaEl : editTextareaEl);
  }
  function grow(el: HTMLTextAreaElement | null) {
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }
  // Changing the order can move the composer, which remounts its textarea.
  $effect(() => {
    const el = textareaEl;
    untrack(() => grow(el));
  });

  // ── LIF-262 / LIF-418: attachment uploads ────────────────
  //
  // Both composers (new comment, and the in-place editor) run the same shared
  // wiring as the description editor and the new-issue form: drag, paste,
  // capture, parallel uploads with progress, the big-paste offer and the
  // alt-text prompt.

  const attach = createComposerAttachments({
    el: () => textareaEl,
    text: {
      read: () => draft,
      write: (next, caret) => {
        draft = next;
        // Not a frame later: a key pressed before it would end up behind the caret.
        void tick().then(() => {
          const el = textareaEl;
          if (!el) return;
          // No caret means a background rewrite (the alt-text prompt): resize
          // for the new text, but leave focus and selection where they are.
          if (caret != null) {
            el.focus();
            el.setSelectionRange(caret, caret);
          }
          resize();
        });
      },
    },
    link: () => attachTo,
  });
  onDestroy(() => attach.destroy());

  // Posting while an upload is still running would drop the markdown
  // reference the upload is about to insert, so the send button waits for it.
  let canSend = $derived(
    draft.trim().length > 0 && !submitting && !attach.uploads.pending,
  );

  const editAttach = createComposerAttachments({
    el: () => editTextareaEl,
    text: {
      read: () => editDraft,
      write: (next, caret) => {
        editDraft = next;
        void tick().then(() => {
          const el = editTextareaEl;
          if (!el) return;
          if (caret != null) {
            el.focus();
            el.setSelectionRange(caret, caret);
          }
          resize();
        });
      },
    },
    // Link only after a successful PUT re-scans the saved Markdown. This
    // keeps Cancel and editor switches free of attachment side effects.
    link: () => null,
  });
  onDestroy(() => editAttach.destroy());

  function initials(name: string): string {
    return name
      .split(/[\s_-]+/)
      .slice(0, 2)
      .map((w) => w[0]?.toUpperCase() ?? "")
      .join("");
  }

  function startEdit(comment: Comment) {
    editAttach.destroy();
    editingId = comment.id;
    editDraft = comment.content;
    menuId = null;
    confirmDeleteId = null;
    tick().then(() => {
      editTextareaEl?.focus();
      resize();
    });
  }

  function cancelEdit() {
    if (updatingId !== null) return;
    editAttach.destroy();
    editingId = null;
    editDraft = "";
    mentionOpen = false;
  }

  async function saveEdit() {
    if (editingId === null || updatingId !== null || editAttach.uploads.pending || editDraft.trim() === "" || !onUpdate) return;
    const id = editingId;
    const saved = editDraft;
    updatingId = id;
    const updated = await onUpdate(id, saved.trim());
    updatingId = null;
    // Anything written during the save stays open to be saved next.
    if (updated && editingId === id && editDraft === saved && !editAttach.uploads.pending && !editAttach.pendingPaste) cancelEdit();
  }

  async function confirmDelete(id: number) {
    if (deletingId !== null || !onDelete) return;
    const next = displayed[displayed.findIndex((c) => c.id === id) + 1]?.id;
    deletingId = id;
    const deleted = await onDelete(id);
    deletingId = null;
    if (deleted) {
      if (editingId === id) cancelEdit();
      menuId = null;
      confirmDeleteId = null;
    }
    await tick();
    // Only focus the deletion itself dropped: the reader may have moved on.
    if (document.activeElement && document.activeElement !== document.body) return;
    const target = deleted
      ? section?.querySelector<HTMLElement>(`#comment-${next} .cmt__menu-button`) ?? textareaEl
      : section?.querySelector<HTMLElement>(`#comment-${id} .cmt__delete`);
    target?.focus();
  }

  /** Swap the menu between its actions and the delete question, keeping
   *  focus inside it. */
  async function askDelete(id: number | null) {
    const menu = section?.querySelector<HTMLElement>(".cmt__menu");
    confirmDeleteId = id;
    await tick();
    menu?.querySelector<HTMLElement>(id === null ? "button:last-child" : ".cmt__menu-confirm button")?.focus();
  }

  // LIF-159 — palette "Add comment" action: scroll the composer into
  // view and put the caret in it.
  export async function focusComposer() {
    panel?.open();
    historyOpen = false;
    await tick();
    const el = textareaEl;
    if (!el) return;
    el.scrollIntoView({ behavior: "smooth", block: "center" });
    el.focus();
  }

  // LIF-111 — called by the quote-in-comment toolbar (via DocumentDetail).
  // Prepends a markdown blockquote of the selected text to the composer,
  // then focuses it, resizes, drops the caret at the end, and scrolls the
  // composer into view.
  export async function insertQuote(text: string) {
    panel?.open();
    historyOpen = false;
    const quoted = text.split("\n").map((l) => "> " + l).join("\n") + "\n\n";
    if (editingId === null) draft = quoted + draft;
    else editDraft = quoted + editDraft;
    await tick();
    const el = editingId === null ? textareaEl : editTextareaEl;
    if (el) {
      el.focus();
      resize();
      const end = el.value.length;
      el.setSelectionRange(end, end);
      el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }
</script>

{#if showContent}
<section class="cmt" class:cmt--panel={!!panel} bind:this={section} aria-label="Discussion">
  <header class="cmt__head">
    <button type="button" class="cmt__tab" aria-pressed={!historyOpen} onclick={() => (historyOpen = false)}>
      Comments
      {#if comments.length > 0}
        <span class="cmt__count" title={showOlderControl ? `${comments.length} newest shown, older comments not loaded yet` : undefined}>
          {comments.length}{showOlderControl ? "+" : ""}
        </span>
      {/if}
    </button>
    {#if activity.length > 0 || historyOpen}
      <button type="button" class="cmt__tab" aria-pressed={historyOpen} onclick={() => (historyOpen = true)}>
        Activity <span class="cmt__count">{activity.length}</span>
      </button>
    {/if}
    {#if !historyOpen && (comments.length || decisionsOnly)}
      <label class="cmt__order" class:filtered={decisionsOnly || !latestFirst}
        title={decisionsOnly ? "Decisions only" : latestFirst ? "Latest first" : "Oldest first"}>
        <select
          aria-label="Show comments"
          value={decisionsOnly ? "decisions" : latestFirst ? "latest" : "oldest"}
          onchange={(event) => changeView(event.currentTarget.value)}
        >
          <option value="latest">Latest first</option>
          <option value="oldest">Oldest first</option>
          {#if onFilterDecisions}<option value="decisions">Decisions only</option>{/if}
        </select>
        {#if !panel}
          <span aria-hidden="true">{decisionsOnly ? "Decisions only" : latestFirst ? "Latest first" : "Oldest first"}</span>
          <ChevronDown size={14} />
        {:else if decisionsOnly}<BookmarkCheck size={16} />
        {:else if latestFirst}<ArrowDownWideNarrow size={16} />
        {:else}<ArrowUpWideNarrow size={16} />{/if}
      </label>
    {/if}
    {#if panel}
      <button type="button" class="cmt__close" data-drawer-close aria-label="Close discussion" onclick={panel.close}>
        <X size={17} />
      </button>
    {/if}
  </header>

  {#if historyOpen}
    <div class="cmt__history"><ActivityTimeline items={activity} embedded /></div>
  {/if}
  <div class="cmt__conversation" hidden={historyOpen}>
    {@render conversation()}
  </div>
</section>
{/if}

{#snippet messages()}
  {#snippet loadMore()}
    {#if pausedTarget}
      <p class="text-center text-body-sm text-[var(--text-muted)]" role="status">
        Comment #{pausedTarget.slice("comment-".length)} is outside the loaded discussion.
      </p>
    {/if}
    <div class="cmt__older">
      <button
        type="button"
        class="cmt__older-button"
        onclick={onLoadOlder}
        disabled={loadingOlder}
        aria-busy={loadingOlder}
      >
        {loadingOlder ? "Loading older comments\u2026" : "Load older comments"}
      </button>
    </div>
  {/snippet}

  {#if showOlderControl && !latestFirst}{@render loadMore()}{/if}
  {#if comments.length > 0}
    <ol class="cmt__thread">
      {#each displayed as comment (comment.id)}
        {@const author = comment.author_display_name || comment.author}
        <li id={`comment-${comment.id}`} tabindex="-1" class="cmt__item" in:fly={{ y: 6, duration: 180 }}>
          <div class="cmt__avatar" aria-hidden="true">
            {#if comment.author_owner_username}<Bot size={18} />{:else}{initials(author)}{/if}
          </div>
          <div class="cmt__body">
            <div class="cmt__meta">
              <span class="cmt__author">{ownedName(author, comment.author_owner_username)}</span>
              {#if comment.kind === "verification"}
                <span class="cmt__kind" title="Evidence recorded when this issue was closed"><ShieldCheck size={14} /> Verification</span>
              {:else if comment.kind === "decision"}
                <span class="cmt__kind decision" title="Decision recorded in this comment"><BookmarkCheck size={14} /> Decision</span>
              {/if}
              <span class="cmt__time"><TimeAgo date={comment.created_at} /></span>
              {#if commentWasEdited(comment)}
                <span class="cmt__edited" title={`Edited ${comment.updated_at}`}>edited</span>
              {/if}
              <a href="#comment-{comment.id}" class="cmt__anchor">#{comment.id}</a>
              {#if canManageComment(comment, currentUser, onUpdate !== undefined && onDelete !== undefined)}
                <div class="cmt__menu-wrap">
                  <button
                    type="button"
                    class="cmt__menu-button"
                    aria-label={`Comment ${comment.id} actions`}
                    aria-haspopup="menu"
                    aria-expanded={menuId === comment.id}
                    onclick={() => {
                      menuId = menuId === comment.id ? null : comment.id;
                      confirmDeleteId = null;
                    }}
                    onkeydown={onMenuKeydown}
                  ><MoreHorizontal size={16} /></button>
                  {#if menuId === comment.id}
                    <div class="cmt__menu" role="menu" tabindex="-1" aria-label={`Comment ${comment.id} actions`} onkeydown={onMenuKeydown}>
                      {#if confirmDeleteId === comment.id}
                        <p>Delete this comment?</p>
                        <div class="cmt__menu-confirm">
                          <button type="button" onclick={() => askDelete(null)} disabled={deletingId === comment.id}>Cancel</button>
                          <button type="button" class="cmt__delete" onclick={() => confirmDelete(comment.id)} disabled={deletingId === comment.id}>
                            {deletingId === comment.id ? "Deleting…" : "Delete"}
                          </button>
                        </div>
                      {:else}
                        <button type="button" role="menuitem" onclick={() => startEdit(comment)} disabled={updatingId !== null || deletingId !== null}>Edit</button>
                        <button type="button" role="menuitem" onclick={() => askDelete(comment.id)} disabled={updatingId !== null || deletingId !== null}>Delete</button>
                      {/if}
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
            {#if editingId === comment.id}
              <div class="cmt__composer cmt__editor">
                <AttachComposer composer={editAttach} footer={editFooter}>
                  <div class="cmt__input-wrap">
                    <textarea bind:this={editTextareaEl} bind:value={editDraft} class="cmt__input" oninput={onInput} onkeydown={(e) => onKeydown(e, "edit")} onclick={updateMentionContext} onpaste={(e) => editAttach.handlePaste(e)}></textarea>
                    {#if mentionOpen && mentionMatches.length > 0}
                      <ul class="mention-pop" role="listbox" aria-label="Mention a user">
                        {#each mentionMatches as cand, i (cand.user_id)}
                          <li><button type="button" role="option" aria-selected={i === mentionIndex} class="mention-pop__row" class:is-active={i === mentionIndex} onmousedown={(e) => { e.preventDefault(); selectMention(cand); }} onmouseenter={() => (mentionIndex = i)}><span class="mention-pop__avatar" aria-hidden="true">{initialsOf(cand.display_name || cand.username)}</span><span class="mention-pop__text"><span class="mention-pop__name">{cand.display_name || cand.username}</span><span class="mention-pop__user">@{cand.username}</span></span></button></li>
                        {/each}
                      </ul>
                    {/if}
                  </div>
                </AttachComposer>
              </div>
            {:else}
              <div class="cmt__md">
                {#key mermaidBudget}
                  <Markdown content={comment.content} mentions={candidates} class="text-sm" {mermaidBudget} commentImages />
                {/key}
              </div>
            {/if}
          </div>
        </li>
      {/each}
    </ol>
  {:else if decisionsOnly || !editable || panel}
    <p class="cmt__empty">{decisionsOnly ? "No decisions to show" : "No comments yet"}</p>
  {/if}
  {#if showOlderControl && latestFirst}{@render loadMore()}{/if}
{/snippet}

{#snippet conversation()}
  {#if composerFirst}{@render composer()}{/if}
  {#if panel}
    <div class="cmt__messages">{@render messages()}</div>
  {:else}
    {@render messages()}
  {/if}
  {#if editable}
    {#if !composerFirst}{@render composer()}{/if}
  {:else if isSignedOut()}
    <!-- LIF-583: where the composer would be for a signed-out reader. -->
    <div class="cmt__signin">
      <span>Sign in to join the conversation.</span>
      <SignInButton label="Sign in to comment" />
    </div>
  {/if}
{/snippet}

{#snippet composer()}
  <div class="cmt__composer" class:cmt__composer--first={composerFirst}>
    <AttachComposer composer={attach} footer={newFooter}>
      <div class="cmt__input-wrap">
      <textarea
        bind:this={textareaEl}
        bind:value={draft}
        {placeholder}
        class="cmt__input"
        oninput={onInput}
        onkeydown={(e) => onKeydown(e, "new")}
        onclick={updateMentionContext}
        onpaste={(e) => attach.handlePaste(e)}
        onblur={() => setTimeout(() => (mentionOpen = false), 120)}
      ></textarea>

      {#if mentionOpen && mentionMatches.length > 0}
        <ul class="mention-pop" role="listbox" aria-label="Mention a user">
          {#each mentionMatches as cand, i (cand.user_id)}
            <li>
              <button
                type="button"
                role="option"
                aria-selected={i === mentionIndex}
                class="mention-pop__row"
                class:is-active={i === mentionIndex}
                onmousedown={(e) => {
                  e.preventDefault();
                  selectMention(cand);
                }}
                onmouseenter={() => (mentionIndex = i)}
              >
                <span class="mention-pop__avatar" aria-hidden="true">
                  {initialsOf(cand.display_name || cand.username)}
                </span>
                <span class="mention-pop__text">
                  <span class="mention-pop__name">{cand.display_name || cand.username}</span>
                  <span class="mention-pop__user">@{cand.username}</span>
                </span>
              </button>
            </li>
          {/each}
        </ul>
      {:else if mentionOpen && candidates.length > 0}
        <div class="mention-pop mention-pop--empty">No people match</div>
      {/if}
      </div>
    </AttachComposer>
  </div>
{/snippet}

{#snippet newFooter()}
  <div class="cmt__toolbar">
    <div class="cmt__toolbar-left">
      <!-- The trigger owns its own inputs: a picker on desktop with a mic
           beside it, and a Files / Camera / Voice menu on a touch device. -->
      <AttachTrigger
        busy={attach.uploads.busy}
        onFiles={(files, source) => attach.enqueue(files, source)}
      />
      <span class="cmt__hint">Markdown · drag, paste or attach files</span>
      <label class="cmt__filter">
        <input type="checkbox" checked={draftKind === "decision"} onchange={(event) => draftKind = event.currentTarget.checked ? "decision" : "comment"} />
        Record as decision
      </label>
    </div>
    <div class="cmt__actions">
      <span class="cmt__kbd" aria-hidden="true">
        <kbd>{isMac ? "\u2318" : "Ctrl"}</kbd>
        <kbd><CornerDownLeft size={11} /></kbd>
      </span>
      <button class="cmt__send touch-target" aria-label={submitting ? "Posting…" : "Comment"} disabled={!canSend} onclick={submit}>
        {#if panel && !submitting}<ArrowUp size={18} />{:else}{submitting ? "Posting\u2026" : "Comment"}{/if}
      </button>
    </div>
  </div>
{/snippet}

{#snippet editFooter()}
  <div class="cmt__toolbar">
    <div class="cmt__toolbar-left">
      <AttachTrigger
        busy={editAttach.uploads.busy}
        onFiles={(files, source) => editAttach.enqueue(files, source)}
      />
      <span class="cmt__hint">Markdown · drag, paste or attach files</span>
    </div>
    <div class="cmt__actions">
      <span class="cmt__kbd" aria-hidden="true">
        <kbd>{isMac ? "⌘" : "Ctrl"}</kbd>
        <kbd><CornerDownLeft size={11} /></kbd>
      </span>
      <button
        type="button"
        class="cmt__cancel"
        onclick={cancelEdit}
        disabled={updatingId === editingId}
      >
        Cancel
      </button>
      <button
        type="button"
        class="cmt__send touch-target"
        onclick={saveEdit}
        disabled={editDraft.trim() === "" || editAttach.uploads.pending || updatingId === editingId}
      >
        {updatingId === editingId ? "Saving…" : "Save"}
      </button>
    </div>
  </div>
{/snippet}

<style>
  .cmt {
    margin-top: 1.5rem;
    scroll-margin-top: 0.5rem;
  }

  .cmt__head {
    container-type: inline-size;
    display: flex;
    align-items: center;
    gap: 0 1.5rem;
    flex-wrap: wrap;
    margin-bottom: 1.25rem;
    box-shadow: inset 0 -1px var(--border);
  }
  .cmt__tab {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.875rem;
    border-bottom: 2px solid transparent;
    color: var(--text-muted);
    font-size: var(--text-body);
    font-weight: 500;
  }
  .cmt__tab[aria-pressed="true"] {
    color: var(--text);
    border-bottom-color: var(--accent);
    font-weight: 600;
  }
  /* The select lies invisibly over its label. Touch fields must be 16px or
     iOS zooms in on them, which would dwarf the tabs beside it. */
  .cmt__order {
    margin-left: auto;
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.25rem;
    min-height: 2.75rem;
    border-radius: 0.375rem;
    white-space: nowrap;
    font-size: var(--text-caption);
    color: var(--text-muted);
  }
  .cmt__order:has(select:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .cmt__order select {
    position: absolute;
    inset: 0;
    width: 100%;
    opacity: 0;
    cursor: pointer;
    appearance: none;
  }
  @media (max-width: 767px), (pointer: coarse) {
    .cmt__order { font-size: var(--text-body-sm); }
  }
  .cmt__order option { color: var(--text); background: var(--surface); }
  .cmt__order:hover, .cmt__tab:hover { color: var(--text); }
  @container (max-width: 20rem) {
    .cmt__tab + .cmt__tab .cmt__count { display: none; }
    .cmt__order { font-size: var(--text-caption); }
  }
  @media (pointer: coarse) {
    .cmt__filter input { flex: none; width: 24px; height: 24px; }
  }
  .cmt__filter {
    display: inline-flex;
    white-space: nowrap;
    align-items: center;
    gap: 0.375rem;
    color: var(--text-muted);
    font-size: 0.75rem;
  }
  .cmt__count {
    color: var(--text-faint);
    font-size: var(--text-caption);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }

  /* ── Older-page control ─────────────────────────────── */

  .cmt__older {
    display: flex;
    justify-content: center;
    margin-bottom: 1.25rem;
  }
  .cmt__older-button {
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 0.3125rem 0.875rem;
    background: var(--surface);
    color: var(--text-muted);
    font-size: 0.75rem;
    font-weight: 500;
    transition:
      border-color 0.15s var(--ease-out-expo),
      color 0.15s var(--ease-out-expo);
  }
  .cmt__older-button:focus-visible:not(:disabled) {
    border-color: var(--accent);
    color: var(--text);
  }
  @media (hover: hover) {
    .cmt__older-button:hover:not(:disabled) {
      border-color: var(--accent);
      color: var(--text);
    }
  }
  .cmt__older-button:disabled {
    opacity: 0.6;
    cursor: progress;
  }

  /* ── Thread ─────────────────────────────────────────── */

  .cmt__thread {
    list-style: none;
    margin: 0 0 1.75rem;
    padding: 0;
  }

  .cmt__item {
    position: relative;
    display: grid;
    grid-template-columns: 2rem minmax(0, 1fr);
    column-gap: 0.75rem;
    scroll-margin-top: 1rem;
  }
  .cmt__item + .cmt__item {
    margin-top: 1.375rem;
    border-top: 1px solid color-mix(in srgb, var(--border) 65%, transparent);
    padding-top: 1.25rem;
  }
  .cmt__item:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 0.25rem;
  }

  .cmt__avatar {
    width: 2rem;
    height: 2rem;
    border-radius: 999px;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--chrome);
    color: var(--text-muted);
    border: 1px solid var(--border);
    font-size: 0.6875rem;
    font-weight: 700;
    letter-spacing: 0.01em;
    user-select: none;
  }

  .cmt__body {
    min-width: 0;
    padding-top: 0.1875rem;
  }
  /* Wraps between whole parts ("just now" never splits), with room kept on
     the first line for the actions button, which sits in the corner. */
  .cmt__meta {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem 0.75rem;
    margin-bottom: 0.375rem;
    min-width: 0;
  }
  .cmt__meta:has(.cmt__menu-wrap) {
    padding-right: 2rem;
  }
  .cmt__meta > :not(.cmt__author) {
    white-space: nowrap;
  }
  .cmt__anchor {
    margin-left: auto;
    font-family: var(--font-mono);
    font-size: 0.75rem;
    font-variant-numeric: tabular-nums;
    color: var(--text-faint);
    text-decoration: none;
  }
  @media (hover: hover) {
    .cmt__anchor:hover {
      color: var(--text-muted);
      text-decoration: underline;
    }
  }
  .cmt__author {
    font-size: 0.875rem;
    font-weight: 600;
    color: var(--text);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .cmt__time {
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  .cmt__kind {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    color: var(--success);
    font-size: var(--text-caption);
    font-weight: 550;
  }
  .cmt__kind.decision { color: var(--accent); }
  .cmt__edited {
    font-size: 0.6875rem;
    color: var(--text-faint);
    font-style: italic;
  }
  .cmt__menu-wrap { position: absolute; top: -0.25rem; right: 0; }
  .cmt__menu-button {
    display: grid; place-items: center; width: 1.75rem; height: 1.75rem;
    border: 0; border-radius: 0.375rem; background: transparent;
    color: var(--text-muted);
  }
  /* A finger-sized target that keeps the same visual footprint. */
  @media (pointer: coarse) {
    .cmt__menu-button { width: 2.75rem; height: 2.75rem; margin-top: -0.5rem; }
    .cmt__meta:has(.cmt__menu-wrap) { padding-right: 2.75rem; }
    .cmt__menu > button, .cmt__menu-confirm > button { min-height: 2.75rem; font-size: 0.875rem; }
  }
  .cmt__menu-button:focus-visible { background: var(--bg-subtle); color: var(--text); outline: none; }
  @media (hover: hover) {
    .cmt__menu-button:hover { background: var(--bg-subtle); color: var(--text); outline: none; }
  }
  .cmt__menu {
    position: absolute; z-index: 30; right: 0; top: calc(100% + 0.25rem);
    min-width: 8rem; padding: 0.25rem; border: 1px solid var(--border);
    border-radius: 0.5rem; background: var(--surface); box-shadow: 0 8px 20px rgb(0 0 0 / 0.18);
  }
  .cmt__menu > button, .cmt__menu-confirm > button {
    border: 0; border-radius: 0.3125rem; background: transparent; color: var(--text);
    padding: 0.375rem 0.5rem; font-size: 0.75rem;
  }
  .cmt__menu > button { display: block; width: 100%; text-align: left; }
  @media (hover: hover) {
    .cmt__menu > button:hover:not(:disabled) { background: var(--bg-subtle); }
  }
  .cmt__menu p { margin: 0; padding: 0.375rem 0.5rem; font-size: 0.75rem; color: var(--text-muted); }
  .cmt__menu-confirm { display: flex; justify-content: flex-end; gap: 0.25rem; }
  .cmt__menu-confirm .cmt__delete { color: var(--error); }
  .cmt__editor { margin-top: 0.5rem; }
  /* Markdown body in full-strength text so it reads as content, not an
     afterthought. Kill the leading margin the prose layer adds. */
  .cmt__md :global(.prose > :first-child) {
    margin-top: 0;
  }
  /* A pasted URL, hash or log token breaks inside the column instead of
     running off a phone screen. Code blocks and tables keep their own
     horizontal scroll. */
  .cmt__md {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .cmt__md :global(:not(pre) > code) {
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  /* ── Empty state ────────────────────────────────────── */

  .cmt__empty {
    margin-bottom: 1rem;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
  }
  @media (max-width: 767px) {
    .cmt { margin-top: 1rem; }
    .cmt__head { gap: 0 0.875rem; margin-bottom: 1rem; }
    .cmt__tab { font-size: var(--text-body-sm); gap: 0.25rem; }
    .cmt__item { grid-template-columns: 1.75rem minmax(0, 1fr); gap: 0.5rem; }
    .cmt__avatar { width: 1.75rem; height: 1.75rem; }
    .cmt__body { display: contents; }
    .cmt__meta { gap: 0.125rem 0.5rem; margin-bottom: 0; }
    .cmt__author { font-size: var(--text-body-sm); }
    .cmt__menu-wrap { top: 0; }
    .cmt__md, .cmt__editor { grid-column: 1 / -1; }
  }
  @media (max-width: 374px) {
    .cmt__head { gap: 0 0.625rem; }
  }

  /* ── Composer ───────────────────────────────────────── */

  .cmt__composer {
    border: 1px solid var(--border);
    border-radius: 0.75rem;
    background: var(--surface);
    /* visible (not hidden) so the @mention popover can overhang the
       composer edge; children carry their own rounding where it matters. */
    overflow: visible;
    transition:
      border-color 0.18s var(--ease-out-expo),
      box-shadow 0.18s var(--ease-out-expo);
  }

  .cmt__input-wrap {
    position: relative;
    border-top-left-radius: 0.75rem;
    border-top-right-radius: 0.75rem;
    overflow: visible;
  }
  .cmt__signin {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.75rem 0.875rem;
    border: 1px dashed var(--border);
    border-radius: 0.75rem;
    color: var(--text-muted);
    font-size: 0.875rem;
  }
  .cmt__composer:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px var(--accent-subtle);
  }
  .cmt__composer {
    position: relative;
  }

  .cmt__composer--first {
    margin-bottom: 1.5rem;
  }

  .cmt__toolbar-left {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    min-width: 0;
  }
  .cmt__input {
    display: block;
    width: 100%;
    min-height: 5.25rem;
    resize: none;
    background: transparent;
    border: 0;
    outline: none;
    padding: 0.875rem 1rem 0.5rem;
    font-family: var(--font-body);
    font-size: 0.875rem;
    line-height: 1.6;
    color: var(--text);
  }
  .cmt__input::placeholder {
    color: var(--text-muted);
  }

  .cmt__toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 0.75rem;
    padding: 0.5rem 0.625rem 0.5rem 1rem;
    border-top: 1px solid var(--border);
  }
  .cmt__hint {
    font-size: 0.75rem;
    color: var(--text-muted);
  }
  .cmt__actions {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    margin-left: auto;
  }
  .cmt__kbd {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
  }
  .cmt__kbd kbd {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 1.125rem;
    height: 1.125rem;
    padding: 0 0.25rem;
    border: 1px solid var(--border);
    border-radius: 0.3125rem;
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.625rem;
    line-height: 1;
  }

  /* Dragging, pasting and the keyboard shortcut are not for a phone. */
  @media (max-width: 767px), (pointer: coarse) {
    .cmt__hint,
    .cmt__kbd {
      display: none;
    }
    /* Keeps the whole toolbar on one row at 390px. */
    .cmt__toolbar,
    .cmt__toolbar-left { column-gap: 0.5rem; }
  }

  .cmt__send {
    display: inline-flex;
    align-items: center;
    border: 0;
    border-radius: 0.5rem;
    padding: 0.4375rem 0.875rem;
    background: var(--accent);
    color: var(--accent-text);
    font-size: 0.8125rem;
    font-weight: 600;
    transition:
      background 0.15s var(--ease-out-expo),
      opacity 0.15s var(--ease-out-expo);
  }
  @media (hover: hover) {
    .cmt__send:hover:not(:disabled) {
      background: var(--accent-hover);
    }
  }
  .cmt__send:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }
  .cmt__cancel {
    border: 0; border-radius: 0.5rem; padding: 0.4375rem 0.625rem;
    background: transparent; color: var(--text-muted); font-size: 0.8125rem; font-weight: 500;
  }
  @media (hover: hover) {
    .cmt__cancel:hover:not(:disabled) { color: var(--text); background: var(--bg-subtle); }
  }

  /* ── @mention popover (LIF-263) ─────────────────────── */
  /* Command-Palette vocabulary: a floating surface card with a soft
     shadow, tight rows, an avatar/initials leading each row, and an
     accent-tinted active row. Anchored just below the caret line by
     sitting at the top of the textarea wrap. */
  .mention-pop {
    position: absolute;
    z-index: 40;
    left: 0.5rem;
    top: 100%;
    margin-top: 0.25rem;
    min-width: min(15rem, calc(100% - 1rem));
    max-width: min(22rem, calc(100% - 1rem));
    max-height: 15rem;
    overflow-y: auto;
    list-style: none;
    margin-block: 0.25rem 0;
    padding: 0.25rem;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.625rem;
    box-shadow:
      0 10px 24px -8px rgb(0 0 0 / 0.28),
      0 2px 6px -2px rgb(0 0 0 / 0.16);
  }
  .mention-pop--empty {
    padding: 0.625rem 0.75rem;
    font-size: 0.8125rem;
    color: var(--text-muted);
  }
  .mention-pop li {
    list-style: none;
  }
  .mention-pop__row {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    width: 100%;
    padding: 0.375rem 0.5rem;
    border: 0;
    border-radius: 0.4375rem;
    background: transparent;
    text-align: left;
    cursor: pointer;
    color: var(--text);
  }
  .mention-pop__row.is-active {
    background: var(--accent-subtle);
  }
  .mention-pop__avatar {
    flex-shrink: 0;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: 999px;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--accent-subtle);
    color: var(--accent);
    border: 1px solid var(--border);
    font-size: 0.5625rem;
    font-weight: 700;
    user-select: none;
  }
  .mention-pop__text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.25;
  }
  .mention-pop__name {
    font-size: 0.8125rem;
    font-weight: 500;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .mention-pop__user {
    font-size: 0.6875rem;
    color: var(--text-muted);
    font-family: var(--font-mono);
  }

  /* A page discussion keeps its composer in reach while the messages
     scroll independently of the document. All editor state stays mounted. */
  .cmt.cmt--panel {
    display: flex;
    flex-direction: column;
    height: 100%;
    margin: 0;
    padding: 0 1.125rem 1.125rem;
  }
  .cmt--panel .cmt__head {
    flex: none;
    gap: 0.5rem;
    margin-bottom: 0;
    padding-top: 0.375rem;
  }
  .cmt--panel .cmt__tab { font-size: var(--text-body-sm); gap: 0.25rem; }
  .cmt--panel .cmt__tab + .cmt__tab { margin-left: 0.375rem; }
  .cmt--panel .cmt__order,
  .cmt__close {
    display: grid;
    place-items: center;
    min-width: 2.125rem;
    min-height: 2.5rem;
    color: var(--text-muted);
    border-radius: 0.375rem;
  }
  .cmt--panel .cmt__order.filtered { color: var(--accent); background: var(--accent-subtle); }
  .cmt--panel .cmt__order:focus-within { outline: 2px solid var(--accent); }
  .cmt__close { margin-left: auto; }
  .cmt__order + .cmt__close { margin-left: 0; }
  .cmt__close:hover, .cmt--panel .cmt__order:hover { background: var(--bg-subtle); color: var(--text); }
  .cmt--panel .cmt__conversation:not([hidden]) {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .cmt--panel .cmt__history, .cmt__messages {
    flex: 1;
    min-height: 4rem;
    margin-inline: -1rem;
    padding: 1.25rem 1rem 0.25rem;
    overflow: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
  }
  .cmt--panel .cmt__thread { margin-bottom: 1.25rem; }
  .cmt--panel .cmt__item { grid-template-columns: 1.625rem minmax(0,1fr); gap: 0.5rem; }
  .cmt--panel .cmt__avatar { width: 1.625rem; height: 1.625rem; }
  .cmt--panel .cmt__body { display: contents; }
  .cmt--panel .cmt__meta { gap: 0.125rem 0.5rem; margin-bottom: 0; }
  .cmt--panel .cmt__md, .cmt--panel .cmt__editor { grid-column: 1 / -1; }
  .cmt--panel .cmt__md :global(.prose) { font-size: var(--text-body); line-height: 1.56; }
  .cmt--panel .cmt__md :global(.comment-pictures) { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .cmt--panel .cmt__md :global(.comment-pictures figure.md-figure > img) { max-height: 7.5rem; }
  .cmt--panel .cmt__composer {
    background: var(--bg-subtle);
    flex: none;
    margin-top: 0.75rem;
  }
  .cmt--panel .cmt__input {
    padding: 0.75rem 0.75rem 0.25rem;
    min-height: 3.75rem;
    max-height: min(13rem, 25dvh);
  }
  .cmt--panel .cmt__conversation > .cmt__composer .mention-pop {
    top: auto;
    bottom: 100%;
    max-height: min(15rem, 32dvh);
  }
  .cmt--panel .cmt__toolbar { padding: 0.25rem 0.4375rem 0.4375rem; gap: 0.25rem; border: 0; }
  .cmt--panel .cmt__toolbar-left { gap: 0.5rem; flex-wrap: wrap; }
  .cmt--panel .cmt__toolbar-left :global(.at__button > span),
  .cmt--panel .cmt__hint, .cmt--panel .cmt__kbd { display: none; }
  .cmt--panel .cmt__send { padding: 0.4375rem; }
  .cmt--panel .cmt__editor .cmt__send { padding-inline: 0.75rem; }
  @container (max-width: 18rem) {
    .cmt--panel .cmt__count { display: none; }
  }
  @media (prefers-reduced-motion: reduce) {
    .cmt__composer,
    .cmt__older-button,
    .cmt__send {
      transition: none;
    }
  }
</style>
