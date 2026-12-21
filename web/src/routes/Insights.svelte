<script lang="ts">
  import { getContext, untrack } from "svelte";
  import { getInsightsReport, listProjects, type InsightsReport } from "../lib/api";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { navLink } from "../lib/navLink";
  import ProjectTopbar from "../lib/overview/ProjectTopbar.svelte";
  import ProjectReport from "../lib/insights/ProjectReport.svelte";
  import Records from "../lib/insights/Records.svelte";
  import { validReport, type Selection } from "../lib/insights/report";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import "../lib/insights/report.css";

  let { navigate, projectIdentifier }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  const topbar = getContext<{ set: (s: import("svelte").Snippet | undefined) => void }>("lific:topbar");
  $effect(() => {
    topbar?.set(header);
    return () => topbar?.set(undefined);
  });

  let projectId = $state<number | null>(null);
  let report = $state.raw<InsightsReport | null>(null);
  let selection = $state.raw<Selection | null>(null);
  let pending = $state<number | null>(null);
  let error = $state("");
  let retryWeeks = $state(12);
  let ticket = 0;

  $effect(() => {
    const ident = projectIdentifier;
    report = null;
    selection = null;
    projectId = null;
    // Resolving the numeric id is part of this load, not a new route.
    untrack(() => void load(ident, 12));
    return () => { ticket++; };
  });

  // Keep the last successful window and its label together during a
  // switch. A response to an older selection can never replace them.
  async function load(ident: string, weeks: number) {
    const request = ++ticket;
    pending = weeks;
    error = "";
    retryWeeks = weeks;
    const current = () => request === ticket && ident === projectIdentifier;
    function fail(message: string, denied = false) {
      if (denied) {
        report = null;
        selection = null;
      }
      pending = null;
      error = message;
    }
    if (projectId === null) {
      const projects = await listProjects();
      if (!current()) return;
      if (!projects.ok) return fail(projects.error);
      const project = projects.data.find(p => p.identifier.toLowerCase() === ident.toLowerCase());
      if (!project) return fail(`Project ${ident} not found.`);
      projectId = project.id;
    }
    const response = await getInsightsReport(projectId, weeks);
    if (!current()) return;
    if (!response.ok) return fail(response.error, [401, 403, 404].includes(response.status ?? 0));
    if (!validReport(response.data, weeks)) return fail("The server returned an incomplete report.");
    report = response.data;
    pending = null;
  }

  function pickWeeks(weeks: number) {
    if (weeks === (pending ?? report?.weeks)) return;
    void load(projectIdentifier, weeks);
  }

  $effect(() => startAutoRefresh({
    refresh: () => load(projectIdentifier, report?.weeks ?? 12),
    isBusy: () => pending !== null || selection !== null,
    realtimeDebounceMs: 1000,
    realtimeMaxWaitMs: 6000,
    shouldRefresh: (event) => event.type === "resync.required" ||
      (projectId !== null && event.project_id === projectId),
  }));

  const empty = $derived(report && !report.status_counts.total &&
    !report.details.pages.some(p => !p.conventions) &&
    !report.details.weeks.some(w => w.done || w.cancelled || w.planning_changes || w.comment_changes));
</script>

{#snippet header()}
  <ProjectTopbar identifier={projectIdentifier} current="insights" {navigate} />
{/snippet}

<div class="insights" data-testid="insights">
  <div class="ir-report">
    {#if !report && error}
      <ErrorState title="Couldn’t load insights" message={error}>
        <button class="ir-action" onclick={() => load(projectIdentifier, retryWeeks)}>Try again</button>
        <a class="ir-action" href="#/{projectIdentifier}/overview" use:navLink={navigate}>Project overview</a>
      </ErrorState>
    {:else if !report}
      <div class="flex flex-col gap-6" role="status" aria-label="Loading insights">
        <div class="flex justify-between"><Skeleton variant="bar" class="w-32 h-5" /><Skeleton variant="bar" class="w-28 h-6" /></div>
        <Skeleton variant="bar" class="w-3/5 h-7" />
        <Skeleton variant="bar" class="w-1/3 h-4" />
        <Skeleton variant="block" class="h-44 w-full" />
        {#each [0, 1, 2] as i (i)}<Skeleton variant="bar" class="h-5 w-full" />{/each}
      </div>
    {:else}
      {#if error}
        <div class="ir-error" role="alert">
          <span>{error} Showing the last successful {report.weeks}-week report.</span>
          <button class="ir-action" onclick={() => load(projectIdentifier, retryWeeks)}>Try again</button>
        </div>
      {/if}
      {#if empty}
        <section class="empty">
          <h1>No project work yet</h1>
          <p>Issues show what’s moving and what’s held up. Pages and comments show where the project is changing.</p>
          <nav>
            <a class="ir-action" href="#/{projectIdentifier}/issues" use:navLink={navigate}>Open issues</a>
            <a class="ir-action" href="#/{projectIdentifier}/pages" use:navLink={navigate}>Open pages</a>
          </nav>
        </section>
      {:else}
        <ProjectReport data={report} project={projectIdentifier} {navigate} {pending} {pickWeeks}
          inspect={(s) => (selection = s)} />
      {/if}
    {/if}
  </div>
  {#if selection}
    <Records {selection} {navigate} onClose={() => (selection = null)} />
  {/if}
</div>

<style>
  .empty { max-width: 38rem; margin: 12vh auto; text-align: center; }
  .empty p { font-size: var(--text-body); line-height: 1.55; color: var(--text-muted); margin: 0.75rem 0; }
  .empty nav { display: flex; flex-wrap: wrap; gap: 1.25rem; justify-content: center; }
</style>
