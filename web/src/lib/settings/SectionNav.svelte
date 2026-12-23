<script lang="ts" module>
  export interface SettingsSection {
    /** The section element's id is `settings-{id}`. */
    id: string;
    label: string;
    danger?: boolean;
  }
</script>

<script lang="ts">
  // The section index of the Account, Project and Instance settings pages.
  // With room beside the content it is a sticky column. On a narrow page it
  // is a picker pinned to the top of the scroller, so every section stays one
  // tap away however far down you are. The page needs `@container` on its
  // scroller and `px-4 @3xl:px-10` around the nav, which the pinned bar bleeds
  // through. Sections need no scroll margin: the scroller gets a scroll
  // padding that clears the bar.
  import { tick } from "svelte";
  import { ChevronDown } from "lucide-svelte";
  import { motionReduced } from "../theme";

  let { sections, scroller }: { sections: SettingsSection[]; scroller: HTMLElement | null } = $props();

  let nav = $state<HTMLElement | null>(null);
  let pinned = $state(false);
  let active = $state("");
  let current = $derived(sections.find((s) => s.id === active) ?? sections[0]);

  // The section last jumped to. It stays current while the scroll passes the
  // others, and afterwards even when it is too near the end to reach the top.
  // Any scrolling of the reader's own lets go of it.
  let target: { id: string; settled: boolean } | null = null;
  let timer = 0;
  let height = 0;

  const element = (id: string) => document.getElementById(`settings-${id}`);

  /** Room to leave above a section: the pinned bar and its margin, when
   *  there is one. */
  function clearance(): number {
    const style = nav && getComputedStyle(nav);
    return nav && style?.position === "sticky" ? nav.offsetHeight + parseFloat(style.marginBottom) : 24;
  }

  /** Where the scroller must be for this section to sit at the top. */
  function offsetOf(root: HTMLElement, id: string): number {
    const el = element(id);
    if (!el) return 0;
    const top = el.getBoundingClientRect().top - root.getBoundingClientRect().top + root.scrollTop - clearance();
    // A first section this close to the top of the page is the top.
    return top < 48 ? 0 : top;
  }

  const lastOffset = (root: HTMLElement) => root.scrollHeight - root.clientHeight;

  function update(root: HTMLElement) {
    const end = lastOffset(root);
    const present = sections.filter((s) => element(s.id));
    if (!present.length) return;
    const starts = present.map((s) => offsetOf(root, s.id));
    // Sections too near the end to reach the top share the scroll that is
    // left, so each still gets its turn and the last one has it at the end.
    const short = starts.findIndex((top, i) => i > 0 && top > end);
    if (short > 0) {
      const from = starts[short - 1];
      const step = (end - from) / (starts.length - short);
      for (let i = short; i < starts.length; i++) starts[i] = from + step * (i - short + 1);
    }
    let next = present[0].id;
    if (end > 0) present.forEach((s, i) => { if (i > 0 && root.scrollTop >= starts[i] - 4) next = s.id; });
    active = next;
  }

  function scrollTo(root: HTMLElement, id: string, behavior: ScrollBehavior) {
    root.scrollTo({ top: offsetOf(root, id), behavior });
  }

  function settle(root: HTMLElement) {
    if (!target) return;
    if (root.scrollHeight !== height) {
      // Content has just changed size: the resize observer runs next.
      target.settled = true;
      return;
    }
    const arrived = Math.abs(root.scrollTop - Math.min(offsetOf(root, target.id), lastOffset(root))) <= 2;
    if (arrived) target.settled = true;
    else if (!target.settled) {
      // Content loaded on the way and moved the section.
      target.settled = true;
      scrollTo(root, target.id, "auto");
    } else {
      target = null;
      update(root);
    }
  }

  // Safari before 26.2 has no scrollend event: call a pause the end.
  const hasScrollEnd: boolean = "onscrollend" in window;
  function wait(root: HTMLElement) {
    if (hasScrollEnd) return;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => settle(root), 150);
  }

  $effect(() => {
    if (!scroller || !nav || !sections.length) return;
    const root = scroller;
    const bar = nav;
    const onScroll = () => {
      pinned = root.scrollTop > 0 && bar.getBoundingClientRect().top <= root.getBoundingClientRect().top + 0.5;
      if (target) wait(root);
      else update(root);
    };
    const onEnd = () => settle(root);
    const release = (e: Event) => { if (!bar.contains(e.target as Node)) target = null; };
    const resized = new ResizeObserver(() => {
      height = root.scrollHeight;
      root.style.scrollPaddingTop = `${clearance()}px`;
      // Labels, members and webhooks load after the page: hold the section
      // that was asked for in place as they push it around.
      if (target?.settled) scrollTo(root, target.id, "auto");
      else if (!target) update(root);
    });
    resized.observe(root);
    resized.observe(bar);
    if (root.firstElementChild) resized.observe(root.firstElementChild);
    root.addEventListener("scroll", onScroll, { passive: true });
    root.addEventListener("scrollend", onEnd);
    for (const type of ["wheel", "touchmove", "pointerdown"]) root.addEventListener(type, release, { passive: true });
    window.addEventListener("keydown", release, true);
    return () => {
      window.clearTimeout(timer);
      resized.disconnect();
      root.style.scrollPaddingTop = "";
      root.removeEventListener("scroll", onScroll);
      root.removeEventListener("scrollend", onEnd);
      for (const type of ["wheel", "touchmove", "pointerdown"]) root.removeEventListener(type, release);
      window.removeEventListener("keydown", release, true);
    };
  });

  /** Tab continues from the section, not from the nav. */
  function focusSection(id: string) {
    const el = element(id);
    if (!el) return;
    el.tabIndex = -1;
    el.focus({ preventScroll: true });
  }

  /** `instant` is for arriving at a section, not for a press. */
  export async function jump(id: string, instant = false) {
    await tick();
    if (!scroller || !element(id) || !sections.some((s) => s.id === id)) return;
    active = id;
    const smooth = !instant && !motionReduced();
    target = { id, settled: !smooth };
    scrollTo(scroller, id, smooth ? "smooth" : "auto");
    wait(scroller);
  }

  export function go(id: string) {
    void jump(id);
    focusSection(id);
  }
</script>

<nav
  bind:this={nav}
  aria-label="Settings sections"
  data-settings-nav
  class="sticky top-0 z-10 -mx-4 px-4 @3xl:-mx-10 @3xl:px-10 py-2 mb-3 bg-[var(--bg)] border-b {pinned ? 'border-[var(--border)]' : 'border-transparent'}
         @4xl:static @4xl:w-44 @4xl:shrink-0 @4xl:m-0 @4xl:p-0 @4xl:bg-transparent @4xl:border-0"
>
  <label
    class="@4xl:hidden relative flex items-center gap-2 min-h-[46px] px-3 rounded-lg border border-[var(--border)] bg-[var(--surface)]
           text-body-sm font-medium has-[select:focus-visible]:ring-2 has-[select:focus-visible]:ring-[var(--accent)]"
  >
    <span aria-hidden="true" class="shrink-0 font-normal text-[var(--text-muted)]">Section</span>
    <span aria-hidden="true" data-current class="min-w-0 flex-1 truncate {current?.danger ? 'text-[var(--error)]' : 'text-[var(--text)]'}">{current?.label}</span>
    <ChevronDown size={16} class="shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
    <select
      class="absolute inset-0 size-full opacity-0 cursor-pointer text-[1rem]"
      aria-label="Go to section"
      value={current?.id}
      onchange={(e) => jump(e.currentTarget.value)}
      onkeydown={(e) => {
        // The focus stays here while the arrow keys walk the sections. Tab
        // then moves on into the one on show.
        if (e.key === "Tab" && !e.shiftKey && current) focusSection(current.id);
      }}
    >
      {#each sections as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
    </select>
  </label>

  <ul class="hidden @4xl:flex flex-col gap-1 sticky top-6 max-h-[calc(100dvh-7rem)] overflow-y-auto">
    {#each sections as s (s.id)}
      <li>
        <button
          type="button"
          class="w-full text-left whitespace-nowrap px-2.5 py-1.5 rounded-md text-body-sm transition-colors
                 outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[var(--accent)]
                 {current?.id === s.id
            ? 'bg-[var(--bg-subtle)] text-[var(--text)] font-medium'
            : 'text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'}
                 {s.danger ? 'mt-3' : ''}"
          aria-current={current?.id === s.id ? "location" : undefined}
          onclick={() => go(s.id)}
        >
          <span class={s.danger ? "text-[var(--error)]" : ""}>{s.label}</span>
        </button>
      </li>
    {/each}
  </ul>
</nav>
