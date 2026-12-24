<script lang="ts">
  // A section of the Feature page. The heading follows the detail family
  // (the Comments heading on Issue and Page detail), not the dashboard's
  // larger h2: a Feature is Issue Detail's sibling. The quiet action sits on
  // the heading's baseline at the right.
  import type { Snippet } from "svelte";

  let {
    title,
    count,
    id,
    action,
    children,
  }: {
    title: string;
    count?: number;
    id: string;
    action?: Snippet;
    children: Snippet;
  } = $props();
</script>

<section class="feature-section" aria-labelledby={id}>
  <header class="head">
    <h2 {id} class="title">{title}</h2>
    {#if count !== undefined && count > 0}
      <span class="count tabular-nums">{count}</span>
    {/if}
    {#if action}
      <div class="ml-auto shrink-0 flex items-center gap-3">{@render action()}</div>
    {/if}
  </header>
  {@render children()}
</section>

<style>
  .feature-section {
    margin-top: 2.5rem;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 0.625rem;
    margin-bottom: 0.875rem;
  }
  .title {
    font-family: var(--font-display);
    font-size: 1.0625rem;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--text);
    margin: 0;
  }
  .count {
    align-self: center;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 1.375rem;
    height: 1.375rem;
    padding: 0 0.4375rem;
    border-radius: 999px;
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-size: var(--text-micro);
    font-weight: 600;
  }
</style>
