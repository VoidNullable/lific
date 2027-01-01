<script lang="ts">
  // How many issues a project has open. Tinted when at least one of them is
  // active; nothing at all when none are open.
  import { openCountOf, openCountsLoaded } from "./openCounts.svelte";

  let { projectId, corner = false, fallbackOpen }: {
    projectId: number;
    /** Sit on the top right corner of an icon, where there is no name. */
    corner?: boolean;
    /** Open total from the parent's own snapshot, used before the shared store
     *  has loaded for the current session. */
    fallbackOpen?: number;
  } = $props();

  const count = $derived.by(() => {
    const live = openCountOf(projectId);
    if (live) return live;
    if (!openCountsLoaded() && fallbackOpen && fallbackOpen > 0) {
      return { project_id: projectId, open: fallbackOpen, active: 0 };
    }
    return null;
  });
  const label = $derived(
    count ? `${count.open} open${count.active > 0 ? `, ${count.active} active` : ""}` : "",
  );
</script>

{#if count}
  <span class="open-chip" class:corner data-open-count={count.open} data-active={count.active > 0 || undefined}
    title={corner ? undefined : label}>
    <span aria-hidden="true">{count.open}</span><span class="sr-only">, {label}</span>
  </span>
{/if}

<style>
  /* Positioned, so the hidden label scrolls with its row. */
  .open-chip {
    position: relative;
    flex: none;
    min-width: 1.25rem;
    padding: 0.1875rem 0.375rem;
    border-radius: 999px;
    background: color-mix(in oklab, var(--text) 9%, transparent);
    color: var(--text-muted);
    text-align: center;
    font-family: var(--font-sans, inherit);
    font-size: var(--text-micro);
    font-weight: 500;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .open-chip[data-active] {
    background: var(--accent);
    color: var(--accent-text);
  }
  .corner {
    position: absolute;
    top: -0.0625rem;
    right: -0.1875rem;
    min-width: 1rem;
    padding: 0.125rem 0.25rem;
    font-size: 0.625rem;
    box-shadow: 0 0 0 2px var(--bg-subtle);
    pointer-events: none;
  }
  /* Opaque on an icon, so the artwork never shows through the number. */
  .corner:not([data-active]) {
    background: color-mix(in oklab, var(--text) 16%, var(--bg-subtle));
    color: var(--text);
  }
</style>
