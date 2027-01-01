<script lang="ts">
  // LIF-237 — Home: the landing dashboard at "/".
  //
  // LIF-507 rebuilt the body around two lanes of work: what an agent can
  // pick up (Todo, unassigned, unblocked and unclaimed, so Backlog stays out
  // since LIF-579; ranked by the same importance score as the project
  // overview) and what only a person can do (the LIF-506
  // attention groups). Above them, open work by how long it has been
  // sitting, a quiet 90-day open count, and which projects are going stale.
  // The aggregates come from one cross-project read, `getHomeOverview`, so
  // they are not truncated by the list endpoint's row cap.

  import {
    me,
    listProjects,
    listAllPages,
    listProjectActivity,
    getAttention,
    getHomeOverview,
    type Attention,
    type AuthUser,
    type HomeOverview,
    type Project,
    type Issue,
    type IssueWait,
    type Page,
    type Activity,
  } from "../lib/api";
  import {
    selectActivityRate,
    type ActivityCountsReader,
  } from "../lib/activityRate";
  import { loadIcons } from "../lib/projectIcons";
  import StatusIcon from "../lib/StatusIcon.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import AgeChart from "../lib/home/AgeChart.svelte";
  import OpenTrend from "../lib/home/OpenTrend.svelte";
  import ProjectFreshness from "../lib/home/ProjectFreshness.svelte";
  import DoneHeatmap from "../lib/home/DoneHeatmap.svelte";
  import HeatBar from "../lib/home/HeatBar.svelte";
  import ClaimChip from "../lib/issues/ClaimChip.svelte"; // LIF-525
  import { liveClaim } from "../lib/issues/claims";
  import { refreshOnClaimExpiry, serverNow } from "../lib/serverClock.svelte";
  import { homeActivityText } from "../lib/home/activity";
  import { recordHomeVisit } from "../lib/home/lastVisit";
  import { ageLabel, daysSince, heat } from "../lib/issues/importance";
  import { idColumnWidth } from "../lib/issues/idColumn";
  import WaitChip from "../lib/issues/WaitChip.svelte";
  import { navLink } from "../lib/navLink";
  import {
    Plus,
    Search,
    FileText,
    UserCheck,
    Users,
    User,
    Hourglass,
    Bot,
    Lock,
    ArrowRight,
  } from "lucide-svelte";
  import { projectCodeOf } from "../lib/references";
  import { ownedName } from "../lib/agentName";
  import { getContext } from "svelte";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    realtimeActivityCounts,
    realtimeActivityReady,
    realtimeActivityRevision,
  }: {
    navigate: (path: string) => void;
    realtimeActivityCounts: ActivityCountsReader;
    realtimeActivityReady: boolean;
    realtimeActivityRevision: number;
  } = $props();

  // Measured once per mount, so auto-refreshes keep comparing against the
  // same "last here".
  const visitSince = recordHomeVisit();
  const sinceIso = visitSince === null ? null : new Date(visitSince).toISOString();

  let user = $state<AuthUser | null>(null);
  let projects = $state<Project[]>([]);
  /** LIF-506: what needs the signed-in person. Null until loaded or when
   *  the request fails, which hides the lane rather than the dashboard. */
  let attention = $state<Attention | null>(null);
  let overview = $state<HomeOverview | null>(null);
  let allPages = $state<Page[]>([]);
  let activityItems = $state<Activity[]>([]);
  let activityNow = $state(Date.now());
  let loading = $state(true);
  let error = $state("");

  // The shortest displayed window is one second, so the shared 30-second
  // relative-time clock is too coarse. Keep the finer timer local to Home.
  $effect(() => {
    const interval = setInterval(() => {
      activityNow = Date.now();
    }, 1_000);
    return () => clearInterval(interval);
  });

  $effect(() => {
    loadData();
  });

  $effect(() =>
    startAutoRefresh({
      refresh: () => loadData(false),
      isBusy: () => loading,
      realtimeDebounceMs: 750,
      realtimeMaxWaitMs: 5_000,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        event.type.startsWith("project.") ||
        event.type.startsWith("issue."),
    }),
  );

  let loadId = 0;
  async function loadData(initial = true) {
    const request = ++loadId;
    if (initial) {
      loading = true;
      error = "";
    }

    const [meRes, projRes] = await Promise.all([me(), listProjects()]);
    if (request !== loadId) return;
    if (!meRes.ok) {
      error = meRes.error;
      loading = false;
      return;
    }
    user = meRes.data;
    if (projRes.ok) projects = projRes.data;
    const icons = loadIcons(projects.map((p) => p.emoji));

    const [attentionRes, overviewRes, pagesRes] = await Promise.all([
      getAttention(),
      getHomeOverview(sinceIso),
      listAllPages(),
    ]);
    if (request !== loadId) return;
    if (!overviewRes.ok || !overviewRes.data.agent_queue) {
      error = overviewRes.ok ? "Agent queue unavailable." : overviewRes.error;
      loading = false;
      return;
    }
    error = "";
    attention = attentionRes.ok ? attentionRes.data : null;
    overview = overviewRes.data;
    allPages = pagesRes.ok ? pagesRes.data : [];

    // There is no cross-project activity feed: merge the three most
    // recently active projects' feeds client-side.
    const feeds = await Promise.all(
      activeProjectIds.slice(0, 3).map((pid) => listProjectActivity(pid, 8, 0)),
    );
    if (request !== loadId) return;
    const combined = feeds.flatMap((f) => (f.ok ? f.data.items : []));
    combined.sort((a, b) => b.ts.localeCompare(a.ts));
    activityItems = combined.slice(0, 8);

    if (initial) {
      await icons;
      if (request !== loadId) return;
      loading = false;
    }
  }

  /** Visible projects, most recently active first. */
  let activeProjectIds = $derived.by(() => {
    const last = new Map((overview?.projects ?? []).map((p) => [p.project_id, p.last_activity ?? ""]));
    return [...projects]
      .sort((a, b) =>
        (last.get(b.id) || b.updated_at).localeCompare(last.get(a.id) || a.updated_at),
      )
      .map((p) => p.id);
  });

  function projectIdent(id: number | null): string | null {
    if (id === null) return null;
    return projects.find((p) => p.id === id)?.identifier ?? null;
  }

  function openIssue(issue: Pick<Issue, "project_id" | "identifier">) {
    const ident = projectIdent(issue.project_id) ?? projectCodeOf(issue.identifier);
    navigate(`/${ident}/issues/${issue.identifier}`);
  }

  // ── Agent queue ──────────────────────────────────────────────

  const agentQueue = $derived(overview?.agent_queue ?? []);
  const agentTotal = $derived(overview?.age_buckets.reduce((n, b) => n + b.agent_ready, 0) ?? 0);

  // This team queue excludes all live claims, even the reader's own.
  // Checked on the server's clock (see lib/issues/claims.ts).
  let liveClaims = $derived(
    (overview?.claims ?? []).filter((held) => liveClaim(held.claim, serverNow(activityNow))),
  );
  $effect(() => {
    if (overview && !loading && !error) return refreshOnClaimExpiry(overview.claims, () => loadData(false));
  });

  // ── Needs you (LIF-506) ──────────────────────────────────────
  //
  // Open issues assigned to you, marked for any person, or with a wait on
  // you, across every project you can see. Empty groups are hidden. An
  // issue can show in "Waiting on you" and in one of the other two. The
  // labels match the Inbox's reasons (lib/inbox/inbox.ts).

  const ATTENTION_CAP = 4;
  let attentionExpanded = $state<Set<string>>(new Set());

  let attentionGroups = $derived.by(() => {
    if (!attention) return [];
    return [
      {
        key: "assigned",
        label: "Assigned to you",
        hint: "Issues that name you",
        icon: UserCheck,
        items: attention.assigned,
      },
      {
        key: "human",
        label: "For anyone",
        hint: "Marked for a person, naming no one. Any person can take these.",
        icon: Users,
        items: attention.human,
      },
      {
        key: "waiting",
        label: "Waiting on you",
        hint: "Someone set a wait on you. Clear it when you have answered.",
        icon: Hourglass,
        items: attention.waiting,
      },
    ].filter((g) => g.items.length > 0);
  });
  let attentionIssues = $derived(attentionGroups.flatMap((g) => g.items));
  let attentionTotal = $derived(new Set(attentionIssues.map((i) => i.id)).size);

  /** The person wait that put an issue under "Waiting on you", for its note. */
  function waitOnMe(issue: Issue) {
    return issue.waits?.find((w) => w.kind === "user" && w.user_id === user?.id);
  }

  /** The waits a row's chip names. Under "Waiting on you" the heading already
   *  says you, so only the others are left. */
  function chipWaits(group: string, issue: Issue): IssueWait[] {
    const waits = issue.waits ?? [];
    return group === "waiting" ? waits.filter((w) => w !== waitOnMe(issue)) : waits;
  }

  function toggleAttentionGroup(key: string) {
    const next = new Set(attentionExpanded);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    attentionExpanded = next;
  }

  // ── Since you were last here ─────────────────────────────────

  function serverTime(ts: string): number {
    return new Date(ts.replace(" ", "T") + "Z").getTime();
  }

  /** Changed since the last visit. An edit, a comment or a status move all
   *  count, so the row says "changed", never "new": the issue may have needed
   *  you long before. */
  function changedSinceVisit(issue: Issue): boolean {
    return visitSince !== null && serverTime(issue.updated_at) > visitSince;
  }

  let sinceLine = $derived.by(() => {
    if (visitSince === null || !overview?.since) return null;
    const s = overview.since;
    const fresh = new Set(
      attentionIssues.filter(changedSinceVisit).map((i) => i.id),
    ).size;
    const parts: string[] = [];
    const did = [
      s.agents_closed ? `closed ${s.agents_closed}` : "",
      s.agents_opened ? `opened ${s.agents_opened}` : "",
    ].filter(Boolean);
    if (did.length > 0) parts.push(`agents ${did.join(" and ")}.`);
    if (fresh > 0) {
      parts.push(
        fresh === 1 ? "1 issue that needs you changed." : `${fresh} issues that need you changed.`,
      );
    }
    const when = relative(visitSince);
    if (parts.length === 0) return `Quiet since you were last here (${when}).`;
    return `Since you were last here (${when}): ${parts.join(" ")}`;
  });

  function relative(ts: number): string {
    const mins = Math.floor((Date.now() - ts) / 60000);
    if (mins < 60) return `${Math.max(1, mins)}m ago`;
    const hrs = Math.floor(mins / 60);
    if (hrs < 24) return `${hrs}h ago`;
    const days = Math.floor(hrs / 24);
    return days === 1 ? "yesterday" : `${days} days ago`;
  }

  /** Net change in open issues over the last week of the trend. */
  let weekDelta = $derived.by(() => {
    const t = overview?.open_trend ?? [];
    if (t.length < 8) return 0;
    return t[t.length - 1].count - t[t.length - 8].count;
  });

  // ── Pinned pages ──────────────────────────────────────────────
  //
  // See api.ts's `listAllPages` doc comment for why this is one
  // cross-project call filtered client-side.

  let pinnedPages = $derived.by(() =>
    allPages
      .filter((p) => p.pinned && p.project_id !== null)
      .sort((a, b) => b.updated_at.localeCompare(a.updated_at))
      .slice(0, 6),
  );

  // ── Activity digest ──────────────────────────────────────────

  function activityActor(a: Activity): string {
    return ownedName(a.actor_display_name || a.actor_username || "system", a.actor_owner_username);
  }

  let activityRate = $derived.by(() => {
    void realtimeActivityRevision;
    return selectActivityRate(realtimeActivityCounts(activityNow));
  });

  function activityDest(a: Activity): string | null {
    const ident = projectIdent(a.project_id);
    if (!ident) return null;
    switch (a.entity_type) {
      case "issue":
        return a.entity_label ? `/${ident}/issues/${a.entity_label}` : null;
      case "page":
        return `/${ident}/pages/${a.entity_id}`;
      case "comment":
        if (a.issue_id !== null && a.entity_label) return `/${ident}/issues/${a.entity_label}`;
        if (a.page_id !== null) return `/${ident}/pages/${a.page_id}`;
        return null;
      default:
        return null;
    }
  }

  // ── Greeting + quick actions ────────────────────────────────────

  function greetingText(h: number): string {
    if (h < 5) return "Good night";
    if (h < 12) return "Good morning";
    if (h < 17) return "Good afternoon";
    if (h < 21) return "Good evening";
    return "Good night";
  }

  const nowHour = new Date().getHours();
  const greeting = greetingText(nowHour);
  const todayLabel = new Date().toLocaleDateString("en-US", {
    weekday: "long",
    month: "long",
    day: "numeric",
  });

  // "New issue" lands in the most recently active project.
  let quickIssueProject = $derived(projectIdent(activeProjectIds[0] ?? null));

  const modKey = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";

  function openPalette() {
    // The palette listens for cmd/ctrl+K globally (CommandPalette.svelte,
    // mounted once in Layout) — dispatch the same chord rather than
    // threading a ref through Layout for a single button.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }));
  }
</script>

{#snippet topbarContent()}
  <!-- Below md the mobile header names the page and has Search; New issue
       sits beside the greeting. -->
  <div class="hidden md:flex items-center gap-2 px-6 py-2 w-full min-w-0">
    <span class="text-body-sm font-medium text-[var(--text)]">Home</span>
    <div class="ml-auto flex items-center gap-2">
      <button
        type="button"
        class="toolbar-pill h-8"
        onclick={openPalette}
        title="Open command palette"
        aria-label="Jump to"
      >
        <Search size={14} class="shrink-0" />
        <span>Jump to…</span>
        <span class="pointer-coarse:hidden inline-flex gap-0.5 ml-0.5">
          {#each [modKey, "K"] as key (key)}
            <kbd class="font-mono text-micro leading-none text-[var(--text-faint)]
                        border border-[var(--border)] rounded px-1 py-0.5">{key}</kbd>
          {/each}
        </span>
      </button>
      {@render newIssue("h-8")}
    </div>
  </div>
{/snippet}

{#snippet newIssue(size: string)}
  {#if quickIssueProject}
    <button
      type="button"
      class="{size} flex items-center gap-1.5 px-3 rounded-md text-body-sm font-medium whitespace-nowrap
             text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]
             active:scale-[0.98] transition-[background-color,transform] duration-150"
      onclick={() => navigate(`/${quickIssueProject}/issues/new`)}
      title="New issue in {quickIssueProject}"
    >
      <Plus size={14} class="shrink-0" /> New issue
    </button>
  {/if}
{/snippet}

{#snippet sectionHeading(
  title: string,
  count?: number,
  note?: string,
  link?: { label: string; path: string },
)}
  <div class="flex items-start justify-between gap-3 mb-3">
    <div class="min-w-0">
      <h2 class="flex items-baseline gap-2 text-heading leading-tight">
        {title}
        {#if count !== undefined}
          <span class="text-body-sm font-medium tabular-nums text-[var(--text-faint)]" style="font-family: var(--font-body)">
            {count}
          </span>
        {/if}
      </h2>
      {#if note}
        <p class="text-body-sm text-[var(--text-muted)] mt-1">{note}</p>
      {/if}
    </div>
    {#if link}
      <a
        href="#{link.path}"
        use:navLink={navigate}
        class="home-link shrink-0 inline-flex items-center gap-1 pt-0.5 text-caption whitespace-nowrap
               text-[var(--text-muted)] hover:text-[var(--text)] transition-colors"
      >
        {link.label} <ArrowRight size={12} class="shrink-0" />
      </a>
    {/if}
  </div>
{/snippet}

<div class="home h-full overflow-y-auto">
  <div class="home-inner max-w-[1320px] mx-auto pt-6 md:pt-8 pb-12">
    {#if loading}
      <!-- LIF-281: content-shaped skeleton mirroring the loaded layout:
           the greeting, the two lanes, then the charts. -->
      <div class="flex flex-col gap-2.5 pb-5">
        <Skeleton variant="bar" class="h-7 w-64 max-w-full" />
        <Skeleton variant="bar" class="h-3.5 w-40" />
      </div>
      <div class="home-split border-t border-[var(--border)]">
        {#each [0, 1] as lane (lane)}
          <div class="py-6 flex flex-col gap-4 min-w-0 {lane === 1 ? 'home-aside' : ''}">
            <Skeleton variant="bar" class="h-5 w-40 mb-1" />
            {#each [0, 1, 2, 3] as row (row)}
              <div class="flex items-center gap-3">
                <Skeleton variant="bar" class="h-3 w-[8ch] shrink-0 font-mono text-caption" />
                <Skeleton variant="bar" class="h-3 flex-1 max-w-[360px]" />
              </div>
            {/each}
          </div>
        {/each}
      </div>
      <div class="py-6 border-t border-[var(--border)]">
        <Skeleton variant="bar" class="h-5 w-48 mb-5" />
        <Skeleton variant="block" class="h-[264px] w-full rounded-lg" />
      </div>
    {:else if error}
      <ErrorState title="Couldn't load your dashboard" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => loadData()}
        >
          Try again
        </button>
      </ErrorState>
    {:else}
      <!-- ── GREETING ─────────────────────────────────────── -->
      <header class="pb-5 min-w-0">
        <div class="flex items-start justify-between gap-3">
          <div class="min-w-0">
            <h1 class="text-title md:text-display leading-tight break-words">
              {greeting}{user ? `, ${user.display_name || user.username}` : ""}
            </h1>
            <p class="text-body text-[var(--text-muted)] mt-1">{todayLabel}</p>
          </div>
          <div class="md:hidden shrink-0">{@render newIssue("h-11")}</div>
        </div>
        {#if sinceLine}
          <p class="text-body text-[var(--text-muted)] mt-0.5" data-testid="since-line">{sinceLine}</p>
        {/if}
      </header>

      <!-- ── THE TWO LANES: what needs a person, what agents can take ── -->
      <div class="home-split border-t border-[var(--border)]">
        <section class="lane py-6 min-w-0" data-testid="needs-you">
          {@render sectionHeading(
            "Needs you",
            attention && attentionTotal > 0 ? attentionTotal : undefined,
            undefined,
            { label: "Inbox", path: "/inbox" },
          )}
          {#if !attention}
            <p class="text-body text-[var(--text-muted)]">
              Couldn't load what needs you.
              <button
                type="button"
                class="ml-1 underline underline-offset-2 hover:text-[var(--text)]"
                onclick={() => loadData(false)}
              >
                Try again
              </button>
            </p>
          {:else if attentionGroups.length === 0}
            <div class="py-2">
              <p class="text-body text-[var(--text)]">Nothing needs you right now.</p>
              <p class="text-body-sm text-[var(--text-muted)] mt-1 max-w-[46ch]">
                Mark an issue for a person, assign it to someone, or set a wait on them, and it lands here.
              </p>
            </div>
          {:else}
            <div class="flex flex-col gap-5">
              {#each attentionGroups as group (group.key)}
                {@const expanded = attentionExpanded.has(group.key)}
                {@const shown = expanded ? group.items : group.items.slice(0, ATTENTION_CAP)}
                {@const idWidth = idColumnWidth(shown.map((i) => i.identifier))}
                <div data-attention-group={group.key}>
                  <div
                    class="flex items-center gap-2 pb-1.5 text-caption font-medium text-[var(--text-muted)]"
                    title={group.hint}
                  >
                    <group.icon
                      size={13}
                      class="shrink-0 {group.key === 'waiting' ? 'text-[var(--warn-text)]' : group.key === 'assigned' ? 'text-[var(--accent)]' : 'text-[var(--text-faint)]'}"
                    />
                    <span>{group.label}</span>
                    <span class="text-[var(--text-faint)] tabular-nums">{group.items.length}</span>
                  </div>
                  <div class="flex flex-col border-t border-[var(--border)]">
                    {#each shown as issue (issue.id)}
                      {@const changed = changedSinceVisit(issue)}
                      {@const myWait = group.key === "waiting" ? waitOnMe(issue) : undefined}
                      {@const waits = chipWaits(group.key, issue)}
                      <button
                        type="button"
                        class="home-row w-full flex items-start gap-2.5 px-1 py-2 pointer-coarse:py-2.5 text-left
                               border-b border-[var(--border)] hover:bg-[var(--chart-hover)] transition-colors"
                        data-identifier={issue.identifier}
                        onclick={() => openIssue(issue)}
                      >
                        <span class="h-5 flex items-center shrink-0"><StatusIcon status={issue.status} size={14} /></span>
                        <span
                          class="h-5 flex items-center text-caption font-mono text-[var(--text-faint)] shrink-0 whitespace-nowrap"
                          style:width={idWidth}
                        >
                          {issue.identifier}
                        </span>
                        <span class="flex-1 min-w-0">
                          <span class="block text-body-sm leading-5 text-[var(--text)] line-clamp-2 break-words">{issue.title}</span>
                          {#if myWait?.note}
                            <span class="block text-caption leading-5 text-[var(--text-muted)] line-clamp-2 break-words">{myWait.note}</span>
                          {/if}
                          {#if waits.length}
                            <span class="wait-below mt-1"><WaitChip {waits} fullDate /></span>
                          {/if}
                        </span>
                        {#if changed}
                          <span
                            class="h-5 flex items-center gap-1 shrink-0 text-micro text-[var(--accent)]"
                            title="Changed since your last visit"
                          >
                            <span class="size-1.5 rounded-full bg-current"></span>
                            <span class="changed-word">changed</span>
                            <span class="sr-only changed-sr">Changed since your last visit</span>
                          </span>
                        {/if}
                        {#if waits.length}
                          <span class="wait-beside h-5 items-center shrink-0"><WaitChip {waits} fullDate /></span>
                        {/if}
                        <span class="h-5 flex items-center shrink-0"><PriorityIcon priority={issue.priority} size={15} /></span>
                      </button>
                    {/each}
                  </div>
                  {#if group.items.length > ATTENTION_CAP}
                    <button
                      type="button"
                      class="mt-1.5 py-1 text-caption text-[var(--text-muted)] hover:text-[var(--text)] transition-colors"
                      aria-expanded={expanded}
                      onclick={() => toggleAttentionGroup(group.key)}
                    >
                      {expanded ? "Show fewer" : `Show all ${group.items.length}`}
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </section>

        <section class="lane home-aside py-6 min-w-0" data-testid="agent-queue">
          {@render sectionHeading(
            "Agent queue",
            agentTotal,
            "Unassigned Todo issues with no blockers or claims, ranked by priority, age and idle time.",
            { label: "Agent activity", path: "/agents" },
          )}
          {#if agentQueue.length === 0}
            <div class="flex flex-col items-center justify-center py-8 gap-2 text-center">
              <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.16} />
              <p class="text-body text-[var(--text-muted)]">Nothing is waiting for an agent.</p>
              <p class="text-body-sm text-[var(--text-faint)] max-w-[40ch]">
                Move an unassigned, unblocked issue to Todo and it queues here.
              </p>
            </div>
          {:else}
            {@const idWidth = idColumnWidth(agentQueue.map((issue) => issue.identifier))}
            <ol class="flex flex-col border-t border-[var(--border)]">
              {#each agentQueue as issue, rank (issue.id)}
                {@const idle = daysSince(issue.updated_at)}
                <li>
                  <button
                    type="button"
                    class="home-row w-full flex items-center gap-3 px-1 py-2.5 text-left border-b border-[var(--border)]
                           hover:bg-[var(--chart-hover)] transition-colors"
                    data-identifier={issue.identifier}
                    title={issue.title}
                    onclick={() => openIssue(issue)}
                  >
                    <span class="w-4 shrink-0 text-caption tabular-nums text-[var(--text-faint)] text-right">{rank + 1}</span>
                    <span class="q-heat w-14 shrink-0"><HeatBar value={heat(issue.score)} /></span>
                    <span class="text-caption font-mono text-[var(--text-faint)] shrink-0 whitespace-nowrap" style:width={idWidth}>
                      {issue.identifier}
                    </span>
                    <span class="text-body-sm text-[var(--text)] truncate flex-1 min-w-0">{issue.title}</span>
                    <PriorityIcon priority={issue.priority} size={15} />
                    <span class="q-age shrink-0 w-[60px] text-right text-micro tabular-nums text-[var(--text-faint)]">
                      {ageLabel(issue.created_at, activityNow)} old
                    </span>
                    {#if idle >= 14}
                      <span
                        class="q-idle shrink-0 text-micro tabular-nums px-1.5 py-0.5 rounded-full
                               text-[var(--warn)] bg-[color-mix(in_oklab,var(--warn)_14%,transparent)]"
                      >
                        idle {ageLabel(issue.updated_at, activityNow)}
                      </span>
                    {:else}
                      <span class="q-idle shrink-0 text-micro tabular-nums px-1.5 py-0.5 text-[var(--text-faint)]">
                        idle {ageLabel(issue.updated_at, activityNow)}
                      </span>
                    {/if}
                  </button>
                </li>
              {/each}
            </ol>
            {#if agentTotal > agentQueue.length}
              <p class="pt-2.5 text-caption text-[var(--text-muted)]">
                {agentTotal - agentQueue.length} more ready after these.
              </p>
            {/if}
          {/if}

          <!-- LIF-525: what workers hold right now, and who. -->
          {#if liveClaims.length > 0}
            {@const idWidth = idColumnWidth(liveClaims.map((c) => c.identifier))}
            <div class="pt-6" data-testid="claimed-now">
              <div class="flex items-center gap-2 pb-1.5 text-caption font-medium text-[var(--text-muted)]">
                <Lock size={13} class="shrink-0 text-[var(--text-faint)]" />
                <span>Claimed now</span>
                <span class="text-[var(--text-faint)] tabular-nums">{liveClaims.length}</span>
              </div>
              <div class="flex flex-col border-t border-[var(--border)]">
                {#each liveClaims as held (held.issue_id)}
                  <button
                    type="button"
                    class="home-row w-full flex items-center gap-2.5 px-1 py-2 text-left border-b border-[var(--border)]
                           hover:bg-[var(--chart-hover)] transition-colors"
                    data-identifier={held.identifier}
                    title={held.title}
                    onclick={() => navigate(`/${projectIdent(held.project_id) ?? projectCodeOf(held.identifier)}/issues/${held.identifier}`)}
                  >
                    <StatusIcon status={held.status} size={14} />
                    <span class="text-caption font-mono text-[var(--text-faint)] shrink-0 whitespace-nowrap" style:width={idWidth}>
                      {held.identifier}
                    </span>
                    <span class="text-body-sm text-[var(--text)] truncate flex-1 min-w-0">{held.title}</span>
                    <ClaimChip claim={held.claim} />
                  </button>
                {/each}
              </div>
            </div>
          {/if}
        </section>
      </div>

      <!-- ── OPEN WORK: AGE AND TREND ──────────────────────── -->
      {#if overview}
        {@const busyProjects = overview.projects.filter((p) => p.open > 0).length}
        <div class="home-split border-t border-[var(--border)]">
          <section class="py-6 min-w-0" data-testid="open-by-age">
            {@render sectionHeading(
              "Open work by age",
              undefined,
              `${overview.open_total} open across ${busyProjects} ${busyProjects === 1 ? "project" : "projects"}, ` +
                `${weekDelta > 0 ? `+${weekDelta}` : weekDelta === 0 ? "no change" : weekDelta} this week`,
            )}
            <AgeChart buckets={overview.age_buckets} />
          </section>
          <section class="home-aside py-6 min-w-0">
            {@render sectionHeading(
              "Open over 90 days",
              undefined,
              `${overview.open_trend[overview.open_trend.length - 1]?.count ?? 0} open now`,
            )}
            <OpenTrend points={overview.open_trend} />
          </section>
        </div>
      {/if}

      <!-- ── FRESHNESS, YOUR WEEKS, ACTIVITY, PINS ─────────── -->
      <div class="home-split border-t border-[var(--border)]">
        <section class="pt-6 min-w-0" data-testid="project-freshness">
          {@render sectionHeading("Project freshness", undefined, "Open work per project, colored by its last change.")}
          {#if overview}
            <ProjectFreshness pulses={overview.projects} {projects} {navigate} />
          {/if}
        </section>

        <div class="home-aside pt-6 home-stack-gap min-w-0 flex flex-col gap-8">
          {#if overview}
            <section>
              {@render sectionHeading("Your last 12 weeks", undefined, "Issues you and your agents finished.")}
              <DoneHeatmap days={overview.my_done} />
            </section>
          {/if}
          <section>
            {@render sectionHeading(
              "Recent activity",
              undefined,
              realtimeActivityReady ? `${activityRate.value} ${activityRate.unit}` : undefined,
            )}
            {#if activityItems.length === 0}
              <p class="text-body text-[var(--text-muted)]">No recent activity yet. Changes to issues and pages show here.</p>
            {:else}
              <ol class="flex flex-col">
                {#each activityItems as a (a.id)}
                  {@const dest = activityDest(a)}
                  {@const text = homeActivityText(a, projectIdent(a.project_id) ?? "")}
                  <li>
                    <button
                      type="button"
                      disabled={!dest}
                      class="home-row w-full flex items-start gap-3 px-1 py-2 rounded-md text-body-sm leading-snug text-left
                             {dest ? 'hover:bg-[var(--chart-hover)]' : ''}
                             transition-colors disabled:cursor-default min-w-0"
                      onclick={() => dest && navigate(dest)}
                    >
                      <span class="size-7 shrink-0 rounded-lg bg-[var(--chart-tile)] flex items-center justify-center text-[var(--text-muted)]">
                        {#if a.actor_is_bot}
                          <Bot size={14} />
                        {:else}
                          <User size={14} />
                        {/if}
                      </span>
                      <span class="flex-1 min-w-0 pt-1 text-[var(--text-muted)] break-words">
                        <span class="font-medium text-[var(--text)]">{activityActor(a)}</span>
                        {text.verb}
                        <span class="font-mono text-caption text-[var(--accent)]">{text.target}</span>
                        {text.detail ?? ""}
                      </span>
                    </button>
                  </li>
                {/each}
              </ol>
            {/if}
          </section>

          {#if pinnedPages.length > 0}
            <section>
              {@render sectionHeading("Pinned pages", pinnedPages.length)}
              <div class="flex flex-col border-t border-[var(--border)]">
                {#each pinnedPages as page (page.id)}
                  {@const ident = projectIdent(page.project_id)}
                  {#if ident}
                    <button
                      type="button"
                      class="home-row w-full flex items-center gap-2.5 px-1 py-2 text-left border-b border-[var(--border)]
                             hover:bg-[var(--chart-hover)] transition-colors"
                      title={page.title}
                      onclick={() => navigate(`/${ident}/pages/${page.id}`)}
                    >
                      <FileText size={14} class="shrink-0 text-[var(--text-faint)]" />
                      <span class="flex-1 min-w-0 text-body-sm text-[var(--text)] truncate">{page.title}</span>
                      <span class="shrink-0 text-micro text-[var(--text-faint)] font-mono">{ident}</span>
                    </button>
                  {/if}
                {/each}
              </div>
            </section>
          {/if}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  /* Chart ink shared by the Home charts, in the spirit of the agent activity
     page but built from the theme so accents and light/dark still apply. */
  .home {
    --chart-grid: color-mix(in oklab, var(--text) 7%, transparent);
    --chart-axis: color-mix(in oklab, var(--text) 22%, transparent);
    --chart-hover: color-mix(in oklab, var(--text) 4.5%, transparent);
    --chart-tile: color-mix(in oklab, var(--text) 7.5%, transparent);
  }
  /* The page's width, not the viewport's, decides the columns, so opening
     or collapsing the sidebar reflows Home on its own. */
  .home {
    container: home / inline-size;
  }
  .home-inner {
    padding-inline: 1rem;
  }
  @container home (min-width: 560px) {
    .home-inner {
      padding-inline: 1.5rem;
    }
  }
  @container home (min-width: 900px) {
    .home-inner {
      padding-inline: 2.5rem;
    }
  }
  .home :global(:is(.home-row, .home-link):focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: 4px;
  }
  .home-row:active:not(:disabled) {
    background: var(--chart-hover);
  }

  /* Two columns split by a hairline on wide screens; stacked, the second
     column gets a rule above it instead. */
  .home-split {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .home-aside {
    border-top: 1px solid var(--border);
  }
  .home-stack-gap {
    margin-top: 1.5rem;
  }
  @container home (min-width: 980px) {
    /* Equal columns, so every row's divider lines up and the two lanes
       weigh the same. */
    .home-split {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }
    .home-split > :first-child {
      padding-right: 2rem;
    }
    .home-aside {
      border-top: 0;
      border-left: 1px solid var(--border);
      padding-left: 2rem;
    }
    .home-stack-gap {
      margin-top: 0;
    }
  }

  /* Each lane drops its quieter columns by its own width. */
  .lane {
    container-type: inline-size;
  }
  .q-heat,
  .q-age,
  .q-idle,
  .wait-beside,
  .changed-word {
    display: none;
  }
  /* Under the title a wait has the whole line, so its chip can use it. */
  .wait-below {
    display: flex;
  }
  .wait-below :global(> *) {
    min-width: 0;
  }
  .wait-below :global(.wait-chip) {
    max-width: 100%;
  }
  @container (min-width: 400px) {
    .q-heat,
    .changed-word {
      display: block;
    }
    .changed-sr {
      display: none;
    }
  }
  @container (min-width: 480px) {
    .q-idle {
      display: block;
    }
    .wait-beside {
      display: flex;
    }
    .wait-below {
      display: none;
    }
  }
  @container (min-width: 600px) {
    .q-age {
      display: block;
    }
  }
</style>
