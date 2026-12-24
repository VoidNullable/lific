<script lang="ts">
  // The Overview's delivery band (LIF-515): present only while the project
  // has an active Milestone, so a project that works from Issues and Plans
  // alone never sees it. The goal, the work line and the acceptance gate
  // read together in the main column; the aside names what is holding the
  // Milestone (a failed or pending required check, then an open scope Issue
  // with an unresolved Issue blocker, counted without names when the blocker
  // is in a project the reader can't open) and links into the evidence.
  //
  // It sits in the same two-column geometry as the Work and Trend split
  // below it, so its hairline continues theirs.

  import { ArrowRight, Circle, CircleX, Lock } from "lucide-svelte";
  import type { Milestone } from "../api";
  import { navLink } from "../navLink";
  import StatusIcon from "../StatusIcon.svelte";
  import DeliveryInstrument from "../planning/shared/DeliveryInstrument.svelte";
  import { MilestoneMark } from "../planning/shared/marks";
  import { outstanding, shortDay } from "../planning/shared/milestoneModel";
  import { checkLabel, milestoneRoute } from "../planning/shared/routes";
  import {
    noteExcerpt,
    OUTSTANDING_CAP,
    quietLine,
    targetLine,
    unseenBlocked,
    unseenBlockedRow,
  } from "./delivery";
  import type { DeliveryState } from "./deliveryState.svelte";

  let {
    delivery,
    project,
    navigate,
  }: {
    delivery: DeliveryState;
    /** Project identifier, for links. */
    project: string;
    navigate: (path: string) => void;
  } = $props();

  const uid = $props.id();
  const list = $derived(delivery.list);
  const selected = $derived(list.find((m) => m.id === delivery.selectedId) ?? list[0]);
  /** The full read on screen. While another Milestone is being read for the
   *  first time this is still the previous one, dimmed. */
  const shown = $derived(delivery.current);
  const tabs = $derived(list.length > 1);
  const route = $derived(selected ? milestoneRoute(project, selected.identifier) : "");
  const dates = $derived(shown ? targetLine(shown) : null);
  const items = $derived(shown ? outstanding(shown, project) : []);
  /** Blocked scope Issues whose blockers this reader may not open: counted,
   *  never named. Always listed, since the Milestone page can't show them
   *  either. */
  const unseen = $derived(shown ? unseenBlocked(shown) : 0);
  const listed = $derived(items.slice(0, unseen > 0 ? OUTSTANDING_CAP - 1 : OUTSTANDING_CAP));

  let tabEls = $state<HTMLButtonElement[]>([]);

  function onTabKey(event: KeyboardEvent, index: number) {
    let next = -1;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") next = (index + 1) % list.length;
    else if (event.key === "ArrowLeft" || event.key === "ArrowUp") next = (index - 1 + list.length) % list.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = list.length - 1;
    if (next < 0) return;
    event.preventDefault();
    tabEls[next]?.focus();
    tabEls[next]?.scrollIntoView({ block: "nearest", inline: "nearest" });
    delivery.select(list[next].id);
  }
</script>

{#if selected}
  <section class="dv-split" aria-labelledby="{uid}-label" data-testid="overview-delivery">
    <div class="dv-main py-6 min-w-0">
      <div class="dv-head">
        <h2 id="{uid}-label" class="dv-label">Delivery</h2>
        {#if tabs}
          <div class="dv-switch" role="tablist" aria-label="Active milestones" data-testid="delivery-switch">
            {#each list as m, i (m.id)}
              {@const on = m.id === selected.id}
              <button
                bind:this={tabEls[i]}
                id="{uid}-tab-{m.id}"
                role="tab"
                aria-selected={on}
                aria-controls="{uid}-panel"
                tabindex={on ? 0 : -1}
                title={m.title}
                data-milestone={m.identifier}
                class="dv-tab"
                onclick={() => delivery.select(m.id)}
                onkeydown={(e) => onTabKey(e, i)}
              >
                {m.title}
              </button>
            {/each}
          </div>
        {:else}
          <span class="dv-single" title={selected.title}>
            <MilestoneMark size={14} class="shrink-0 text-[var(--text-faint)]" aria-hidden="true" />
            <span class="truncate">{selected.title}</span>
          </span>
        {/if}
        <a
          href="#{route}"
          use:navLink={navigate}
          class="dv-open"
          aria-label="Open {selected.title}"
          data-testid="delivery-open"
        >
          Open milestone <ArrowRight size={12} aria-hidden="true" />
        </a>
      </div>

      <div
        id="{uid}-panel"
        role={tabs ? "tabpanel" : undefined}
        aria-labelledby={tabs ? `${uid}-tab-${selected.id}` : undefined}
        aria-busy={delivery.switching}
        class="dv-panel"
        class:dim={delivery.switching}
      >
        {#if shown}
          {#if shown.goal}
            <p class="dv-goal" data-testid="delivery-goal">{shown.goal}</p>
          {/if}
          <p class="dv-meta">
            <span class="font-mono text-caption whitespace-nowrap">{shown.identifier}</span>
            {#if dates?.date}
              <span aria-hidden="true">·</span>
              {#if dates.draft}
                <span class="draft" title="A draft date, not a commitment">Target {dates.date}, draft</span>
              {:else}
                <span>Target <span class="text-[var(--text)]">{dates.date}</span></span>
                {#if dates.remaining}<span aria-hidden="true">·</span><span>{dates.remaining}</span>{/if}
              {/if}
            {/if}
            {#if dates?.started}
              <span aria-hidden="true">·</span><span>started {dates.started}</span>
            {/if}
          </p>
          <div class="mt-5">
            <DeliveryInstrument milestone={shown} {project} {navigate} changes={false} />
          </div>
        {:else if delivery.error}
          <div class="flex flex-wrap items-center gap-x-3 gap-y-2 pt-1 text-body-sm text-[var(--text-muted)]">
            <span>Couldn't load {selected.title}.</span>
            <button
              class="text-[var(--text)] underline underline-offset-2 decoration-[var(--border)] hover:decoration-current"
              onclick={() => delivery.retry()}
            >
              Try again
            </button>
          </div>
        {/if}
      </div>
    </div>

    <div class="dv-aside py-6 min-w-0" data-testid="delivery-outstanding">
      <div class="dv-head mb-2">
        <h3 class="dv-label">Outstanding</h3>
      </div>
      {#if shown}
        {#if items.length === 0 && unseen === 0}
          <p class="text-body-sm text-[var(--text-muted)] pt-1">{quietLine(shown)}</p>
        {:else}
          <ul class="flex flex-col border-t border-[var(--border)]" class:dim={delivery.switching}>
            {#each listed as item (item.kind === "check" ? `c${item.check.id}` : `b${item.issue.id}-${item.blocker.id}`)}
              <li class="border-b border-[var(--border)]">
                {#if item.kind === "check"}
                  {@const latest = item.check.history[0]}
                  {@const failed = item.check.result === "failed"}
                  {@const note = latest?.note ? noteExcerpt(latest.note) : ""}
                  <a
                    href="#{item.href}"
                    use:navLink={navigate}
                    class="dv-row"
                    data-check={item.check.number}
                  >
                    <span class="dv-glyph">
                      {#if failed}
                        <CircleX size={15} class="text-[var(--error)]" aria-hidden="true" />
                      {:else}
                        <Circle size={15} class="pending text-[var(--text-faint)]" aria-hidden="true" />
                      {/if}
                    </span>
                    <span class="dv-id">{checkLabel(item.check)}</span>
                    <span class="min-w-0">
                      <span class="text-body-sm text-[var(--text)] line-clamp-2 [overflow-wrap:anywhere]" title={item.check.title}>{item.check.title}</span>
                      {#if note}
                        <span class="mt-0.5 text-caption text-[var(--text-muted)] line-clamp-2 [overflow-wrap:anywhere]">{note}</span>
                      {/if}
                      <span class="dv-sub">
                        {#if failed}
                          <span class="text-[var(--error)]">Failed</span>{#if item.at}&nbsp;{shortDay(item.at)}{/if}
                          · <span class="dv-go">Evidence <ArrowRight size={11} aria-hidden="true" /></span>
                        {:else}
                          No result yet · <span class="dv-go">Open check <ArrowRight size={11} aria-hidden="true" /></span>
                        {/if}
                      </span>
                    </span>
                  </a>
                {:else}
                  <div class="dv-row">
                    <span class="dv-glyph"><StatusIcon status={item.issue.status} size={14} /></span>
                    <a
                      href="#/{project}/issues/{item.issue.identifier}"
                      use:navLink={navigate}
                      class="dv-id dv-link"
                    >{item.issue.identifier}</a>
                    <span class="min-w-0">
                      <a
                        href="#/{project}/issues/{item.issue.identifier}"
                        use:navLink={navigate}
                        class="block text-body-sm text-[var(--text)] truncate dv-link"
                        title={item.issue.title}
                        tabindex="-1"
                      >{item.issue.title}</a>
                      <span class="dv-sub dv-blocker">
                        <span class="shrink-0">Blocked by</span>
                        <a
                          href="#/{project}/issues/{item.blocker.identifier}"
                          use:navLink={navigate}
                          class="shrink-0 font-mono text-[var(--text-muted)] dv-link"
                        >{item.blocker.identifier}</a>
                        <span class="truncate" title={item.blocker.title}>{item.blocker.title}</span>
                      </span>
                    </span>
                  </div>
                {/if}
              </li>
            {/each}
            {#if unseen > 0}
              {@const row = unseenBlockedRow(unseen)}
              <li class="border-b border-[var(--border)]" data-testid="delivery-unseen-blocked">
                <div class="dv-row">
                  <span class="dv-glyph"><Lock size={13} class="text-[var(--text-faint)]" aria-hidden="true" /></span>
                  <span class="dv-id" aria-hidden="true"></span>
                  <span class="min-w-0">
                    <span class="block text-body-sm text-[var(--text)]">{row.title}</span>
                    <span class="dv-sub">{row.detail}</span>
                  </span>
                </div>
              </li>
            {/if}
          </ul>
          {#if items.length > listed.length}
            <a href="#{route}" use:navLink={navigate} class="dv-open mt-2.5">
              {items.length - listed.length} more on {shown.identifier} <ArrowRight size={12} aria-hidden="true" />
            </a>
          {/if}
        {/if}
      {/if}
    </div>
  </section>
{/if}

<style>
  .dv-split {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .dv-main {
    container-type: inline-size;
  }
  .dv-aside {
    border-top: 1px solid var(--border);
  }
  /* The same columns as the Overview's Work and activity split, measured
     on the Overview's own width; the rule sits in the middle of its gap. */
  @container overview (min-width: 980px) {
    .dv-split {
      grid-template-columns: minmax(0, 1fr) minmax(calc(300px + 1.5rem), calc(380px + 1.5rem));
    }
    .dv-main {
      padding-right: 1.5rem;
    }
    .dv-aside {
      border-top: 0;
      border-left: 1px solid var(--border);
      padding-left: 1.5rem;
    }
  }

  .dv-label {
    margin: 0;
    font-size: var(--text-micro);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-faint);
    line-height: 1.5;
  }
  .dv-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem 1rem;
    min-height: 2rem;
  }
  .dv-open {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    font-size: var(--text-caption);
    color: var(--text-muted);
    white-space: nowrap;
    border-radius: 0.25rem;
    transition: color 120ms ease;
  }
  .dv-aside .dv-open {
    margin-left: 0;
  }
  .dv-open:hover {
    color: var(--text);
  }
  .dv-single {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    max-width: 100%;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text);
  }

  /* The active-Milestone switch: Agent Activity's window switch, with the
     chosen segment lifted rather than filled, scrolling when it is long. */
  .dv-switch {
    display: inline-flex;
    max-width: 100%;
    overflow-x: auto;
    scrollbar-width: none;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    padding: 2px;
    gap: 2px;
    background: var(--chart-tile);
  }
  .dv-switch::-webkit-scrollbar {
    display: none;
  }
  .dv-tab {
    flex: none;
    /* Long names truncate so the next Milestone stays in sight. */
    max-width: min(18rem, 62cqw);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 0.25rem 0.75rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    transition: color 120ms ease, background-color 120ms ease;
  }
  .dv-tab[aria-selected="true"] {
    background: var(--surface);
    color: var(--text);
    font-weight: 500;
    box-shadow: 0 1px 2px color-mix(in oklab, var(--text) 14%, transparent);
  }
  @media (hover: hover) {
    .dv-tab[aria-selected="false"]:hover {
      color: var(--text);
    }
  }
  @media (pointer: coarse) {
    .dv-tab {
      min-height: 2.25rem;
    }
  }
  .dv-tab:focus-visible,
  .dv-open:focus-visible,
  .dv-row:focus-visible,
  .dv-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  /* A narrow main column puts the switch on its own row, full width. */
  @container (max-width: 560px) {
    .dv-switch {
      order: 3;
      flex-basis: 100%;
      display: flex;
    }
  }

  .dv-panel {
    margin-top: 1rem;
    transition: opacity 160ms ease;
  }
  .dim {
    opacity: 0.55;
  }
  .dv-goal {
    margin: 0;
    font-size: var(--text-body-lg);
    line-height: 1.45;
    color: var(--text);
    max-width: 68ch;
    overflow-wrap: anywhere;
  }
  .dv-meta {
    margin: 0.35rem 0 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 0.4rem;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .draft {
    text-decoration: underline dashed var(--text-faint);
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .dv-row {
    display: grid;
    grid-template-columns: 16px auto minmax(0, 1fr);
    align-items: start;
    column-gap: 0.75rem;
    padding: 0.625rem 0.25rem;
    min-height: 2.5rem;
    border-radius: 0.25rem;
    transition: background-color 120ms ease;
  }
  a.dv-row:hover {
    background: var(--chart-hover);
  }
  .dv-glyph {
    display: grid;
    place-items: center;
    height: 1.25rem;
  }
  .dv-glyph :global(.pending) {
    stroke-dasharray: 3 3;
  }
  .dv-id {
    font-family: var(--font-mono);
    font-size: var(--text-caption);
    line-height: 1.25rem;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .dv-sub {
    display: block;
    margin-top: 0.15rem;
    font-size: var(--text-caption);
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .dv-blocker {
    display: flex;
    gap: 0.3rem;
    min-width: 0;
  }
  .dv-go {
    display: inline-flex;
    align-items: center;
    gap: 0.2rem;
    color: var(--text-muted);
  }
  a.dv-row:hover .dv-go {
    color: var(--text);
  }
  @media (hover: hover) {
    .dv-link:hover {
      color: var(--accent);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .dv-panel,
    .dv-tab,
    .dv-row {
      transition: none;
    }
  }
</style>
