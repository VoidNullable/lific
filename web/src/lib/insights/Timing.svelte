<script lang="ts">
  import { ChevronDown, ChevronRight } from "lucide-svelte";
  import type { InsightsReport } from "../api";
  import { count, durations, issueRow, timeLabel, timedIssues, type Inspect, type TimedIssue } from "./report";

  let { data, inspect }: { data: InsightsReport; inspect: Inspect } = $props();
  const samples = $derived(timedIssues(data.details.issues, data.details.outcomes));
  const summary = $derived(durations(samples));
  const done = $derived(data.details.weeks.reduce((n, w) => n + w.done, 0));
  let by = $state<"module" | "label">("module");
  let expanded = $state(false);
  const groups = $derived.by(() => {
    const names = new Map(data.module_counts.map(m => [m.module_id, m.name]));
    const buckets = new Map<string, { label: string; items: TimedIssue[] }>();
    function add(key: string, label: string, item: TimedIssue) {
      const bucket = buckets.get(key) ?? { label, items: [] };
      bucket.items.push(item);
      buckets.set(key, bucket);
    }
    for (const item of samples) {
      if (by === "module") {
        const id = item.issue.module_id;
        add(String(id), names.get(id) ?? "No module", item);
      } else {
        if (!item.issue.labels.length) add("none", "No label", item);
        for (const label of item.issue.labels) add(`l:${label}`, label, item);
      }
    }
    return [...buckets.values()].sort((a, b) => b.items.length - a.items.length || a.label.localeCompare(b.label));
  });

  function show(items: TimedIssue[], label: string) {
    const stats = durations(items);
    if (!stats) return;
    const average = stats.count >= 5
      ? ` Average ${timeLabel(stats.average)} after excluding ${count(stats.outliers, "outlier")}.` : "";
    inspect({
      title: `${label}: time to done`,
      note: `${count(items.length, "completion")} with recorded times. Longest first.${average}`,
      rows: items.map(s => issueRow(s.issue, timeLabel(s.seconds))),
    });
  }
</script>

{#if done}
  <details class="timing" data-testid="insight-timing" bind:open={expanded}>
    <summary>
      <span class="name">Time to done</span>
      {#if summary}
        <span><b>{timeLabel(summary.median)}</b> median</span>
        {#if summary.count >= 5}<span>90% within <b>{timeLabel(summary.p90)}</b></span>{/if}
        <span class="coverage">{summary.count.toLocaleString()} of {done.toLocaleString()} timed</span>
      {:else}
        <span>No recorded start times</span>
      {/if}
      <ChevronRight size={15} class="carat" />
    </summary>
    <p>
      Elapsed time from the first recorded Active status to the final Done, including waits and reopens.
      Only issues with both dates count.
      {#if summary && summary.count < 5}Fewer than five samples. Treat the median as a description of this small set.{/if}
    </p>
    {#if expanded && summary}
      <div class="ir-head">
        <button class="ir-action" onclick={() => show(samples, "Project")}>See {count(samples.length, "timed issue")}</button>
        <label class="ir-select">
          <select aria-label="Compare delivery times" bind:value={by}>
            <option value="module">By module</option>
            <option value="label">By label</option>
          </select>
          <ChevronDown size={14} />
        </label>
      </div>
      <div class="stats labels">
        <span>{by === "module" ? "Module" : "Label"}</span><span>Timed</span><span>Median</span><span>90% within</span>
      </div>
      {#each groups as group}
        {@const stats = durations(group.items)!}
        <button class="stats" onclick={() => show(group.items, group.label)}>
          <span>{group.label}</span><span>{stats.count.toLocaleString()}</span>
          <span>{timeLabel(stats.median)}</span><span>{stats.count < 5 ? "Few samples" : timeLabel(stats.p90)}</span>
        </button>
      {/each}
      <p>Median and 90th percentile include long completions. Groups with at least five samples also show an average in their issue list. It excludes times more than 1.5 interquartile ranges beyond either quartile.</p>
    {/if}
  </details>
{/if}

<style>
  .timing { border-top: 1px solid var(--border); margin-top: 0.75rem; }
  .timing[open] { padding-bottom: 0.75rem; }
  summary {
    display: flex;
    position: relative;
    align-items: baseline;
    gap: 0.4rem 1.4rem;
    flex-wrap: wrap;
    padding: 1rem 1.5rem 1rem 0;
    list-style: none;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
    cursor: pointer;
  }
  summary::-webkit-details-marker { display: none; }
  summary :global(.carat) { position: absolute; top: 1.17rem; right: 0; }
  details[open] summary :global(.carat) { transform: rotate(90deg); }
  .name, b { font-weight: 550; color: var(--text); }
  .name { font-size: var(--text-body); }
  .coverage { margin-left: auto; color: var(--text-faint); }
  p { margin: 0 0 0.8rem; color: var(--text-muted); font-size: var(--text-body-sm); line-height: 1.55; max-width: 76ch; }
  p:last-child { margin-top: 0.6rem; font-size: var(--text-caption); }
  .stats {
    display: grid;
    width: 100%;
    grid-template-columns: minmax(0, 1fr) 12% 18% 21%;
    padding-block: 0.62rem;
    gap: 0.6rem;
    text-align: right;
    font-size: var(--text-body-sm);
    color: var(--text);
    border-bottom: 1px solid var(--border);
  }
  .stats span:first-child { text-align: left; overflow-wrap: anywhere; }
  .labels { color: var(--text-faint); font-size: var(--text-caption); }
  @media (hover:hover) { button.stats:hover { background: var(--bg-subtle); } }
  @container (width < 39rem) {
    .name { width: 100%; }
    summary { gap: 0.25rem 0.8rem; }
    .coverage { width: 100%; margin-left: 0; font-size: var(--text-caption); }
    .stats { font-size: var(--text-caption); gap: 0.3rem; grid-template-columns: minmax(0, 1fr) 14% 20% 22%; }
  }
</style>
