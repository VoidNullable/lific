<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { ListTree } from "lucide-svelte";
  import { outlineOf, tableOfContents } from "../detail/outline";
  import type EditableMarkdown from "../EditableMarkdown.svelte";

  let { body, editor, scroller, compact }: {
    body: string;
    editor: EditableMarkdown | null;
    scroller: HTMLElement | null;
    compact: boolean;
  } = $props();

  const headings = $derived(tableOfContents(outlineOf(body), 2));
  const topLevel = $derived(headings.reduce((top, h) => Math.min(top, h.level), 6));
  let active = $state(0);
  let pending = $state<number | null>(null);
  let open = $state(false);
  let nav = $state<HTMLElement>();
  let trigger = $state<HTMLButtonElement>();
  let reset: ReturnType<typeof setTimeout> | undefined;

  // The marks are a miniature scroll position indicator. The expanded
  // outline always includes every heading, even on very long documents.
  const marks = $derived(Math.min(20, headings.length));
  const currentMark = $derived(Math.floor(active * marks / Math.max(1, headings.length)));

  $effect(() => {
    const el = scroller;
    const items = headings;
    const view = editor;
    if (!el || !items.length || !view) return;
    let frame = 0;
    const measure = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        const limit = el.getBoundingClientRect().top + 96;
        const tops = view.headingTops();
        const current = items.findLastIndex((h) => tops[h.index] <= limit);
        active = Math.max(0, current);
      });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    el.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => {
      el.removeEventListener("scroll", measure);
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  });

  // A click can beat the lazy editor import. Reading the editor handle
  // here repeats the measurement when its lines become available.
  $effect(() => {
    if (pending === null || !scroller) return;
    const y = editor?.headingTops()[pending];
    if (y === undefined) return;
    const offset = y - scroller.getBoundingClientRect().top - 24;
    scroller.scrollBy({ top: offset, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
    pending = null;
  });

  function close(restore = false) {
    clearTimeout(reset);
    open = false;
    if (restore) trigger?.focus({ preventScroll: true });
  }

  function leave(event: PointerEvent) {
    if (compact || event.pointerType !== "mouse" || nav?.contains(document.activeElement)) return;
    reset = setTimeout(() => close(), 180);
  }

  function outside(event: Event) {
    if (!nav?.contains(event.target as Node)) close();
  }
  // Only while open, for the reason in PageBar.
  $effect(() => {
    if (!open) return;
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("focusin", outside);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("focusin", outside);
    };
  });

  function escape(event: KeyboardEvent) {
    if (!open || event.defaultPrevented || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close(true);
  }

  async function toggle(event: MouseEvent) {
    clearTimeout(reset);
    // Hover may already have opened the menu on the way to the trigger.
    if (open && (compact || !matchMedia("(hover: hover)").matches)) return close();
    open = true;
    await tick();
    const current = nav?.querySelector<HTMLElement>('[aria-current="location"]');
    current?.scrollIntoView({ block: "nearest" });
    if (event.detail === 0) current?.focus();
  }

  onDestroy(() => clearTimeout(reset));
</script>

<svelte:window onkeydowncapture={escape} />

{#if headings.length}
  <nav
    aria-label="On this page" bind:this={nav} class:compact
    onpointerenter={(e) => {
      clearTimeout(reset);
      if (!compact && e.pointerType === "mouse") open = true;
    }}
    onpointerleave={leave}
  >
    <button type="button" bind:this={trigger} class="trigger" aria-label="On this page"
      aria-expanded={open} onclick={toggle}>
      {#if compact}
        <ListTree size={18} />
      {:else}
        {#each Array(marks) as _, i}
          <span class:current={i === currentMark} class:sub={headings[Math.floor(i * headings.length / marks)].level > topLevel}></span>
        {/each}
      {/if}
    </button>
    {#if open}
      <div class="index">
        <p>On this page</p>
        {#each headings as heading, i (heading.index)}
          <button type="button" class="jump" aria-current={active === i ? "location" : undefined}
            style:padding-left="{0.625 + 0.875 * (heading.level - topLevel)}rem"
            onclick={() => { close(true); pending = heading.index; }}>
            {heading.text}
          </button>
        {/each}
      </div>
    {/if}
  </nav>
{/if}

<style>
  nav {
    position: absolute;
    top: calc(100% + clamp(3rem, 10dvh, 8rem));
    right: 0.625rem;
    z-index: 15;
  }
  nav.compact { position: relative; top: auto; right: auto; }
  button { color: var(--text-muted); border-radius: 0.375rem; }
  button:hover, button[aria-expanded="true"] { background: var(--bg-subtle); color: var(--text); }
  .trigger {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    justify-content: center;
    width: 2.625rem;
    min-height: 2.75rem;
    padding: 0.75rem 0.625rem;
    gap: min(0.625rem, 2dvh);
  }
  .compact .trigger { padding: 0; align-items: center; width: 2.5rem; }
  .trigger span { width: 1.0625rem; height: 2px; border-radius: 2px; background: var(--text-faint); opacity: 0.55; }
  .trigger span.sub { width: 0.75rem; }
  .trigger span.current { width: 1.375rem; background: var(--accent); opacity: 1; }
  .index {
    position: absolute;
    right: 100%;
    top: 0;
    width: clamp(12rem, calc((var(--reader-width) - 41rem) / 2 - 3.75rem), 17rem);
    max-height: min(65dvh, 35rem);
    overflow: auto;
    overscroll-behavior: contain;
    border-radius: 0.625rem;
    border: 1px solid var(--border);
    background: var(--chrome);
    color: var(--text-muted);
    box-shadow: 0 10px 32px rgb(0 0 0 / 0.14);
    padding: 0.4375rem;
  }
  .compact .index {
    position: fixed;
    top: calc(3.375rem + env(safe-area-inset-top));
    right: 0.75rem;
    width: min(17rem, calc(100vw - 1.5rem));
  }
  .index p { font-size: var(--text-caption); font-weight: 550; margin: 0.35rem 0.625rem; }
  .jump {
    width: 100%;
    display: block;
    text-align: left;
    overflow-wrap: anywhere;
    padding: 0.5625rem 0.625rem;
    font-size: var(--text-body-sm);
    line-height: 1.4;
    color: var(--text);
  }
  .jump[aria-current] { color: var(--accent); }
  @media (pointer: coarse) { .jump { min-height: 2.75rem; } }
</style>
