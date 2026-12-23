<script lang="ts">
  // LIF-158 — project activity feed, full surface.
  //
  // Two-pane layout: the feed (day-grouped, expandable rows) plus an
  // actor rail showing who's been doing what — humans and agents ranked
  // by action count, each a one-click filter. Expanding a row reveals
  // the full record: exact timestamps (local + UTC), transport, the
  // actor's standing in this project, and complete old → new values.
  // Background-polls every 15s so an agent working over MCP is visible
  // in near-real-time.

  import {
    listProjects,
    listProjectActivity,
    listProjectActivityActors,
    type Project,
    type Activity,
    type ActorStat,
  } from "../lib/api";
  import ActivitySentence from "../lib/ActivitySentence.svelte";
  import { activityRoute, activityWords, isCheckResult } from "../lib/activityWords";
  import { loadNewer, loadOlder } from "../lib/activityFeed";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { formatDate } from "../lib/format";
  import { ownedName } from "../lib/agentName";
  import TimeAgo from "../lib/TimeAgo.svelte";
  import {
    ChevronRight, ChevronDown, History, ArrowUpRight,
    CircleDot, FileText, MessageSquare, Layers, Tag, FolderClosed, Box,
  } from "lucide-svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import {
    diffLines,
    foldContext,
    isUnchanged,
    parseStoredDiff,
    STORED_DIFF_FIELD,
    type DiffRow,
  } from "../lib/linediff";
  import { getContext } from "svelte";
  import { FeatureMark, MilestoneMark } from "../lib/planning/shared/marks";

  const PAGE_SIZE = 50;
  const signedOut = isSignedOut();

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  let project = $state<Project | null>(null);
  let items = $state<Activity[]>([]);
  let actors = $state<ActorStat[]>([]);
  let hasMore = $state(false);
  let loading = $state(true);
  let loadingMore = $state(false);
  let error = $state("");
  /** A failed Load more or filter change; the loaded entries stay. */
  let feedError = $state("");
  /** The filter changed and its first page is on the way. */
  let filtering = $state(false);
  /** The actor that page is for; `filterActor` once it arrives. */
  let wantedActor = $state<number | null | undefined>(undefined);
  let scroller = $state<HTMLElement>();

  // Row expansion (one at a time — the expanded card is the focus).
  let expandedId = $state<number | null>(null);

  // Actor filter: undefined = everyone, null = system bucket, number = user.
  // The server applies it, and this is the filter `items` was loaded with: it
  // changes with the rows, never before them, so the label, the count, Load
  // more and a refresh always describe what is on screen.
  let filterActor = $state<number | null | undefined>(undefined);

  $effect(() => {
    const id = projectIdentifier;
    filterActor = undefined;
    expandedId = null;
    loadProject(id);
  });

  // Every project load and filter change takes a ticket. A response that
  // comes back after the route moved to another project, or after another
  // actor was chosen, belongs to the old ticket and is dropped, so one feed's
  // entries never land in another's.
  let ticket = 0;

  function pageOf(projectId: number, actor: number | null | undefined) {
    return (offset: number) => listProjectActivity(projectId, PAGE_SIZE, offset, actor);
  }

  async function loadProject(ident: string) {
    const mine = ++ticket;
    loading = true;
    loadingMore = false;
    filtering = false;
    error = "";
    feedError = "";
    items = [];
    actors = [];
    project = null;
    const projRes = await listProjects();
    if (mine !== ticket) return;
    if (!projRes.ok) { error = projRes.error; loading = false; return; }
    const found = projRes.data.find((p) => p.identifier === ident);
    if (!found) { error = `Project ${ident} not found`; loading = false; return; }
    project = found;

    const [feedRes, actorRes] = await Promise.all([
      listProjectActivity(found.id, PAGE_SIZE, 0),
      listProjectActivityActors(found.id),
    ]);
    if (mine !== ticket) return;
    if (feedRes.ok) {
      items = feedRes.data.items;
      hasMore = feedRes.data.has_more;
    } else {
      // Not "No activity yet": the feed could not be read.
      error = feedRes.error;
    }
    if (actorRes.ok) actors = actorRes.data;
    loading = false;
  }

  async function loadMore() {
    if (!project || loadingMore) return;
    const mine = ticket;
    loadingMore = true;
    feedError = "";
    const res = await loadOlder(items, pageOf(project.id, filterActor));
    if (mine !== ticket) return;
    if (res.ok) {
      items = [...items, ...res.items];
      hasMore = res.hasMore;
    } else {
      feedError = `Couldn't load more. ${res.error}`;
    }
    loadingMore = false;
  }

  /** Show one actor's history, or everyone's. The current rows stay until the
   *  new ones arrive, so the page does not collapse in between. */
  async function setActor(actor: number | null | undefined) {
    actorsOpen = false;
    if (!project) return;
    const mine = ++ticket;
    wantedActor = actor;
    loadingMore = false;
    filtering = true;
    feedError = "";
    const res = await listProjectActivity(project.id, PAGE_SIZE, 0, actor);
    if (mine !== ticket) return;
    filtering = false;
    if (!res.ok) {
      feedError = `Couldn't change the filter. ${res.error}`;
      // Changing the filter dropped any refresh on its way to these rows.
      void refreshFeed();
      return;
    }
    filterActor = actor;
    expandedId = null;
    items = res.data.items;
    hasMore = res.data.has_more;
    scroller?.scrollTo({ top: 0 });
  }

  // Background refresh: put new entries in front + refresh actor counts.
  async function refreshFeed() {
    if (!project) return;
    const mine = ticket;
    const [newer, actorRes] = await Promise.all([
      loadNewer(items, pageOf(project.id, filterActor)),
      listProjectActivityActors(project.id),
    ]);
    if (mine !== ticket) return;
    if (newer.ok && newer.restart) {
      // A Load more on its way continues the rows this replaces.
      ticket++;
      loadingMore = false;
      items = newer.items;
      hasMore = newer.restart.hasMore;
    } else if (newer.ok && newer.items.length > 0) {
      items = [...newer.items, ...items];
    }
    if (actorRes.ok) actors = actorRes.data;
  }

  $effect(() =>
    startAutoRefresh({
      refresh: refreshFeed,
      isBusy: () => loading || loadingMore || filtering,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.project_id === "number" && event.project_id === project?.id),
    }),
  );

  // ── Counts + day grouping ────────────────────────────

  /** Every entry the current filter covers, loaded or not. */
  let total = $derived(
    actors.reduce(
      (n, s) => (filterActor === undefined || s.actor_user_id === filterActor ? n + s.actions : n),
      0,
    ),
  );

  let dayGroups = $derived.by(() => {
    const groups: { label: string; entries: Activity[] }[] = [];
    let currentKey = "";
    for (const a of items) {
      const d = new Date(a.ts + "Z");
      const key = d.toDateString();
      if (key !== currentKey) {
        currentKey = key;
        groups.push({ label: dayLabel(d), entries: [] });
      }
      groups[groups.length - 1].entries.push(a);
    }
    return groups;
  });

  function dayLabel(d: Date): string {
    const now = new Date();
    if (d.toDateString() === now.toDateString()) return "Today";
    const yesterday = new Date(now.getTime() - 86_400_000);
    if (d.toDateString() === yesterday.toDateString()) return "Yesterday";
    return d.toLocaleDateString("en-US", {
      weekday: "short",
      month: "short",
      day: "numeric",
      ...(d.getFullYear() !== now.getFullYear() ? { year: "numeric" } : {}),
    });
  }

  // ── Presentation helpers ─────────────────────────────

  function actorName(a: Activity): string {
    return ownedName(a.actor_display_name || a.actor_username || "system", a.actor_owner_username);
  }

  function shortValue(v: string | null, max = 60): string {
    if (!v) return "(none)";
    const flat = v.replace(/\n+/g, " ").trim();
    if (!flat) return "(none)";
    return flat.length > max ? flat.slice(0, max) + "…" : flat;
  }

  /** A step's done flag is stored as 0 or 1; everything else is shown as is. */
  function fullValue(a: Activity, v: string): string {
    if (a.entity_type === "plan_step" && a.field === "done") return v === "1" ? "Done" : "Not done";
    return v;
  }

  /** Red and green mean removed and added, except for a check, whose result
   *  has a color of its own: a failure on green would read as good news. */
  function newValueTint(a: Activity): string {
    if (!isCheckResult(a) || a.new_value === "passed") return "bg-[var(--success-bg)]";
    return a.new_value === "failed" ? "bg-[var(--error-bg)]" : "bg-[var(--bg-subtle)]";
  }

  /** Stats for the expanded entry's actor, with rank among project actors. */
  function actorStanding(a: Activity): { stat: ActorStat; rank: number } | null {
    const idx = actors.findIndex((s) => s.actor_user_id === a.actor_user_id);
    if (idx < 0) return null;
    return { stat: actors[idx], rank: idx + 1 };
  }

  function ordinal(n: number): string {
    const s = ["th", "st", "nd", "rd"];
    const v = n % 100;
    return n + (s[(v - 20) % 10] ?? s[v] ?? s[0]);
  }

  function actorStatName(s: ActorStat): string {
    return ownedName(s.display_name || s.username || "system", s.owner_username);
  }

  function initials(name: string): string {
    return name
      .split(/[\s_-]+/)
      .slice(0, 2)
      .map((w) => w[0]?.toUpperCase() ?? "")
      .join("");
  }

  let maxActions = $derived(actors.reduce((m, s) => Math.max(m, s.actions), 1));

  // ── Value diffing ────────────────────────────────────
  //
  // Description and content edits are multi-line, and showing the whole old
  // value in red above the whole new value in green buried a one-word change
  // in a wall of text. Those get a line diff instead. Single-line fields
  // (status, priority, title) keep the two-block rendering, and so does any
  // document too large to diff cheaply. Only the expanded row is diffed.

  type ValueDiff = { rows: DiffRow[]; unchanged: boolean };

  let expandedDiff = $derived.by<ValueDiff | null>(() => {
    if (expandedId === null) return null;
    const a = items.find((entry) => entry.id === expandedId);
    if (!a) return null;
    // Page content edits arrive already diffed (LIF-486).
    if (a.field === STORED_DIFF_FIELD) {
      const rows = parseStoredDiff(a.new_value ?? "");
      return { rows, unchanged: rows.every((row) => row.kind === "context") };
    }
    const oldText = a.old_value ?? "";
    const newText = a.new_value ?? "";
    if (!oldText.includes("\n") && !newText.includes("\n")) return null;
    const lines = diffLines(oldText, newText);
    if (lines === null) return null; // too large: fall back to whole values
    return { rows: foldContext(lines), unchanged: isUnchanged(lines) };
  });

  function toggleExpand(id: number) {
    expandedId = expandedId === id ? null : id;
  }

  /** The list marks a choice at once; the rows and their label follow. */
  let chosenActor = $derived(filtering ? wantedActor : filterActor);

  function toggleActorFilter(s: ActorStat) {
    void setActor(chosenActor === s.actor_user_id ? undefined : s.actor_user_id);
  }

  /** Enter and Space open a row, as a click does; keys on the link inside it
   *  stay with the link. */
  function rowKey(e: KeyboardEvent, id: number) {
    if (e.target !== e.currentTarget) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      toggleExpand(id);
    }
  }

  // Below the two-pane width the actor list sits above the feed, folded
  // behind one row so it does not push the feed off a phone screen.
  let actorsOpen = $state(false);
  let activeActor = $derived(
    filterActor === undefined ? undefined : actors.find((s) => s.actor_user_id === filterActor),
  );
</script>

{#snippet entityIcon(type: string, size: number)}
  {#if type === "issue"}
    <CircleDot {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "page"}
    <FileText {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "comment"}
    <MessageSquare {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "module"}
    <Layers {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "label"}
    <Tag {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "folder"}
    <FolderClosed {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "feature"}
    <FeatureMark {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else if type === "milestone"}
    <MilestoneMark {size} class="shrink-0 text-[var(--text-faint)]" />
  {:else}
    <Box {size} class="shrink-0 text-[var(--text-faint)]" />
  {/if}
{/snippet}

{#snippet topbarContent()}
  <div class="flex {signedOut ? 'max-sm:flex-wrap' : ''} items-center gap-2 sm:gap-3 px-4 sm:px-6 py-2 w-full min-w-0">
    <div class="flex items-center gap-1.5 shrink-0">
      <button
        class="text-body-sm font-mono font-medium text-[var(--text-muted)]
               hover:text-[var(--text)] transition-colors"
        onclick={() => navigate(`/${projectIdentifier}/overview`)}
      >
        {projectIdentifier}
      </button>
      <ChevronRight size={12} class="text-[var(--text-faint)]" />
      <span class="text-body-sm font-medium text-[var(--text)]">
        Activity
      </span>
      {#if !loading}
        <span
          class="ml-1 text-micro text-[var(--text-faint)] font-medium
                 tabular-nums"
        >
          {actors.length > 0 ? total.toLocaleString() : `${items.length}${hasMore ? "+" : ""}`}
        </span>
      {/if}
    </div>

    {#if filterActor !== undefined}
      <!-- Taller than the breadcrumb: the negative margin keeps the bar, and
           the feed under it, where they were. -->
      <div class="flex items-center gap-1.5 min-w-0 {signedOut ? 'max-sm:order-last max-sm:w-full sm:-my-1' : '-my-1'}">
        <span
          class="flex items-center gap-1 min-w-0 text-caption font-medium
                 text-[var(--accent)] bg-[var(--accent-subtle)]
                 pl-2.5 pr-0.5 py-0.5 rounded-full"
        >
          <span class="truncate">{activeActor ? actorStatName(activeActor) : "?"}</span>
          <span class="shrink-0">only</span>
          <button
            class="size-5 shrink-0 flex items-center justify-center rounded-full
                   hover:bg-[var(--accent)] hover:text-[var(--accent-text)]
                   transition-colors"
            title="Clear actor filter"
            aria-label="Clear actor filter"
            onclick={() => void setActor(undefined)}
          >
            ×
          </button>
        </span>
      </div>
    {/if}
    {#if signedOut}<SignInButton class="ml-auto" />{/if}
  </div>
{/snippet}

<div class="h-full flex flex-col">
  <div class="flex-1 min-h-0 overflow-y-auto @container" bind:this={scroller}>
    {#if loading}
      <!-- LIF-281: feed-shaped skeleton. Mirrors the loaded two-pane frame
           (px-8 py-6 max-w-[1280px] wrapper, lg:w-[260px] actor rail), the
           day header (label + count + divider rule), the gap-2.5 px-2.5 py-1.5
           entity rows with a 14px leading icon, and the actor-rail rows
           (px-2.5 py-2, size-6 avatar + two text lines + trailing count).
           Corrects drift from the earlier LIF-246 skeleton (rail was 280px,
           header lacked the divider, rows lacked padding + trailing count). -->
      <div class="flex flex-col @4xl:flex-row gap-5 @4xl:gap-8 px-4 @lg:px-8 py-6 max-w-[1280px] mx-auto items-start">
        <div class="flex-1 min-w-0 w-full">
          <!-- Day header: label + count + divider, matching the sticky row. -->
          <div class="-mx-2 px-2 py-1.5 mb-1 flex items-center gap-2">
            <Skeleton variant="bar" class="h-2.5 w-20" />
            <Skeleton variant="bar" class="h-2.5 w-4" />
            <div class="flex-1 h-px bg-[var(--border)]"></div>
          </div>
          <div class="flex flex-col">
            {#each Array(6) as _, i (i)}
              <div class="flex items-center gap-2.5 px-2.5 py-1.5">
                <Skeleton variant="circle" class="size-3.5" />
                <Skeleton variant="bar" class="h-3 flex-1 max-w-[420px]" />
                <Skeleton variant="bar" class="h-2.5 w-8 shrink-0" />
              </div>
            {/each}
          </div>
        </div>
        <aside class="w-full @4xl:w-[260px] shrink-0 order-first @4xl:order-none">
          <div class="flex items-center gap-2 mb-3">
            <Skeleton variant="bar" class="h-2.5 w-16" />
            <Skeleton variant="bar" class="h-2.5 w-4" />
          </div>
          <div class="flex flex-col gap-0.5">
            {#each Array(4) as _, i (i)}
              <div class="flex items-center gap-2.5 px-2.5 py-2">
                <Skeleton variant="circle" class="size-6 shrink-0" />
                <div class="flex-1 min-w-0 flex flex-col gap-1.5">
                  <Skeleton variant="bar" class="h-3 w-24" />
                  <Skeleton variant="bar" class="h-2 w-32" />
                </div>
                <Skeleton variant="bar" class="h-2.5 w-6 shrink-0" />
              </div>
            {/each}
          </div>
        </aside>
      </div>
    {:else if error}
      <ErrorState title="Couldn't load activity" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => loadProject(projectIdentifier)}
        >
          Try again
        </button>
        <button
          class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
          onclick={() => navigate(`/${projectIdentifier}/overview`)}
        >
          Project overview
        </button>
      </ErrorState>
    {:else if items.length === 0 && filterActor === undefined && !filtering}
      <div class="flex flex-col items-center py-20 gap-3 px-6 max-w-[480px] mx-auto text-center">
        <History size={32} class="text-[var(--text-faint)]" />
        <p class="text-body-lg text-[var(--text-muted)]">No activity yet</p>
        <p class="text-body-sm text-[var(--text-faint)] leading-relaxed">
          Every change in this project lands here: who made it, what changed,
          and whether it came from the web, an agent over MCP, the API or the CLI.
        </p>
        <button
          class="mt-1 text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => navigate(`/${projectIdentifier}/issues`)}
        >
          Go to Issues
        </button>
      </div>
    {:else}
      <div class="flex flex-col @4xl:flex-row gap-5 @4xl:gap-8 px-4 @lg:px-8 py-6 max-w-[1280px] mx-auto items-start">
        <!-- ── FEED ──────────────────────────────────────── -->
        <div
          class="flex-1 min-w-0 w-full transition-opacity duration-150 motion-reduce:transition-none
                 {filtering ? 'opacity-60 delay-150' : ''}"
          aria-busy={filtering}
          data-testid="activity-feed"
        >
          {#if items.length === 0 && !filtering}
            <p class="px-2.5 py-1.5 text-body-sm text-[var(--text-muted)]">Nothing here from this actor.</p>
          {/if}
          {#each dayGroups as group, g (g)}
            <div class="mb-6 last:mb-0">
              <!-- Day header: sticky so long days keep their context. -->
              <div
                class="sticky top-0 z-10 -mx-2 px-2 py-1.5 mb-1
                       bg-[var(--bg)] flex items-center gap-2"
              >
                <span
                  class="text-micro font-semibold uppercase tracking-widest
                         text-[var(--text-muted)]"
                >
                  {group.label}
                </span>
                <span class="text-micro text-[var(--text-faint)] tabular-nums">
                  {group.entries.length}{hasMore && g === dayGroups.length - 1 ? "+" : ""}
                </span>
                <div class="flex-1 h-px bg-[var(--border)]"></div>
              </div>

              {#each group.entries as a (a.id)}
                {@const isOpen = expandedId === a.id}
                {@const dest = activityRoute(a, projectIdentifier)}
                {@const words = activityWords(a)}
                <div
                  class="rounded-md transition-colors
                         {isOpen
                    ? 'bg-[var(--surface)] border border-[var(--border)] shadow-[0_1px_3px_rgba(0,0,0,0.05)] my-1.5'
                    : 'hover:bg-[var(--bg-subtle)] border border-transparent'}"
                >
                  <div
                    class="flex items-center gap-2.5 px-2.5 py-1.5 cursor-pointer rounded-md
                           focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:-outline-offset-2"
                    role="button"
                    tabindex="0"
                    aria-expanded={isOpen}
                    onclick={() => toggleExpand(a.id)}
                    onkeydown={(e) => rowKey(e, a.id)}
                  >
                    {@render entityIcon(a.entity_type, 14)}

                    <!-- Two lines before the ellipsis, three where they are short; the
                         row opens to the full record. -->
                    <div class="flex-1 min-w-0 text-body-sm leading-relaxed text-[var(--text-muted)] line-clamp-3 @lg:line-clamp-2 [overflow-wrap:anywhere]">
                      <span class="font-medium text-[var(--text)]">{actorName(a)}</span>
                      {#if a.actor_is_bot}
                        <span
                          class="inline-block align-middle text-micro font-semibold
                                 uppercase tracking-wider px-1 py-px rounded
                                 bg-[var(--accent-subtle)] text-[var(--accent)] mx-0.5"
                        >
                          agent
                        </span>
                      {/if}
                      <ActivitySentence {words} href={dest ? `#${dest}` : undefined} />
                      {#if a.entity_type === "comment" && a.action === "create"}
                        <span class="text-[var(--text-faint)] italic">“{shortValue(a.new_value, 48)}”</span>
                      {:else if words.title}
                        <span class="text-[var(--text-faint)]">{words.title}</span>
                      {/if}
                    </div>

                    <TimeAgo
                      class="shrink-0 text-micro text-[var(--text-faint)] tabular-nums"
                      date={a.ts}
                    />
                    <ChevronDown
                      size={12}
                      class="shrink-0 text-[var(--text-faint)] transition-transform
                             {isOpen ? 'rotate-180' : ''}"
                    />
                  </div>

                  <!-- ── Expanded record ──────────────────── -->
                  {#if isOpen}
                    {@const standing = actorStanding(a)}
                    {@const recordTitle = (a.entity_type === "plan_step" ? a.part_title : null) ?? a.entity_title ?? words.title}
                    <div class="px-4 pb-3.5 pt-1 border-t border-[var(--border)] mx-2.5 mb-1">
                      <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-8 gap-y-3 pt-2.5">
                        <!-- When -->
                        <div>
                          <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-1">
                            When
                          </p>
                          <p class="text-body-sm text-[var(--text)] m-0">
                            {formatDate(a.ts)}
                          </p>
                          <p class="text-micro font-mono text-[var(--text-faint)] m-0 mt-0.5">
                            {a.ts} UTC
                          </p>
                        </div>

                        <!-- Who -->
                        <div>
                          <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-1">
                            Who
                          </p>
                          <p class="text-body-sm text-[var(--text)] m-0">
                            {actorName(a)}
                            {#if a.actor_username && a.actor_display_name && a.actor_username !== a.actor_display_name}
                              <span class="text-[var(--text-faint)]">({a.actor_username})</span>
                            {/if}
                            {#if a.actor_is_bot}
                              <span
                                class="inline-block align-middle text-micro font-semibold
                                       uppercase tracking-wider px-1 py-px rounded
                                       bg-[var(--accent-subtle)] text-[var(--accent)] ml-1"
                              >
                                agent
                              </span>
                            {/if}
                            <span class="text-[var(--text-muted)]">via {a.transport}</span>
                          </p>
                          {#if standing}
                            <p class="text-micro text-[var(--text-muted)] m-0 mt-0.5">
                              {standing.stat.actions.toLocaleString()} action{standing.stat.actions === 1 ? "" : "s"}
                              in this project · {ordinal(standing.rank)} most active
                              · last seen <TimeAgo date={standing.stat.last_ts} />
                            </p>
                          {/if}
                        </div>

                        <!-- What -->
                        <div class="sm:col-span-2">
                          <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-1">
                            What
                          </p>
                          <p class="text-body-sm text-[var(--text)] m-0 flex items-center gap-1.5 flex-wrap">
                            {@render entityIcon(a.entity_type, 13)}
                            <span class="first-letter:uppercase">{a.entity_type.replace(/_/g, " ")}</span>
                            <span class="font-mono text-caption text-[var(--text-muted)]">
                              {a.entity_label ?? `#${a.entity_id}`}
                            </span>
                            {#if recordTitle}
                              <span class="min-w-0 text-[var(--text-muted)] [overflow-wrap:anywhere]">{recordTitle}</span>
                            {/if}
                            {#if dest}
                              <button
                                class="inline-flex items-center gap-0.5 text-caption
                                       text-[var(--accent)] hover:underline"
                                onclick={(e) => { e.stopPropagation(); navigate(dest); }}
                              >
                                Open <ArrowUpRight size={11} />
                              </button>
                            {/if}
                          </p>
                        </div>

                        <!-- Values: a line diff for multi-line text, full
                             old → new blocks for everything else -->
                        {#if a.old_value !== null || a.new_value !== null}
                          <div class="sm:col-span-2 flex flex-col gap-1.5">
                            {#if expandedDiff}
                              <!-- Line diff: red for removed, green for added,
                                   plain for context, with long unchanged runs
                                   folded behind a divider. -->
                              <div
                                class="text-caption leading-relaxed rounded-md
                                       border border-[var(--border)] overflow-hidden
                                       max-h-[320px] overflow-y-auto"
                              >
                                {#if expandedDiff.unchanged}
                                  <p class="px-3 py-2 m-0 text-[var(--text-faint)] italic">
                                    No line-level changes
                                  </p>
                                {/if}
                                {#each expandedDiff.rows as row, i (i)}
                                  {#if row.kind === "fold"}
                                    <div
                                      class="flex items-center gap-2 px-3 py-1
                                             bg-[var(--bg-subtle)] select-none"
                                    >
                                      <span class="h-px flex-1 bg-[var(--border)]"></span>
                                      <span class="text-micro text-[var(--text-faint)] tabular-nums">
                                        {row.count} unchanged line{row.count === 1 ? "" : "s"}
                                      </span>
                                      <span class="h-px flex-1 bg-[var(--border)]"></span>
                                    </div>
                                  {:else}
                                    <div
                                      class="flex gap-2 px-3 min-h-[1.5em]
                                             {row.kind === 'removed'
                                        ? 'bg-[var(--error-bg)] text-[var(--text-muted)]'
                                        : row.kind === 'added'
                                          ? 'bg-[var(--success-bg)] text-[var(--text)]'
                                          : 'text-[var(--text-muted)]'}"
                                    >
                                      <span
                                        class="shrink-0 w-3 font-mono select-none
                                               text-[var(--text-faint)]"
                                        aria-hidden="true"
                                      >{row.kind === "removed" ? "-" : row.kind === "added" ? "+" : ""}</span>
                                      <span
                                        class="flex-1 min-w-0 whitespace-pre-wrap break-words"
                                      >{row.text}</span>
                                    </div>
                                  {/if}
                                {/each}
                              </div>
                            {:else if a.old_value !== null}
                              <div
                                class="text-caption leading-relaxed px-3 py-2 rounded-md
                                       border border-[var(--border)] {isCheckResult(a) ? 'bg-[var(--bg-subtle)]' : 'bg-[var(--error-bg)]'}
                                       text-[var(--text-muted)] whitespace-pre-wrap break-words
                                       max-h-[240px] overflow-y-auto"
                              >{fullValue(a, a.old_value)}</div>
                            {/if}
                            {#if !expandedDiff && a.new_value !== null}
                              <div
                                class="text-caption leading-relaxed px-3 py-2 rounded-md
                                       border border-[var(--border)] {newValueTint(a)}
                                       text-[var(--text)] whitespace-pre-wrap break-words
                                       max-h-[240px] overflow-y-auto"
                              >{fullValue(a, a.new_value)}</div>
                            {/if}
                          </div>
                        {/if}
                      </div>
                    </div>
                  {/if}
                </div>
              {/each}
            </div>
          {/each}

          {#if feedError}
            <p class="mt-2 px-2.5 text-body-sm text-[var(--error)]" role="alert">{feedError}</p>
          {/if}
          {#if hasMore}
            <button
              class="mt-2 text-caption text-[var(--text-muted)]
                     hover:text-[var(--text)] inline-flex items-center gap-1
                     transition-colors px-2.5 py-1 rounded-md
                     hover:bg-[var(--bg-subtle)]"
              disabled={loadingMore}
              onclick={loadMore}
            >
              <ChevronDown size={12} />
              {loadingMore ? "Loading..." : "Load more"}
            </button>
          {/if}
        </div>

        <!-- ── ACTOR RAIL ────────────────────────────────── -->
        <aside class="w-full @4xl:w-[260px] shrink-0 @4xl:sticky @4xl:top-6 order-first @4xl:order-none">
          <!-- Narrow: one row that unfolds the list, above the feed. -->
          <button
            class="@4xl:hidden w-full flex items-center gap-2 px-2.5 py-2 rounded-md
                   border border-[var(--border)] hover:bg-[var(--bg-subtle)] transition-colors text-left"
            aria-expanded={actorsOpen}
            aria-controls="activity-actors"
            onclick={() => (actorsOpen = !actorsOpen)}
          >
            <span class="text-micro font-semibold uppercase tracking-widest text-[var(--text-muted)]">
              Actors
            </span>
            <span class="text-micro text-[var(--text-faint)] tabular-nums">{actors.length}</span>
            <span class="flex-1 min-w-0 truncate text-caption text-[var(--text-muted)] text-right">
              {activeActor ? `${actorStatName(activeActor)} only` : "Everyone"}
            </span>
            <ChevronDown
              size={14}
              class="shrink-0 text-[var(--text-faint)] transition-transform duration-150 motion-reduce:transition-none
                     {actorsOpen ? 'rotate-180' : ''}"
            />
          </button>
          <div class="hidden @4xl:flex items-center gap-2 mb-3">
            <span
              class="text-micro font-semibold uppercase tracking-widest
                     text-[var(--text-muted)]"
            >
              Actors
            </span>
            <span class="text-micro text-[var(--text-faint)] tabular-nums">
              {actors.length}
            </span>
          </div>

          <div
            id="activity-actors"
            class="{actorsOpen ? 'flex mt-1.5' : 'hidden'} @4xl:flex @4xl:mt-0 flex-col gap-0.5"
          >
            {#each actors as s (s.actor_user_id)}
              {@const name = actorStatName(s)}
              {@const active = chosenActor === s.actor_user_id}
              <button
                class="relative text-left px-2.5 py-2 rounded-md transition-colors
                       overflow-hidden
                       {active
                  ? 'bg-[var(--accent-subtle)]'
                  : 'hover:bg-[var(--bg-subtle)]'}"
                title="{active ? 'Clear filter' : `Show only ${name}`} · most via {s.top_transport}"
                aria-pressed={active}
                onclick={() => toggleActorFilter(s)}
              >
                <div class="flex items-center gap-2.5">
                  <span
                    class="size-6 rounded-full flex items-center justify-center
                           text-micro font-bold shrink-0 select-none
                           {s.is_bot
                      ? 'bg-[var(--accent-subtle)] text-[var(--accent)] border border-[var(--accent)]'
                      : 'bg-[var(--accent)] text-[var(--accent-text)]'}"
                  >
                    {initials(s.display_name || s.username || "system")}
                  </span>
                  <div class="flex-1 min-w-0">
                    <div class="flex flex-wrap items-center gap-x-1.5">
                      <span class="text-body-sm text-[var(--text)] min-w-0 [overflow-wrap:anywhere] font-medium">
                        {name}
                      </span>
                      {#if s.is_bot}
                        <span
                          class="text-micro font-semibold uppercase tracking-wider
                                 px-1 py-px rounded bg-[var(--accent-subtle)]
                                 text-[var(--accent)] shrink-0"
                        >
                          agent
                        </span>
                      {/if}
                    </div>
                    <div class="text-micro text-[var(--text-faint)]">
                      via {s.top_transport} · <TimeAgo date={s.last_ts} />
                    </div>
                  </div>
                  <span class="text-caption text-[var(--text-muted)] tabular-nums shrink-0">
                    {s.actions.toLocaleString()}
                  </span>
                </div>
                <!-- Relative-volume bar along the bottom edge. -->
                <span
                  class="absolute bottom-0 left-2.5 h-[2px] rounded-full
                         bg-[var(--accent)] opacity-30"
                  style="width: calc({Math.max(4, (s.actions / maxActions) * 100)}% - 1.25rem)"
                  aria-hidden="true"
                ></span>
              </button>
            {/each}
          </div>
        </aside>
      </div>
    {/if}
  </div>
</div>
