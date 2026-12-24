<script lang="ts">
  // The phone board's column strip: one label per column, the one on screen
  // underlined like every other set of section tabs. A tap scrolls the board
  // there. Showing and hiding columns is in View.
  import { statusLabel } from "./grouping";
  import { motionReduced } from "../theme";

  let {
    columns,
    current,
    onJump,
  }: {
    columns: { status: string; count: number }[];
    current: string | null;
    onJump: (status: string) => void;
  } = $props();

  let nav = $state<HTMLElement | null>(null);

  // The strip pans inside the toolbar, so bring the current label with it,
  // gliding like the board does. Its first position isn't a move.
  let placed = false;
  $effect(() => {
    const strip = nav?.closest<HTMLElement>("[data-board-columns]");
    const label = nav?.querySelector<HTMLElement>(`[data-column-tab="${current}"]`);
    if (!strip || !label) return;
    const box = label.getBoundingClientRect();
    const start = box.left - strip.getBoundingClientRect().left + strip.scrollLeft;
    strip.scrollTo({
      left: start - (strip.clientWidth - box.width) / 2,
      behavior: placed && !motionReduced() ? "smooth" : "instant",
    });
    placed = true;
  });
</script>

<nav bind:this={nav} class="flex items-center gap-1" aria-label="Board columns">
  {#each columns as { status, count } (status)}
    {@const on = status === current}
    <button
      class="relative h-11 px-1.5 flex items-center gap-1.5 whitespace-nowrap text-body-sm font-medium transition-colors
             after:absolute after:inset-x-1.5 after:bottom-0 after:h-0.5 after:rounded-full after:transition-colors
             {on
        ? 'text-[var(--text)] after:bg-[var(--accent)]'
        : 'text-[var(--text-muted)] after:bg-transparent'}"
      data-column-tab={status}
      aria-current={on ? "true" : undefined}
      onclick={() => onJump(status)}
    >
      {statusLabel(status)}
      <span class="text-caption font-normal tabular-nums text-[var(--text-muted)]">{count}</span>
    </button>
  {/each}
</nav>
