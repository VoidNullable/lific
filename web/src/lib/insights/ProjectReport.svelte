<script lang="ts">
  import { ChevronDown } from "lucide-svelte";
  import type { InsightsReport } from "../api";
  import { changes, changeTypes, count, flowHeadline, flowRecords, flows, timeline, utcDay, WINDOWS,
    type ChangeType, type Flow, type Inspect, type Week } from "./report";
  import TrendChart from "./TrendChart.svelte";
  import Timing from "./Timing.svelte";
  import WorkReport from "./WorkReport.svelte";
  import ActivityReport from "./ActivityReport.svelte";

  let { data, project, pending, pickWeeks, inspect, navigate }: {
    data: InsightsReport;
    project: string;
    pending: number | null;
    pickWeeks: (weeks: number) => void;
    inspect: Inspect;
    navigate: (path: string) => void;
  } = $props();

  const weeks = $derived(timeline(data));
  const start = $derived(weeks[0].week_start);
  const end = $derived(data.details.through);
  const sum = (field: Flow | ChangeType | "changes") => weeks.reduce((n, w) => n + w[field], 0);
  const totals = $derived({ opened: sum("opened"), done: sum("done"), cancelled: sum("cancelled") });
  const hasIssues = $derived(data.status_counts.total > 0 || totals.done + totals.cancelled > 0);
  let activity = $state(false);
  let kind = $state<"changes" | ChangeType>("changes");
  const flow = $derived(hasIssues && !activity);
  const changeTotal = $derived(sum(kind));
  const activityTitle = $derived(kind === "changes"
    ? `${count(changeTotal, "change")} recorded`
    : count(changeTotal, `${kind.split("_")[0]} change`));

  function show(which: Flow, week?: Week) {
    inspect(flowRecords(data, which, week));
  }
</script>

<section class="period" class:timed={flow && totals.done > 0} aria-label="Project history" aria-busy={pending !== null}>
  <div class="ir-head">
    {#if hasIssues}
      <div class="modes" role="group" aria-label="Report">
        <button aria-pressed={flow} onclick={() => (activity = false)}>Issue flow</button>
        <button aria-pressed={!flow} onclick={() => (activity = true)}>Activity</button>
      </div>
    {:else}
      <h2>Project activity</h2>
    {/if}
    <div class="ranges" role="group" aria-label="Weeks to chart">
      {#each WINDOWS as w}
        <button aria-label="{w} weeks" aria-pressed={w === data.weeks} class:loading={pending === w}
          onclick={() => pickWeeks(w)}>{w}w</button>
      {/each}
    </div>
    <label class="ir-select small-range">
      <select aria-label="Weeks to chart" value={pending ?? data.weeks} onchange={e => pickWeeks(Number(e.currentTarget.value))}>
        {#each WINDOWS as w}<option value={w}>{w} weeks</option>{/each}
      </select>
      <ChevronDown size={14} />
    </label>
  </div>

  <div class="headline">
    <h1 data-testid="insight-headline">{flow ? flowHeadline(totals.opened, totals.done, totals.cancelled) : activityTitle}</h1>
    <span class="dates">{utcDay(start, start.slice(0, 4) !== end.slice(0, 4))} to {utcDay(end, true)} · UTC</span>
  </div>

  {#if flow}
    <div class="totals" data-testid="flow-totals">
      {#each flows as key}
        <button class={key} disabled={!totals[key]} onclick={() => show(key)}
          aria-label="Show {totals[key]} {key} issues">
          <i aria-hidden="true"></i>
          <b>{totals[key].toLocaleString()}</b> <span>{key}</span>
        </button>
      {/each}
    </div>
  {:else}
    <div class="changes">
      <label class="ir-select">
        <select aria-label="Type of change" bind:value={kind}>
          <option value="changes">All changes</option>
          {#each changeTypes as type}
            <option value={type}>{changes[type]} ({sum(type).toLocaleString()})</option>
          {/each}
        </select>
        <ChevronDown size={14} />
      </label>
      {#if kind === "changes"}
        {#each changeTypes.filter(k => sum(k)) as type}
          <button onclick={() => (kind = type)}>{changes[type]} <b>{sum(type).toLocaleString()}</b></button>
        {/each}
      {:else}
        <button class="ir-action" onclick={() => (kind = "changes")}>Show all changes</button>
      {/if}
    </div>
  {/if}

  {#key `${start}:${end}`}
    <TrendChart {weeks} through={end} metric={flow ? "flow" : kind} onFlow={show} />
  {/key}
  {#if flow}
    <Timing {data} {inspect} />
  {/if}
</section>

{#if flow}
  <WorkReport {data} {project} {inspect} {navigate} />
{:else}
  <ActivityReport {data} {project} {inspect} {navigate} />
{/if}

<details class="definitions">
  <summary>How these numbers are counted</summary>
  <p>Weeks start Monday at midnight UTC. The last week includes only the days so far.</p>
  {#if flow}
    <p>Opened counts current issues by creation date. Closed counts the latest recorded move to Done or Cancelled. Reopening removes the earlier close. A removed issue can still count as a historical close.</p>
    <p>The difference compares openings and closures. Use Issues now for the actual open count, including the backlog. A dependency or a pending wait can block an issue. An issue can appear in multiple groups.</p>
  {:else}
    <p>Changes count entries in the activity log, including repeated edits. Planning includes plans, steps, features and milestones. Older entries can disappear when history expires.</p>
  {/if}
</details>

<style>
  .period { padding-block: 0 0.7rem; }
  .period.timed { padding-bottom: 0; }
  .period[aria-busy="true"] .headline { opacity: 0.7; }
  .modes, .ranges, .totals, .changes, .totals button, .headline {
    display: flex; align-items: center;
  }
  .modes { gap: 1.25rem; }
  .modes button {
    font-weight: 500;
    font-size: var(--text-body);
    color: var(--text-faint);
    padding: 0.62rem 0;
    border-bottom: 2px solid transparent;
    white-space: nowrap;
  }
  .modes [aria-pressed="true"] { border-color: var(--accent); color: var(--text); }
  .ranges { border-radius: 0.53rem; background: var(--bg-subtle); padding: 0.18rem; }
  .ranges button {
    min-width: 2.8rem;
    border-radius: 0.38rem;
    padding: 0.4rem 0.55rem;
    color: var(--text-muted);
    font-size: var(--text-caption);
    font-weight: 500;
  }
  .ranges [aria-pressed="true"] { color: var(--text); background: var(--surface); box-shadow: 0 1px 4px rgb(0 0 0 / 12%); }
  .ranges button.loading { color: var(--accent); }
  .period .small-range { display: none; }
  .headline { flex-wrap: wrap; justify-content: space-between; align-items: baseline; gap: 0.45rem 1rem; margin: 1.45rem 0 0.45rem; }
  .dates { color: var(--text-faint); font-size: var(--text-caption); }
  .totals, .changes { gap: 0.2rem 1.35rem; flex-wrap: wrap; }
  .totals button, .changes button {
    gap: 0.32rem;
    padding-block: 0.48rem;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    white-space: nowrap;
  }
  .totals i { width: 0.6rem; height: 0.6rem; border-radius: 2px; background: var(--opened); margin-right: 0.1rem; }
  .done i { background: var(--finished); }
  .cancelled i { background: repeating-linear-gradient(-45deg, var(--text-faint) 0 1.5px, var(--bg-subtle) 1.5px 3px); }
  .totals b, .changes b { font-size: var(--text-body); font-weight: 600; color: var(--text); }
  .totals button:enabled b, .changes button b { text-decoration: underline dotted var(--text-faint); text-underline-offset: 0.25em; }
  .totals button:disabled { cursor: default; }
  .definitions { color: var(--text-faint); font-size: var(--text-caption); padding: 1.25rem 0; border-top: 1px solid var(--border); }
  .definitions summary { cursor: pointer; width: fit-content; padding-block: 0.3rem; }
  .definitions p { max-width: 76ch; margin-top: 0.5rem; line-height: 1.55; }
  @media (hover:hover) {
    .modes button:hover, .ranges button:hover, .definitions summary:hover { color: var(--text); }
    .totals button:enabled:hover, .changes button:hover { text-decoration: underline; text-underline-offset: 3px; }
  }
  @container (width < 30rem) {
    .ranges { display: none; }
    .period .small-range { display: inline-flex; }
    .headline { margin-top: 0.8rem; }
    .modes { gap: 0.85rem; }
    .totals, .changes { column-gap: 0.85rem; }
    .totals button { font-size: var(--text-caption); gap: 0.2rem; }
    .totals i { width: 0.48rem; height: 0.48rem; }
  }
  @container (width < 19rem) {
    .totals { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); column-gap: 0.3rem; }
    .totals button { display: grid; grid-template-columns: auto 1fr; text-align: left; row-gap: 0; }
    .totals b { font-size: var(--text-body); }
    .totals button i { grid-row: 1; }
    .totals button b { grid-column: 2; }
    .totals button span { grid-column: 1 / -1; }
  }
</style>
