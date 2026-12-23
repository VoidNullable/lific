<script lang="ts">
  import { getContext, untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { ChevronDown } from "lucide-svelte";
  import { getInsightsReport, listProjects, type InsightsReport, type Milestone } from "../lib/api";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { navLink } from "../lib/navLink";
  import ProjectTopbar from "../lib/overview/ProjectTopbar.svelte";
  import ProjectReport from "../lib/insights/ProjectReport.svelte";
  import MilestoneReport from "../lib/insights/MilestoneReport.svelte";
  import { readDelivery, reportScopes, type DeliveryReport } from "../lib/insights/scopes";
  import { groupMilestones } from "../lib/planning/milestones/model";
  import { loadDeliveryChoice, pickMilestone, saveDeliveryChoice } from "../lib/overview/delivery";
  import Records from "../lib/insights/Records.svelte";
  import { validReport, type Selection } from "../lib/insights/report";
  import ErrorState from "../lib/ErrorState.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import { isSignedOut } from "../lib/signedOut";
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

  // A phone has no room for the scope beside Sign in, so it gets its own row.
  const signedOut = isSignedOut();
  const phone = new MediaQuery("max-width: 47.99rem");
  const scopeBelow = $derived(signedOut && phone.current);

  let projectId = $state<number | null>(null);
  let report = $state.raw<InsightsReport | null>(null);
  let milestones = $state.raw<Milestone[]>([]);
  let delivery = $state.raw<DeliveryReport | null>(null);
  let scope = $state<number | "project" | null>(null);
  let scopeError = $state(false);
  const groups = $derived(groupMilestones(milestones));
  const selected = $derived(milestones.find(m => m.id === scope));
  let selection = $state.raw<Selection | null>(null);
  let pending = $state<number | null>(null);
  let error = $state("");
  let retryWeeks = $state(12);
  let ticket = 0;
  let scroller: HTMLDivElement;

  $effect(() => {
    const ident = projectIdentifier;
    scroller.scrollTop = 0;
    report = null;
    milestones = [];
    delivery = null;
    scope = null;
    scopeError = false;
    selection = null;
    projectId = null;
    // Resolving the numeric id is part of this load, not a new route.
    untrack(() => void load(ident, 12));
    return () => { ticket++; };
  });

  // Keep the last successful window and its label together during a
  // switch. A response to an older selection can never replace them.
  async function load(ident: string, weeks: number, refreshScopes = true) {
    const request = ++ticket;
    pending = weeks;
    error = "";
    retryWeeks = weeks;
    const current = () => request === ticket && ident === projectIdentifier;
    function fail(message: string, denied = false) {
      if (denied) {
        report = null;
        delivery = null;
        scope = null;
        milestones = [];
        projectId = null;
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
    if (refreshScopes) {
      const list = await reportScopes(projectId);
      if (!current()) return;
      scopeError = !list.ok;
      if (list.ok) {
        milestones = list.data;
        if (scope !== "project" && !milestones.some(m => m.id === scope)) {
          scope = pickMilestone(milestones, loadDeliveryChoice(projectId))?.id ?? "project";
        }
      } else if ([401, 403, 404].includes(list.status ?? 0)) {
        return fail(list.error, true);
      }
    }
    if (selected) {
      report = null;
      if (delivery?.milestone.id !== selected.id) delivery = null;
      const result = await readDelivery(selected);
      if (!current()) return;
      if (!result.ok) {
        delivery = null;
        return fail(result.error, [401, 403].includes(result.status ?? 0));
      }
      delivery = result.data;
      pending = null;
      return;
    }
    delivery = null;
    const response = await getInsightsReport(projectId, weeks);
    if (!current()) return;
    if (!response.ok) return fail(response.error, [401, 403, 404].includes(response.status ?? 0));
    if (!validReport(response.data, weeks)) return fail("The server returned an incomplete report.");
    report = response.data;
    pending = null;
  }

  function pickWeeks(weeks: number) {
    if (weeks === (pending ?? report?.weeks)) return;
    void load(projectIdentifier, weeks, false);
  }

  function choose(value: string) {
    if (projectId === null) return;
    const choice = milestones.find(m => m.id === Number(value));
    if (choice?.status === "active") saveDeliveryChoice(projectId, choice.id);
    scope = choice?.id ?? "project";
    delivery = null;
    report = null;
    selection = null;
    scroller.scrollTop = 0;
    void load(projectIdentifier, retryWeeks, false);
  }

  $effect(() => startAutoRefresh({
    refresh: () => load(projectIdentifier, report?.weeks ?? retryWeeks),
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
  <div class="w-full min-w-0">
    <ProjectTopbar identifier={projectIdentifier} current="insights" {navigate}>
      {#snippet actions()}
        {#if !scopeBelow}{@render scopePicker()}{/if}
        {#if signedOut}<SignInButton />{/if}
      {/snippet}
    </ProjectTopbar>
    {#if scopeBelow && milestones.length}
      <div class="flex px-2 pb-2">{@render scopePicker()}</div>
    {/if}
  </div>
{/snippet}

{#snippet scopePicker()}
  {#if milestones.length}
    <label class="scope" class:signed-out={signedOut} class:below={scopeBelow}>
      <span>{selected?.title ?? "Whole project"}</span><ChevronDown size={14} />
      <select aria-label="Report scope" data-testid="insights-scope" value={String(scope ?? "project")}
        onchange={e => choose(e.currentTarget.value)}>
        <option value="project">Whole project</option>
        {#each groups as group}
          <optgroup label={group.title}>
            {#each group.rows as m (m.id)}
              <option value={String(m.id)}>{m.title} ({m.identifier})</option>
            {/each}
          </optgroup>
        {/each}
      </select>
    </label>
  {/if}
{/snippet}

<div class="insights" data-testid="insights" bind:this={scroller}>
  <div class="ir-report">
    {#if scopeError && !error}
      <div class="ir-error" role="alert">
        <span>Couldn’t refresh the milestone list.</span>
        <button class="ir-action" onclick={() => load(projectIdentifier, retryWeeks)}>Try again</button>
      </div>
    {/if}
    {#if delivery}
      {#key delivery.milestone.id}
        <MilestoneReport data={delivery} project={projectIdentifier} {navigate}
          retry={() => load(projectIdentifier, retryWeeks)} inspect={(s) => (selection = s)} />
      {/key}
    {:else if !report && error}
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
  .scope {
    position: relative;
    display: flex;
    align-items: center;
    max-width: min(38cqi, 22rem);
    gap: 0.4rem;
    border-radius: 0.45rem;
    padding: 0.45rem 0.55rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text);
    background: var(--bg);
  }
  .scope.signed-out { max-width: min(28cqi, 22rem); }
  .scope.below { max-width: 100%; }
  .scope span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .scope :global(svg) { flex: none; color: var(--text-muted); }
  .scope:focus-within { outline: 2px solid var(--accent); }
  .scope select { position: absolute; inset: 0; opacity: 0; width: 100%; height: 100%; cursor: pointer; font-size: 1rem; }
  .scope option, .scope optgroup { background: var(--surface); color: var(--text); }
  @media (pointer: coarse) { .scope { min-height: 40px; } }
  .empty { max-width: 38rem; margin: 12vh auto; text-align: center; }
  .empty p { font-size: var(--text-body); line-height: 1.55; color: var(--text-muted); margin: 0.75rem 0; }
  .empty nav { display: flex; flex-wrap: wrap; gap: 1.25rem; justify-content: center; }
</style>
