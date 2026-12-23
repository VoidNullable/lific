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
  // scroller, and sections need `scroll-mt-16 @4xl:scroll-mt-6`.
  import { ChevronDown } from "lucide-svelte";
  import { motionReduced } from "../theme";

  let { sections, scroller }: { sections: SettingsSection[]; scroller: HTMLElement | null } = $props();

  let active = $state("");
  let current = $derived(sections.find((s) => s.id === active) ?? sections[0]);

  $effect(() => {
    if (!scroller || !sections.length) return;
    const root = scroller;
    const list = sections;
    const update = () => {
      // The last section whose top has passed a line a little below the top
      // of the scroller is the one being read. At the very bottom the last
      // section wins, even when it is too short to reach that line.
      const line = root.getBoundingClientRect().top + 96;
      let next = list[0].id;
      for (const s of list) {
        const el = document.getElementById(`settings-${s.id}`);
        if (el && el.getBoundingClientRect().top <= line) next = s.id;
      }
      if (root.scrollHeight > root.clientHeight && root.scrollTop + root.clientHeight >= root.scrollHeight - 4) {
        next = list[list.length - 1].id;
      }
      active = next;
    };
    update();
    root.addEventListener("scroll", update, { passive: true });
    return () => root.removeEventListener("scroll", update);
  });

  function jump(id: string) {
    active = id;
    document.getElementById(`settings-${id}`)
      ?.scrollIntoView({ behavior: motionReduced() ? "auto" : "smooth", block: "start" });
  }
</script>

<nav
  aria-label="Settings sections"
  data-settings-nav
  class="sticky top-0 z-10 -mx-4 px-4 py-2 mb-4 bg-[var(--bg)] border-b border-[var(--border)]
         @4xl:static @4xl:w-44 @4xl:shrink-0 @4xl:m-0 @4xl:p-0 @4xl:bg-transparent @4xl:border-0"
>
  <label
    class="@4xl:hidden relative flex items-center gap-2 h-11 px-3 rounded-lg border border-[var(--border)] bg-[var(--surface)]
           text-body-sm font-medium has-[select:focus-visible]:ring-2 has-[select:focus-visible]:ring-[var(--accent)]"
  >
    <span class="min-w-0 flex-1 truncate {current?.danger ? 'text-[var(--error)]' : 'text-[var(--text)]'}">{current?.label}</span>
    <ChevronDown size={16} class="shrink-0 text-[var(--text-muted)]" aria-hidden="true" />
    <select
      class="absolute inset-0 w-full opacity-0 cursor-pointer text-[1rem]"
      aria-label="Go to section"
      value={current?.id}
      onchange={(e) => jump(e.currentTarget.value)}
    >
      {#each sections as s (s.id)}<option value={s.id}>{s.label}</option>{/each}
    </select>
  </label>

  <ul class="hidden @4xl:flex flex-col gap-1 sticky top-6">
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
          aria-current={current?.id === s.id ? "true" : undefined}
          onclick={() => jump(s.id)}
        >
          <span class={s.danger ? "text-[var(--error)]" : ""}>{s.label}</span>
        </button>
      </li>
    {/each}
  </ul>
</nav>
