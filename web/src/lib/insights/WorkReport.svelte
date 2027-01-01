<script lang="ts">
  import { ArrowRight, ChevronDown } from "lucide-svelte";
  import type { InsightsReport } from "../api";
  import type { IssueRow } from "../sync/types";
  import { navLink } from "../navLink";
  import { now } from "../now.svelte";
  import { count, currentWork, groupings, issueRow, workGroups, type Grouping, type Inspect } from "./report";

  let { data, project, inspect, navigate }: {
    data: InsightsReport;
    project: string;
    inspect: Inspect;
    navigate: (path: string) => void;
  } = $props();

  const work = $derived(currentWork(data, new Date(now())));
  const hasModules = $derived(data.module_counts.some(m => m.module_id !== null));
  let choice = $state<Grouping | null>(null);
  const by = $derived(choice ?? (hasModules ? "module" : "status"));
  const groups = $derived(workGroups(data, by));
  const compareOpen = $derived(by !== "status" && work.open.length > 0);
  const scale = $derived(groups.reduce((max, g) => Math.max(max, (compareOpen ? g.open : g.all).length), 1));
  const pageSize = 6;
  let expanded = $state(false);

  function show(title: string, items: IssueRow[], note?: string) {
    inspect({
      title: `${title} · ${items.length.toLocaleString()}`,
      note,
      rows: items.map(issue => issueRow(issue, work.note(issue))),
    });
  }

  const signals = $derived([
    { label: "overdue", rows: work.overdue, help: "Open issues with a target before today (UTC).", warn: true },
    { label: "blocked", rows: work.blocked, help: "Open issues with an unresolved dependency or a wait still in effect.", warn: true },
    { label: "waiting", rows: work.waiting, help: "A person or a date is holding these issues. They are included in Blocked." },
    { label: "ready for agents", rows: work.ready, help: "Unassigned Todo issues without a blocker, wait or active claim." },
    { label: "for a person", rows: work.people, help: "Assigned to a person or marked for human work." },
    { label: "quiet for 30+ days", rows: work.idle, help: "Open issues last updated at least 30 days ago, oldest update first." },
  ].filter(s => s.rows.length));

  const columns = $derived(by === "status"
    ? (["blocked", "all"] as const)
    : (["open", "blocked", "done", "all"] as const));
  const headings = { open: "Open", blocked: "Blocked", done: "Done", all: "All" };
</script>

<section class="ir-section" aria-labelledby="work-title" data-testid="insights-work">
  <div class="ir-head">
    <h2 id="work-title">Issues now</h2>
    <label class="ir-select">
      <select aria-label="Group issues by" value={by}
        onchange={e => { choice = e.currentTarget.value as Grouping; expanded = false; }}>
        {#each Object.entries(groupings) as [key, title]}
          {#if key !== "module" || hasModules}
            <option value={key}>By {title.toLowerCase()}</option>
          {/if}
        {/each}
      </select>
      <ChevronDown size={14} />
    </label>
  </div>
  <div class="signals">
    <button disabled={!work.open.length}
      onclick={() => show("Open issues", work.open, "Includes Backlog, Todo and Active. Highest ranked first.")}>
      <b>{work.open.length.toLocaleString()}</b> open
    </button>
    {#each signals as signal}
      <button onclick={() => show(`${signal.label[0].toUpperCase()}${signal.label.slice(1)}`, signal.rows, signal.help)}
        title={signal.help} class:warn={signal.warn}>
        <b>{signal.rows.length.toLocaleString()}</b> {signal.label}
      </button>
    {/each}
  </div>

  {#if work.blockers.length}
    {@const [source, held] = work.blockers[0]}
    <div class="bottleneck">
      <a href="#/{project}/issues/{source.identifier}" use:navLink={navigate}>{source.identifier}</a>
      <span>{source.title}</span>
      <button onclick={() => show(`Blocked by ${source.identifier}`, held, source.title)}>
        Blocks {count(held.length, "issue")} <ArrowRight size={13} />
      </button>
    </div>
  {/if}

  <div class="breakdown" class:status={by === "status"}>
    <div class="labels">
      <span>{groupings[by]}</span>
      {#each columns as col}<span class:optional={col === "done"}>{headings[col]}</span>{/each}
    </div>
    {#each expanded ? groups : groups.slice(0, pageSize) as group (group.key)}
      <div class="group-row">
        <button class="group-name" onclick={() => show(group.title, group.all)}>
          <span>{group.title}</span>
          <span class="track" aria-hidden="true" title={compareOpen ? "Open issues" : "All issues"}>
            <span class="volume" style:width="{100 * (compareOpen ? group.open : group.all).length / scale}%"></span>
          </span>
        </button>
        {#each columns as col}
          {@const n = group[col].length}
          <button class="number" class:optional={col === "done"} disabled={!n}
            aria-label="{group.title}, {headings[col]}: {n}"
            onclick={() => show(`${group.title} · ${headings[col]}`, group[col])}>
            {n.toLocaleString()}
          </button>
        {/each}
      </div>
    {/each}
  </div>
  {#if groups.length > pageSize}
    <button class="ir-more" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
      {expanded ? "Show fewer" : `Show all ${groups.length} ${groupings[by].toLowerCase()}s`}
    </button>
  {/if}
  {#if by === "label"}<p class="ir-note">An issue appears under each of its labels.</p>{/if}
  {#if by === "age"}<p class="ir-note">Age is measured from creation, including closed issues.</p>{/if}
</section>

<style>
  .signals { display: flex; flex-wrap: wrap; gap: 0.15rem 1.2rem; margin: 0.1rem 0 0.8rem; }
  .signals button { display: flex; align-items: baseline; gap: 0.32rem; font-size: var(--text-body-sm); padding-block: 0.38rem; color: var(--text-muted); }
  .signals b { font-size: var(--text-body-lg); color: var(--text); font-weight: 600; }
  .signals .warn b { color: var(--ir-warn); }
  .bottleneck {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0.2rem 0.7rem;
    font-size: var(--text-body-sm);
    line-height: 1.45;
    margin-bottom: 1rem;
  }
  .bottleneck a { font: 500 var(--text-caption) var(--font-mono); color: var(--accent); }
  .bottleneck span { flex: 1 1 17rem; overflow-wrap: anywhere; }
  .bottleneck button { display: flex; align-items: center; gap: 0.4rem; color: var(--text-muted); }
  .breakdown { --columns: minmax(0, 1fr) repeat(4, clamp(4.8rem, 12%, 7.4rem)); }
  .breakdown.status { --columns: minmax(0, 1fr) repeat(2, clamp(4.8rem, 12%, 7.4rem)); }
  .labels, .group-row { display: grid; align-items: stretch; grid-template-columns: var(--columns); text-align: right; }
  .labels { color: var(--text-faint); font-size: var(--text-caption); padding: 0 0 0.48rem; }
  .labels span:first-child { text-align: left; }
  .group-row { font-size: var(--text-body-sm); border-top: 1px solid var(--border); }
  .group-name { display: flex; align-items: center; text-align: left; min-width: 0; gap: 1.25rem; padding-block: 0.72rem; }
  .group-name span:first-child { flex: 1; overflow-wrap: anywhere; }
  .track { width: 45%; height: 0.44rem; background: var(--bg-subtle); border-radius: 0.14rem; overflow: hidden; }
  .volume { display: block; height: 100%; background: var(--opened); }
  .number { text-align: right; color: var(--text); }
  .number:disabled { color: var(--text-faint); cursor: default; }
  @media (hover: hover) {
    .group-row:hover { background: var(--bg-subtle); }
    button:enabled:hover { text-decoration: underline; text-underline-offset: 3px; }
  }
  @media (pointer: coarse) { .number, .group-name { min-height: 44px; } .signals button { min-height: 36px; } }
  @container (width < 41rem) {
    .track, .optional { display: none; }
    .breakdown { --columns: minmax(0, 1fr) 15% 21% 14%; }
    .breakdown.status { --columns: minmax(0, 1fr) 24% 20%; }
    .signals { column-gap: 0.85rem; }
    .bottleneck { display: block; }
    .bottleneck a { margin-right: 0.3rem; }
    .bottleneck button { margin-block: 0.25rem; }
  }
</style>
