<script lang="ts">
  // LIF-543: agent actions per bucket, stacked Read / Edit / Create / Close.
  // Drawn in pixel coordinates against the measured width, so the plot keeps
  // a fixed height at any width and its text never scales with it. A
  // positioned-div overlay (one invisible column per bucket) handles hover.

  import type { AgentActivityBucket, AgentWindow } from "../api";
  import {
    SERIES,
    WINDOW_PHRASE,
    bucketLabel,
    bucketRange,
    countTicks,
    labelLayout,
    totalOf,
  } from "./activity";

  let {
    buckets,
    win,
    bucketSeconds,
  }: {
    buckets: AgentActivityBucket[];
    win: AgentWindow;
    bucketSeconds: number;
  } = $props();

  const H = 236;
  const TICK_GAP = 10;
  const PAD_R = 4;
  const PAD_T = 8;
  const PAD_B = 28;
  const plotH = H - PAD_T - PAD_B;
  const LABEL_GAP = 8;

  let width = $state(720);
  // Measure the right-aligned labels together so the widest count fits, even after a font swap.
  let tickBounds = $state<DOMRectReadOnly>();
  let padL = $derived(Math.max(34, Math.ceil(tickBounds?.width ?? 0) + TICK_GAP + 2));
  let plotW = $derived(Math.max(0, width - padL - PAD_R));

  let n = $derived(buckets.length);
  let totals = $derived(buckets.map((b) => totalOf(b)));
  let domainMax = $derived(Math.max(0, ...totals));
  let ticks = $derived(countTicks(domainMax));
  let axisMax = $derived(ticks[ticks.length - 1] || 1);
  let quiet = $derived(domainMax === 0);

  let slot = $derived(n > 0 ? plotW / n : plotW);
  let barW = $derived(Math.max(4, Math.min(72, slot * 0.72)));

  function slotCenter(i: number): number {
    return padL + slot * i + slot / 2;
  }
  function yAt(v: number): number {
    return PAD_T + plotH - (v / axisMax) * plotH;
  }

  /** Stacked segments for one bucket, bottom up, zero-height ones dropped. */
  function segments(b: AgentActivityBucket) {
    let acc = 0;
    const out: { key: string; color: string; y: number; h: number; top: boolean }[] = [];
    for (const s of SERIES) {
      const v = b[s.key];
      if (v <= 0) continue;
      const y0 = yAt(acc);
      acc += v;
      const y1 = yAt(acc);
      out.push({ key: s.key, color: s.color, y: y1, h: y0 - y1, top: false });
    }
    if (out.length) out[out.length - 1].top = true;
    return out;
  }

  // Axis text is sized in rem so it follows the app's font scale; 13px at
  // the default 16px root.
  const fontPx =
    (typeof document === "undefined"
      ? 16
      : parseFloat(getComputedStyle(document.documentElement).fontSize) || 16) * 0.8125;

  // The widest label: a weekday ("Wed") or a time ("00:00"), 28 and 38px at 13px.
  let labelW = $derived(((win === "7d" ? 28 : 38) * fontPx) / 13);
  let labels = $derived(
    new Map(labelLayout(n, padL, slot, width, labelW, LABEL_GAP, win === "24h" ? 8 : 12).map((l) => [l.index, l.x])),
  );
  let hover = $state<number | null>(null);
  let tipW = $state(160);

  /** Beside the bar when the card fits there, else centred and clamped. */
  let tipLeft = $derived.by(() => {
    if (hover === null) return 0;
    const x = slotCenter(hover);
    const right = x + barW / 2 + 8;
    const left = x - barW / 2 - 8 - tipW;
    if (x <= width * 0.7 && right + tipW <= width) return right;
    if (left >= 0) return left;
    if (right + tipW <= width) return right;
    return Math.max(0, Math.min(width - tipW, x - tipW / 2));
  });

  function pick(e: PointerEvent) {
    if (n === 0) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    hover = Math.min(n - 1, Math.max(0, Math.floor((e.clientX - r.left) / (slot || 1))));
  }

  function leave(e: PointerEvent) {
    // A touch lifts straight after the tap; keep its card until the next one.
    if (e.pointerType === "mouse") hover = null;
  }

  function onKey(e: KeyboardEvent) {
    if (n === 0) return;
    const last = n - 1;
    let next: number | null = null;
    if (e.key === "ArrowRight") next = hover === null ? last : Math.min(last, hover + 1);
    else if (e.key === "ArrowLeft") next = hover === null ? last : Math.max(0, hover - 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = last;
    else if (e.key === "Escape" && hover !== null) hover = null;
    else return;
    e.preventDefault();
    if (next !== null) hover = next;
  }

  let summary = $derived(
    `Agent actions per ${win === "7d" ? "day" : win === "24h" ? "hour" : "5 minutes"}, ` +
      SERIES.map((s) => `${buckets.reduce((sum, b) => sum + b[s.key], 0)} ${s.label.toLowerCase()}`).join(", "),
  );
</script>

<div class="flex flex-wrap items-center gap-x-5 gap-y-1 mb-4">
  {#each SERIES as s (s.key)}
    <span class="flex items-center gap-2 text-[0.9rem] text-[var(--aa-text-2)]">
      <span class="size-3 rounded-[3px] shrink-0" style="background: {s.color}"></span>
      {s.label}
    </span>
  {/each}
</div>

<div class="relative select-none" bind:clientWidth={width} style="height: {H}px">
  <svg width={width} height={H} class="block" role="img" aria-label={summary}>
    <!-- A quiet window has no scale to read: only the baseline is drawn, so
         the message never sits on top of gridlines. -->
    {#each quiet ? [0] : ticks as t (t)}
      <line
        x1={padL}
        x2={width - PAD_R}
        y1={yAt(t) + 0.5}
        y2={yAt(t) + 0.5}
        stroke={t === 0 ? "var(--aa-axis)" : "var(--aa-grid)"}
        stroke-width="1"
      />
    {/each}
    <g bind:contentRect={tickBounds} transform="translate({padL - TICK_GAP}, 0)" text-anchor="end" fill="var(--aa-text-2)" style="font-size: {fontPx}px">
      {#each quiet ? [0] : ticks as t (t)}
        <text y={yAt(t) + fontPx * 0.3}>{t}</text>
      {/each}
    </g>

    <line x1={padL + 0.5} x2={padL + 0.5} y1={PAD_T} y2={PAD_T + plotH} stroke="var(--aa-axis)" stroke-width="1" />

    {#each buckets as b, i (b.start)}
      {#if labels.has(i)}
        <text x={labels.get(i)} y={H - 6} text-anchor="middle" fill="var(--aa-text-2)" style="font-size: {fontPx}px">
          {bucketLabel(b.start, win)}
        </text>
      {/if}
    {/each}

    {#if !quiet}
      {#if hover !== null}
        <rect
          x={padL + slot * hover + 1}
          y={PAD_T}
          width={Math.max(0, slot - 2)}
          height={plotH}
          rx="4"
          fill="var(--aa-hover)"
        />
      {/if}
      {#each buckets as b, i (b.start)}
        <g opacity={hover === null || hover === i ? 1 : 0.5}>
          {#each segments(b) as seg (seg.key)}
            <rect
              x={slotCenter(i) - barW / 2}
              y={seg.y}
              width={barW}
              height={Math.max(0, seg.h)}
              rx="0"
              fill={seg.color}
            />
          {/each}
        </g>
      {/each}
    {/if}
  </svg>

  {#if quiet}
    <div
      class="absolute flex items-center justify-center pointer-events-none"
      style="left: {padL}px; right: {PAD_R}px; top: {PAD_T}px; height: {plotH}px;"
    >
      <p class="px-4 text-center text-[0.9rem] text-[var(--aa-text-2)]">No agent activity in {WINDOW_PHRASE[win]}.</p>
    </div>
  {:else}
    <!-- One strip over the plot: pointer and touch pick a bucket, arrow
         keys step through buckets when it has focus. -->
    <div
      class="chart-strip absolute rounded-md"
      style="left: {padL}px; width: {plotW}px; top: 0; height: {PAD_T + plotH}px;"
      role="slider"
      tabindex="0"
      aria-label="Time bucket"
      aria-valuemin={1}
      aria-valuemax={n}
      aria-valuenow={hover === null ? n : hover + 1}
      aria-valuetext={hover === null || !buckets[hover]
        ? "Use the arrow keys to read each bucket"
        : `${bucketRange(buckets[hover].start, win, bucketSeconds, hover === n - 1)}: ` +
          SERIES.map((s) => `${buckets[hover!][s.key]} ${s.label.toLowerCase()}`).join(", ")}
      onpointermove={pick}
      onpointerdown={pick}
      onpointerleave={leave}
      onkeydown={onKey}
      onblur={() => (hover = null)}
    ></div>

    {#if hover !== null && buckets[hover]}
      {@const b = buckets[hover]}
      <div
        bind:clientWidth={tipW}
        class="absolute z-10 pointer-events-none px-3 py-2 rounded-lg whitespace-nowrap
               bg-[var(--aa-pop)] border border-[var(--aa-line)] shadow-[0_8px_24px_rgba(0,0,0,0.28)]"
        style="top: 0; left: {tipLeft}px"
        aria-hidden="true"
      >
        <p class="text-[0.8rem] font-medium text-[var(--aa-text)] mb-1">
          {bucketRange(b.start, win, bucketSeconds, hover === n - 1)}
        </p>
        {#each [...SERIES].reverse() as s (s.key)}
          <p class="flex items-center gap-2 text-[0.8rem] text-[var(--aa-text-2)] m-0 leading-6">
            <span class="size-2.5 rounded-[2px] shrink-0" style="background: {s.color}"></span>
            {s.label}
            <span class="ml-auto pl-6 tabular-nums text-[var(--aa-text)]">{b[s.key]}</span>
          </p>
        {/each}
        <p class="flex items-center gap-2 text-[0.8rem] text-[var(--aa-text-2)] m-0 mt-1 pt-1 border-t border-[var(--aa-line)] leading-6">
          Total
          <span class="ml-auto pl-6 tabular-nums font-semibold text-[var(--aa-text)]">{totals[hover]}</span>
        </p>
      </div>
    {/if}
  {/if}
</div>

<style>
  .chart-strip {
    cursor: default;
    touch-action: pan-y;
  }
  .chart-strip:focus-visible {
    outline: 2px solid var(--aa-primary);
    outline-offset: 2px;
  }
</style>
