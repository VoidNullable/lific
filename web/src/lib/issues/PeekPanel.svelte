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
  import { deriveCanEdit, projectRole } from "../projectRole.svelte";
  import { isSignedOut } from "../signedOut";
  import { cachedProject, peekProjectModel } from "../sync/readModel.svelte";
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
  import { describeDue, holdsOf, type BlockerIssue } from "./holds";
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
  import { onMount, tick, untrack } from "svelte";
  import { X, ArrowLeft, ArrowUpRight, CalendarDays, ChevronRight, MessageSquare, Layers, SquareCheckBig, User } from "lucide-svelte";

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
  /** The role came after the first frame, so the fields keep the width of
   *  their chevrons whatever it turned out to be. */
  let roleLate = $state(false);
  /** Whose `modules` and `labels` these are; null while they are read. */
  let detailsProject = $state<number | null>(null);
  /** False until everything around the issue has been read once. */
  let settled = false;
  /** Issues read since the panel opened, for an instant way back. */
  const seen = new Map<string, Issue>();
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
      if (peekState.trail.length === 0 && !returning) {
        roles.clear();
        seen.clear();
        if (issue && issue.identifier !== ident) issue = null;
      }
      // A way back is drawn from memory at once and read again behind it.
      const known = seen.get(ident);
      if (known && issue?.identifier !== ident) show(known);
      else if (issue?.identifier === ident) seedBlockers(issue);
      const onScreen = issue?.identifier === ident;
      void loadIssue(ident, onScreen && permissionsChecked);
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
      settled = false;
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
    if (issue?.id === res.data.id) {
      issue = res.data;
      addBlockers(res.data);
    } else {
      show(res.data);
    }
    seen.set(identifier, res.data);
    loading = false;
    void loadBlockers(res.data);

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
    detailsProject = res.data.project_id;
    settled = true;
    if (cmtRes.ok) {
      commentCount = cmtRes.data.items.length;
      commentCountIsPartial = cmtRes.data.hasMore;
    }
  }

  /** Put another issue on screen. Everything drawn here keeps its place:
   *  what is still being read fills in or is added, and never pushes. */
  function show(next: Issue) {
    if (detailsProject !== next.project_id) {
      modules = [];
      labels = [];
      detailsProject = null;
    }
    allBlockers = false;
    commentCount = null;
    commentCountIsPartial = false;
    const known = knownRole(next.project_id);
    permissionsChecked = known !== undefined;
    permissionsFailed = false;
    roleLate = known === undefined;
    editable = known ?? false;
    seedBlockers(next);
    issue = next;
    backTo = peekState.trail.at(-1)?.identifier ?? null;
    void settlePlace();
  }

  /** May the reader edit in this project, if that was already learned. */
  function knownRole(projectId: number): boolean | undefined {
    if (isSignedOut()) return false;
    const known = roles.get(projectId);
    if (known !== undefined) return known;
    return projectRole.known && projectRole.projectId === projectId ? projectRole.canEdit : undefined;
  }

  /** The list's own copy of an issue, when its project has been opened. */
  function listed(identifier: string) {
    const project = cachedProject(projectCodeOf(identifier));
    return project ? peekProjectModel(project.id)?.issueList.find((row) => row.identifier === identifier) : undefined;
  }

  /** What the header can say before the issue is read. */
  const heading = $derived.by(() => {
    if (issue) return { identifier: issue.identifier, title: issue.title };
    const identifier = peekState.identifier;
    return identifier && !error ? { identifier, title: untrack(() => listed(identifier)?.title) } : null;
  });

  // ── What holds it ────────────────────────────────────
  // An issue names its blockers but not their status. The project's list
  // usually knows it, so the answer is there in the first frame, and each
  // blocker is then read to confirm it. One the list doesn't know gets a row
  // that says so and keeps it, even if it turns out to be done.

  const MAX_BLOCKERS = 3;
  let blockerIssues = $state<Map<string, BlockerIssue>>(new Map());
  let blockersReady = $state(false);
  let unknownAtFirst = $state<Set<string>>(new Set());
  let allBlockers = $state(false);
  let blockerRead = 0;

  function seedBlockers(source: Issue) {
    blockerRead++;
    blockerIssues = new Map();
    unknownAtFirst = new Set();
    addBlockers(source);
  }

  function addBlockers(source: Issue) {
    const next = new Map(blockerIssues);
    const unknown = new Set(unknownAtFirst);
    for (const id of source.blocked_by ?? []) {
      if (next.has(id)) continue;
      const row = listed(id);
      const read = seen.get(id);
      const known = read && (read.seq ?? 0) >= (row?.seq ?? 0) ? read : row;
      if (known) next.set(id, known);
      else unknown.add(id);
    }
    blockerIssues = next;
    unknownAtFirst = unknown;
    blockersReady = (source.blocked_by ?? []).every((id) => next.has(id));
  }

  async function loadBlockers(source: Issue) {
    const read = ++blockerRead;
    const ids = [...new Set(source.blocked_by ?? [])];
    const found = await Promise.all(ids.map((id) => resolveIssue(id)));
    if (read !== blockerRead) return;
    const next = new Map<string, BlockerIssue>();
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
  const blockerRows = $derived.by(() => {
    const open = new Set(holds?.blockers.map((b) => b.id));
    return [...new Set(issue?.blocked_by ?? [])]
      .filter((id) => open.has(id) || unknownAtFirst.has(id))
      .map((id) => ({ id, other: blockerIssues.get(id) }));
  });
  const shownBlockers = $derived(allBlockers ? blockerRows : blockerRows.slice(0, MAX_BLOCKERS));
  const moreBlockers = $derived(blockerRows.length - shownBlockers.length);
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
  /** The way back from the issue on screen, which stays until the next one
   *  is ready to replace it. */
  let backTo = $state<string | null>(null);
  let returning: { from: string; scrollTop: number } | null = null;

  function openRelation(e: MouseEvent, id: string) {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    if (!loading) openPeek(id);
  }

  /** The button goes away with the click, so focus moves to what it added. */
  async function showAllBlockers() {
    const next = blockerRows[MAX_BLOCKERS]?.id;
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
  async function settlePlace() {
    const back = returning;
    returning = null;
    const shown = issue?.id;
    await tick();
    if (!bodyEl || shown !== issue?.id) return;
    bodyEl.scrollTop = back?.scrollTop ?? 0;
    const active = document.activeElement;
    if (active && active !== document.body && active !== sheetEl && active !== backEl) return;
    const origin = back && sheetEl?.querySelector<HTMLElement>(`[data-peek-relation="${CSS.escape(back.from)}"]`);
    (origin || backEl || sheetEl)?.focus({ preventScroll: true });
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
          seen.set(issue.identifier, issue);
        }
        notifyPeekSync(id, applied);
      },
    });
    saving--;
    resyncTick++;
    finishReading(id);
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
      if (issue && issue.id === id) {
        issue = res.data;
        seen.set(issue.identifier, issue);
      }
      notifyPeekSync(id, { title: next });
    } else {
      toast(`Couldn't save ${issue.identifier}: ${res.error}`, { kind: "error" });
    }
    finishReading(id);
  }

  /** A write made while the preview was still filling in dropped that read. */
  function finishReading(id: number) {
    if (!settled && issue?.id === id) void loadIssue(issue.identifier, true);
  }

  function openFullView() {
    const identifier = heading?.identifier;
    if (!identifier) return;
    const path = `/${projectCodeOf(identifier)}/issues/${identifier}`;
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
  // The panel's file can arrive after the click that opened it. Drawn one
  // step after mounting, it still slides in instead of appearing in place.
  let mounted = $state(false);
  onMount(() => void (mounted = true));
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

{#if peekState.open && mounted}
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
           inset-x-0 bottom-0 h-[85dvh] rounded-t-[1.25rem] border-t border-[var(--border)]
           pb-[env(safe-area-inset-bottom)]
           md:inset-y-0 md:right-0 md:left-auto md:bottom-auto
           md:h-full md:w-[480px] md:max-w-[92vw]
           md:rounded-none md:border-t-0 md:border-l"
    bind:this={sheetEl}
    in:fly={panelInParams()}
    out:fly={panelOutParams()}
    tabindex="-1"
    role="dialog"
    aria-modal="true"
    aria-label={heading ? `${heading.identifier} preview` : "Issue preview"}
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
      {#if backTo}
        {@const label = `Back to ${backTo}`}
        <button
          bind:this={backEl}
          class="size-7 -ml-1.5 pointer-coarse:size-11 pointer-coarse:-ml-3 pointer-coarse:-my-0.5 shrink-0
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
      {#if heading}
        <!-- `label` echoes the visible identifier so the accessible name is
             "Copy LIF-42", keeping the pill's visible text inside its name
             (WCAG 2.5.3) rather than the generic "Copy identifier". -->
        <CopyIdButton
          value={heading.identifier}
          label={heading.identifier}
          iconSize={14}
          class="group inline-flex items-center gap-2 h-8 -ml-1 px-1 rounded-md text-caption font-mono
                 text-[var(--text-muted)] hover:text-[var(--accent)] hover:bg-[var(--bg-subtle)] transition-colors"
        >
          {heading.identifier}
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
        <!-- The title sits where it will stay. The rest is a placeholder: the
             description's height isn't known until the issue is read. -->
        <div class="peek-title">
          {#if heading?.title}
            <InlineTitle value={heading.title} editable={false} size="md" onSave={() => {}} />
          {:else}
            <Skeleton variant="bar" class="h-6 w-3/4 mt-2.5 mb-6" />
          {/if}
        </div>
        <div class="flex flex-col gap-2.5" data-peek-skeleton>
          <Skeleton variant="bar" class="h-3.5 w-full" />
          <Skeleton variant="bar" class="h-3.5 w-2/3" />
          <Skeleton variant="bar" class="h-7 w-full mt-4" />
          <Skeleton variant="bar" class="h-7 w-full" />
          <Skeleton variant="bar" class="h-7 w-full" />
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
        <div class="peek-title"><InlineTitle value={issue.title} {editable} size="md" onSave={saveTitle} /></div>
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
            No description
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
        <!-- A value that can't be changed, or not yet: the chevron holds its
             space so the control lands exactly on top. -->
        {#snippet fixedValue(value: import("svelte").Snippet, pending: boolean)}
          <span class="flex items-center gap-1.5 min-w-0">
            {@render value()}
            {#if roleLate || editable}
              <ChevronRight size={14} class="shrink-0 mr-px text-[var(--text-faint)] {pending ? '' : 'invisible'}" />
            {/if}
          </span>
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
              {#snippet value()}{@render statusValue(statusOptions.find((o) => o.value === issue?.status) ?? { value: issue!.status, label: issue!.status })}{/snippet}
              {@render fixedValue(value, !permissionsChecked)}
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
              {#snippet value()}{@render priorityValue(priorityOptions.find((o) => o.value === issue?.priority) ?? { value: issue!.priority, label: issue!.priority })}{/snippet}
              {@render fixedValue(value, !permissionsChecked)}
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
              {#snippet value()}
                {#if issue!.module_id != null && detailsProject !== issue!.project_id}
                  <Skeleton variant="bar" class="h-3.5 w-20" />
                {:else}
                  {@render moduleValue({
                    value: issue!.module_id,
                    label: issue!.module_id == null ? "No module" : modules.find((m) => m.id === issue?.module_id)?.name ?? `Module #${issue!.module_id}`,
                  })}
                {/if}
              {/snippet}
              {@render fixedValue(value, !permissionsChecked || detailsProject !== issue!.project_id)}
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

          {#if holds && (shownBlockers.length > 0 || holds.hidden)}
            <div class="relation-row" data-peek-blockers>
              <span class="relation-label">Blocked by</span>
              <ul class="min-w-0 flex-1 flex flex-col items-start m-0 p-0 list-none">
                {#each shownBlockers as { id, other } (id)}
                  <li class="max-w-full">
                    <a
                      href={`#/${projectCodeOf(id)}/issues/${id}`}
                      class="relation-link"
                      title={other ? `${id}: ${other.title} (${statusLabel(other.status)})` : id}
                      data-peek-relation={id}
                      onclick={(e) => openRelation(e, id)}
                    >
                      <span class="shrink-0 size-3.5">{#if other}<StatusIcon status={other.status} size={14} />{/if}</span>
                      <span class="shrink-0 font-mono text-caption">{id}</span>
                      {#if other?.status === "done"}
                        <span class="text-[var(--text-muted)]" data-peek-finished>Done</span>
                      {:else if other}
                        <span class="truncate text-[var(--text-muted)]">{other.title}</span>
                      {:else if !blockersReady}
                        <span class="text-[var(--text-faint)]" data-peek-checking>Checking status</span>
                      {/if}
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
        {#if permissionsChecked && !editable}
          <p class="mt-1 text-caption text-[var(--text-faint)]">
            {permissionsFailed ? "Editing permissions could not be checked." : "Read-only access"}
          </p>
        {/if}
      {/if}
    </div>

    <!-- Footer: start a selection here (the list's way in on a phone), or
         hand off to the real editor for everything peek doesn't cover. -->
    {#if heading}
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
  /* The title is a button for an editor and a heading for a reader. Both
     are drawn alike, so learning which one it is moves nothing. */
  .peek-title {
    display: flex;
    flex-direction: column;
  }
  .peek-title :global(h1) {
    font-weight: 400;
    line-height: inherit;
  }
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
