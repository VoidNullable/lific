<script lang="ts">
  // LIF-539: Inbox, everything that needs the signed-in person across the
  // projects they can see, as one triage feed. Each issue appears once with
  // every reason it is here. It can be read and unread (per device), put
  // off until a day (a real date wait, so it comes back on its own),
  // started or closed, and read in a pane without leaving the page.
  import { getContext, untrack } from "svelte";
  import {
    Inbox as InboxIcon,
    Search,
    Ban,
    CheckCheck,
    Flame,
    CircleAlert,
    Clock,
    PanelRight,
    PanelRightClose,
    ChevronRight,
    CircleCheck,
    Mail,
    MailOpen,
    X,
    UserCheck,
    Users,
    Hourglass,
  } from "lucide-svelte";
  import {
    addIssueWait,
    clearIssueWait,
    getAttention,
    listProjects,
    updateIssue,
    type Attention,
    type Issue,
    type Project,
  } from "../lib/api";
  import ErrorState from "../lib/ErrorState.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import Select from "../lib/Select.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import WorkspaceSkeleton from "../lib/workspace/WorkspaceSkeleton.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { now } from "../lib/now.svelte";
  import { ensureServerClock, serverDay } from "../lib/serverClock.svelte";
  import { shortcutsSuppressed } from "../lib/shortcuts";
  import { updateIssueWithUndo } from "../lib/issues/state.svelte";
  import { TERMINAL_STATUSES } from "../lib/issues/grouping";
  import { idColumnWidth } from "../lib/issues/idColumn";
  import { projectCodeOf } from "../lib/references";
  import InboxRow from "../lib/inbox/InboxRow.svelte";
  import InboxPane from "../lib/inbox/InboxPane.svelte";
  import InboxBar from "../lib/inbox/InboxBar.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { edgeFade } from "../lib/inbox/edgeFade";
  import type { InboxFilterState } from "../lib/inbox/filters";
  import {
    LATER_NOTE,
    addDays,
    anyCapped,
    applyBaseFilter,
    buildEntries,
    groupEntries,
    hasOverdueWait,
    hiddenCount,
    inTab,
    isPressing,
    isUnread,
    markRead,
    markUnread,
    reconcileRead,
    sortEntries,
    type GroupBy,
    type InboxEntry,
    type InboxTab,
    type ReadState,
    type SortBy,
  } from "../lib/inbox/inbox";
  import {
    loadHideBlocked,
    loadReadState,
    loadView,
    onHideBlocked,
    saveHideBlocked,
    saveReadState,
    saveView,
    type InboxView,
  } from "../lib/inbox/store";

  let { navigate }: { navigate: (path: string) => void } = $props();

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  /** The attention endpoint returns at most this many issues per group. */
  const ATTENTION_LIMIT = 50;

  let attention = $state<Attention | null>(null);
  let projects = $state<Project[]>([]);
  let loading = $state(true);
  let error = $state("");

  let view = $state<InboxView>(loadView());
  $effect(() => saveView($state.snapshot(view)));

  let readState = $state.raw<ReadState>(loadReadState());
  function setRead(next: ReadState) {
    if (next === readState) return;
    readState = next;
    saveReadState(next);
  }

  // Issues read while the Unread tab is open stay on it until the tab
  // changes, so rows do not vanish from under the cursor.
  let keptUnread = $state<Set<number>>(new Set());
  function readIssues(issues: Issue[]) {
    if (view.tab === "unread") {
      const next = new Set(keptUnread);
      for (const i of issues) if (isUnread(readState, i)) next.add(i.id);
      keptUnread = next;
    }
    setRead(markRead(readState, issues));
  }

  let query = $state("");
  let projectFilter = $state<number | null>(null);
  let pressingOnly = $state(false);
  let overdueOnly = $state(false);
  let collapsed = $state<Set<string>>(new Set());
  let checked = $state<Set<number>>(new Set());
  let lastChecked = $state<number | null>(null);
  let activeId = $state<number | null>(null);
  let searchEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLElement | null>(null);
  let tablistEl = $state<HTMLElement | null>(null);
  let scrollerEl = $state<HTMLElement | null>(null);
  let headEl = $state<HTMLElement | null>(null);

  // The tab strip scrolls sideways on phones: keep the chosen tab in view
  // and clear of the faded edge, including one picked with the number keys
  // or a stat button, and again once the first counts have widened the tabs.
  $effect(() => {
    const tab = view.tab;
    void loading;
    const strip = tablistEl;
    const el = strip?.querySelector<HTMLElement>(`[data-tab="${tab}"]`);
    if (!strip || !el) return;
    const clear = 40;
    const left = el.getBoundingClientRect().left - strip.getBoundingClientRect().left + strip.scrollLeft;
    const right = left + el.offsetWidth;
    if (left - clear < strip.scrollLeft) strip.scrollLeft = left - clear;
    else if (right + clear > strip.scrollLeft + strip.clientWidth) strip.scrollLeft = right + clear - strip.clientWidth;
  });

  // The reading pane needs room: from lg up, and only when it is turned on.
  let wide = $state(typeof window !== "undefined" && window.matchMedia("(min-width: 1024px)").matches);
  $effect(() => {
    const mq = window.matchMedia("(min-width: 1024px)");
    const on = () => (wide = mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  });
  const paneMode = $derived(wide && view.pane);

  // Under the phone header, or in a pane under 32rem, the title and stats go
  // and the pickers move into InboxBar's Filter sheet.
  const PHONE = "(width < 48rem)";
  let phone = $state(typeof window !== "undefined" && window.matchMedia(PHONE).matches);
  let narrowPane = $state(false);
  let rootEl = $state<HTMLElement | null>(null);
  let bar = $state<ReturnType<typeof InboxBar> | null>(null);
  let sheetOpen = $state(false);
  $effect(() => {
    const mq = window.matchMedia(PHONE);
    const on = () => (phone = mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  });
  $effect(() => {
    const root = rootEl;
    if (!root) return;
    const observer = new ResizeObserver(() => {
      narrowPane = root.clientWidth < 32 * parseFloat(getComputedStyle(document.documentElement).fontSize);
    });
    observer.observe(root);
    return () => observer.disconnect();
  });
  const compact = $derived(!wide && (phone || narrowPane));
  $effect(() => {
    if (!compact) sheetOpen = false;
  });

  const today = $derived(serverDay(now()));
  $effect(() => ensureServerClock(now()));

  // Saved for this account on this device. The server does the filtering, so
  // blocked issues never use up its per-group limit.
  // `hideBlocked` is what the rows on screen were read with; `wanted` is what
  // the next read asks for. A change shows and is saved once its read works.
  let hideBlocked = $state(loadHideBlocked());
  let wanted = untrack(() => hideBlocked);
  function setHideBlocked(on: boolean) {
    wanted = on;
    void load(false);
  }
  // Another tab changed it.
  $effect(() =>
    onHideBlocked((on) => {
      if (on !== wanted) setHideBlocked(on);
    }),
  );

  $effect(() => {
    untrack(() => void load());
  });

  $effect(() =>
    startAutoRefresh({
      refresh: () => load(false),
      isBusy: () => loading,
      // A blocker in a project this person cannot see sends them no event
      // when it is done, so look again now and then.
      intervalMs: hideBlocked ? 60_000 : 0,
      realtimeDebounceMs: 750,
      realtimeMaxWaitMs: 5_000,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        event.type.startsWith("project.") ||
        event.type.startsWith("issue."),
    }),
  );

  let loadId = 0;
  /** An answer overtaken by a newer request is dropped: it may be for the
   *  other "Hide blocked" setting. */
  async function load(initial = true) {
    if (initial) {
      loading = true;
      error = "";
    }
    const request = ++loadId;
    const hide = wanted;
    const [attentionRes, projectsRes] = await Promise.all([getAttention(hide), listProjects()]);
    if (request !== loadId) return;
    if (projectsRes.ok) projects = projectsRes.data;
    if (attentionRes.ok) {
      attention = attentionRes.data;
      error = "";
      if (hide !== hideBlocked) {
        hideBlocked = hide;
        saveHideBlocked(hide);
      }
    } else {
      if (initial || !attention) error = attentionRes.error;
      if (hide !== hideBlocked) {
        // Keep the rows and the setting they were read with. A change saved
        // by another tab stays wanted, so the next refresh tries it again.
        if (hide !== loadHideBlocked()) wanted = hideBlocked;
        toast("Couldn't change Hide blocked. Try again.", { kind: "error" });
      }
    }
    loading = false;
  }

  const entries = $derived(attention ? buildEntries(attention, today) : []);

  // First sight on this device seeds everything as read; afterwards records
  // for issues that left the inbox are dropped.
  $effect(() => {
    if (!attention) return;
    const { assigned = [], human = [] } = attention.hidden ?? {};
    setRead(reconcileRead(readState, [...entries.map((e) => e.issue), ...assigned, ...human]));
  });

  const projectNames = $derived(new Map(projects.map((p) => [p.id, p.name])));
  const projectEmoji = $derived(new Map(projects.map((p) => [p.id, p.emoji])));
  const nameOf = (id: number) => projectNames.get(id);

  const filter = $derived({
    tab: view.tab,
    projects: projectFilter === null ? [] : [projectFilter],
    query,
    pressing: pressingOnly,
    overdue: overdueOnly,
  });

  const base = $derived(applyBaseFilter(entries, filter, today, nameOf));
  const unreadOf = (e: InboxEntry) => isUnread(readState, e.issue);
  const unreadForTab = (e: InboxEntry) => unreadOf(e) || keptUnread.has(e.issue.id);

  const TABS: { key: InboxTab; label: string }[] = [
    { key: "all", label: "All" },
    { key: "unread", label: "Unread" },
    { key: "assigned", label: "Assigned" },
    { key: "human", label: "For anyone" },
    { key: "waiting", label: "Waiting" },
    { key: "later", label: "Later" },
  ];

  const tabCounts = $derived(
    Object.fromEntries(TABS.map((t) => [t.key, base.filter((e) => inTab(e, t.key, t.key === "unread" ? unreadOf(e) : false)).length])) as Record<InboxTab, number>,
  );

  const visible = $derived(sortEntries(base.filter((e) => inTab(e, view.tab, unreadForTab(e))), view.sort));
  const groups = $derived(groupEntries(visible, view.group, nameOf));
  /** The rows in screen order, skipping collapsed groups: j/k walk this. */
  const order = $derived(groups.filter((g) => !collapsed.has(g.key)).flatMap((g) => g.entries));

  // Whole-inbox numbers for the header, ignoring the toolbar's filters.
  const current = $derived(entries.filter((e) => !e.later));
  const stats = $derived({
    unread: current.filter(unreadOf).length,
    pressing: current.filter((e) => isPressing(e.issue)).length,
    overdue: current.filter((e) => hasOverdueWait(e.issue, today)).length,
    later: entries.length - current.length,
    back: current.filter((e) => e.returned).length,
  });

  /** Blocked issues left out of the whole inbox, and of the open tab where
   *  the server's answer says so. */
  const hiddenTotal = $derived(attention ? hiddenCount(attention, "all") : 0);
  const hiddenHere = $derived(attention ? hiddenCount(attention, view.tab) : 0);

  const capped = $derived(attention ? anyCapped(attention, ATTENTION_LIMIT) : false);
  const filtered = $derived(query.trim() !== "" || projectFilter !== null || pressingOnly || overdueOnly);

  /** What the reading pane shows. It may have left the list since. */
  const activeEntry = $derived(entries.find((e) => e.issue.id === activeId) ?? null);
  // Keys and bulk actions only ever change rows on screen.
  const cursorEntry = $derived(order.find((e) => e.issue.id === activeId) ?? null);
  const checkedEntries = $derived(order.filter((e) => checked.has(e.issue.id)));

  // A row that leaves the screen (a search, a filter, a collapsed group, a
  // change made elsewhere) leaves the selection, so it can't return checked.
  $effect(() => {
    const live = new Set(order.map((e) => e.issue.id));
    if ([...checked].some((id) => !live.has(id))) checked = new Set([...checked].filter((id) => live.has(id)));
  });

  // In pane mode, start on the first row so the pane is never empty when
  // there is something to read.
  $effect(() => {
    if (!paneMode || loading) return;
    if (activeId === null || !entries.some((e) => e.issue.id === activeId)) {
      activeId = order[0]?.issue.id ?? null;
    }
  });

  // Reading in the pane marks an issue read once it has been shown for a
  // moment, so skimming past with j/k does not.
  $effect(() => {
    const entry = activeEntry;
    if (!paneMode || !entry || !isUnread(readState, entry.issue)) return;
    const t = setTimeout(() => readIssues([entry.issue]), 900);
    return () => clearTimeout(t);
  });

  // ── Local edits ────────────────────────────────────────────────────

  function replaceIssue(id: number, fn: (i: Issue) => Issue | null) {
    if (!attention) return;
    const map = (list: Issue[]) =>
      list.flatMap((i) => {
        if (i.id !== id) return [i];
        const next = fn(i);
        return next ? [next] : [];
      });
    attention = { ...attention, assigned: map(attention.assigned), human: map(attention.human), waiting: map(attention.waiting) };
  }

  /** The row after `id` in screen order, then the one before. */
  function neighbour(id: number): number | null {
    const i = order.findIndex((e) => e.issue.id === id);
    if (i < 0) return null;
    return order[i + 1]?.issue.id ?? order[i - 1]?.issue.id ?? null;
  }

  function open(entry: InboxEntry) {
    readIssues([entry.issue]);
    navigate(`/${projectCodeOf(entry.issue.identifier)}/issues/${entry.issue.identifier}`);
  }

  function toggleRead(list: InboxEntry[]) {
    const issues = list.map((e) => e.issue);
    const anyUnread = issues.some((i) => isUnread(readState, i));
    if (anyUnread) readIssues(issues);
    else setRead(markUnread(readState, issues));
  }

  function markAllRead() {
    const list = order.filter(unreadOf).map((e) => e.issue);
    if (list.length === 0) return;
    const before = readState;
    readIssues(list);
    toast(list.length === 1 ? "Marked 1 issue read" : `Marked ${list.length} issues read`, {
      kind: "success",
      action: { label: "Undo", fn: () => setRead(before) },
    });
  }

  function dayLabel(day: string): string {
    const [y, m, d] = day.split("-").map(Number);
    return new Date(y, m - 1, d).toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });
  }

  async function later(list: InboxEntry[], day: string) {
    const targets = list.filter((e) => !e.later);
    if (targets.length === 0) return;
    if (activeId !== null && targets.some((e) => e.issue.id === activeId) && view.tab !== "later") {
      activeId = neighbour(activeId);
    }
    const added: { issueId: number; waitId: number }[] = [];
    const failed: string[] = [];
    await Promise.all(
      targets.map(async (e) => {
        const res = await addIssueWait(e.issue.id, { from: day, note: LATER_NOTE });
        if (!res.ok) {
          failed.push(e.issue.identifier);
          return;
        }
        added.push({ issueId: e.issue.id, waitId: res.data.id });
        replaceIssue(e.issue.id, (i) => ({ ...i, waits: [...(i.waits ?? []), res.data] }));
      }),
    );
    if (failed.length) toast(`Couldn't put off ${failed.join(", ")}`, { kind: "error" });
    if (added.length === 0) return;
    const what = added.length === 1 ? targets.find((e) => e.issue.id === added[0].issueId)!.issue.identifier : `${added.length} issues`;
    toast(`${what} put off until ${dayLabel(day)}`, {
      kind: "success",
      action: {
        label: "Undo",
        fn: async () => {
          await Promise.all(added.map((a) => clearWait(a.issueId, a.waitId, false)));
        },
      },
    });
  }

  async function clearWait(issueId: number, waitId: number, announce = true) {
    const res = await clearIssueWait(issueId, waitId);
    if (!res.ok) {
      toast(`Couldn't clear the wait: ${res.error}`, { kind: "error" });
      return;
    }
    replaceIssue(issueId, (i) => ({ ...i, waits: (i.waits ?? []).filter((w) => w.id !== waitId) }));
    if (announce) toast("Back in the inbox", { kind: "info", duration: 2500 });
  }

  function applyUpdated(updated: Issue) {
    if (TERMINAL_STATUSES.includes(updated.status)) {
      replaceIssue(updated.id, () => null);
    } else if (entries.some((e) => e.issue.id === updated.id)) {
      replaceIssue(updated.id, () => updated);
    } else {
      // Undone after it left the inbox: fetch it back.
      void load(false);
    }
  }

  async function setStatus(list: InboxEntry[], status: string) {
    const targets = list.filter((e) => e.issue.status !== status);
    if (targets.length === 0) return;
    if (TERMINAL_STATUSES.includes(status) && activeId !== null && targets.some((e) => e.issue.id === activeId)) {
      activeId = neighbour(activeId);
    }
    if (targets.length === 1) {
      const issue = targets[0].issue;
      await updateIssueWithUndo({
        id: issue.id,
        identifier: issue.identifier,
        patch: { status },
        prevPatch: { status: issue.status },
        modules: [],
        onApplied: (_patch, updated) => applyUpdated(updated),
      });
      return;
    }
    const done: { id: number; prev: string }[] = [];
    const failed: string[] = [];
    await Promise.all(
      targets.map(async (e) => {
        const res = await updateIssue(e.issue.id, { status });
        if (res.ok) {
          done.push({ id: e.issue.id, prev: e.issue.status });
          applyUpdated(res.data);
        } else failed.push(e.issue.identifier);
      }),
    );
    if (failed.length) toast(`Couldn't update ${failed.join(", ")}`, { kind: "error" });
    if (done.length === 0) return;
    toast(`${done.length} issues moved to ${status}`, {
      kind: "success",
      action: {
        label: "Undo",
        fn: async () => {
          const results = await Promise.all(done.map((d) => updateIssue(d.id, { status: d.prev })));
          if (results.some((r) => !r.ok)) toast("Couldn't undo every change", { kind: "error" });
          void load(false);
        },
      },
    });
  }

  // ── Selection ──────────────────────────────────────────────────────

  function toggleCheck(id: number, shift: boolean) {
    const next = new Set(checked);
    if (shift && lastChecked !== null) {
      const a = order.findIndex((e) => e.issue.id === lastChecked);
      const b = order.findIndex((e) => e.issue.id === id);
      if (a >= 0 && b >= 0) {
        const on = !checked.has(id);
        for (const e of order.slice(Math.min(a, b), Math.max(a, b) + 1)) {
          if (on) next.add(e.issue.id);
          else next.delete(e.issue.id);
        }
        checked = next;
        lastChecked = id;
        return;
      }
    }
    if (next.has(id)) next.delete(id);
    else next.add(id);
    checked = next;
    lastChecked = id;
  }

  function selectAllShown() {
    const all = order.every((e) => checked.has(e.issue.id));
    checked = all ? new Set() : new Set(order.map((e) => e.issue.id));
  }

  function toggleGroup(key: string) {
    const next = new Set(collapsed);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    collapsed = next;
  }

  function setTab(tab: InboxTab) {
    view.tab = tab;
    checked = new Set();
    keptUnread = new Set();
    // A new tab starts at its first row, not wherever the last one was.
    if (paneMode) {
      if (listEl) listEl.scrollTop = 0;
    } else if (scrollerEl && headEl) {
      scrollerEl.scrollTop = Math.min(scrollerEl.scrollTop, headEl.offsetHeight);
    }
  }

  function clearFilters() {
    query = "";
    projectFilter = null;
    pressingOnly = false;
    overdueOnly = false;
  }

  function moveCursor(delta: number) {
    if (order.length === 0) return;
    // Enter belongs to the cursor now, not to the last thing clicked.
    if (delta !== 0) (document.activeElement as HTMLElement | null)?.blur();
    const i = order.findIndex((e) => e.issue.id === activeId);
    const next = i < 0 ? (delta >= 0 ? 0 : order.length - 1) : Math.max(0, Math.min(order.length - 1, i + delta));
    const { id, identifier } = order[next].issue;
    activeId = id;
    requestAnimationFrame(() => {
      listEl?.querySelector(`[data-identifier="${identifier}"]`)?.scrollIntoView({ block: "nearest" });
    });
  }

  /** Tabbing to a row moves the cursor there, so keys act on the row in focus. */
  function onListFocus(e: FocusEvent) {
    const link = e.target as HTMLElement;
    if (!link.matches("[data-identifier] a:focus-visible")) return;
    const identifier = link.closest<HTMLElement>("[data-identifier]")!.dataset.identifier;
    activeId = order.find((entry) => entry.issue.identifier === identifier)?.issue.id ?? activeId;
  }

  /** Bulk actions take the checked rows; single-key actions the cursor row. */
  function actionTargets(): InboxEntry[] {
    if (checkedEntries.length) return checkedEntries;
    return cursorEntry ? [cursorEntry] : [];
  }

  function onKeydown(e: KeyboardEvent) {
    // The search field and the pickers handle some of these keys themselves.
    if (e.defaultPrevented || sheetOpen || shortcutsSuppressed() || e.metaKey || e.ctrlKey || e.altKey) return;
    const key = e.key;
    // Enter presses the button or link in focus; on a row's link it opens the row.
    if (key === "Enter" && document.activeElement?.matches("button, a[href]") && !document.activeElement.matches("[data-identifier] a")) return;
    if (key === "/") {
      e.preventDefault();
      if (compact) bar?.openSearch();
      else searchEl?.focus();
      return;
    }
    if (key === "j" || key === "ArrowDown") {
      e.preventDefault();
      moveCursor(1);
    } else if (key === "k" || key === "ArrowUp") {
      e.preventDefault();
      moveCursor(-1);
    } else if ((key === "Enter" || key === "o") && cursorEntry) {
      e.preventDefault();
      open(cursorEntry);
    } else if (key === "u") {
      toggleRead(actionTargets());
    } else if (key === "e") {
      void setStatus(actionTargets(), "done");
    } else if (key === "l" && today) {
      void later(actionTargets(), addDays(today, 1));
    } else if (key === "x" && cursorEntry) {
      toggleCheck(cursorEntry.issue.id, e.shiftKey);
    } else if (key === "A" && e.shiftKey) {
      markAllRead();
    } else if (/^[1-6]$/.test(key)) {
      setTab(TABS[Number(key) - 1].key);
    } else if (key === "Escape") {
      if (checkedEntries.length) checked = new Set();
      else if (filtered) clearFilters();
    }
  }

  const SORTS: { value: SortBy; label: string }[] = [
    { value: "priority", label: "Priority" },
    { value: "newest", label: "Newest" },
    { value: "oldest", label: "Oldest" },
  ];
  const GROUPS: { value: GroupBy; label: string }[] = [
    { value: "project", label: "Project" },
    { value: "priority", label: "Priority" },
    { value: "reason", label: "Reason" },
    { value: "updated", label: "Updated" },
    { value: "none", label: "No grouping" },
  ];
  const REASON_ICON = { assigned: UserCheck, human: Users, waiting: Hourglass } as const;

  const projectOptions = $derived([
    { value: null, label: "All projects" },
    ...[...new Set(entries.map((e) => e.issue.project_id))]
      .map((id) => ({ value: id, label: nameOf(id) ?? `Project ${id}` }))
      .sort((a, b) => a.label.localeCompare(b.label)),
  ]);

  const filterState: InboxFilterState = {
    get query() { return query; },
    set query(v) { query = v; },
    get project() { return projectFilter; },
    set project(v) { projectFilter = v; },
    get sort() { return view.sort; },
    set sort(v) { view.sort = v; },
    get group() { return view.group; },
    set group(v) { view.group = v; },
    get pressing() { return pressingOnly; },
    set pressing(v) { pressingOnly = v; },
    get overdue() { return overdueOnly; },
    set overdue(v) { overdueOnly = v; },
    get hideBlocked() { return hideBlocked; },
    set hideBlocked(v) { setHideBlocked(v); },
    get hidden() { return hiddenTotal; },
    get pressingCount() { return stats.pressing; },
    get overdueCount() { return stats.overdue; },
    get projects() {
      return projectOptions.map((o) => ({ ...o, emoji: o.value === null ? null : projectEmoji.get(o.value) }));
    },
    sorts: SORTS,
    groups: GROUPS,
  };

  const EMPTY: Record<InboxTab, { title: string; body: string }> = {
    all: { title: "Inbox zero", body: "Nothing needs you right now." },
    unread: { title: "All caught up", body: "Everything here has been read." },
    assigned: { title: "Nothing assigned to you", body: "Issues that name you land here." },
    human: { title: "Nothing for anyone", body: "Issues marked for any person, naming no one, land here." },
    waiting: { title: "No one is waiting on you", body: "Issues with a wait on you land here." },
    later: { title: "Nothing put off", body: "Use Later on a row to bring it back on a day you pick." },
  };
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet topbarContent()}
  <div class="hidden md:flex items-center gap-2 px-6 py-2 w-full">
    <InboxIcon size={14} class="shrink-0 text-[var(--text-faint)]" />
    <span class="text-body-sm font-medium text-[var(--text)]">Inbox</span>
    {#if stats.unread > 0}
      <span class="text-micro font-semibold tabular-nums px-1.5 py-px rounded-full bg-[var(--accent)] text-[var(--accent-text)]">
        {stats.unread}
      </span>
    {/if}
  </div>
{/snippet}

{#snippet selectText(o: { label: string }, prefix?: string)}
  <span class="min-w-0 truncate text-body-sm text-[var(--text)]">
    {#if prefix}<span class="hidden @3xl/inbox:inline text-[var(--text-faint)]">{prefix}</span>{/if}
    {o.label}
  </span>
{/snippet}
{#snippet projectSelected(o: { label: string })}{@render selectText(o)}{/snippet}
{#snippet sortSelected(o: { label: string })}{@render selectText(o, "Sort ")}{/snippet}
{#snippet groupSelected(o: { label: string })}{@render selectText(o, "Group ")}{/snippet}

<div class="@container/inbox h-full flex flex-col min-h-0" bind:this={rootEl}>
  {#if loading && !compact}
    <div class="max-w-[960px] w-full mx-auto px-6 md:px-8 py-8 md:py-10">
      <WorkspaceSkeleton groups={[3, 2, 2]} />
    </div>
  {:else if error}
    <ErrorState title="Couldn't load your inbox" message={error}>
      <button
        class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
        onclick={() => load()}
      >
        Try again
      </button>
    </ErrorState>
  {:else}
    <!-- Without the reading pane the whole page scrolls as one, so the
         header and toolbar give their height back to the list on phones
         and short windows; the tabs stay pinned. With the pane, the list
         and the pane scroll on their own under a fixed header. -->
    <div
      class="flex-1 min-h-0 flex flex-col
             {paneMode ? '' : 'overflow-y-auto scroll-pt-12'} {!paneMode && checkedEntries.length > 0 ? 'scroll-pb-16' : ''}"
      data-testid="inbox-scroller"
      bind:this={scrollerEl}
    >
    <!-- Header: title, the inbox at a glance, and the toolbar. -->
    <div class="shrink-0" bind:this={headEl}>
      {#if compact}
        <!-- The app header above already names the page. -->
        <h1 class="sr-only">Inbox</h1>
      {:else}
      <div class="inbox-head px-4 sm:px-6 pb-3 flex items-start sm:items-end gap-4">
        <div class="flex-1 min-w-0">
          <h1 class="font-display text-title tracking-tight text-[var(--text)] leading-none flex items-baseline gap-2.5">
            Inbox
            <span class="text-body-sm font-sans tracking-normal text-[var(--text-faint)] tabular-nums" data-testid="inbox-total">
              {current.length}
            </span>
          </h1>
          <div class="mt-2 flex flex-wrap items-center gap-1.5 text-caption" data-testid="inbox-stats">
            <button type="button" class="stat {view.tab === 'unread' ? 'stat-on' : ''}" onclick={() => setTab(view.tab === "unread" ? "all" : "unread")}>
              <span class="size-1.5 rounded-full bg-[var(--accent)]"></span>
              <b class="tabular-nums">{stats.unread}</b> unread
            </button>
            <button type="button" class="stat {pressingOnly ? 'stat-on' : ''}" onclick={() => (pressingOnly = !pressingOnly)}>
              <Flame size={12} class="text-[var(--error)]" />
              <b class="tabular-nums">{stats.pressing}</b> urgent or high
            </button>
            {#if stats.overdue > 0}
              <button type="button" class="stat {overdueOnly ? 'stat-on' : ''}" onclick={() => (overdueOnly = !overdueOnly)}>
                <CircleAlert size={12} class="text-[var(--error)]" />
                <b class="tabular-nums">{stats.overdue}</b> overdue
              </button>
            {/if}
            {#if stats.later > 0}
              <button type="button" class="stat {view.tab === 'later' ? 'stat-on' : ''}" onclick={() => setTab(view.tab === "later" ? "all" : "later")}>
                <Clock size={12} class="text-[var(--warn-text)]" />
                <b class="tabular-nums">{stats.later}</b> put off
              </button>
            {/if}
            <button
              type="button"
              class="stat {hideBlocked ? 'stat-on' : ''}"
              aria-pressed={hideBlocked}
              title="Hide issues that another issue blocks. Issues waiting on you stay."
              onclick={() => setHideBlocked(!hideBlocked)}
            >
              <Ban size={12} class="text-[var(--text-faint)]" />
              Hide blocked
              {#if hiddenTotal > 0}<b class="tabular-nums">{hiddenTotal}<span class="sr-only"> hidden</span></b>{/if}
            </button>
            {#if stats.back > 0}
              <span class="text-[var(--text-muted)] px-1">{stats.back} back from later</span>
            {/if}
          </div>
        </div>
        <div class="shrink-0 flex items-center gap-1.5">
          <button
            type="button"
            class="tool-btn"
            disabled={!order.some(unreadOf)}
            onclick={markAllRead}
            aria-label="Mark all read"
            title="Mark everything shown as read (Shift A)"
          >
            <CheckCheck size={14} /> <span class="hidden sm:inline">Mark all read</span>
          </button>
          {#if wide}
            <button
              type="button"
              class="tool-btn"
              aria-pressed={view.pane}
              aria-label="Reading pane"
              onclick={() => (view.pane = !view.pane)}
              title={view.pane ? "Hide the reading pane" : "Show the reading pane"}
            >
              {#if view.pane}<PanelRightClose size={14} />{:else}<PanelRight size={14} />{/if}
            </button>
          {/if}
        </div>
      </div>
      {/if}
    </div>

      <!-- Tabs -->
      <div class="shrink-0 border-b border-[var(--border)] {paneMode ? '' : 'sticky top-0 z-20 bg-[var(--bg)]'}">
      <div class="overflow-x-auto overscroll-x-contain no-scrollbar" use:edgeFade bind:this={tablistEl}>
      <div
        class="w-max flex items-end gap-1 {compact ? 'tabs-compact' : 'px-4 sm:px-6'}"
        role="tablist"
        aria-label="Inbox views"
      >
        {#each TABS as t, i (t.key)}
          <button
            type="button"
            role="tab"
            aria-selected={view.tab === t.key}
            data-tab={t.key}
            class="tab {view.tab === t.key ? 'tab-on' : ''}"
            title="{t.label} ({i + 1})"
            onclick={() => setTab(t.key)}
          >
            {t.label}
            {#if tabCounts[t.key] > 0}
              <span class="tab-count {t.key === 'unread' && tabCounts.unread > 0 ? 'tab-count-hot' : ''}">{tabCounts[t.key]}</span>
            {/if}
          </button>
        {/each}
      </div>
      </div>
      </div>

    {#if compact}
      <InboxBar
        bind:this={bar}
        bind:sheetOpen
        state={filterState}
        canMarkRead={order.some(unreadOf)}
        onMarkAllRead={markAllRead}
        onSearchDone={() => moveCursor(0)}
      />
    {:else}
    <!-- Toolbar: search, project, sort, grouping. -->
    <!-- Narrow: search on its own line, the three pickers share the next. -->
    <div class="shrink-0 px-4 sm:px-6 py-2 flex flex-wrap items-center gap-2 border-b border-[var(--border)] bg-[var(--bg)]">
      <label class="relative basis-full @lg/inbox:basis-0 flex-1 min-w-0 @lg/inbox:min-w-[8rem] @lg/inbox:max-w-[20rem]">
        <Search size={13} class="absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--text-faint)] pointer-events-none" />
        <input
          bind:this={searchEl}
          bind:value={query}
          type="search"
          placeholder="Search the inbox"
          aria-label="Search the inbox"
          class="w-full h-7 pl-8 pr-7 rounded-md text-body-sm bg-[var(--surface)] border border-[var(--border)]
                 text-[var(--text)] outline-none focus:border-[var(--accent)] placeholder:text-[var(--text-faint)]"
          onkeydown={(e) => {
            if (e.key === "Escape") {
              if (query) query = "";
              else (e.currentTarget as HTMLInputElement).blur();
            } else if (e.key === "Enter" || e.key === "ArrowDown") {
              e.preventDefault();
              (e.currentTarget as HTMLInputElement).blur();
              moveCursor(0);
            }
          }}
        />
        {#if !query}
          <kbd
            class="absolute right-1.5 top-1/2 -translate-y-1/2 hidden md:[@media(hover:hover)]:grid place-items-center
                   size-[1.15rem] rounded border border-[var(--border)] bg-[var(--bg-subtle)]
                   text-[0.625rem] font-mono text-[var(--text-muted)] pointer-events-none">/</kbd>
        {/if}
      </label>
      <div class="flex-[1.2_1_0%] min-w-0 @lg/inbox:flex-none @lg/inbox:w-[8.5rem] @3xl/inbox:w-[10rem]" title="Project">
        <Select size="sm" options={projectOptions} value={projectFilter} renderSelected={projectSelected} onchange={(o) => (projectFilter = o.value as number | null)} />
      </div>
      <div class="flex-1 min-w-0 @lg/inbox:flex-none @lg/inbox:w-[6.5rem] @3xl/inbox:w-[8.5rem]" title="Sort by">
        <Select size="sm" options={SORTS} value={view.sort} renderSelected={sortSelected} onchange={(o) => (view.sort = o.value as SortBy)} />
      </div>
      <div class="flex-1 min-w-0 @lg/inbox:flex-none @lg/inbox:w-[7.5rem] @3xl/inbox:w-[10rem]" title="Group by">
        <Select size="sm" options={GROUPS} value={view.group} renderSelected={groupSelected} onchange={(o) => (view.group = o.value as GroupBy)} />
      </div>
      {#if filtered}
        <button type="button" class="text-caption text-[var(--text-muted)] hover:text-[var(--text)] inline-flex items-center gap-1" onclick={clearFilters}>
          <X size={12} /> Clear filters
        </button>
      {/if}
    </div>
    {/if}

    <div class="flex {paneMode ? 'flex-1 min-h-0' : 'flex-1 shrink-0'}">
      <!-- The list -->
      <!-- While rows are checked the bulk bar sticks to the bottom edge. It
           sits in the flow, so the last row scrolls clear of it, and scroll
           padding keeps the j/k cursor out from under it. -->
      <div
        class="@container flex-1 min-w-0 flex flex-col
               {paneMode ? 'overflow-y-auto' : ''} {paneMode && checkedEntries.length > 0 ? 'scroll-pb-16' : ''}"
        bind:this={listEl}
        onfocusin={onListFocus}
      >
        <div class="flex-1">
        {#if loading}
          <!-- Same offsets as the list below, so the rows land in place. -->
          <div class="px-2 sm:px-4 py-3" aria-hidden="true">
            {#if view.group !== "none"}
              <div class="px-2 py-1 pointer-coarse:py-2 flex items-center text-caption leading-[1.2]">&nbsp;<Skeleton variant="bar" class="h-3 w-32" /></div>
            {/if}
            <div class="mt-1 rounded-lg border border-[var(--border)] bg-[var(--surface)]">
              {#each [0, 1, 2, 3] as row (row)}
                <div class="h-16 px-4 flex items-center gap-2.5 border-b border-[var(--border)] last:border-b-0">
                  <Skeleton variant="circle" class="size-3.5 shrink-0" />
                  <Skeleton variant="bar" class="h-3 flex-1 max-w-[320px]" />
                </div>
              {/each}
            </div>
          </div>
        {:else if visible.length === 0}
          <div class="flex flex-col items-center justify-center text-center py-16 px-6 gap-3" data-testid="inbox-empty">
            {#if filtered}
              <Mascot src="/LizzyReading.png" nativeW={527} nativeH={674} scale={0.12} />
              <p class="text-body font-medium text-[var(--text)]">Nothing matches</p>
              <button type="button" class="tool-btn" onclick={clearFilters}>Clear filters</button>
            {:else if hiddenHere > 0}
              <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.16} />
              <p class="text-body font-medium text-[var(--text)]">Nothing to show here</p>
              <p class="text-body-sm text-[var(--text-muted)] max-w-[360px]">
                {hiddenHere === 1 ? "1 blocked issue is hidden." : `${hiddenHere} blocked issues are hidden.`}
              </p>
              <button type="button" class="tool-btn" onclick={() => setHideBlocked(false)}>Show blocked issues</button>
            {:else}
              <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.16} />
              <p class="text-body font-medium text-[var(--text)]">{EMPTY[view.tab].title}</p>
              <p class="text-body-sm text-[var(--text-muted)] max-w-[360px]">{EMPTY[view.tab].body}</p>
            {/if}
            {#if !filtered && view.tab !== "all" && tabCounts.all > 0}
              <button type="button" class="tool-btn" onclick={() => setTab("all")}>Show all {tabCounts.all}</button>
            {/if}
          </div>
        {:else}
          <div class="px-2 sm:px-4 py-3 flex flex-col gap-4" role="listbox" aria-label="Inbox" aria-multiselectable="true">
            {#each groups as g (g.key)}
              {@const isCollapsed = collapsed.has(g.key)}
              {@const unreadInGroup = g.entries.filter(unreadOf).length}
              <section data-group={g.key}>
                {#if view.group !== "none"}
                  <h2>
                    <button
                      type="button"
                      class="w-full flex items-center gap-2 px-2 py-1 pointer-coarse:py-2 rounded-md text-left hover:bg-[var(--bg-subtle)] transition-colors"
                      aria-expanded={!isCollapsed}
                      onclick={() => toggleGroup(g.key)}
                    >
                      <ChevronRight size={13} class="shrink-0 text-[var(--text-faint)] transition-transform {isCollapsed ? '' : 'rotate-90'}" />
                      {#if g.projectId !== undefined}
                        <ProjectIcon value={projectEmoji.get(g.projectId) ?? null} size={14} />
                      {:else if g.priority}
                        <PriorityIcon priority={g.priority} size={14} />
                      {:else if g.reason}
                        {@const Icon = REASON_ICON[g.reason]}
                        <Icon size={13} class="text-[var(--text-muted)]" />
                      {/if}
                      <span class="text-caption font-semibold text-[var(--text)] truncate" title={g.label}>{g.label}</span>
                      <span class="text-micro tabular-nums text-[var(--text-faint)]">{g.entries.length}</span>
                      {#if unreadInGroup > 0}
                        <span class="text-micro tabular-nums text-[var(--accent)]">{unreadInGroup} unread</span>
                      {/if}
                    </button>
                  </h2>
                {/if}
                {#if !isCollapsed}
                  {@const idWidth = idColumnWidth(g.entries.map((e) => e.issue.identifier))}
                  <div class="mt-1 rounded-lg border border-[var(--border)] bg-[var(--surface)] overflow-visible">
                    {#each g.entries as entry (entry.issue.id)}
                      <InboxRow
                        {entry}
                        projectName={nameOf(entry.issue.project_id)}
                        unread={unreadOf(entry)}
                        active={entry.issue.id === activeId}
                        checked={checked.has(entry.issue.id)}
                        selecting={checkedEntries.length > 0}
                        {paneMode}
                        showProject={view.group !== "project"}
                        {today}
                        {idWidth}
                        onSelect={() => (activeId = entry.issue.id)}
                        onOpen={() => open(entry)}
                        onToggleCheck={(shift) => toggleCheck(entry.issue.id, shift)}
                        onToggleRead={() => toggleRead([entry])}
                        onLater={(day) => later([entry], day)}
                        onBringBack={() => entry.later && clearWait(entry.issue.id, entry.later.id)}
                        onDone={() => setStatus([entry], "done")}
                      />
                    {/each}
                  </div>
                {/if}
              </section>
            {/each}
            {#if capped}
              <p class="text-caption text-[var(--text-faint)] px-2">
                Showing up to {ATTENTION_LIMIT} issues for each reason.
              </p>
            {/if}
          </div>
        {/if}
        </div>

        <!-- Bulk actions for checked rows -->
        {#if checkedEntries.length > 0}
          <div class="sticky bottom-0 z-30 flex justify-center px-2 pt-1 pb-3 pointer-events-none">
            <div
              class="bulk-in pointer-events-auto max-w-full flex items-center gap-0.5 p-1 pl-3 rounded-xl
                     bg-[var(--surface)] border border-[var(--border)] shadow-lg text-body-sm"
              data-testid="inbox-bulk"
              role="toolbar"
              aria-label="Selected issues"
            >
              <span class="font-medium tabular-nums text-[var(--text)] pr-1.5 whitespace-nowrap">{checkedEntries.length}<span class="bulk-count-label">{" selected"}</span></span>
              <button type="button" class="bulk-btn" onclick={selectAllShown}>
                {order.every((e) => checked.has(e.issue.id)) ? "None" : "All"}
              </button>
              <span class="w-px h-5 shrink-0 bg-[var(--border)]"></span>
              <button
                type="button"
                class="bulk-btn"
                aria-label={checkedEntries.some(unreadOf) ? "Mark read" : "Mark unread"}
                onclick={() => toggleRead(checkedEntries)}
              >
                {#if checkedEntries.some(unreadOf)}<MailOpen size={13} /><span class="bulk-label">Read</span>{:else}<Mail size={13} /><span class="bulk-label">Unread</span>{/if}
              </button>
              {#if today && view.tab !== "later"}
                <button type="button" class="bulk-btn" aria-label="Put off until tomorrow" onclick={() => void later(checkedEntries, addDays(today, 1))}>
                  <Clock size={13} /><span class="bulk-label">Tomorrow</span>
                </button>
              {/if}
              <button type="button" class="bulk-btn" aria-label="Mark done" onclick={() => setStatus(checkedEntries, "done")}>
                <CircleCheck size={13} /><span class="bulk-label">Done</span>
              </button>
              <button type="button" class="bulk-btn" aria-label="Clear selection" onclick={() => (checked = new Set())}>
                <X size={13} />
              </button>
            </div>
          </div>
        {/if}
      </div>

      <!-- The reading pane -->
      {#if paneMode}
        <aside class="w-[min(460px,40%)] shrink-0 border-l border-[var(--border)] bg-[var(--surface)] min-h-0">
          {#if activeEntry}
            {#key activeEntry.issue.id}
              <InboxPane
                entry={activeEntry}
                projectName={nameOf(activeEntry.issue.project_id)}
                unread={unreadOf(activeEntry)}
                {today}
                onOpen={() => open(activeEntry)}
                onToggleRead={() => toggleRead([activeEntry])}
                onLater={(day) => later([activeEntry], day)}
                onClearWait={(waitId) => clearWait(activeEntry.issue.id, waitId)}
                onStatus={(status) => setStatus([activeEntry], status)}
                onClose={() => (view.pane = false)}
              />
            {/key}
          {:else}
            <div class="h-full flex flex-col items-center justify-center gap-3 text-center px-8">
              <Mascot src="/LizzyReading.png" nativeW={527} nativeH={674} scale={0.14} />
              <p class="text-body-sm text-[var(--text-muted)]">Pick an issue to read it here.</p>
            </div>
          {/if}
        </aside>
      {/if}
    </div>
    </div>

    <!-- Keyboard hint bar -->
    <div
      class="hint-bar hidden md:[@media(hover:hover)]:flex shrink-0 items-center gap-4 px-6 h-8
             border-t border-[var(--border)] text-micro text-[var(--text-faint)] overflow-hidden"
    >
      <span><kbd class="hint-kbd">J</kbd><kbd class="hint-kbd">K</kbd> move</span>
      <span><kbd class="hint-kbd">Enter</kbd> open</span>
      <span><kbd class="hint-kbd">U</kbd> read</span>
      <span><kbd class="hint-kbd">E</kbd> done</span>
      <!-- Narrower windows drop the secondary hints; "all shortcuts" stays. -->
      <span class="hidden @2xl/inbox:block"><kbd class="hint-kbd">L</kbd> tomorrow</span>
      <span class="hidden @2xl/inbox:block"><kbd class="hint-kbd">X</kbd> select</span>
      <span class="hidden @4xl/inbox:block"><kbd class="hint-kbd">1</kbd>…<kbd class="hint-kbd">6</kbd> tabs</span>
      <span class="hidden @4xl/inbox:block"><kbd class="hint-kbd">/</kbd> search</span>
      <span><kbd class="hint-kbd">?</kbd> all shortcuts</span>
    </div>
  {/if}
</div>

<style>
  .stat {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    height: 1.5rem;
    padding: 0 0.55rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--text-muted);
    transition: background-color 120ms, border-color 120ms, color 120ms;
  }
  .stat b {
    color: var(--text);
    font-weight: 600;
  }
  @media (hover: hover) {
    .stat:hover {
      background: var(--bg-subtle);
    }
  }
  .stat-on {
    border-color: var(--accent);
    background: var(--accent-subtle);
    color: var(--text);
  }
  .tool-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    height: 1.75rem;
    padding: 0 0.6rem;
    border-radius: 0.4rem;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font-size: var(--text-caption);
    font-weight: 500;
    transition: background-color 120ms;
  }
  @media (hover: hover) {
    .tool-btn:hover:not(:disabled) {
      background: var(--bg-subtle);
    }
  }
  .tool-btn:disabled {
    opacity: 0.45;
  }
  .tool-btn[aria-pressed="true"] {
    color: var(--accent);
  }
  .tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    height: 2.25rem;
    padding: 0 0.7rem;
    flex-shrink: 0;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    transition: color 120ms;
  }
  @media (hover: hover) {
    .tab:hover {
      color: var(--text);
    }
  }
  .tab-on {
    color: var(--text);
    font-weight: 500;
  }
  .tab-on::after {
    content: "";
    position: absolute;
    left: 0.5rem;
    right: 0.5rem;
    bottom: -1px;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
  }
  /* Touch-height tabs whose first label lines up with the bar below. */
  .tabs-compact {
    padding: 0 0.3rem;
  }
  .tabs-compact .tab {
    height: 2.75rem;
  }
  .tab-count {
    font-size: var(--text-micro);
    font-variant-numeric: tabular-nums;
    padding: 0 0.35rem;
    border-radius: 999px;
    background: var(--bg-subtle);
    color: var(--text-muted);
    line-height: 1.1rem;
  }
  .tab-count-hot {
    background: var(--accent);
    color: var(--accent-text);
  }
  .bulk-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    height: 1.85rem;
    padding: 0 0.6rem;
    border-radius: 0.5rem;
    color: var(--text);
    font-size: var(--text-caption);
    font-weight: 500;
  }
  @media (hover: hover) {
    .bulk-btn:hover {
      background: var(--bg-subtle);
    }
  }
  @media (pointer: coarse) {
    .bulk-btn {
      height: 2.5rem;
      min-width: 2.25rem;
      justify-content: center;
    }
  }
  /* A narrow list keeps the bulk bar to icons, so it fits a 320px phone. */
  .bulk-label {
    display: none;
  }
  @container (min-width: 28rem) {
    .bulk-label {
      display: inline;
    }
  }
  .bulk-count-label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  @container (min-width: 20rem) {
    .bulk-count-label {
      position: static;
      width: auto;
      height: auto;
      clip-path: none;
    }
  }
  .bulk-in {
    animation: popover-in 160ms var(--ease-out-expo);
  }
  .inbox-head {
    padding-top: 1rem;
  }
  @media (min-width: 640px) and (min-height: 760px) {
    .inbox-head {
      padding-top: 1.5rem;
    }
  }
  .hint-kbd {
    display: inline-grid;
    place-items: center;
    min-width: 1.15rem;
    height: 1.15rem;
    padding: 0 0.3rem;
    margin-right: 0.3rem;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.625rem;
    line-height: 1;
  }
  .hint-kbd + .hint-kbd {
    margin-left: -0.15rem;
  }
  .hint-bar > span {
    flex-shrink: 0;
  }
  .no-scrollbar {
    scrollbar-width: none;
  }
</style>
