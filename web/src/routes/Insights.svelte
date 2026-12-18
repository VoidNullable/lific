<script lang="ts">
  // LIF-240 — Insights: per-project analytics tab. One round trip
  // (getInsights) drives a hero created-vs-closed trend chart, three
  // current-distribution cards (status/priority/module), and a
  // window-scoped top-actors list. Read this alongside ProjectActivity.svelte
  // and ModuleList.svelte "Mission Control" — same card language
  // (rounded-xl surface, soft shadow), same empty-state mascot vocabulary.

  import {
    listProjects,
    getInsights,
    type Project,
    type InsightsPayload,
  } from "../lib/api";
  import StatusIcon from "../lib/StatusIcon.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import TrendChart from "../lib/insights/TrendChart.svelte";
  import DistributionList from "../lib/insights/DistributionList.svelte";
  import ActorList from "../lib/insights/ActorList.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { ChevronRight, TrendingUp, Users } from "lucide-svelte";
  import { getContext } from "svelte";
  import { navLink } from "../lib/navLink";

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

  const WEEK_OPTIONS = [4, 12, 26, 52] as const;

  let project = $state<Project | null>(null);
  let data = $state<InsightsPayload | null>(null);
  let weeks = $state<number>(12);
  let loading = $state(true);
  /** A window switch is in flight; the previous window stays on screen, dimmed. */
  let switching = $state(false);
  let error = $state("");

  // Every load takes a ticket; only the latest may write state, so a slow
  // response for another project or an earlier window is dropped.
  let ticket = 0;

  $effect(() => {
    const id = projectIdentifier;
    weeks = 12;
    loadProject(id);
  });

  async function loadProject(ident: string) {
    const mine = ++ticket;
    loading = true;
    switching = false;
    error = "";
    data = null;
    const projRes = await listProjects();
    if (mine !== ticket) return;
    if (!projRes.ok) { error = projRes.error; loading = false; return; }
    const found = projRes.data.find((p) => p.identifier === ident);
    if (!found) { error = `Project ${ident} not found`; loading = false; return; }
    project = found;
    const res = await getInsights(found.id, weeks);
    if (mine !== ticket) return;
    if (res.ok) data = res.data;
    else error = res.error;
    loading = false;
  }

  async function pickWeeks(w: number) {
    if (w === weeks || !project || loading) return;
    const mine = ++ticket;
    weeks = w;
    switching = true;
    const res = await getInsights(project.id, w);
    if (mine !== ticket) return;
    switching = false;
    if (res.ok) data = res.data;
    // A failed switch keeps the chart on screen; the selector goes back to
    // the window it still shows.
    else if (data) weeks = data.weeks;
  }

  // ── Distribution rows ─────────────────────────────────

  const STATUS_LABEL: Record<string, string> = {
    backlog: "Backlog", todo: "Todo", active: "Active", done: "Done", cancelled: "Cancelled",
  };
  const PRIORITY_LABEL: Record<string, string> = {
    urgent: "Urgent", high: "High", medium: "Medium", low: "Low", none: "None",
  };

  let statusItems = $derived(
    data
      ? (["backlog", "todo", "active", "done", "cancelled"] as const).map((k) => ({
          key: k,
          label: STATUS_LABEL[k],
          count: data!.status_counts[k],
        }))
      : [],
  );

  let priorityItems = $derived(
    data
      ? (["urgent", "high", "medium", "low", "none"] as const).map((k) => ({
          key: k,
          label: PRIORITY_LABEL[k],
          count: data!.priority_counts[k],
        }))
      : [],
  );

  const MODULE_ROW_CAP = 6;
  let moduleItems = $derived(
    data
      ? data.module_counts
          .slice(0, MODULE_ROW_CAP)
          .map((m) => ({ key: String(m.module_id ?? "none"), label: m.name, count: m.count }))
      : [],
  );
  let moduleOverflow = $derived(
    data && data.module_counts.length > MODULE_ROW_CAP
      ? data.module_counts.length - MODULE_ROW_CAP
      : 0,
  );

  let hasAnyIssues = $derived((data?.status_counts.total ?? 0) > 0);
</script>

{#snippet statusIconSnip(key: string)}
  <StatusIcon status={key} size={13} />
{/snippet}

{#snippet priorityIconSnip(key: string)}
  <PriorityIcon priority={key} size={13} />
{/snippet}

{#snippet topbarContent()}
  <div class="flex items-center gap-2 sm:gap-3 px-4 sm:px-6 py-2 w-full min-w-0">
    <div class="flex items-center gap-1.5 min-w-0">
      <button
        class="hidden sm:block text-body-sm font-mono font-medium text-[var(--text-muted)]
               hover:text-[var(--text)] transition-colors"
        onclick={() => navigate(`/${projectIdentifier}/overview`)}
      >
        {projectIdentifier}
      </button>
      <ChevronRight size={12} class="hidden sm:block text-[var(--text-faint)]" />
      <span class="text-body-sm font-medium text-[var(--text)] truncate">Insights</span>
    </div>

    <!-- Weeks selector: segmented control, matches Settings' theme/density
         pattern. -->
    <div class="ml-auto flex items-center gap-1.5 shrink-0">
      <div
        class="inline-flex p-0.5 rounded-lg bg-[var(--bg)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)]"
        role="group"
        aria-label="Weeks to chart"
      >
        {#each WEEK_OPTIONS as w (w)}
          <button
            class="px-1.5 sm:px-2.5 py-1 rounded-md text-caption font-medium tabular-nums transition
                   {weeks === w
              ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.12)]'
              : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
            aria-pressed={weeks === w}
            aria-label="{w} weeks"
            onclick={() => pickWeeks(w)}
          >
            {w}w
          </button>
        {/each}
      </div>
    </div>
  </div>
{/snippet}

<div class="h-full flex flex-col">
  <div class="flex-1 min-h-0 overflow-y-auto @container">
    {#if loading}
      <!-- LIF-281: skeleton now mirrors the loaded layout's exact wrapper
           (max-w-[1100px] … gap-5, was gap-6) and reuses the real section
           card classes (rounded-xl surface + shadow + p-5/p-4) with
           correctly-sized Skeleton primitives inside, so the hero header,
           the 3-up distribution grid, and the top-actors card land at the
           same y-positions as their loaded counterparts instead of a set of
           flat blocks of the wrong height. -->
      <div class="max-w-[1100px] mx-auto px-4 @lg:px-6 py-6 flex flex-col gap-5">
        <!-- Hero: header row + chart placeholder -->
        <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 @lg:p-5">
          <div class="flex items-center gap-2 mb-4">
            <Skeleton variant="circle" class="size-[15px] rounded" />
            <Skeleton variant="bar" class="h-4 w-40" />
            <Skeleton variant="bar" class="h-3 w-24 ml-auto" />
          </div>
          <Skeleton variant="block" class="h-[220px] w-full" />
        </section>

        <!-- Distribution row: status / priority / module -->
        <div class="grid grid-cols-1 @3xl:grid-cols-3 gap-4 items-stretch">
          {#each [0, 1, 2] as i (i)}
            <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 flex flex-col">
              <Skeleton variant="bar" class="h-3 w-20 mb-3" />
              <div class="flex flex-col gap-2">
                {#each [0, 1, 2, 3, 4] as row (row)}
                  <div class="flex items-center gap-2.5">
                    <Skeleton variant="circle" class="size-3.5" />
                    <Skeleton variant="bar" class="h-3 w-[92px] shrink-0" />
                    <Skeleton variant="bar" class="h-2 flex-1 rounded-full" />
                    <Skeleton variant="bar" class="h-3 w-7 shrink-0" />
                  </div>
                {/each}
              </div>
            </section>
          {/each}
        </div>

        <!-- Top actors -->
        <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4">
          <div class="flex items-center gap-2 mb-2">
            <Skeleton variant="circle" class="size-3.5 rounded" />
            <Skeleton variant="bar" class="h-3 w-24" />
            <Skeleton variant="bar" class="h-3 w-24 ml-auto" />
          </div>
          <div class="flex flex-col gap-1">
            {#each [0, 1, 2] as row (row)}
              <div class="flex items-center gap-2.5 px-1 py-1.5">
                <Skeleton variant="circle" class="size-6 shrink-0" />
                <div class="flex-1 min-w-0 flex flex-col gap-1">
                  <Skeleton variant="bar" class="h-3 w-32" />
                  <Skeleton variant="bar" class="h-2.5 w-24" />
                </div>
                <Skeleton variant="bar" class="h-3 w-8 shrink-0" />
              </div>
            {/each}
          </div>
        </section>
      </div>
    {:else if error}
      <ErrorState title="Couldn't load insights" message={error}>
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
    {:else if !hasAnyIssues}
      <div class="flex flex-col items-center py-20 gap-4 px-6 max-w-[480px] mx-auto text-center">
        <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.25} />
        <div class="flex flex-col items-center gap-1.5">
          <p class="text-heading font-medium text-[var(--text)]">Nothing to chart yet</p>
          <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
            Insights fills in once this project has issues: how many open and close
            each week, where they sit, and who is doing the work.
          </p>
        </div>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => navigate(`/${projectIdentifier}/issues`)}
        >
          Go to Issues
        </button>
      </div>
    {:else if data}
      <div
        class="max-w-[1100px] mx-auto px-4 @lg:px-6 py-6 flex flex-col gap-5 transition-opacity {switching ? 'opacity-60' : ''}"
        aria-busy={switching}
      >
        <!-- Hero: created vs closed per week -->
        <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 @lg:p-5">
          <div class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 mb-4">
            <TrendingUp size={15} class="text-[var(--text-muted)] self-center" />
            <h2 class="text-body-lg font-semibold text-[var(--text)]">Created vs. closed</h2>
            <span class="text-micro text-[var(--text-faint)] tabular-nums ml-auto">
              last {data.weeks} weeks
            </span>
          </div>
          <TrendChart created={data.created_per_week} closed={data.closed_per_week} />
        </section>

        <!-- Distribution row: status / priority / module. Three across only
             when the column (not the window) has room for the bars. -->
        <div class="grid grid-cols-1 @3xl:grid-cols-3 gap-4 items-stretch">
          <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 flex flex-col">
            <h3 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-3">
              Status
            </h3>
            <DistributionList items={statusItems} icon={statusIconSnip} />
          </section>

          <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 flex flex-col">
            <h3 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-3">
              Priority
            </h3>
            <DistributionList items={priorityItems} icon={priorityIconSnip} />
          </section>

          <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4 flex flex-col">
            <h3 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-3">
              Module
            </h3>
            <DistributionList items={moduleItems} emptyLabel="No modules yet" />
            {#if moduleOverflow > 0}
              <a
                href="#/{projectIdentifier}/modules"
                use:navLink={navigate}
                class="self-start text-micro text-[var(--text-muted)] hover:text-[var(--text)] hover:underline mt-2"
              >
                {moduleOverflow} more in Modules
              </a>
            {/if}
          </section>
        </div>

        <!-- Top actors -->
        <section class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] p-4">
          <div class="flex items-center gap-2 mb-2">
            <Users size={14} class="text-[var(--text-muted)]" />
            <h3 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)]">
              Top actors
            </h3>
            <span class="text-micro text-[var(--text-faint)] tabular-nums ml-auto">
              last {data.weeks} weeks
            </span>
          </div>
          <ActorList actors={data.top_actors} />
        </section>
      </div>
    {/if}
  </div>
</div>
