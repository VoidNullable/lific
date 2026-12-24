<script lang="ts">
  // Side-by-side columns compare discrete weeks, including zeroes. The
  // right column stacks cancellations above Done, keeping the total
  // consistent with Overview. The readout never covers another week.
  import { ChevronLeft, ChevronRight } from "lucide-svelte";
  import { countTicks, labelLayout } from "../agents/activity";
  import { count, flows, period, utcDay, weekEnd, type ChangeType, type Flow, type Week } from "./report";

  let { weeks, through, metric, onFlow }: {
    weeks: Week[];
    through: string;
    metric: "flow" | "changes" | ChangeType;
    onFlow: (kind: Flow, week: Week) => void;
  } = $props();

  const uid = $props.id();
  let width = $state(0);
  let height = $state(0);
  let rem = $state(16);
  let tickBounds = $state<DOMRectReadOnly>();
  const flow = $derived(metric === "flow");
  const values = $derived(weeks.map(w => metric === "flow" ? w.opened : w[metric]));
  const peak = $derived(Math.max(...values, ...(flow ? weeks.map(w => w.done + w.cancelled) : [])));
  const ticks = $derived(countTicks(peak, width < 420 ? 3 : 4));
  const ceiling = $derived(ticks.at(-1) ?? 1);
  const left = $derived(Math.max(18, (tickBounds?.width ?? 0) + 12));
  const plot = $derived(Math.max(0, width - left - 2));
  const floor = $derived(height - rem * 1.6);
  const slot = $derived(plot / weeks.length);
  const scale = $derived(Math.max(0, floor - rem * 0.7) / ceiling);
  const gap = $derived(Math.min(4, slot * 0.07));
  const bar = $derived(Math.min(2.05 * rem, slot * (flow ? 0.33 : 0.66)));
  const labels = $derived(labelLayout(weeks.length, left, slot, width, rem * 2.9, 9, width > 800 ? 12 : 7));
  const last = $derived(weeks.length - 1);
  let picked = $state<number | null>(null);
  const index = $derived(Math.min(picked ?? last, last));
  const week = $derived(weeks[index]);
  const caption = $derived(period(week.week_start, weekEnd(week.week_start, through)) + (index === last ? " so far" : ""));
  const valueText = $derived(flow
    ? `${caption}: ${week.opened} opened, ${week.done} done, ${week.cancelled} cancelled`
    : `${caption}: ${values[index]} changes`);

  function pick(event: PointerEvent) {
    if (!plot || (event.type === "pointermove" && event.pointerType !== "mouse" && !event.buttons)) return;
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
    picked = Math.max(0, Math.min(last, Math.floor((event.clientX - r.left) / slot)));
  }

  function step(delta: number) {
    picked = Math.max(0, Math.min(last, index + delta));
  }

  function keydown(event: KeyboardEvent) {
    switch (event.key) {
      case "ArrowLeft":
      case "ArrowDown": step(-1); break;
      case "ArrowRight":
      case "ArrowUp": step(1); break;
      case "Home": picked = 0; break;
      case "End":
      case "Escape": picked = last; break;
      default: return;
    }
    event.preventDefault();
  }
</script>

{#if peak > 0}
  <div class="plot" bind:clientWidth={width} bind:clientHeight={height} data-testid="insights-trend">
    <span class="ruler" bind:clientWidth={rem}></span>
    {#if width && height}
      <svg {width} {height} aria-hidden="true">
        <defs>
          <pattern id="{uid}-hatch" patternUnits="userSpaceOnUse" width="5" height="5">
            <rect width="5" height="5" fill="var(--bg-subtle)" />
            <path d="M-1,1 L1,-1 M0,5 L5,0 M4,6 L6,4" stroke="var(--text-muted)" stroke-width="1.6" />
          </pattern>
        </defs>
        <g bind:contentRect={tickBounds} transform="translate({left - 10}, 0)" text-anchor="end">
          {#each ticks as tick}
            <text y={floor - tick * scale + rem * 0.27}>{tick.toLocaleString()}</text>
          {/each}
        </g>
        {#each ticks as tick}
          {@const y = Math.round(floor - tick * scale) + 0.5}
          <path d="M{left},{y}H{width}" stroke="var(--border)" stroke-dasharray={tick ? "3 4" : undefined} />
        {/each}
        {#each weeks as w, i (w.week_start)}
          {@const x = left + (i + 0.5) * slot}
          {@const h = values[i] * scale}
          {@const right = x + gap / 2}
          {#if index === i}
            <rect x={x - slot / 2} y="0" width={slot} height={floor} rx={Math.min(slot / 4, 5)}
              fill="var(--text)" opacity="0.055" />
          {/if}
          <rect x={flow ? x - gap / 2 - bar : x - bar / 2} y={floor - h}
            width={bar} height={h} rx={Math.min(2.5, bar / 5, h / 4)} fill="var(--opened)" />
          {#if flow}
            <rect x={right} y={floor - w.done * scale} width={bar} height={w.done * scale}
              rx={w.cancelled ? 0 : Math.min(2.5, bar / 5, w.done * scale / 4)} fill="var(--finished)" />
            {#if w.cancelled}
              <rect x={right} y={floor - (w.done + w.cancelled) * scale}
                width={bar} height={w.cancelled * scale} fill="url(#{uid}-hatch)" />
            {/if}
          {/if}
        {/each}
        {#each labels as label}
          <text text-anchor="middle" x={Math.max(rem * 1.45, label.x)} y={height - 3}
            class:chosen={index === label.index}>{utcDay(weeks[label.index].week_start)}</text>
        {/each}
      </svg>
      <div class="scrub" role="slider" tabindex="0" aria-label="Week" aria-valuemin={1}
        aria-valuemax={weeks.length} aria-valuenow={index + 1} aria-valuetext={valueText}
        style="left: {left}px; width: {plot}px; height: {floor}px"
        onpointerdown={pick} onpointermove={pick} onkeydown={keydown}></div>
    {/if}
  </div>
  <div class="readout" data-testid="insight-week">
    <div class="stepper">
      <button class="ir-icon" aria-label="Previous week" disabled={index === 0} onclick={() => step(-1)}>
        <ChevronLeft size={16} />
      </button>
      <span>{caption}</span>
      <button class="ir-icon" aria-label="Next week" disabled={index === last} onclick={() => step(1)}>
        <ChevronRight size={16} />
      </button>
    </div>
    {#if flow}
      <div class="week-values">
        {#each flows as key}
          <button disabled={!week[key]} onclick={() => onFlow(key, week)}
            aria-label="Show {week[key]} {key} for {caption}">
            <strong>{week[key].toLocaleString()}</strong> {key}
          </button>
        {/each}
      </div>
    {:else}
      <span>{count(values[index], "change")}</span>
    {/if}
  </div>
{:else}
  <p class="quiet">{flow ? "No recorded openings or closures in this period." : "No recorded changes in this period."}</p>
{/if}

<style>
  .plot { position: relative; height: clamp(9rem, 21cqi, 14rem); margin-block: 0.85rem 0.55rem; user-select: none; }
  .ruler { position: absolute; width: 1rem; visibility: hidden; }
  svg { display: block; max-width: 100%; overflow: visible; }
  text { font-size: var(--text-caption); fill: var(--text-faint); font-variant-numeric: tabular-nums; }
  text.chosen { font-weight: 600; fill: var(--text); }
  .scrub { position: absolute; top: 0; cursor: crosshair; touch-action: pan-y; border-radius: 0.3rem; }
  .scrub:focus-visible { outline: 2px solid var(--accent); }
  .readout, .stepper, .week-values { display: flex; align-items: center; }
  .readout {
    justify-content: space-between;
    gap: 0.25rem 1rem;
    flex-wrap: wrap;
    color: var(--text-muted);
    font-size: var(--text-body-sm);
    font-variant-numeric: tabular-nums;
  }
  .stepper { margin-left: -0.4rem; color: var(--text); font-weight: 500; }
  .stepper span { text-align: center; min-width: 10rem; }
  .week-values { gap: 1.25rem; }
  .week-values button { padding: 0.55rem 0; }
  strong { font-weight: 600; color: var(--text); }
  .week-values button:disabled { opacity: 0.74; cursor: default; }
  .quiet { font-size: var(--text-body); color: var(--text-muted); margin-top: 1rem; }
  @media (hover: hover) { .week-values button:enabled:hover { text-decoration: underline; text-underline-offset: 3px; } }
  @container (width < 39rem) {
    .plot { margin-block: 0.4rem 0.2rem; }
    .readout { justify-content: center; gap: 0; }
    .stepper { width: 100%; justify-content: space-between; margin: 0; }
    .week-values { width: 100%; font-size: var(--text-caption); justify-content: space-between; gap: 0.25rem; }
  }
</style>
