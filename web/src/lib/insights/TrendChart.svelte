<script lang="ts">
  // LIF-240 — hero chart: issues created vs closed per week. Hand-rolled
  // SVG (no chart library) using a monotone cubic (see ./curve.ts), so a
  // quiet run of weeks stays on the baseline. Drawn in pixel coordinates
  // against the measured width: the plot keeps a fixed height and its text
  // follows the app's type scale instead of shrinking with a narrow column.
  // One overlay strip takes pointer, touch and arrow keys to pick a week;
  // its card is clamped inside the chart.

  import type { WeekPoint } from "../api";
  import { countTicks } from "../agents/activity";
  import { smoothPath, smoothAreaPath, type Point } from "./curve";

  let { created, closed }: { created: WeekPoint[]; closed: WeekPoint[] } = $props();

  const TICK_GAP = 8;
  const PAD_R = 6;
  const PAD_T = 10;
  const LABEL_GAP = 12;

  // Text is sized in rem so the axis follows the app's font scale.
  const rem = typeof document === "undefined"
    ? 16
    : parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
  const fontPx = rem * 0.75;
  // Widest week label ("Sep 28") at the axis size, plus a little slack.
  const labelW = fontPx * 3.6;

  let width = $state(640);
  let H = $derived(width < 440 ? 190 : 230);
  let padB = $derived(Math.ceil(fontPx + 14));
  let plotH = $derived(H - PAD_T - padB);

  // Measure the right-aligned tick labels so the widest count always fits.
  let tickBounds = $state<DOMRectReadOnly>();
  let padL = $derived(Math.max(20, Math.ceil(tickBounds?.width ?? 0) + TICK_GAP + 2));
  let plotW = $derived(Math.max(0, width - padL - PAD_R));

  let n = $derived(created.length);
  let step = $derived(n > 1 ? plotW / (n - 1) : 0);

  let domainMax = $derived(
    Math.max(0, ...created.map((p) => p.count), ...closed.map((p) => p.count)),
  );
  let ticks = $derived(countTicks(domainMax));
  let axisMax = $derived(ticks[ticks.length - 1] || 1);

  function xAt(i: number): number {
    return n <= 1 ? padL + plotW / 2 : padL + step * i;
  }
  function yAt(v: number): number {
    return PAD_T + plotH - (v / axisMax) * plotH;
  }

  let createdPts = $derived<Point[]>(created.map((p, i) => ({ x: xAt(i), y: yAt(p.count) })));
  let closedPts = $derived<Point[]>(closed.map((p, i) => ({ x: xAt(i), y: yAt(p.count) })));

  let createdLine = $derived(smoothPath(createdPts));
  let closedLine = $derived(smoothPath(closedPts));
  let createdArea = $derived(smoothAreaPath(createdPts, PAD_T + plotH));
  let closedArea = $derived(smoothAreaPath(closedPts, PAD_T + plotH));

  function weekLabel(iso: string): string {
    if (!iso) return "";
    const d = new Date(`${iso}T00:00:00Z`);
    return d.toLocaleDateString("en-US", { month: "short", day: "numeric", timeZone: "UTC" });
  }

  /** Label x for week i, kept wholly inside the chart. */
  function labelX(i: number): number {
    return Math.min(width - labelW / 2, Math.max(labelW / 2, xAt(i)));
  }

  // Count back from the newest week with the smallest stride that keeps a
  // gap between labels (the newest one is clamped in from the right edge),
  // showing at most six.
  let xLabelIndices = $derived.by(() => {
    if (n <= 1) return n === 1 ? [0] : [];
    const room = labelW + LABEL_GAP;
    const fits = (stride: number) =>
      stride >= n || (labelX(n - 1) - labelX(n - 1 - stride) >= room && step * stride >= room);
    let stride = Math.max(1, Math.ceil(n / 6));
    while (stride < n && !fits(stride)) stride++;
    const out: number[] = [];
    for (let i = n - 1; i >= 0; i -= stride) out.unshift(i);
    // The oldest label can collide with the left edge clamp; drop it then.
    if (out.length > 1 && labelX(out[1]) - labelX(out[0]) < room) out.shift();
    return out;
  });

  let hoverIndex = $state<number | null>(null);
  let tipW = $state(120);

  let hasAnyData = $derived(domainMax > 0);

  let summary = $derived(
    `Issues created and closed per week over ${n} weeks: ` +
      `${created.reduce((sum, p) => sum + p.count, 0)} created, ` +
      `${closed.reduce((sum, p) => sum + p.count, 0)} closed`,
  );

  // The strip reaches half a week past the first and last points, but never
  // past the chart, so it cannot widen the page.
  let stripL = $derived(Math.max(0, padL - step / 2));
  let stripR = $derived(Math.min(width, padL + plotW + step / 2));

  function pick(e: PointerEvent) {
    if (n <= 1) {
      hoverIndex = 0;
      return;
    }
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const i = Math.round((e.clientX - r.left + stripL - padL) / step);
    hoverIndex = Math.min(n - 1, Math.max(0, i));
  }

  function leave(e: PointerEvent) {
    // A touch lifts straight after the tap; keep its card until the next one.
    if (e.pointerType === "mouse") hoverIndex = null;
  }

  function onKey(e: KeyboardEvent) {
    if (n === 0) return;
    const last = n - 1;
    let next: number | null = null;
    if (e.key === "ArrowRight") next = hoverIndex === null ? last : Math.min(last, hoverIndex + 1);
    else if (e.key === "ArrowLeft") next = hoverIndex === null ? last : Math.max(0, hoverIndex - 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = last;
    else if (e.key === "Escape" && hoverIndex !== null) hoverIndex = null;
    else return;
    e.preventDefault();
    if (next !== null) hoverIndex = next;
  }

  let tipLeft = $derived(
    hoverIndex === null ? 0 : Math.max(0, Math.min(width - tipW, xAt(hoverIndex) - tipW / 2)),
  );
</script>

<div class="relative select-none" bind:clientWidth={width} style="height: {H}px">
  <svg {width} height={H} class="block" role="img" aria-label={summary}>
    <!-- gridlines + y labels -->
    {#each ticks as t (t)}
      <line
        x1={padL}
        x2={width - PAD_R}
        y1={yAt(t) + 0.5}
        y2={yAt(t) + 0.5}
        stroke="var(--border)"
        stroke-width="1"
        stroke-dasharray={t === 0 ? undefined : "2 3"}
      />
    {/each}
    <g
      bind:contentRect={tickBounds}
      transform="translate({padL - TICK_GAP}, 0)"
      text-anchor="end"
      class="fill-[var(--text-faint)]"
      style="font-size: {fontPx}px"
    >
      {#each ticks as t (t)}
        <text y={yAt(t) + fontPx * 0.35}>{t}</text>
      {/each}
    </g>

    <!-- x labels -->
    {#each xLabelIndices as i (i)}
      <text
        x={labelX(i)}
        y={H - 6}
        text-anchor="middle"
        class="fill-[var(--text-faint)]"
        style="font-size: {fontPx}px"
      >
        {weekLabel(created[i]?.week_start ?? "")}
      </text>
    {/each}

    {#if hasAnyData}
      <!-- areas -->
      <path d={createdArea} fill="var(--accent)" opacity="0.10" />
      <path d={closedArea} fill="var(--success)" opacity="0.10" />

      <!-- lines -->
      <path d={createdLine} fill="none" stroke="var(--accent)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
      <path d={closedLine} fill="none" stroke="var(--success)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />

      {#if hoverIndex !== null}
        <line
          x1={xAt(hoverIndex)}
          x2={xAt(hoverIndex)}
          y1={PAD_T}
          y2={PAD_T + plotH}
          stroke="var(--text-faint)"
          stroke-width="1"
          stroke-dasharray="2 3"
        />
      {/if}

      <!-- dots -->
      {#each createdPts as p, i (`c${i}`)}
        <circle cx={p.x} cy={p.y} r={hoverIndex === i ? 3.5 : n > 26 ? 1.5 : 2} fill="var(--accent)" />
      {/each}
      {#each closedPts as p, i (`d${i}`)}
        <circle cx={p.x} cy={p.y} r={hoverIndex === i ? 3.5 : n > 26 ? 1.5 : 2} fill="var(--success)" />
      {/each}
    {/if}
  </svg>

  {#if hasAnyData}
    <!-- One strip over the plot: pointer and touch pick the nearest week,
         arrow keys step through weeks when it has focus. -->
    <div
      class="chart-strip absolute rounded-md"
      style="left: {stripL}px; width: {stripR - stripL}px; top: 0; height: {PAD_T + plotH}px;"
      role="slider"
      tabindex="0"
      aria-label="Week"
      aria-valuemin={1}
      aria-valuemax={n}
      aria-valuenow={hoverIndex === null ? n : hoverIndex + 1}
      aria-valuetext={hoverIndex === null
        ? "Use the arrow keys to read each week"
        : `Week of ${weekLabel(created[hoverIndex].week_start)}: ${created[hoverIndex].count} created, ${closed[hoverIndex]?.count ?? 0} closed`}
      onpointermove={pick}
      onpointerdown={pick}
      onpointerleave={leave}
      onkeydown={onKey}
      onblur={() => (hoverIndex = null)}
    ></div>

    {#if hoverIndex !== null}
      {@const pt = created[hoverIndex]}
      {@const cpt = closed[hoverIndex]}
      <div
        bind:clientWidth={tipW}
        class="absolute z-10 pointer-events-none px-2.5 py-1.5 rounded-md
               bg-[var(--surface)] border border-[var(--border)]
               shadow-[0_4px_12px_rgba(0,0,0,0.18)] whitespace-nowrap"
        style="left: {tipLeft}px; top: 2px;"
        aria-hidden="true"
      >
        <p class="text-caption font-medium text-[var(--text)] mb-0.5">Week of {weekLabel(pt.week_start)}</p>
        <p class="text-micro text-[var(--accent)] m-0">
          Created <span class="tabular-nums font-semibold">{pt.count}</span>
        </p>
        <p class="text-micro text-[var(--success)] m-0">
          Closed <span class="tabular-nums font-semibold">{cpt?.count ?? 0}</span>
        </p>
      </div>
    {/if}
  {/if}
</div>

<!-- legend -->
<div class="flex flex-wrap items-center gap-x-4 gap-y-1 mt-1 px-1">
  <span class="flex items-center gap-1.5 text-caption text-[var(--text-muted)]">
    <span class="size-2 rounded-full shrink-0" style="background: var(--accent)"></span>
    Created
  </span>
  <span class="flex items-center gap-1.5 text-caption text-[var(--text-muted)]">
    <span class="size-2 rounded-full shrink-0" style="background: var(--success)"></span>
    Closed
  </span>
</div>

<style>
  .chart-strip {
    cursor: crosshair;
    touch-action: pan-y;
  }
  .chart-strip:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
