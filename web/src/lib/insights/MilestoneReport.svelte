<script lang="ts">
  import { ArrowUpRight, ChevronRight } from "lucide-svelte";
  import { navLink } from "../navLink";
  import { noteExcerpt, targetLine, unseenBlocked, unseenBlockedRow } from "../overview/delivery";
  import { milestoneVerdict } from "../planning/shared/milestoneModel";
  import { milestoneRoute } from "../planning/shared/routes";
  import { count, period, stampDay, timeLabel, utcDay, type Inspect, type RecordRow } from "./report";
  import { comparison, impediments, movements, remainingTitle, scopeHistory, states, type Snapshot } from "./milestone";
  import type { DeliveryReport } from "./scopes";

  let { data, project, inspect, navigate, retry }: {
    data: DeliveryReport;
    project: string;
    inspect: Inspect;
    navigate: (path: string) => void;
    retry: () => void;
  } = $props();

  const m = $derived(data.milestone);
  const final = $derived(m.figures_final);
  const verdict = $derived(milestoneVerdict(m));
  const dates = $derived(targetLine(m));
  const comparisonData = $derived(comparison(m, project));
  const start = $derived(comparisonData.start);
  const diff = $derived(comparisonData.difference);
  const unchanged = $derived(start && !final && !m.figures.added && !m.figures.removed &&
    m.issues.every(i => i.baseline_status === i.status));
  const maximum = $derived(Math.max(1, start?.total ?? 0, m.figures.scope));
  const history = $derived(data.history && scopeHistory(m, data.history));
  const attention = $derived(impediments(m, project));
  const hidden = $derived(unseenBlocked(m));
  const destination = $derived(milestoneRoute(project, m.identifier));
  const names = { open: "Open", done: "Done", cancelled: "Cancelled", added: "Added", removed: "Removed" };
  const closing = $derived(final ? "At close" : "Now");
  const startingNote = "Status at activation. Removed issues stay in this snapshot.";
  const show = (title: string, rows: RecordRow[], note?: string) =>
    inspect({ title: `${title} · ${rows.length.toLocaleString()}`, rows, note });
  let expanded = $state(false);
  let allSources = $state(false);
</script>

{#snippet figure(label: string, value: number, rows?: RecordRow[], note?: string)}
  {#if rows?.length}
    <button class="value" aria-label="{label}: {value}" onclick={() => show(label, rows, note)}>{value.toLocaleString()}</button>
  {:else}
    <span class="value" class:zero={!value}>{value.toLocaleString()}</span>
  {/if}
{/snippet}

{#snippet snapshot(name: string, time: string | null, item: Snapshot, note?: string)}
  <div class="balance line">
    <span class="when">{name}{#if time}<small>{stampDay(time, true)}</small>{/if}</span>
    <span class="bar" aria-hidden="true">
      {#each states as key}
        <i class={key} style:width="{100 * item.counts[key] / maximum}%"></i>
      {/each}
    </span>
    {#each states as key}
      {@render figure(`${name} · ${names[key]}`, item.counts[key], item.rows?.[key], note)}
    {/each}
    {@render figure(`${name} · All`, item.total, item.rows ? Object.values(item.rows).flat() : undefined, note)}
  </div>
{/snippet}

<section aria-label="Milestone delivery" data-testid="insights-delivery">
  <div class="ir-head ms-head">
    <a href="#{destination}" use:navLink={navigate} class="ms-link">
      <span class="code">{m.identifier}</span>{m.title}<ArrowUpRight size={15} aria-hidden="true" />
    </a>
    {#if dates.date}
      <p>Target {dates.date}{dates.draft ? ", draft" : ""}{#if !final && dates.remaining}{" "}<span>· {dates.remaining}</span>{/if}</p>
    {/if}
  </div>
  <h1 data-testid="insight-headline">
    {#if m.status !== "active"}{verdict.title}
    {:else if m.figures.open}{remainingTitle(m.figures.open, false)}
    {:else}{verdict.title}{/if}
  </h1>
  {#if m.goal}<p class="goal">{m.goal}</p>{/if}
  <p class="summary">
    {#if final}
      {remainingTitle(m.figures.open, true)}. Figures were saved when the milestone closed.
    {:else if !start}
      The starting scope is recorded at activation.
    {:else if !m.figures.scope}
      No issues in scope.
    {:else}
      {#if m.figures.scope === m.figures.cancelled}
        All issues cancelled.
      {:else}
        {m.figures.delivered} of {m.figures.scope - m.figures.cancelled} delivered.
      {/if}
      {#if diff}
        {Math.abs(diff).toLocaleString()} {diff > 0 ? "more" : "fewer"} open than at the start.
      {:else if !m.check_summary.blocking}
        {m.check_summary.required ? "All required checks passed." : "No required checks."}
      {/if}
    {/if}
    {#if !final && m.check_summary.blocking}
      <span class="warning">{count(m.check_summary.blocking, "required check")} outstanding.</span>
    {/if}
  </p>

  <div class="comparison" data-testid="scope-comparison">
    <div class="balance labels">
      <span>Scope</span><span class="spacer"></span>
      {#each states as key}<span><i class={key}></i>{names[key]}</span>{/each}
      <span>All</span>
    </div>
    {#if start && !unchanged}{@render snapshot("At start", m.activated_at, start, startingNote)}{/if}
    {@render snapshot(closing, m.closed_at, comparisonData.current)}
  </div>
  {#if unchanged && start?.rows && start.total}
    {@const rows = start.rows}
    <button class="ir-action same" onclick={() => show("At start", Object.values(rows).flat(), startingNote)}>
      Matches starting scope{m.activated_at ? ` · ${stampDay(m.activated_at)}` : ""} <ChevronRight size={14} />
    </button>
  {:else if start && (m.figures.added || m.figures.removed || (final && m.figures.blocked))}
    <div class="delta">
      <span>{@render figure("Added since the start", m.figures.added, !final ? comparisonData.added : undefined)} added</span>
      <span>{@render figure("Removed since the start", m.figures.removed, !final ? comparisonData.removed : undefined, startingNote)} removed</span>
      {#if final && m.figures.blocked}<span>{m.figures.blocked} blocked at close</span>{/if}
    </div>
  {/if}
  {#if history}
    {#if history.pace}
      {@const pace = history.pace}
      <p class="pace" class:warning={pace.beyondTarget}>
        {pace.recent} done in four full weeks. At that pace, allow about {count(pace.weeks, "week")} for the remaining issues{pace.beyondTarget ? ", past the target" : ""}.
        This assumes unchanged scope and leaves out checks.
      </p>
    {:else if m.figures.open}
      <p class="ir-note">Too little completion history to estimate a finish date.</p>
    {/if}
    <details class="weekly" data-testid="scope-weeks">
      <summary>
        <b>Weekly changes</b>
        <span>{count(history.done, "new completion")}{#if history.timing} · {timeLabel(history.timing.median)} median{/if}</span>
        <ChevronRight size={15} />
      </summary>
      <p class="ir-note">
        {period(history.first, history.through)} UTC. Only weeks with changes are shown.
        Added and Removed compare today’s scope with the start. Done and Cancelled count the latest close after an issue joined, for issues still in scope.
        {#if history.undated}{count(history.undated, "change")} without a date in this period.{/if}
      </p>
      {#if history.active.length}
        <div class="week labels">
          <span>Week of</span>{#each movements as key}<span>{names[key]}</span>{/each}
        </div>
        {#each history.active as w}
          <div class="week line">
            <span>{utcDay(w.start)}</span>
            {#each movements as key}
              {@render figure(`${utcDay(w.start)} · ${names[key]}`, w.rows[key].length, w.rows[key], `Week of ${utcDay(w.start, true)} UTC`)}
            {/each}
          </div>
        {/each}
      {:else}
        <p class="ir-note">No dated changes to show.</p>
      {/if}
      {#if history.timing}
        <button class="ir-action" onclick={() => show("Time to done", history.timed, "First recorded Active to final Done, including waits and reopens.")}>
          {history.timing.count} of {history.done} completions timed
          {#if history.timing.count >= 5} · 90% within {timeLabel(history.timing.p90)}{/if}
          <ChevronRight size={14} />
        </button>
      {/if}
      <p class="ir-note">A pace estimate needs at least eight completions over the last four full weeks, with completions in at least three of them.</p>
    </details>
  {:else if m.status === "active"}
    <div class="ir-error" role="alert">Weekly history unavailable. <button class="ir-action" onclick={retry}>Try again</button></div>
  {/if}
</section>

{#if !final && (attention.checks.length || attention.blockers.length || hidden)}
  <section class="ir-section" aria-labelledby="attention-title" data-testid="scope-attention">
    <div class="ir-head">
      <h2 id="attention-title">What needs attention</h2>
      {#if m.figures.blocked}<span class="muted">{count(m.figures.blocked, "issue")} blocked</span>{/if}
    </div>
    {#each attention.checks as item (item.check.id)}
      {@const check = item.check}
      {@const note = check.history[0]?.note}
      <a href="#{item.href}" use:navLink={navigate} class="attention check">
        <span class="flag" class:failed={check.result === "failed"}>C{check.number} {check.result}</span>
        <span>{check.title}{#if note}<small>{noteExcerpt(note)}</small>{/if}</span>
        <ArrowUpRight size={15} />
      </a>
    {/each}
    {#each expanded ? attention.blockers : attention.blockers.slice(0, 4) as group (group.source.id)}
      <div class="attention">
        <a class="code" href="#{group.source.path}" use:navLink={navigate}>{group.source.id}</a>
        <span>{group.source.title}</span>
        <button class="ir-action" onclick={() => show(`Blocked by ${group.source.id}`, group.held, group.source.title)}>
          Blocks {count(group.held.length, "issue")} <ChevronRight size={14} />
        </button>
      </div>
    {/each}
    {#if attention.blockers.length > 4}
      <button class="ir-more" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
        {expanded ? "Show fewer" : `Show all ${attention.blockers.length} blockers`}
      </button>
    {/if}
    {#if hidden}
      {@const missing = unseenBlockedRow(hidden)}
      <p class="ir-note">{missing.title}. {missing.detail}</p>
    {/if}
  </section>
{/if}

{#if comparisonData.sources.length}
  <section aria-labelledby="sources-title" class="ir-section" data-testid="scope-sources">
    <h2 id="sources-title">Work by feature and plan</h2>
    <div class="source-row labels">
      <span>Selected through</span><span>Open</span><span>Done</span>{#if start}<span>Added</span>{/if}
    </div>
    {#each allSources ? comparisonData.sources : comparisonData.sources.slice(0, 6) as source}
      <div class="source-row line">
        {#if source.path}
          <a href="#{source.path}" use:navLink={navigate}>
            {source.title} <ArrowUpRight size={13} aria-hidden="true" /><small>{source.kind}</small>
          </a>
        {:else}
          <span>{source.title}</span>
        {/if}
        {@render figure(`${source.title} · Open`, source.rows.open.length, source.rows.open)}
        {@render figure(`${source.title} · Done`, source.rows.done.length, source.rows.done)}
        {#if start}{@render figure(`${source.title} · Added`, source.added.length, source.added)}{/if}
      </div>
    {/each}
    {#if comparisonData.sources.length > 6}
      <button class="ir-more" aria-expanded={allSources} onclick={() => (allSources = !allSources)}>
        {allSources ? "Show fewer" : `Show all ${comparisonData.sources.length} sources`}
      </button>
    {/if}
    <p class="ir-note">An issue can appear under several sources. The milestone counts it once.</p>
  </section>
{/if}

<style>
  section { min-width: 0; font-size: var(--text-body); }
  .ms-head { color: var(--text-muted); font-size: var(--text-body-sm); }
  .ms-link, .attention, .source-row a { overflow-wrap: anywhere; }
  .ms-link { font-weight: 500; font-size: var(--text-body); color: var(--text); }
  .ms-link :global(svg), .source-row :global(svg) { display: inline; vertical-align: -0.1em; margin-left: 0.3rem; color: var(--text-faint); }
  .code { font: 500 var(--text-caption) var(--font-mono); color: var(--accent); margin-right: 0.6rem; }
  h1 { margin-top: 1.25rem; }
  h2 { margin-block: 0 0.8rem; }
  .goal, .summary, .pace { line-height: 1.5; max-width: 78ch; overflow-wrap: anywhere; margin-top: 0.45rem; }
  .summary, .muted, .pace { color: var(--text-muted); font-size: var(--text-body-sm); }
  .warning { color: var(--ir-warn); }
  .comparison { margin-top: 1.45rem; }
  .balance, .source-row, .week {
    display: grid;
    grid-template-columns: minmax(5.5rem, 0.9fr) minmax(0, 2fr) repeat(4, minmax(0, 0.88fr));
    align-items: center;
    row-gap: 0.5rem;
    text-align: right;
    font-size: var(--text-body-sm);
  }
  .source-row { grid-template-columns: minmax(0, 1fr); grid-auto-flow: column; grid-auto-columns: 14%; }
  .week { grid-template-columns: minmax(0, 1fr) repeat(4, 16%); }
  .labels { color: var(--text-faint); font-size: var(--text-caption); padding-bottom: 0.5rem; }
  .line { border-top: 1px solid var(--border); }
  .line > :first-child { padding-block: 0.75rem; overflow-wrap: anywhere; }
  .line > :first-child, .labels > :first-child { text-align: left; }
  small { display: block; font-size: var(--text-caption); color: var(--text-faint); margin-top: 0.18rem; line-height: 1.45; }
  .bar { display: flex; gap: 0; height: 0.64rem; }
  .bar i { display: block; }
  .labels i { width: 0.55rem; height: 0.55rem; display: inline-block; border-radius: 2px; margin-right: 0.3rem; }
  i.open { background: var(--opened); }
  i.done { background: var(--finished); }
  i.cancelled { background: repeating-linear-gradient(-45deg, var(--text-faint) 0 1.5px, var(--bg-subtle) 1.5px 3px); }
  .value { color: var(--text); font-weight: 550; }
  .zero { color: var(--text-faint); font-weight: 400; }
  button.value { text-decoration: underline dotted var(--text-faint); text-underline-offset: 0.24em; }
  .line button { text-align: right; align-self: stretch; }
  .delta { display: flex; flex-wrap: wrap; gap: 0.2rem 1.3rem; color: var(--text-muted); font-size: var(--text-body-sm); border-top: 1px solid var(--border); }
  .delta > span { display: flex; align-items: baseline; gap: 0.3rem; padding-top: 0.75rem; }
  .delta button { margin-block: -0.68rem; padding-block: 0.68rem; min-width: 1.4rem; text-align: left; }
  .same { font-size: var(--text-caption); }
  .weekly { margin-top: 1.1rem; border-top: 1px solid var(--border); }
  .weekly[open] { margin-bottom: 1.25rem; }
  .weekly summary { list-style: none; cursor: pointer; display: flex; align-items: center; gap: 0.8rem; padding-block: 1rem; }
  .weekly summary::-webkit-details-marker { display: none; }
  .weekly summary b { font-weight: 550; }
  .weekly summary span { color: var(--text-muted); font-size: var(--text-body-sm); }
  .weekly summary :global(svg) { margin-left: auto; flex: none; color: var(--text-muted); }
  .weekly[open] summary :global(svg) { transform: rotate(90deg); }
  .weekly p:first-of-type { margin: 0 0 1rem; max-width: 78ch; }
  .attention { display: grid; grid-template-columns: 7rem minmax(0, 1fr) auto; align-items: baseline; gap: 0.8rem; font-size: var(--text-body-sm); padding-block: 0.8rem; border-top: 1px solid var(--border); }
  .attention .ir-action { padding-block: 0.5rem; margin-block: -0.5rem; }
  .attention :global(svg) { align-self: center; color: var(--text-faint); }
  .attention small { color: var(--text-muted); max-width: 72ch; }
  .flag { font-weight: 550; color: var(--ir-warn); }
  .flag.failed { color: var(--error); }
  @media (hover: hover) {
    a:hover, button.value:hover { color: var(--accent); text-decoration: underline; text-underline-offset: 3px; }
    .line:hover { background: var(--bg-subtle); }
  }
  @container (width < 38rem) {
    .balance { grid-template-columns: 24% 16% 17% 28% 15%; }
    .balance .bar { grid-row: 2; grid-column: 1 / -1; height: 0.45rem; margin-bottom: 1rem; }
    .balance .spacer { display: none; }
    .balance small { font-size: var(--text-micro); }
    .balance .when { padding-bottom: 0; }
    .balance .value { padding-top: 0.6rem; }
    .week { grid-template-columns: 19% 18% 22% 15% 26%; }
    .source-row { grid-auto-columns: 17%; }
    .weekly summary { flex-wrap: wrap; gap: 0.25rem 0.75rem; }
    .weekly summary span { font-size: var(--text-caption); }
    .attention { grid-template-columns: minmax(0, 1fr) auto; gap: 0.3rem; }
    .attention > span:nth-child(2) { grid-row: 2; grid-column: 1 / -1; }
    .attention .ir-action { padding-block: 0.38rem; margin-block: -0.38rem; }
    .attention .code { padding-block: 0.38rem; margin-block: -0.38rem; }
  }
  @container (width < 24rem) {
    .labels i { display: none; }
    .source-row :global(svg) { display: none; }
    .week, .labels, .source-row { font-size: var(--text-caption); }
    .weekly summary { display: grid; grid-template-columns: minmax(0, 1fr) auto; }
    .weekly summary span { grid-row: 2; }
  }
  @container (width < 21rem) {
    .labels { font-size: var(--text-micro); }
  }
</style>
