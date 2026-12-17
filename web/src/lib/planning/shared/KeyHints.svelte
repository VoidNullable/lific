<script lang="ts">
  // The keyboard hint line under a Features or Milestones index, in the
  // Inbox hint bar's key style. Hidden on touch screens and narrow windows,
  // where the keys do nothing.
  let { hints }: { hints: { keys: string[]; label: string }[] } = $props();
</script>

<p class="hints hidden md:[@media(hover:hover)]:flex flex-wrap items-center gap-x-4 gap-y-1 pt-4 text-micro text-[var(--text-faint)]">
  {#each hints as hint (hint.label)}
    <span>{#each hint.keys as key (key)}<kbd>{key}</kbd>{/each}{hint.label}</span>
  {/each}
</p>

<style>
  kbd {
    display: inline-grid;
    place-items: center;
    min-width: 1.15rem;
    height: 1.15rem;
    padding: 0 0.3rem;
    margin-right: 0.3rem;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.625rem;
    line-height: 1;
  }
  kbd + kbd {
    margin-left: -0.15rem;
  }
</style>
