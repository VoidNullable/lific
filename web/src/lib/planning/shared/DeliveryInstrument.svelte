<script lang="ts">
  // The line and the gate (design brief §3): work as one segment per counted
  // Issue, acceptance as one stamp per check, side by side on one axis. The
  // Milestone page shows it with its WORK and ACCEPTANCE labels; the Overview
  // band without them. Work at 100% running into a red gate is the whole
  // story of an unready pilot at a glance.
  //
  // Colors are never the only signal: each stamp has a glyph and an
  // accessible name ("C1 failed"), and the line carries its caption as its
  // label.

  import type { Milestone } from "../../api";
  import { navLink } from "../../navLink";
  import { deliveryModel, gateModel, type Stamp } from "./milestoneModel";
  import { Check, X } from "lucide-svelte";

  let {
    milestone,
    project,
    navigate,
    labels = false,
    changes = true,
    onStamp,
  }: {
    milestone: Milestone;
    /** Project identifier, for the check links. */
    project: string;
    navigate: (path: string) => void;
    /** Show the WORK and ACCEPTANCE micro labels (Milestone page). */
    labels?: boolean;
    /** Include "1 added and 1 removed since the start" in the caption. */
    changes?: boolean;
    /** Handle a stamp in place instead of following its link (for example
     *  to expand the check on the page already showing it). Return true to
     *  stop the navigation. */
    onStamp?: (stamp: Stamp) => boolean | void;
  } = $props();

  let model = $derived(deliveryModel(milestone, { changes }));
  let stamps = $derived(gateModel(milestone, project));
  // The gate sits beside the line while it takes no more than half the width,
  // and under it, wrapping, once there are more checks than that.
  let width = $state(0);
  let stacked = $derived.by(() => {
    if (!width) return false;
    const small = width <= 420;
    const gate = stamps.length * (small ? 34 : 38) + (small ? 8 : 16);
    return gate > width / 2;
  });
  let greyed = $derived(milestone.status === "cancelled");

  let deliveredPct = $derived(model.counted ? (model.delivered / model.counted) * 100 : 0);
  let progressPct = $derived(model.counted ? (model.inProgress / model.counted) * 100 : 0);

  function stampClick(event: MouseEvent, stamp: Stamp) {
    if (!onStamp) return;
    if (onStamp(stamp) === true) event.preventDefault();
  }
</script>

<div class="instrument" class:greyed class:stacked bind:clientWidth={width} data-planning-instrument>
  <div class="line-wrap">
    {#if labels}<p class="micro-label">Work</p>{/if}
    <div class="trackbox">
      {#if model.counted === 0}
        <div class="track empty" role="img" aria-label={model.label}></div>
      {:else if model.merged}
        <div class="track meter" role="img" aria-label={model.label}>
          <span class="fill delivered" style="width: {deliveredPct}%"></span>
          <span class="fill progress" style="width: {progressPct}%"></span>
        </div>
      {:else}
        <div class="track" role="img" aria-label={model.label}>
          {#each model.segments as segment (segment.key)}
            <span
              class="seg {segment.state}"
              class:added={segment.added}
              title={segment.identifier ? `${segment.identifier}: ${segment.title}${segment.added ? " (added since the start)" : ""}` : undefined}
              aria-hidden="true"
            ></span>
          {/each}
        </div>
      {/if}
    </div>
    <p class="caption" aria-hidden="true">
      {#if model.counted === 0}
        No Issues in scope
      {:else}
        <b>{model.lead}</b>{model.rest}
      {/if}
    </p>
  </div>

  <div class="gate-wrap">
    {#if labels}<p class="micro-label">Acceptance</p>{/if}
    <div class="gate">
      {#if stamps.length === 0}
        <span class="caption gate-empty">{milestone.status === "completed" || milestone.status === "cancelled" ? "No checks" : "No checks yet"}</span>
      {:else}
        {#each stamps as stamp (stamp.checkId)}
          <a
            href={`#${stamp.href}`}
            use:navLink={navigate}
            class="stamp {stamp.result}"
            class:optional={!stamp.required}
            aria-label={stamp.name}
            title={stamp.name}
            data-check={stamp.number}
            onclick={(e) => stampClick(e, stamp)}
          >
            <span class="box" aria-hidden="true">
              {#if stamp.result === "failed"}<X size={15} strokeWidth={2.25} />
              {:else if stamp.result === "passed"}<Check size={15} strokeWidth={2.25} />{/if}
            </span>
            <span class="id" aria-hidden="true">{stamp.label}</span>
          </a>
        {/each}
      {/if}
    </div>
  </div>
</div>

<style>
  .instrument {
    container-type: inline-size;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 0 1.5rem;
    align-items: start;
  }
  .greyed {
    filter: grayscale(1);
    opacity: 0.7;
  }
  .line-wrap,
  .gate-wrap {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
  }
  .micro-label {
    margin: 0;
    font-size: var(--text-micro);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--text-faint);
  }
  .trackbox {
    height: 30px;
    display: flex;
    align-items: center;
  }
  .track {
    flex: 1;
    display: flex;
    gap: 3px;
    height: 10px;
  }
  .track.empty {
    border-radius: 3px;
    border: 1px dashed var(--border);
  }
  .seg {
    flex: 1;
    border-radius: 3px;
    background: var(--chart-tile, color-mix(in oklab, var(--text) 7.5%, transparent));
    position: relative;
  }
  .seg.delivered {
    background: var(--success);
  }
  .seg.progress {
    background: var(--accent);
  }
  .seg.added::before {
    content: "";
    position: absolute;
    left: 50%;
    top: -7px;
    width: 4px;
    height: 4px;
    margin-left: -2px;
    border-radius: 50%;
    background: var(--accent);
  }
  .meter {
    gap: 0;
    border-radius: 3px;
    overflow: hidden;
    background: var(--chart-tile, color-mix(in oklab, var(--text) 7.5%, transparent));
  }
  .fill {
    height: 100%;
    transition: width 480ms var(--ease-out-expo);
  }
  .fill.delivered {
    background: var(--success);
  }
  .fill.progress {
    background: var(--accent);
  }
  .caption {
    margin: 0;
    font-size: var(--text-body-sm);
    line-height: 1.4;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .caption b {
    color: var(--text);
    font-weight: 600;
  }
  .gate {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    padding-left: 1.5rem;
    border-left: 1px solid var(--border);
    min-height: 30px;
  }
  .gate-empty {
    align-self: center;
    white-space: nowrap;
  }
  .stamp {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.25rem;
    border-radius: 0.5rem;
    text-decoration: none;
    outline: none;
  }
  .stamp:focus-visible .box {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .stamp.optional {
    opacity: 0.7;
  }
  .box {
    width: 30px;
    height: 30px;
    border-radius: 0.375rem;
    display: grid;
    place-items: center;
    box-sizing: border-box;
  }
  .stamp.failed .box {
    background: var(--error-bg);
    color: var(--error);
    box-shadow: inset 0 0 0 1px color-mix(in oklab, var(--error) 45%, transparent);
  }
  .stamp.passed .box {
    background: var(--success-bg);
    color: var(--success);
  }
  .stamp.pending .box {
    border: 1.5px dashed var(--text-faint);
  }
  .id {
    font-family: var(--font-mono);
    font-size: var(--text-micro);
    line-height: 1;
    color: var(--text-faint);
  }
  .stamp.failed .id {
    color: var(--error);
    font-weight: 600;
  }
  @media (hover: hover) {
    .stamp:hover .id {
      color: var(--text);
    }
    .stamp.failed:hover .id {
      color: var(--error);
    }
  }
  @container (max-width: 420px) {
    .instrument {
      gap: 0 1rem;
    }
    .gate {
      padding-left: 1rem;
    }
    .box {
      width: 26px;
      height: 26px;
    }
  }
  @container (max-width: 300px) {
    .instrument {
      grid-template-columns: minmax(0, 1fr);
      gap: 1rem;
    }
    .gate {
      padding-left: 0;
      border-left: 0;
    }
  }
  .instrument.stacked {
    grid-template-columns: minmax(0, 1fr);
    gap: 1rem;
  }
  .instrument.stacked .gate {
    padding-left: 0;
    border-left: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .fill {
      transition: none;
    }
  }
</style>
