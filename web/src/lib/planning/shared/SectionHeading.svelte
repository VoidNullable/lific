<script lang="ts">
  // A dashboard section heading, exactly as Home and Agent Activity draw
  // theirs: h2, count pill, one muted note line, and an optional quiet
  // action aligned to the title's baseline on the right (`Add work`,
  // `Link a plan`). Shared so the Milestone page and both indexes cannot
  // drift from each other or from Home.
  import type { Snippet } from "svelte";

  let {
    title,
    count,
    note,
    id,
    action,
  }: {
    title: string;
    count?: number;
    note?: string;
    /** For `aria-labelledby` on the section. */
    id?: string;
    action?: Snippet;
  } = $props();
</script>

<div class="mb-4">
  <div class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2">
    <h2 {id} class="flex items-center gap-2.5 text-[1.35rem] font-semibold tracking-tight leading-tight text-[var(--text)] min-w-0">
      <span class="min-w-0 wrap-anywhere">{title}</span>
      {#if count !== undefined}
        <span
          class="text-[0.8rem] font-medium tabular-nums text-[var(--text)]
                 bg-[var(--chart-tile,color-mix(in_oklab,var(--text)_7.5%,transparent))]
                 min-w-6 h-6 px-2 rounded-full inline-flex items-center justify-center shrink-0"
        >
          {count}
        </span>
      {/if}
    </h2>
    {#if action}
      <div class="flex max-w-full flex-wrap items-center gap-3">{@render action()}</div>
    {/if}
  </div>
  {#if note}
    <p class="text-[0.95rem] text-[var(--text-muted)] mt-1">{note}</p>
  {/if}
</div>
