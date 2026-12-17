<script lang="ts">
  // Rows of the Features index, in the Agent activity roster's manner: one
  // line per capability with precise columns (identifier, name, the first
  // line of its statement, home Module, open work, Plans). Below 660px of
  // list width the statement drops under the name and the figures move to
  // a second line. Each row is one link.

  import type { Feature } from "../../api";
  import { navLink } from "../../navLink";
  import { featureRoute } from "../shared/routes";
  import { indexFigures, statementLead } from "./model";

  let {
    features,
    project,
    navigate,
    idWidth,
    muted = false,
    topRule = true,
  }: {
    features: Feature[];
    project: string;
    navigate: (path: string) => void;
    /** Shared by every group on the page, so the columns line up. */
    idWidth: string;
    /** Archived rows read quieter. */
    muted?: boolean;
    /** Off when a rule above (the page header's) already opens the list. */
    topRule?: boolean;
  } = $props();
</script>

<ul class="rows m-0 p-0 list-none {topRule ? 'border-t border-[var(--border)]' : ''}" style:--id-width={idWidth}>
  {#each features as feature (feature.id)}
    {@const figures = indexFigures(feature)}
    {@const lead = statementLead(feature.description)}
    <li class="border-b border-[var(--border)]">
      <a
        href={`#${featureRoute(project, feature.identifier)}`}
        use:navLink={navigate}
        class="row"
        data-feature-row={feature.identifier}
      >
        <span class="id font-mono text-caption text-[var(--text-faint)] whitespace-nowrap">{feature.identifier}</span>
        <span
          class="name text-body-sm font-medium truncate {muted ? 'text-[var(--text-muted)]' : 'text-[var(--text)]'}"
          title={feature.title}
        >
          {feature.title}
        </span>
        <span class="lead text-body-sm truncate {lead ? 'text-[var(--text-muted)]' : 'text-[var(--text-faint)] italic'}" title={lead || undefined}>
          {lead || "No statement yet"}
        </span>
        <span class="figs">
        {#if feature.module_name}
          <span class="module text-caption text-[var(--text-muted)] truncate" title={`Home module ${feature.module_name}`}>{feature.module_name}</span>
        {/if}
        {#if figures.open}
          <span class="open text-caption tabular-nums {figures.hasOpen ? 'text-[var(--text)]' : 'text-[var(--text-faint)]'}">{figures.open}</span>
        {/if}
        {#if figures.plans}
          <span class="plans text-caption tabular-nums text-[var(--text-muted)]">{figures.plans}</span>
        {/if}
        </span>
      </a>
    </li>
  {/each}
</ul>

<style>
  .rows {
    container-type: inline-size;
  }
  .row {
    display: grid;
    grid-template-columns: var(--id-width) minmax(8rem, 13rem) minmax(0, 1fr) 8rem 5.5rem 5rem;
    grid-template-areas: "id name lead module open plans";
    align-items: baseline;
    column-gap: 1rem;
    padding: 0.75rem 0.5rem;
    text-decoration: none;
    transition: background-color 120ms;
  }
  .row:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: 0.375rem;
  }
  @media (hover: hover) {
    .row:hover {
      background: var(--chart-hover, var(--bg-subtle));
    }
  }
  .id {
    grid-area: id;
  }
  .name {
    grid-area: name;
  }
  .lead {
    grid-area: lead;
  }
  .module {
    grid-area: module;
  }
  .open {
    grid-area: open;
    text-align: right;
  }
  .plans {
    grid-area: plans;
    text-align: right;
  }
  /* One line of figures on a narrow list; transparent to the grid above. */
  .figs {
    display: contents;
  }
  @container (max-width: 660px) {
    .row {
      /* As the Milestones index on a phone: the full ID as a caption above
         the name, so the two indexes read the same way. */
      grid-template-columns: minmax(0, 1fr);
      grid-template-areas:
        "id"
        "name"
        "lead"
        "figs";
      row-gap: 0.2rem;
      min-height: 2.5rem;
    }
    .lead {
      white-space: normal;
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
    }
    .figs {
      grid-area: figs;
      display: flex;
      flex-wrap: wrap;
      column-gap: 1rem;
    }
    .figs:empty {
      display: none;
    }
    .module,
    .open,
    .plans {
      text-align: left;
    }
  }
</style>
