<script lang="ts">
  // LIF-193: shared error surface. Deliberately NOT the centered vertical
  // stack used by empty states — here the copy sits left and the "Oops"
  // mascot bolts off toward the right edge (tilted + bleeding past the
  // frame), so an error reads as "Lizzy ran off with it" rather than a calm
  // empty room. No animation: the artwork already implies the motion, so a
  // static tilt + exit does the work.
  //
  // IMPORTANT (no server-state leak): callers choose `message`. Use the
  // backend's deliberate API error strings for expected failures; for
  // UNEXPECTED exceptions (error boundary) pass generic copy, never raw
  // Error/stack text.
  //
  // The layout follows the room this surface has, not the window, because it
  // also renders inside panels. With room for both, she runs off beside the
  // copy; without it, she takes her own row below. Either way the copy and
  // its buttons are never on top of her.
  import Mascot from "./Mascot.svelte";

  let {
    title,
    message = "",
    scale = 0.42,
    children,
  }: {
    title: string;
    message?: string;
    scale?: number;
    /** Action buttons (e.g. Home / Reload). */
    children?: import("svelte").Snippet;
  } = $props();

  // She only runs off an edge that is really there. In a padded column the
  // frame ends short of the page, and cutting her there would leave a blunt
  // tail in the middle of the screen, so she stays whole.
  let frame = $state<HTMLElement>();
  let atEdge = $state(true);
  $effect(() => {
    if (!frame) return;
    const el = frame;
    const page = el.closest("main") ?? document.documentElement;
    const observer = new ResizeObserver(measure);
    function measure() {
      const edge = page.getBoundingClientRect().left + page.clientWidth;
      atEdge = el.getBoundingClientRect().right >= edge - 1;
    }
    measure();
    observer.observe(el);
    observer.observe(page);
    return () => observer.disconnect();
  });
</script>

<!-- w-full + grow so the surface fills its parent even inside a flex *row*
     (e.g. the board's column track), where a default flex child would shrink
     to content width and pin left, leaving dead space on the right. The
     frame clips without becoming a scroller, so it grows with its content. -->
<div class="@container w-full grow shrink-0 min-h-full flex flex-col">
  <div
    bind:this={frame}
    data-error-state
    class="relative grow shrink-0 min-h-[max(55vh,17rem)] overflow-clip flex flex-col justify-center
           @[800px]:flex-row @[800px]:items-center @[800px]:justify-start"
  >
    <div class="w-full max-w-[440px] pl-8 @[480px]:pl-14 pr-6 pt-12 @[800px]:pb-12">
      <p class="font-display text-title tracking-tight text-[var(--text)] leading-tight [overflow-wrap:anywhere]">
        {title}
      </p>
      {#if message}
        <p class="text-body text-[var(--text-muted)] leading-relaxed mt-2 max-w-[42ch] [overflow-wrap:anywhere]">
          {message}
        </p>
      {/if}
      {#if children}
        <div class="flex flex-wrap items-center gap-2 mt-5">{@render children()}</div>
      {/if}
    </div>

    <!-- Lizzy bolting for the exit: low-right, tilted into the run, and
         translated so she's already half off the frame. The margins leave
         room for the tilt's corners, and a narrow panel shrinks her. -->
    <div
      aria-hidden="true"
      data-error-mascot
      class="pointer-events-none self-end max-w-[82cqi] aspect-[762/467] mt-10 mb-8 rotate-[7deg]
             {atEdge ? 'translate-x-[18%]' : '-translate-x-3'}
             @[800px]:m-0 @[800px]:absolute @[800px]:right-0 @[800px]:bottom-[14%]"
      style="width: {762 * scale}px"
    >
      <Mascot src="/LizzyOops.png" nativeW={762} nativeH={467} {scale} class="!size-full" />
    </div>
  </div>
</div>
