<script lang="ts">
  // LIF-244 — issue peek panel: a slide-over preview of an issue from the
  // list/board, without leaving the route. LIF-248: mounted once in
  // Layout.svelte (available on every authenticated route, not just
  // list/board) and driven by the peek.svelte.ts module singleton, so any
  // row/card/chip can open it via `openPeek(identifier)` without a prop
  // chain.
  //
  // Deliberately NOT a re-render of IssueDetail: no activity timeline, no
  // export/delete, no full comment thread — just enough to preview and
  // triage without a route change. "Open full view →" hands off to the
  // real detail route for everything else.
  //
  // Positioning: the panel slides in via Svelte's `fly` transition (like
  // Toaster.svelte) rather than a persistent `translate-x` Tailwind class.
  // This matters beyond aesthetics — a persistent CSS `transform` on an
  // ancestor establishes a new containing block for `position: fixed`
  // descendants (CSS spec), which would silently break Select.svelte's
  // fixed-position dropdown menu (it computes menu coordinates via
  // getBoundingClientRect(), i.e. real viewport coordinates, and expects
  // `position: fixed` to honor those relative to the viewport — not
  // relative to a transformed ancestor). Svelte's transition-driven
  // `transform` only exists as a CSS animation during the ~200ms
  // open/close and is removed once it settles, so at rest (the only time
  // a dropdown can be open) there's no transform in the ancestor chain and
  // Select behaves exactly as it does everywhere else in the app.
  import {
    resolveIssue,
    updateIssue,
    listModules,
    listLabels,
    listComments,
    getMyProjectRole,
    type Issue,
    type Module,
    type Label,
  } from "../api";
  import { safeLabelColor } from "../labelColors";
  import { deriveCanEdit } from "../projectRole.svelte";
  import { peekState, closePeek, notifyPeekSync, openPeek, peekBack, peekSelection } from "./peek.svelte";
  import { sheetDrag } from "../actions/sheetdrag"; // swipe-down dismiss (mobile sheet)
  import { updateIssueWithUndo } from "./state.svelte";
  import { toast } from "../toast/toast.svelte";
  import { STATUSES, PRIORITIES, statusLabel } from "./grouping";
  import { projectCodeOf } from "../references";
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import ProjectIcon from "../ProjectIcon.svelte";
  import Skeleton from "../Skeleton.svelte"; // LIF-281
  import CopyIdButton from "../CopyIdButton.svelte";
  import ClaimChip from "./ClaimChip.svelte"; // LIF-525
  import { liveClaim } from "./claims";
  import { describeDue, holdsOf } from "./holds";
  import WaitIcon from "./WaitIcon.svelte";
  import PersonAvatar from "./PersonAvatar.svelte";
  import { assignmentKind, describeAssignment } from "./assignees";
  import { RELATION_KINDS, relationsOf } from "./relations";
  import { startAutoRefresh } from "../autoRefresh.svelte";
  import { now } from "../now.svelte";
  import { ensureServerClock, serverDay, serverNow } from "../serverClock.svelte";
  import InlineTitle from "../InlineTitle.svelte";
  import Markdown from "../Markdown.svelte";
  import Select from "../Select.svelte";
  import { formatDate } from "../format";
  import { motionReduced } from "../theme";
  import { fly, fade } from "svelte/transition";
  import { tick, untrack } from "svelte";
  import { X, ArrowLeft, ArrowUpRight, CalendarDays, MessageSquare, Layers, SquareCheckBig, User } from "lucide-svelte";

  let {
    navigate,
  }: {
    navigate: (path: string) => void;
  } = $props();

  let issue = $state<Issue | null>(null);
  let modules = $state<Module[]>([]);
  let labels = $state<Label[]>([]);
  // The preview reads one bounded page of comments, so this is a count of
  // what that page held, not a thread total. `commentCountIsPartial` says
  // the real number is higher, and the badge renders "50+" rather than
  // passing a page length off as a total.
  let commentCount = $state<number | null>(null);
  let commentCountIsPartial = $state(false);
  let loading = $state(false);
  let error = $state("");
  let editable = $state(false);
  let selectIssue = $derived(peekState.open && editable && issue ? peekSelection(issue.id) : undefined);
  let permissionsChecked = $state(false);
  let permissionsFailed = $state(false);
  /** May the reader edit, by project, so following a relation and coming
   *  back doesn't take the controls away while the role is read again. */
  const roles = new Map<number, boolean>();

  // Guards against a stale fetch (for a since-superseded identifier)
  // landing after a newer one — "opening another issue while open swaps
  // content in place" means identifier can change while a fetch is still
  // in flight.
  let loadToken = 0;

  $effect(() => {
    const ident = peekState.identifier;
    if (!peekState.open || !ident) return;
    untrack(() => {
      const reopened = issue?.identifier === ident && permissionsChecked;
      if (peekState.trail.length === 0 && !returning) roles.clear();
      // What was read last time may have finished since.
      if (reopened) resetBlockers();
      void loadIssue(ident, reopened);
    });
  });

  $effect(() => {
    if (!peekState.open) return;
    return startAutoRefresh({
      refresh: () => (issue ? loadIssue(issue.identifier, true) : undefined),
      isBusy: () => loading || !permissionsChecked || saving > 0 || editingInPanel(),
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.issue_id === "number" &&
          (event.issue_id === issue?.id || [...blockerIssues.values()].some((b) => b.id === event.issue_id))) ||
        (event.type.startsWith("project.") && event.project_id === issue?.project_id),
    });
  });

  /** A refresh must not close an open menu or a title being typed. */
  function editingInPanel(): boolean {
    return !!sheetEl?.querySelector("textarea, input, [data-peek-property] [aria-expanded='true']");
  }

  /** `background` re-reads the issue on screen in place: no skeleton, and
   *  the reader's role is kept. */
  async function loadIssue(identifier: string, background = false) {
    const token = ++loadToken;
    if (!background) {
      loading = true;
      error = "";
    }
    const res = await resolveIssue(identifier);
    if (token !== loadToken) return;
    if (!res.ok) {
      // A refresh that failed on the way leaves what is on screen.
      if (background && res.status !== 404) return;
      // Covers both "deleted underneath us" and "never existed" — the
      // panel shows a quiet error instead of stale content.
      error = res.error;
      issue = null;
      loading = false;
      return;
    }
    if (!background) {
      resetBlockers();
      allBlockers = false;
      commentCount = null;
      commentCountIsPartial = false;
      // Until this read answers, only what was already learned about this
      // same project counts.
      const known = roles.get(res.data.project_id);
      permissionsChecked = known !== undefined;
      permissionsFailed = false;
      editable = known ?? false;
    }
    issue = res.data;
    loading = false;
    const blockersRead = loadBlockers(res.data);
    if (!background) void settlePlace(blockersRead);

    // Peek can open an issue from another project without changing the route.
    // Its capability must not borrow the background page's singleton role.
    const [modRes, lblRes, cmtRes, roleRes] = await Promise.all([
      listModules(res.data.project_id),
      listLabels(res.data.project_id),
      listComments(res.data.id),
      background ? null : getMyProjectRole(res.data.project_id),
    ]);
    if (token !== loadToken) return;
    if (roleRes) {
      permissionsChecked = true;
      permissionsFailed = !roleRes.ok;
      editable = roleRes.ok && deriveCanEdit({ role: roleRes.data.role, isAdmin: roleRes.data.is_admin });
      if (roleRes.ok) roles.set(res.data.project_id, editable);
      else roles.delete(res.data.project_id);
    }
    if (modRes.ok) modules = modRes.data;
    if (lblRes.ok) labels = lblRes.data;
    if (cmtRes.ok) {
      commentCount = cmtRes.data.items.length;
      commentCountIsPartial = cmtRes.data.hasMore;
    }
  }

  // ── What holds it ────────────────────────────────────
  // An issue names its blockers but not their status, so each is read after
  // the preview is already on screen.

  const MAX_BLOCKERS = 3;
  let blockerIssues = $state<Map<string, Issue>>(new Map());
  let blockersReady = $state(false);
  let allBlockers = $state(false);
  let blockerRead = 0;

  function resetBlockers() {
    blockerRead++;
    blockerIssues = new Map();
    blockersReady = false;
  }

  async function loadBlockers(source: Issue) {
    const read = ++blockerRead;
    const ids = [...new Set(source.blocked_by ?? [])];
    if (!ids.every((id) => blockerIssues.has(id))) blockersReady = false;
    const found = await Promise.all(ids.map((id) => resolveIssue(id)));
    if (read !== blockerRead) return;
    const next = new Map<string, Issue>();
    found.forEach((res, i) => {
      const other = res.ok ? res.data : blockerIssues.get(ids[i]);
      if (other) next.set(ids[i], other);
    });
    blockerIssues = next;
    blockersReady = true;
  }

  const clock = $derived(now());
  $effect(() => {
    if (peekState.open && (issue?.claim || issue?.waits?.length)) ensureServerClock(clock);
  });
  const holds = $derived(issue ? holdsOf(issue, blockerIssues, blockersReady, serverDay(clock)) : null);
  const shownBlockers = $derived(
    allBlockers ? (holds?.blockers ?? []) : (holds?.blockers.slice(0, MAX_BLOCKERS) ?? []),
  );
  const moreBlockers = $derived((holds?.blockers.length ?? 0) - shownBlockers.length);
  const due = $derived(issue ? describeDue(issue, clock) : null);
  // Blockers are listed above with their status.
  const otherRelations = $derived.by(() => {
    const shown = issue;
    if (!shown) return [];
    return RELATION_KINDS.filter((kind) => kind.field !== "blocked_by")
      .map((kind) => ({ kind, ids: relationsOf(shown, kind) }))
      .filter(({ ids }) => ids.length > 0);
  });

  const WAIT_TONE = {
    holding: "text-[var(--warn-text)]",
    due: "text-[var(--accent)]",
    overdue: "text-[var(--error)]",
  } as const;

  // ── Following a relation ─────────────────────────────
  // A linked issue opens in the same panel, with a way back to this one at
  // the same scroll position. Modified clicks keep the browser's meaning.

  let bodyEl = $state<HTMLElement | null>(null);
  let backEl = $state<HTMLButtonElement | null>(null);
  let returning: { from: string; scrollTop: number } | null = null;

  function openRelation(e: MouseEvent, id: string) {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    openPeek(id);
  }

  /** The button goes away with the click, so focus moves to what it added. */
  async function showAllBlockers() {
    const next = holds?.blockers[MAX_BLOCKERS]?.id;
    allBlockers = true;
    await tick();
    if (next) sheetEl?.querySelector<HTMLElement>(`[data-peek-relation="${CSS.escape(next)}"]`)?.focus({ preventScroll: true });
  }

  function goBack() {
    const from = peekState.identifier;
    const place = peekBack();
    returning = place && from ? { from, scrollTop: place.scrollTop } : null;
  }

  /** Put scroll and focus where they belong once another issue is shown. */
  async function settlePlace(blockersRead: Promise<void>) {
    const back = returning;
    returning = null;
    const token = loadToken;
    await tick();
    if (!bodyEl || token !== loadToken) return;
    bodyEl.scrollTop = back?.scrollTop ?? 0;
    const landed = bodyEl.scrollTop;
    const origin = () =>
      back ? sheetEl?.querySelector<HTMLElement>(`[data-peek-relation="${CSS.escape(back.from)}"]`) : null;
    const lostFocus = () => {
      const active = document.activeElement;
      return !active || active === document.body || active === sheetEl || active === backEl;
    };
    if (lostFocus()) (origin() ?? backEl ?? sheetEl)?.focus({ preventScroll: true });
    if (!back) return;
    // The link back may be a blocker, listed only once its status is read.
    await blockersRead;
    await tick();
    if (!bodyEl || token !== loadToken) return;
    if (bodyEl.scrollTop === landed) bodyEl.scrollTop = back.scrollTop;
    if (lostFocus()) origin()?.focus({ preventScroll: true });
  }

  // ── Mutations ─────────────────────────────────────────
  // Status/priority/module route through the shared undo layer (LIF-243) —
  // same toast + single-shot Undo as every other entry point. `onApplied`
  // updates this panel's own copy of `issue` AND forwards the patch to the
  // caller (IssueList) so the row/card behind the scrim reflects it live.

  // Bumped after every mutation attempt settles (success or failure) and
  // mixed into each Select's `{#key}` below. On success `issue.status` /
  // `.priority` / `.module_id` also changed, so the key would remount
  // anyway — but on failure `updateIssueWithUndo` never calls `onApplied`,
  // meaning the field prop never changes even though Select already
  // flipped its own internal display optimistically at click-time (before
  // the PUT resolved). Without `resyncTick` in the key, that failure would
  // leave the control silently stuck showing a value nothing ever
  // confirmed until the next unrelated remount. ProjectMembers.svelte's
  // role picker has the identical fix for the identical reason.
  let resyncTick = $state(0);
  let saving = 0;

  async function applyMeta(patch: Record<string, unknown>, prevPatch: Record<string, unknown>) {
    if (!issue || !editable) return;
    const id = issue.id;
    const identifier = issue.identifier;
    loadToken++; // a refresh already on its way predates this write
    saving++;
    await updateIssueWithUndo({
      id,
      identifier,
      patch,
      prevPatch,
      modules,
      onApplied: (applied) => {
        if (issue && issue.id === id) {
          if (permissionsChecked) loadToken++;
          issue = { ...issue, ...(applied as Partial<Issue>) };
        }
        notifyPeekSync(id, applied);
      },
    });
    saving--;
    resyncTick++;
  }

  function setStatus(value: string) {
    if (issue && value !== issue.status) applyMeta({ status: value }, { status: issue.status });
  }
  function setPriority(value: string) {
    if (issue && value !== issue.priority) applyMeta({ priority: value }, { priority: issue.priority });
  }
  function setModule(id: number | null) {
    if (issue && id !== issue.module_id) applyMeta({ module_id: id }, { module_id: issue.module_id });
  }

  // Title isn't a one-click-reversible value (it's free text), so it skips
  // the undo layer — mirrors IssueDetail's saveField for the same field.
  async function saveTitle(next: string) {
    if (!issue || !editable) return;
    const id = issue.id;
    loadToken++;
    saving++;
    const res = await updateIssue(id, { title: next });
    saving--;
    if (res.ok) {
      if (issue && issue.id === id) issue = res.data;
      notifyPeekSync(id, { title: next });
    } else {
      toast(`Couldn't save ${issue.identifier}: ${res.error}`, { kind: "error" });
    }
  }

  function openFullView() {
    if (!issue) return;
    const path = `/${projectCodeOf(issue.identifier)}/issues/${issue.identifier}`;
    closePeek();
    navigate(path);
  }

  function moduleEmoji(id: number | null): string | null {
    if (id == null) return null;
    return modules.find((m) => m.id === id)?.emoji ?? null;
  }

  const statusOptions = STATUSES.map((s) => ({
    value: s,
    label: s[0].toUpperCase() + s.slice(1),
  }));
  const priorityOptions = PRIORITIES.map((p) => ({
    value: p,
    label: p === "none" ? "No priority" : p[0].toUpperCase() + p.slice(1),
  }));
  let moduleOptions = $derived([
    { value: null as number | null, label: "No module" },
    ...modules.map((m) => ({ value: m.id as number | null, label: m.name })),
  ]);

  // The description opens clamped, so the editable fields sit near the top
  // (on a phone they are why the sheet was opened). Show more reveals the
  // rest in place.
  let descEl = $state<HTMLDivElement | null>(null);
  const descExpanded = $derived(peekState.descExpanded);
  let descClamped = $state(false);
  $effect(() => {
    const el = descEl;
    if (!el) return;
    const measure = () => {
      descClamped = !descExpanded && el.scrollHeight > el.clientHeight + 2;
    };
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    if (el.firstElementChild) ro.observe(el.firstElementChild);
    measure();
    return () => ro.disconnect();
  });

  // ── Panel transition ─────────────────────────────────
  // Slides from the right on md+ (side panel), from the bottom on mobile
  // (bottom sheet) — see the mobile-vs-desktop layout classes below.
  // Respects the appearance system's reduced-motion setting like every
  // other transition in the app (Toaster, etc).
  function isMobileViewport(): boolean {
    return typeof window !== "undefined" && window.innerWidth < 768;
  }
  function panelInParams() {
    if (motionReduced()) return { duration: 0 };
    return isMobileViewport() ? { y: 480, duration: 240 } : { x: 480, duration: 240 };
  }
  // Swipe-down dismiss (mobile): sheetDrag slides the sheet off and latches
  // it `visibility: hidden` before closing, so the out: transition below can
  // play (or not) without ever making the sheet reappear. No special-casing
  // needed here — see sheetdrag.ts's module doc.
  let sheetEl = $state<HTMLElement | null>(null);
  function panelOutParams() {
    if (motionReduced()) return { duration: 0 };
    return isMobileViewport() ? { y: 480, duration: 180 } : { x: 480, duration: 180 };
  }
  function scrimParams() {
    return motionReduced() ? { duration: 0 } : { duration: 180 };
  }

  // Keyboard focus: the panel takes focus when it opens, so Tab starts
  // inside the preview instead of on the page behind the scrim, and goes
  // back to whatever opened it (a row, a card, a chip) when it closes.
  let opener: HTMLElement | null = null;
  $effect(() => {
    if (!peekState.open) return;
    const active = document.activeElement;
    opener = active instanceof HTMLElement && active !== document.body ? active : null;
    tick().then(() => {
      if (sheetEl && !sheetEl.contains(document.activeElement)) sheetEl.focus({ preventScroll: true });
    });
    return () => {
      const el = opener;
      opener = null;
      const now = document.activeElement;
      const focusLeftWithPanel = !now || now === document.body || (sheetEl?.contains(now) ?? false);
      if (el?.isConnected && focusLeftWithPanel) el.focus({ preventScroll: true });
    };
  });

  function trapTab(e: KeyboardEvent) {
    if (!sheetEl) return;
    const items = [
      ...sheetEl.querySelectorAll<HTMLElement>(
        "button:not([disabled]), [href], input:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])",
      ),
    ].filter((el) => el.offsetParent !== null);
    if (items.length === 0) return;
    const first = items[0];
    const last = items[items.length - 1];
    const now = document.activeElement;
    if (e.shiftKey && (now === first || now === sheetEl)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && now === last) {
      e.preventDefault();
      first.focus();
    } else if (!sheetEl.contains(now)) {
      e.preventDefault();
      first.focus();
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (!peekState.open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      closePeek();
    } else if (e.key === "Tab") {
      trapTab(e);
    }
  }
</script>

<!-- `<svelte:window>` must be a top-level tag (can't live inside the
     `{#if peekState.open}` block below), so the open-guard lives inside
     handleKeydown instead — this listener is a permanent no-op cost while
     the panel is closed. -->
<svelte:window onkeydown={handleKeydown} />

{#if peekState.open}
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <!-- Deliberately doesn't touch body/html overflow — the list/board
       behind the scrim stays exactly as scrollable as it was; peek is a
       lightweight preview, not a scroll-locking modal. -->
  <div
    class="fixed inset-0 z-[90] bg-black/30 backdrop-blur-[1px]"
    onclick={closePeek}
    transition:fade={scrimParams()}
  ></div>

  <div
    class="fixed z-[95] flex flex-col bg-[var(--surface)] shadow-2xl outline-none
           inset-x-0 bottom-0 max-h-[85dvh] rounded-t-[1.25rem] border-t border-[var(--border)]
           pb-[env(safe-area-inset-bottom)]
           md:inset-y-0 md:right-0 md:left-auto md:bottom-auto
           md:h-full md:max-h-none md:w-[480px] md:max-w-[92vw]
           md:rounded-none md:border-t-0 md:border-l"
    bind:this={sheetEl}
    in:fly={panelInParams()}
    out:fly={panelOutParams()}
    tabindex="-1"
    role="dialog"
    aria-modal="true"
    aria-label={issue ? `${issue.identifier} preview` : "Issue preview"}
  >
    <!-- Grab zone: pill + header. On mobile, dragging anywhere here slides
         the sheet down to dismiss (sheetdrag.ts); the pill is the visual
         hint that this is possible. Scrim click and the X still work. -->
    <div
      class="shrink-0"
      use:sheetDrag={{ sheet: () => sheetEl, onDismiss: closePeek }}
    >
    <!-- Drag-handle visual (mobile bottom sheet only). -->
    <div class="md:hidden flex justify-center pt-2 pb-1 shrink-0">
      <div class="h-1 w-9 rounded-full bg-[var(--border)]"></div>
    </div>

    <!-- Header: identifier + copy + close. Stays put while the body below
         scrolls. -->
    <div class="flex items-center gap-2 px-[1.125rem] md:px-5 pt-1 pb-1 md:pt-4">
      {#if peekState.trail.length > 0}
        {@const label = `Back to ${peekState.trail[peekState.trail.length - 1].identifier}`}
        <button
          bind:this={backEl}
          class="size-7 -ml-1.5 pointer-coarse:size-11 pointer-coarse:-ml-3 shrink-0
                 flex items-center justify-center rounded-md
                 text-[var(--text-muted)] hover:text-[var(--text)]
                 hover:bg-[var(--bg-subtle)] transition-colors"
          aria-label={label}
          title={label}
          data-peek-back
          onclick={goBack}
        >
          <ArrowLeft size={16} />
        </button>
      {/if}
      {#if issue}
        <!-- `label` echoes the visible identifier so the accessible name is
             "Copy LIF-42", keeping the pill's visible text inside its name
             (WCAG 2.5.3) rather than the generic "Copy identifier". -->
        <CopyIdButton
          value={issue.identifier}
          label={issue.identifier}
          iconSize={14}
          class="group inline-flex items-center gap-2 h-8 -ml-1 px-1 rounded-md text-caption font-mono
                 text-[var(--text-muted)] hover:text-[var(--accent)] hover:bg-[var(--bg-subtle)] transition-colors"
        >
          {issue.identifier}
        </CopyIdButton>
        {#if commentCount !== null && commentCount > 0}
          <span
            class="inline-flex items-center gap-1 text-caption text-[var(--text-faint)]"
            title={commentCountIsPartial
              ? `${commentCount} or more comments`
              : `${commentCount} comment${commentCount === 1 ? "" : "s"}`}
          >
            <MessageSquare size={12} />
            {commentCount}{commentCountIsPartial ? "+" : ""}
          </span>
        {/if}
      {/if}
      <div class="flex-1"></div>
      <button
        class="size-7 pointer-coarse:size-10 pointer-coarse:-mr-1.5 shrink-0
               flex items-center justify-center rounded-md
               text-[var(--text-faint)] hover:text-[var(--text)]
               hover:bg-[var(--bg-subtle)] transition-colors"
        aria-label="Close preview"
        onclick={closePeek}
      >
        <X size={16} />
      </button>
    </div>
    </div>

    <!-- Body: its own scroll region, independent of the list behind it. -->
    <div
      bind:this={bodyEl}
      class="flex-1 min-h-0 overflow-y-auto px-[1.125rem] md:px-5 pt-1 pb-4"
      data-peek-body
      onscroll={() => (peekState.scrollTop = bodyEl?.scrollTop ?? 0)}
    >
      {#if loading && !issue}
        <!-- LIF-281: body skeleton mirroring the loaded layout below so the
             panel doesn't reflow when the issue lands — the header/footer
             chrome is already outside this branch. Order + spacing match:
             the InlineTitle bar (text-title mb-4), the status/priority/
             module meta row (flex flex-wrap gap-2 mb-4), the full-bleed
             divider (border-t -mx-4 mb-4), then description lines. -->
        <div>
          <!-- Title (InlineTitle md → text-title mb-4, py-1). -->
          <Skeleton variant="bar" class="h-6 w-3/4 mt-1 mb-5" />
          <!-- Meta row: status / priority / module Selects. -->
          <div class="flex flex-wrap items-center gap-2 mb-4">
            <Skeleton variant="bar" class="h-7 w-24 rounded-md" />
            <Skeleton variant="bar" class="h-7 w-24 rounded-md" />
            <Skeleton variant="bar" class="h-7 w-28 rounded-md" />
          </div>
          <!-- Full-bleed divider, same as the loaded body. -->
          <div class="border-t border-[var(--border)] -mx-4 mb-4"></div>
          <!-- Description lines. -->
          <div class="flex flex-col gap-2.5">
            <Skeleton variant="bar" class="h-3.5 w-full" />
            <Skeleton variant="bar" class="h-3.5 w-full" />
            <Skeleton variant="bar" class="h-3.5 w-5/6" />
            <Skeleton variant="bar" class="h-3.5 w-2/3" />
          </div>
        </div>
      {:else if error}
        <div class="flex flex-col items-center gap-2 py-16 text-center">
          <p class="text-body-sm text-[var(--text-muted)]">Couldn't load this issue.</p>
          <p class="text-caption text-[var(--text-faint)] break-words max-w-full">{error}</p>
          {#if peekState.identifier}
            <button
              class="mt-2 text-body-sm text-[var(--text-muted)] border border-[var(--border)]
                     px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={() => peekState.identifier && loadIssue(peekState.identifier)}
            >
              Try again
            </button>
          {/if}
        </div>
      {:else if issue}
        <InlineTitle value={issue.title} {editable} size="md" onSave={saveTitle} />
        {#if !editable}
          <p class="text-caption text-[var(--text-faint)] mb-3">
            {permissionsFailed ? "Editing permissions could not be checked." : permissionsChecked ? "Read-only access" : "Checking editing permissions..."}
          </p>
        {/if}

        <!-- Description, clamped until asked for. Rendered read-only (hover
             cards on auto-linked identifiers come free from Markdown). -->
        {#if issue.description}
          <div
            bind:this={descEl}
            class="min-w-0 break-words text-[var(--text-muted)] {descExpanded ? '' : 'max-h-[6.5rem] overflow-hidden'}
                   {descClamped ? '[mask-image:linear-gradient(to_bottom,#000_60%,transparent)]' : ''}"
            data-peek-description
          >
            <div><Markdown content={issue.description} /></div>
          </div>
          {#if descClamped || descExpanded}
            <button
              class="mt-1 text-body-sm font-medium text-[var(--accent)] hover:underline underline-offset-2"
              aria-expanded={descExpanded}
              onclick={() => (peekState.descExpanded = !descExpanded)}
            >
              {descExpanded ? "Show less" : "Show more"}
            </button>
          {/if}
        {:else}
          <p class="text-body-sm text-[var(--text-faint)] italic">
            {editable ? "No description yet. Open the issue to write one." : "No description"}
          </p>
        {/if}

        <!-- Status / priority / module, one labelled row each. Each Select
             is keyed by its current server value so a failed mutation
             (updateIssueWithUndo returns without calling onApplied) or an
             Undo re-mounts the control from truth instead of leaving it
             stuck on an optimistic value nothing ever confirmed. -->
        {#snippet property(name: string, value: import("svelte").Snippet)}
          <div class="min-h-[2.875rem] flex items-center gap-3 border-t border-[var(--border)]" data-peek-property={name}>
            <span class="shrink-0 text-body-sm text-[var(--text-muted)]">{name}</span>
            <span class="flex-1"></span>
            {@render value()}
          </div>
        {/snippet}
        {#snippet statusValue(opt: { value: string | number | null; label: string })}
          <span class="flex items-center gap-2 text-body-sm font-medium text-[var(--text)]">
            <StatusIcon status={String(opt.value)} size={15} />
            {opt.label}
          </span>
        {/snippet}
        {#snippet priorityValue(opt: { value: string | number | null; label: string })}
          <span class="flex items-center gap-2 text-body-sm font-medium text-[var(--text)]">
            <PriorityIcon priority={String(opt.value)} size={15} />
            {opt.label}
          </span>
        {/snippet}
        {#snippet moduleValue(opt: { value: string | number | null; label: string })}
          <span class="flex items-center gap-2 min-w-0 text-body-sm font-medium text-[var(--text)]">
            {#if moduleEmoji(opt.value as number | null)}
              <ProjectIcon value={moduleEmoji(opt.value as number | null)} size={15} class="shrink-0" />
            {:else}
              <Layers size={15} class="text-[var(--text-faint)] shrink-0" />
            {/if}
            <span class="truncate">{opt.label}</span>
          </span>
        {/snippet}

        <div class="mt-4 mb-4 border-b border-[var(--border)]">
          {#snippet statusField()}
            {#if editable}
              {#key `${issue!.status}:${resyncTick}`}
                <Select
                  options={statusOptions}
                  value={issue!.status}
                  onchange={(opt) => setStatus(String(opt.value))}
                  plain
                  ariaLabel="Status"
                  class="-mr-2"
                >
                  {#snippet renderSelected(opt)}{@render statusValue(opt)}{/snippet}
                  {#snippet renderOption(opt, isSelected)}
                    <span class="flex items-center gap-2 text-body-sm {isSelected ? 'text-[var(--accent)] font-medium' : 'text-[var(--text)]'}">
                      <StatusIcon status={String(opt.value)} size={13} />
                      {opt.label}
                    </span>
                  {/snippet}
                </Select>
              {/key}
            {:else}
              {@render statusValue(statusOptions.find((o) => o.value === issue?.status) ?? { value: issue!.status, label: issue!.status })}
            {/if}
          {/snippet}
          {@render property("Status", statusField)}

          {#snippet priorityField()}
            {#if editable}
              {#key `${issue!.priority}:${resyncTick}`}
                <Select
                  options={priorityOptions}
                  value={issue!.priority}
                  onchange={(opt) => setPriority(String(opt.value))}
                  plain
                  ariaLabel="Priority"
                  class="-mr-2"
                >
                  {#snippet renderSelected(opt)}{@render priorityValue(opt)}{/snippet}
                  {#snippet renderOption(opt, isSelected)}
                    <span class="flex items-center gap-2 text-body-sm {isSelected ? 'text-[var(--accent)] font-medium' : 'text-[var(--text)]'}">
                      <PriorityIcon priority={String(opt.value)} size={13} />
                      {opt.label}
                    </span>
                  {/snippet}
                </Select>
              {/key}
            {:else}
              {@render priorityValue(priorityOptions.find((o) => o.value === issue?.priority) ?? { value: issue!.priority, label: issue!.priority })}
            {/if}
          {/snippet}
          {@render property("Priority", priorityField)}

          {#snippet moduleField()}
            {#if editable && modules.length > 0}
              {#key `${issue!.module_id}:${resyncTick}`}
                <Select
                  options={moduleOptions}
                  value={issue!.module_id}
                  onchange={(opt) => setModule(opt.value as number | null)}
                  plain
                  ariaLabel="Module"
                  class="-mr-2 min-w-0 max-w-[65%]"
                >
                  {#snippet renderSelected(opt)}{@render moduleValue(opt)}{/snippet}
                  {#snippet renderOption(opt, isSelected)}
                    <span class="flex items-center gap-2 text-body-sm {isSelected ? 'text-[var(--accent)] font-medium' : 'text-[var(--text)]'}">
                      {#if moduleEmoji(opt.value as number | null)}
                        <ProjectIcon value={moduleEmoji(opt.value as number | null)} size={13} class="shrink-0" />
                      {:else}
                        <Layers size={13} class="text-[var(--text-faint)] shrink-0" />
                      {/if}
                      {opt.label}
                    </span>
                  {/snippet}
                </Select>
              {/key}
            {:else}
              {@render moduleValue({
                value: issue!.module_id,
                label: issue!.module_id == null ? "No module" : modules.find((m) => m.id === issue?.module_id)?.name ?? `Module #${issue!.module_id}`,
              })}
            {/if}
          {/snippet}
          {@render property("Module", moduleField)}

          <!-- Who has it, when it is due and what still holds it. Each row
               is there only when it has something to say. -->
          {#if assignmentKind(issue) !== "agents"}
            {#snippet assigneeField()}
              <span class="min-w-0 py-2 flex items-center gap-2 text-body-sm font-medium text-[var(--text)]">
                {#if issue!.assignees?.length}
                  <span class="shrink-0 inline-flex -space-x-1">
                    {#each issue!.assignees.slice(0, 3) as person (person.user_id)}
                      <PersonAvatar {person} size="xs" ring />
                    {/each}
                  </span>
                {:else}
                  <User size={15} class="shrink-0 text-[var(--text-faint)]" />
                {/if}
                <span class="min-w-0 [overflow-wrap:anywhere]">{describeAssignment(issue!)}</span>
              </span>
            {/snippet}
            {@render property("Assigned to", assigneeField)}
          {/if}

          {#if due}
            {#snippet dueField()}
              <span class="flex items-center gap-2 text-body-sm font-medium {due!.tone || 'text-[var(--text)]'}">
                <CalendarDays size={15} class="shrink-0 {due!.tone ? '' : 'text-[var(--text-faint)]'}" />
                {due!.value}
              </span>
            {/snippet}
            {@render property("Due", dueField)}
          {/if}

          {#each holds?.waits ?? [] as { wait, state, headline } (wait.id)}
            <div
              class="min-h-[2.875rem] py-2.5 flex items-start gap-2 border-t border-[var(--border)] text-body-sm"
              data-peek-wait={state}
            >
              <span class="shrink-0 h-[1lh] inline-flex items-center {WAIT_TONE[state]}"><WaitIcon {wait} {state} size={15} /></span>
              <div class="min-w-0 [overflow-wrap:anywhere]">
                <p class={state === "overdue" ? "font-medium text-[var(--error)]" : "text-[var(--text)]"}>{headline}</p>
                {#if wait.note}<p class="text-[var(--text-muted)]">{wait.note}</p>{/if}
              </div>
            </div>
          {/each}

          {#if holds && (shownBlockers.length > 0 || holds.hidden || holds.checking)}
            <div class="relation-row" data-peek-blockers>
              <span class="relation-label">Blocked by</span>
              <ul class="min-w-0 flex flex-col items-start m-0 p-0 list-none">
                {#each shownBlockers as { id, other } (id)}
                  <li class="max-w-full">
                    <a
                      href={`#/${projectCodeOf(id)}/issues/${id}`}
                      class="relation-link"
                      title={other ? `${id}: ${other.title} (${statusLabel(other.status)})` : id}
                      data-peek-relation={id}
                      onclick={(e) => openRelation(e, id)}
                    >
                      {#if other}<span class="shrink-0"><StatusIcon status={other.status} size={14} /></span>{/if}
                      <span class="shrink-0 font-mono text-caption">{id}</span>
                      {#if other}<span class="truncate text-[var(--text-muted)]">{other.title}</span>{/if}
                    </a>
                  </li>
                {/each}
                {#if holds.hidden}<li class="relation-text" data-peek-hidden>An issue you can't see</li>{/if}
                {#if moreBlockers > 0}
                  <li>
                    <button class="relation-link text-[var(--text-muted)]" onclick={showAllBlockers}>
                      {moreBlockers} more
                    </button>
                  </li>
                {/if}
                {#if holds.checking}<li class="relation-text text-[var(--text-faint)]" data-peek-checking>Checking status</li>{/if}
              </ul>
            </div>
          {/if}

          {#each otherRelations as { kind, ids } (kind.field)}
            <div class="relation-row" data-peek-relations={kind.field}>
              <span class="relation-label">{kind.label}</span>
              <ul class="min-w-0 flex flex-wrap justify-end gap-x-3 m-0 p-0 list-none">
                {#each ids as id (id)}
                  <li>
                    <a
                      href={`#/${projectCodeOf(id)}/issues/${id}`}
                      class="relation-link font-mono text-caption"
                      data-peek-relation={id}
                      onclick={(e) => openRelation(e, id)}
                    >
                      {id}
                    </a>
                  </li>
                {/each}
              </ul>
            </div>
          {/each}
        </div>

        <!-- LIF-525: the worker holding it right now. -->
        {#if liveClaim(issue.claim, serverNow(now()))}
          <div class="flex mb-4"><ClaimChip claim={issue.claim} /></div>
        {/if}

        <!-- Labels — read-only chips (edit lives in the full detail view). -->
        {#if issue.labels.length > 0}
          <div class="flex flex-wrap gap-1.5 mb-4">
            {#each issue.labels as lbl}
              {@const labelObj = labels.find((l) => l.name === lbl)}
              <span
                class="max-w-full break-words text-caption font-medium px-2 py-0.5 rounded-full border"
                style={labelObj
                  ? `color: ${safeLabelColor(labelObj.color)}; border-color: ${safeLabelColor(labelObj.color)}40; background: ${safeLabelColor(labelObj.color)}10;`
                  : "border-color: var(--border);"}
              >
                {lbl}
              </span>
            {/each}
          </div>
        {/if}

        <p class="text-caption text-[var(--text-faint)]">
          Updated {formatDate(issue.updated_at)}
        </p>
      {/if}
    </div>

    <!-- Footer: start a selection here (the list's way in on a phone), or
         hand off to the real editor for everything peek doesn't cover. -->
    {#if issue}
      <div class="shrink-0 px-[1.125rem] md:px-5 pt-2 pb-3 flex items-center justify-between gap-2">
        {#if selectIssue}
          <button
            class="h-10 -ml-2 px-2 inline-flex items-center gap-2 rounded-md text-body-sm font-medium
                   text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
            data-peek-select
            onclick={() => { selectIssue?.(); closePeek(); }}
          >
            <SquareCheckBig size={16} />
            Select
          </button>
        {:else}
          <span></span>
        {/if}
        <button
          class="h-10 px-3.5 inline-flex items-center gap-2 rounded-lg text-body-sm font-semibold
                 text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]
                 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--btn-success)]
                 focus-visible:ring-offset-1 focus-visible:ring-offset-[var(--surface)]"
          onclick={openFullView}
        >
          <ArrowUpRight size={16} />
          Open issue
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .relation-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.75rem;
    min-height: 2.875rem;
    padding-block: 0.4375rem;
    border-top: 1px solid var(--border);
    font-size: var(--text-body-sm);
  }
  .relation-label {
    flex-shrink: 0;
    line-height: 2rem;
    color: var(--text-muted);
  }
  .relation-link,
  .relation-text {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2rem;
    max-width: 100%;
  }
  .relation-link {
    color: var(--text);
    text-decoration: none;
    border-radius: 0.25rem;
    cursor: pointer;
  }
  .relation-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  @media (hover: hover) {
    .relation-link:hover {
      color: var(--accent);
    }
  }
  @media (pointer: coarse) {
    .relation-row {
      padding-block: 0;
    }
    .relation-label {
      line-height: 2.8125rem;
    }
    .relation-link,
    .relation-text {
      min-height: 2.8125rem;
      min-width: 2.75rem;
    }
    [data-peek-relations] .relation-link {
      justify-content: flex-end;
    }
  }
</style>
