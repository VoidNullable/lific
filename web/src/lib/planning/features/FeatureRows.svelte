<script lang="ts">
  import { Check, ChevronDown, ListChecks } from "lucide-svelte";
  import type { Feature } from "../../api";
  import { colorForName } from "../../labelColors";
  import { navLink } from "../../navLink";
  import { featureRoute } from "../shared/routes";
  import FeatureIcon from "./FeatureIcon.svelte";
  import { groupByHome, indexFigures, plural, statementLead } from "./model";

  let {
    features, project, navigate, onIcon, muted = false,
  }: {
    features: Feature[];
    project: string;
    navigate: (path: string) => void;
    onIcon?: (feature: Feature, value: string) => void;
    muted?: boolean;
  } = $props();

  const groups = $derived(groupByHome(features));
</script>

{#snippet rows(items: Feature[])}
  <ul class="rows" class:muted>
    {#each items as f (f.id)}
      {@const figures = indexFigures(f)}
      {@const lead = statementLead(f.description)}
      <li>
        <FeatureIcon
          value={f.emoji} title={f.title} tile label={`Choose icon for ${f.title}`}
          onchange={onIcon ? (value) => onIcon?.(f, value) : undefined}
        />
        <a href={`#${featureRoute(project, f.identifier)}`} use:navLink={navigate} data-feature-row={f.identifier}>
          <span class="heading">
            <span class="name">{f.title}</span>
            <span class="id">{f.identifier}</span>
          </span>
          {#if lead}<span class="lead" title={lead}>{lead}</span>{/if}
          {#if figures.open}
            <span class="issues" class:open={figures.hasOpen} title={`${plural(f.issue_count, "linked issue")}, ${figures.open.toLowerCase()}`}>
              {#if figures.hasOpen}
                <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke-width="3" aria-hidden="true">
                  <circle cx="10" cy="10" r="8" stroke="var(--border)" />
                  <circle cx="10" cy="10" r="8" stroke="var(--accent)" pathLength="100"
                    stroke-dasharray="{(f.open_issue_count / f.issue_count) * 100} 100" transform="rotate(-90 10 10)" />
                </svg>
                <span>{f.open_issue_count} <span class="total">of {f.issue_count}</span> open</span>
              {:else}
                <Check size={15} color="var(--success)" />{figures.open}
              {/if}
            </span>
          {/if}
          {#if figures.plans}
            <span class="plans"><ListChecks size={15} />{figures.plans}</span>
          {/if}
        </a>
      </li>
    {/each}
  </ul>
{/snippet}

{#each groups as group (group.id)}
  {#if group.id === null && groups.length === 1}
    {@render rows(group.rows)}
  {:else}
    <details open>
      <summary>
        <span class="fold"><ChevronDown size={15} /></span>
        <span class="marker" style:background={group.id === null ? "var(--text-faint)" : colorForName(group.name)}></span>
        <span class="group-name">{group.name}</span>
        <span class="count">{group.rows.length}</span>
      </summary>
      {@render rows(group.rows)}
    </details>
  {/if}
{/each}

<style>
  details + details { margin-top: 1.4rem; }
  summary {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    padding: 0.55rem 0.65rem;
    background: var(--bg-subtle);
    border-radius: 0.5rem;
    cursor: pointer;
    list-style: none;
    color: var(--text);
    font-size: 0.91rem;
    font-weight: 600;
  }
  summary::-webkit-details-marker { display: none; }
  .group-name, .name { overflow-wrap: anywhere; }
  .marker { width: 0.5rem; height: 0.5rem; flex: none; border-radius: 2px; }
  .fold { color: var(--text-muted); }
  details:not([open]) .fold { transform: rotate(-90deg); }
  .count { font-size: 0.8rem; font-weight: 450; color: var(--text-faint); }
  .rows { container-type: inline-size; margin: 0; padding: 0; list-style: none; }
  li {
    position: relative;
    display: flex;
    align-items: center;
    padding: 0.85rem 0.75rem;
    gap: 0.9rem;
    border-bottom: 1px solid color-mix(in oklab, var(--border) 60%, transparent);
  }
  li :global(button.tile) { position: relative; z-index: 1; }
  a {
    flex: 1;
    min-width: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 7.75rem 5.25rem;
    grid-template-areas: "heading issues plans" "lead issues plans";
    align-items: center;
    gap: 0.18rem 0.8rem;
    text-decoration: none;
    color: var(--text);
  }
  a::before { content: ""; position: absolute; inset: 0; border-radius: 0.45rem; }
  a:focus-visible { outline: none; }
  a:focus-visible::before, summary:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  @media (hover: hover) {
    li:hover { background: var(--chart-hover); }
    summary:hover { background: color-mix(in oklab, var(--text) 5%, var(--bg-subtle)); }
  }
  .heading { grid-area: heading; display: flex; align-items: baseline; gap: 0.2rem 0.7rem; flex-wrap: wrap; }
  .name { font-size: 0.96rem; font-weight: 550; line-height: 1.4; }
  .muted .name { color: var(--text-muted); }
  .id {
    font: 0.7rem var(--font-mono);
    color: var(--text-faint);
    white-space: nowrap;
  }
  .lead {
    grid-area: lead;
    color: var(--text-muted);
    font-size: 0.84rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .issues, .plans {
    font-size: 0.8rem;
    font-variant-numeric: tabular-nums;
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    white-space: nowrap;
  }
  .issues { grid-area: issues; }
  .issues.open { color: var(--text); }
  .total { color: var(--text-muted); }
  .plans { grid-area: plans; }
  @container (max-width: 650px) {
    li { align-items: flex-start; gap: 0.7rem; padding-inline: 0.4rem; }
    a { display: flex; flex-wrap: wrap; align-items: center; gap: 0.36rem 0.75rem; }
    .heading { display: contents; }
    .name, .lead { min-width: 0; width: 100%; }
    .lead {
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
      white-space: normal;
      overflow-wrap: anywhere;
    }
    .id { order: 1; }
    .issues, .plans { order: 2; gap: 0.25rem; font-size: 0.75rem; }
  }
  @container (max-width: 385px) {
    .total { display: none; }
    a { column-gap: 0.6rem; }
  }
</style>
