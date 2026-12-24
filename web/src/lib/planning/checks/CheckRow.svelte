<script lang="ts">
  // One acceptance check: a row that reads as a sentence (result glyph,
  // stable ID, what has to be true, then who recorded what and when), and
  // opens in place to its evidence. Recording a result and rewording the
  // check both happen inside the open row, so the person never loses sight
  // of what they are judging.

  import { tick } from "svelte";
  import type { Milestone, MilestoneCheck } from "../../api";
  import Markdown from "../../Markdown.svelte";
  import { copyToClipboard } from "../../clipboard";
  import { ChevronRight, Link as LinkIcon, PenLine, Plus } from "lucide-svelte";
  import { checkResult } from "../shared/marks";
  import { checkLabel } from "../shared/routes";
  import CheckEvidence from "./CheckEvidence.svelte";
  import CheckForm from "./CheckForm.svelte";
  import RecordResultForm from "./RecordResultForm.svelte";
  import {
    checkUrl,
    currentRecord,
    earlierRecords,
    rowMeta,
    type CheckSeed,
    type ResultDraft,
    type RowMode,
  } from "./checksModel";

  let {
    milestone,
    project,
    check,
    open,
    mode,
    changeable,
    arrived = false,
    draft = $bindable(),
    onToggle,
    onMode,
    onRecorded,
    onSaved,
    onDeleted,
    onReplace,
    onDraft,
  }: {
    milestone: Milestone;
    project: string;
    check: MilestoneCheck;
    open: boolean;
    mode: RowMode;
    /** Record results and edit the check. */
    changeable: boolean;
    /** Just reached through a deep link: a brief tint marks it. */
    arrived?: boolean;
    draft: ResultDraft;
    onToggle: () => void;
    onMode: (mode: RowMode) => void;
    onRecorded: (m: Milestone) => void;
    onSaved: (m: Milestone) => void;
    onDeleted: (m: Milestone) => void;
    /** Start a new check from this one's recorded wording. */
    onReplace: (seed: CheckSeed) => void;
    /** The unsaved wording while the check is being edited. */
    onDraft: (draft: CheckSeed | null) => void;
  } = $props();

  let rowEl = $state<HTMLLIElement | null>(null);
  let showEarlier = $state(false);
  // Mounted on first open and kept, so closing can animate and a draft's
  // form state survives a collapse.
  let mounted = $state(false);
  $effect(() => {
    if (open) mounted = true;
  });

  let label = $derived(checkLabel(check));
  let meta = $derived(checkResult(check.result));
  let row = $derived(rowMeta(check));
  let current = $derived(currentRecord(check));
  let earlier = $derived(earlierRecords(check));
  let bodyId = $derived(`acceptance-check-${check.number}-body`);

  async function focusIn(selector: string) {
    await tick();
    rowEl?.querySelector<HTMLElement>(selector)?.focus({ preventScroll: false });
  }

  /** Saving a form closes it, so the second click of a double click on its
   *  button lands on whatever moved up under the pointer. */
  function once(run: () => void) {
    return (event: MouseEvent) => {
      if (event.detail < 2) run();
    };
  }

  function cancelRecord() {
    onMode("view");
    void focusIn('[data-action="record"]');
  }

  function recorded(m: Milestone) {
    onRecorded(m);
    void focusIn("[data-check-head]");
  }

  function cancelEdit() {
    onMode("view");
    void focusIn('[data-action="edit"]');
  }

  function saved(m: Milestone) {
    onSaved(m);
    void focusIn('[data-action="edit"]');
  }

  function copyLink() {
    void copyToClipboard(checkUrl(window.location, project, milestone, check), { label: `link to ${check.identifier}` });
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || !open || event.defaultPrevented) return;
    const target = event.target as HTMLElement | null;
    if (target?.closest("form, [role='dialog']")) return;
    event.preventDefault();
    onToggle();
    rowEl?.querySelector<HTMLElement>("[data-check-head]")?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<li
  bind:this={rowEl}
  id="acceptance-check-{check.number}"
  class="check {check.result}"
  class:open
  class:arrived
  class:optional={!check.required}
  data-check-row={check.number}
  onkeydown={onKeydown}
>
  <button
    type="button"
    class="head"
    aria-expanded={open}
    aria-controls={bodyId}
    data-check-head
    onclick={once(onToggle)}
  >
    <span class="glyph" style="color: {meta.color}" aria-hidden="true">
      <meta.icon size={16} />
    </span>
    <span class="cid">{label}</span>
    <span class="name">
      <span class="name-text">{check.title}</span>
      {#if !check.required}<span class="optional-word">optional</span>{/if}
    </span>
    <span class="meta" title={row.sentence}>
      <span class="word" class:quiet={!current} style="color: {current ? meta.color : 'var(--text-faint)'}">{row.word}</span>{#if row.who}<span class="sep" aria-hidden="true">{" · "}</span><span class="who">{row.who}</span>{/if}{#if row.when}<span class="sep" aria-hidden="true">{" · "}</span><span class="when">{row.when}</span>{/if}
    </span>
    <span class="chev" aria-hidden="true"><ChevronRight size={14} /></span>
  </button>

  {#if mounted}
    <div class="body-wrap" class:open id={bodyId} inert={!open} role="region" aria-label="{label} details">
      <div class="body-clip">
        <div class="body">
          {#if mode === "edit" && changeable}
            <CheckForm {milestone} {check} onSaved={saved} onDeleted={onDeleted} {onReplace} {onDraft} onCancel={cancelEdit} />
          {:else}
            {#if check.description.trim()}
              <div class="definition">
                <Markdown content={check.description} class="prose text-sm" />
              </div>
            {/if}

            {#if current}
              <CheckEvidence record={current} failed={check.result === "failed"} />
            {:else}
              <p class="empty">
                {check.history.length ? "Reset to pending; no one has checked again yet." : "No one has recorded a result yet."}
              </p>
            {/if}

            {#if mode === "record" && changeable}
              <RecordResultForm {milestone} {check} bind:draft onRecorded={recorded} onCancel={cancelRecord} />
            {:else}
              <div class="actions">
                {#if changeable}
                  <button type="button" class="act" data-action="record" onclick={once(() => onMode("record"))}>
                    <Plus size={14} class="shrink-0" aria-hidden="true" />
                    Record a new result
                  </button>
                {/if}
                <button type="button" class="act" data-action="copy" onclick={copyLink} title="Copy a link to {check.identifier}">
                  <LinkIcon size={14} class="shrink-0" aria-hidden="true" />
                  Copy link
                </button>
                {#if changeable}
                  <button type="button" class="act" data-action="edit" onclick={once(() => onMode("edit"))}>
                    <PenLine size={14} class="shrink-0" aria-hidden="true" />
                    Edit
                  </button>
                {/if}
                <span class="full-id" title="Agents and links use this ID">{check.identifier}</span>
              </div>
            {/if}

            {#if earlier.length > 0}
              <div class="earlier">
                <button
                  type="button"
                  class="earlier-toggle"
                  aria-expanded={showEarlier}
                  aria-controls="{bodyId}-earlier"
                  onclick={() => (showEarlier = !showEarlier)}
                >
                  <span class="earlier-chev" class:turned={showEarlier} aria-hidden="true"><ChevronRight size={13} /></span>
                  Earlier results <span class="count">{earlier.length}</span>
                </button>
                {#if showEarlier}
                  <ol id="{bodyId}-earlier" class="history">
                    {#each earlier as record (record.id)}
                      <li><CheckEvidence {record} compact /></li>
                    {/each}
                  </ol>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      </div>
    </div>
  {/if}
</li>

<style>
  .check {
    border-bottom: 1px solid var(--border);
    scroll-margin-top: 1.25rem;
    transition: background-color 0.6s var(--ease-out-expo);
  }
  .check.open.failed {
    background: color-mix(in oklab, var(--error) 4%, transparent);
  }
  .check.arrived {
    background: color-mix(in oklab, var(--accent) 7%, transparent);
    transition: none;
  }
  .head {
    display: grid;
    grid-template-columns: 1rem var(--id-col, 2.25rem) minmax(0, 1fr) auto 0.875rem;
    grid-template-areas: "glyph id name meta chev";
    align-items: baseline;
    column-gap: 0.75rem;
    width: 100%;
    min-height: 2.75rem;
    padding: 0.625rem 0.5rem 0.625rem 0.25rem;
    text-align: left;
    border-radius: 0.375rem;
    cursor: pointer;
  }
  @media (hover: hover) {
    .head:hover {
      background: color-mix(in oklab, var(--text) 3.5%, transparent);
    }
    .head:hover .chev {
      color: var(--text-muted);
    }
  }
  .head:active {
    background: color-mix(in oklab, var(--text) 6%, transparent);
  }
  .head:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .glyph {
    grid-area: glyph;
    align-self: start;
    display: flex;
    padding-top: 0.125rem;
  }
  .cid {
    grid-area: id;
    font-family: var(--font-mono);
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
  }
  .failed .cid {
    color: var(--error);
    font-weight: 600;
  }
  .name {
    grid-area: name;
    min-width: 0;
    overflow-wrap: anywhere;
    font-size: var(--text-body-sm);
    color: var(--text);
    line-height: 1.45;
  }
  .open .name-text {
    font-weight: 500;
  }
  .optional-word {
    margin-left: 0.5rem;
    font-size: var(--text-caption);
    color: var(--text-faint);
  }
  .meta {
    grid-area: meta;
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .word {
    font-weight: 600;
  }
  .word.quiet {
    font-weight: 400;
  }
  .sep {
    white-space: pre;
  }
  .optional-word {
    white-space: nowrap;
  }
  .chev {
    grid-area: chev;
    align-self: center;
    display: flex;
    color: var(--text-faint);
    opacity: 0.7;
    transition: transform 0.18s var(--ease-out-expo);
  }
  .open .chev {
    transform: rotate(90deg);
  }

  /* Open and close by animating the row track, never the height. */
  .body-wrap {
    display: grid;
    grid-template-rows: 0fr;
    transition:
      grid-template-rows 0.2s var(--ease-out-expo),
      visibility 0s linear 0.2s;
    visibility: hidden;
  }
  .body-wrap.open {
    grid-template-rows: 1fr;
    visibility: visible;
    transition: grid-template-rows 0.2s var(--ease-out-expo);
  }
  /* The evidence settles in as the row opens, and fades first on close. */
  .body-wrap .body {
    opacity: 0;
    transform: translateY(-4px);
    transition:
      opacity 0.12s var(--ease-out-expo),
      transform 0.2s var(--ease-out-expo);
  }
  .body-wrap.open .body {
    opacity: 1;
    transform: none;
    transition:
      opacity 0.18s var(--ease-out-expo) 0.04s,
      transform 0.2s var(--ease-out-expo);
  }
  .body-clip {
    min-height: 0;
    overflow: hidden;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    /* Indented to the name column: glyph + gap + id + gap. */
    padding: 0 0.75rem 1rem calc(0.25rem + 1rem + 0.75rem + var(--id-col, 2.25rem) + 0.75rem);
  }
  .definition {
    color: var(--text-muted);
    max-width: 46rem;
  }
  .definition :global(.prose) {
    color: var(--text-muted);
  }
  .definition :global(.prose > :first-child) {
    margin-top: 0;
  }
  .definition :global(.prose > :last-child) {
    margin-bottom: 0;
  }
  .empty {
    margin: 0;
    font-size: var(--text-body-sm);
    color: var(--text-faint);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem;
    margin-left: -0.5rem;
  }
  .act {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    height: 1.875rem;
    padding: 0 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text-muted);
    transition: color 0.15s, background 0.15s;
  }
  @media (hover: hover) {
    .act:hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .act:focus-visible,
  .earlier-toggle:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .full-id {
    margin-left: auto;
    font-family: var(--font-mono);
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
  }
  .earlier {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .earlier-toggle {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    margin-left: -0.25rem;
    padding: 0.125rem 0.25rem;
    border-radius: 0.375rem;
    font-size: var(--text-micro);
    font-weight: 600;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  @media (hover: hover) {
    .earlier-toggle:hover {
      color: var(--text-muted);
    }
  }
  .earlier-chev {
    display: flex;
    transition: transform 0.2s var(--ease-out-expo);
  }
  .earlier-chev.turned {
    transform: rotate(90deg);
  }
  .count {
    letter-spacing: 0;
    font-variant-numeric: tabular-nums;
  }
  .history {
    list-style: none;
    margin: 0;
    padding: 0 0 0 0.875rem;
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    border-left: 1px solid var(--border);
  }

  /* Narrow columns: the verdict drops under the name, the ID stays whole. */
  @container acceptance (max-width: 560px) {
    .head {
      grid-template-columns: 1rem var(--id-col, 2.25rem) minmax(0, 1fr) 0.875rem;
      grid-template-areas:
        "glyph id name chev"
        ". . meta .";
      row-gap: 0.25rem;
      min-height: 3rem;
    }
    .meta {
      white-space: normal;
    }
    .body {
      padding: 0 0.25rem 1rem calc(0.25rem + 1rem + 0.75rem);
    }
    .full-id {
      margin-left: 0.5rem;
    }
    /* Writing a result needs the width more than the indent does: the
       form lines up with the result glyph instead of the name. */
    .body :global(.record) {
      margin-left: -1.75rem;
      padding: 0.625rem;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .check,
    .chev,
    .earlier-chev,
    .body-wrap,
    .body-wrap.open,
    .body-wrap .body,
    .body-wrap.open .body {
      transition: none;
    }
  }
</style>
