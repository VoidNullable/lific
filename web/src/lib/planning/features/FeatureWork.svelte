<script lang="ts">
  // The Issues linked to a Feature, open work first. Each row is a link to
  // the Issue (shift-click peeks, as everywhere else). The right column
  // names the Issue's own Module only when it is not the Feature's home:
  // linking never moves an Issue. An Issue that sits inside a linked Plan
  // says where (`Step 2 of PAY-PLAN-2`).

  import { X } from "lucide-svelte";
  import type { Feature, FeatureIssue } from "../../api";
  import StatusIcon from "../../StatusIcon.svelte";
  import { navLink } from "../../navLink";
  import { openPeek } from "../../issues/peek.svelte";
  import { idColumnWidth } from "../../issues/idColumn";
  import { moduleNote, splitWork, stepPlaceText, type StepPlace } from "./model";

  let {
    feature,
    project,
    navigate,
    editable,
    places = new Map(),
    onUnlink,
  }: {
    feature: Feature;
    project: string;
    navigate: (path: string) => void;
    editable: boolean;
    places?: Map<number, StepPlace[]>;
    onUnlink: (issue: FeatureIssue) => void;
  } = $props();

  let showAll = $state(false);
  const work = $derived(splitWork(feature.issues, showAll));
  const idWidth = $derived(idColumnWidth(feature.issues.map((i) => i.identifier)));

  function open(e: MouseEvent, identifier: string) {
    if (e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      openPeek(identifier);
    }
  }
</script>

<div class="work" style:--id-width={idWidth}>
  <ul class="m-0 p-0 list-none border-t border-[var(--border)]" data-testid="feature-work">
    {#each [...work.open, ...work.closed] as issue (issue.id)}
      {@const closed = work.closed.includes(issue)}
      {@const note = moduleNote(issue, feature)}
      {@const step = stepPlaceText(places.get(issue.id))}
      <li class="work-item border-b border-[var(--border)]" data-issue={issue.identifier}>
        <a
          href={`#/${project}/issues/${issue.identifier}`}
          use:navLink={navigate}
          onclickcapture={(e) => open(e, issue.identifier)}
          class="work-row"
          title={issue.title}
        >
          <span class="glyph"><StatusIcon status={issue.status} size={15} /></span>
          <span class="id font-mono text-caption text-[var(--text-faint)] whitespace-nowrap">{issue.identifier}</span>
          <span class="what min-w-0">
            <span class="title block text-body-sm {closed ? 'text-[var(--text-muted)]' : 'text-[var(--text)]'}">{issue.title}</span>
            {#if step}
              <span class="step block text-caption text-[var(--text-faint)] truncate">{step}</span>
            {/if}
          </span>
          {#if note}
            <span class="note text-caption text-[var(--text-muted)] truncate" title={`Module ${note}`}>{note}</span>
          {/if}
        </a>
        {#if editable}
          <button
            type="button"
            class="unlink"
            aria-label={`Unlink ${issue.identifier} from ${feature.title}`}
            title="Unlink this issue"
            onclick={() => onUnlink(issue)}
          >
            <X size={13} />
          </button>
        {/if}
      </li>
    {/each}
  </ul>
  {#if work.hiddenClosed > 0}
    <button
      type="button"
      class="mt-2 text-caption text-[var(--text-muted)] hover:text-[var(--text)] rounded px-1 -mx-1
             focus-visible:outline-2 focus-visible:outline-[var(--accent)]"
      onclick={() => (showAll = true)}
    >
      Show {work.hiddenClosed} more closed
    </button>
  {/if}
</div>

<style>
  .work {
    container-type: inline-size;
  }
  .work-item {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }
  .work-row {
    flex: 1;
    min-width: 0;
    display: grid;
    grid-template-columns: 1rem var(--id-width) minmax(0, 1fr) auto;
    grid-template-areas: "glyph id what note";
    align-items: baseline;
    column-gap: 0.75rem;
    padding: 0.625rem 0.25rem;
    text-decoration: none;
    border-radius: 0.375rem;
    transition: background-color 120ms;
  }
  /* The status glyph sits on the first line, however far the title wraps. */
  .glyph {
    grid-area: glyph;
    align-self: start;
    height: 1.25rem;
    display: grid;
    place-items: center;
  }
  .id {
    grid-area: id;
  }
  .what {
    grid-area: what;
  }
  /* Titles wrap in full: a phone has no hover to disclose a cut title, and
     an emoji at the end of a clipped line loses its ink. */
  .title {
    line-height: 1.25rem;
    overflow-wrap: anywhere;
  }
  .note {
    grid-area: note;
    max-width: 10rem;
    text-align: right;
  }
  .work-row:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .unlink {
    flex-shrink: 0;
    width: 1.75rem;
    height: 1.75rem;
    display: grid;
    place-items: center;
    border-radius: 0.375rem;
    color: var(--text-faint);
  }
  .unlink:hover {
    color: var(--error);
    background: var(--bg-subtle);
  }
  .unlink:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (hover: hover) {
    .work-row:hover {
      background: var(--bg-subtle);
    }
    .unlink {
      opacity: 0;
    }
    .work-item:hover .unlink,
    .unlink:focus-visible {
      opacity: 1;
    }
  }
  @media (pointer: coarse) {
    .unlink {
      width: 2.5rem;
      height: 2.5rem;
    }
  }
  /* Narrow: the full identifier above the title, the Module under it.
     Rows stay at least 40px tall for touch. */
  @container (max-width: 520px) {
    .work-row {
      grid-template-columns: 1rem minmax(0, 1fr);
      grid-template-areas:
        "glyph id"
        ". what"
        ". note";
      row-gap: 0.125rem;
      min-height: 2.5rem;
    }
    .glyph {
      align-self: center;
    }
    .note {
      max-width: none;
      text-align: left;
    }
    .note,
    .step {
      overflow: visible;
      white-space: normal;
      overflow-wrap: anywhere;
    }
  }
</style>
