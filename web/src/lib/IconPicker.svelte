<script lang="ts">
  import { icons as lucideIcons } from "lucide";
  import { Icon as LucideIcon, type IconNode } from "lucide-svelte";
  import emojiData from "unicode-emoji-json";
  import ProjectIcon from "./ProjectIcon.svelte";
  import { portal } from "./actions/portal";

  let {
    value = "",
    onchange,
    size = "md",
    empty,
    anchor,
    onclose,
  }: {
    value?: string;
    onchange?: (value: string) => void;
    /** md is the 40px field trigger; lg the 48px tile a project header uses. */
    size?: "md" | "lg";
    /** What the trigger shows with no icon chosen; a plus by default. */
    empty?: import("svelte").Snippet;
    /** An existing trigger can mount just the panel when opened, even inside a scrolling list. */
    anchor?: HTMLButtonElement;
    onclose?: () => void;
  } = $props();

  let open = $state(false);
  let trigger: HTMLButtonElement;
  let tab = $state<"icons" | "emoji">("icons");
  let search = $state("");
  let searchEl = $state<HTMLInputElement | null>(null);
  let scrollContainer = $state<HTMLElement | null>(null);
  let scrollTop = $state(0);

  // Sentinel value for the Lific logo, smuggled into the emoji grid as if
  // it were just another emoji. Renderers special-case it to draw the
  // actual logo image. Not a real unicode char — purely a stored marker.
  const LIFIC_LOGO = "lific:logo";

  // ── Emoji data from unicode-emoji-json ─────────────
  // Pre-process into a flat searchable list, excluding skin tone variants and flags
  type EmojiEntry = { emoji: string; name: string; group: string };
  const ALL_EMOJIS: EmojiEntry[] = Object.entries(emojiData)
    .filter(([_, v]) => !v.skin_tone_support && v.group !== "Flags")
    .map(([emoji, v]) => ({ emoji, name: v.name, group: v.group }));

  // Group order for browsing
  const GROUP_ORDER = [
    "Objects", "Smileys & Emotion", "Animals & Nature",
    "Travel & Places", "Activities", "Food & Drink",
    "People & Body", "Symbols",
  ];
  // Logo rides at the very front (searchable by "lific" / "logo").
  const sortedEmojis: EmojiEntry[] = [
    { emoji: LIFIC_LOGO, name: "lific logo", group: "Lific" },
    ...ALL_EMOJIS.sort((a, b) => {
      const ai = GROUP_ORDER.indexOf(a.group);
      const bi = GROUP_ORDER.indexOf(b.group);
      return (ai === -1 ? 99 : ai) - (bi === -1 ? 99 : bi);
    }),
  ];

  // ── Lucide icons ─────────────────────────────────────
  const allIconNames = Object.keys(lucideIcons).sort();

  const POPULAR_ICONS = [
    "Folder", "FolderOpen", "Package", "Box", "Archive",
    "Code", "Terminal", "Braces", "FileCode", "GitBranch",
    "Bug", "Wrench", "Settings", "Cog", "Database",
    "Server", "Globe", "Shield", "Lock", "Key",
    "Palette", "PenTool", "Image", "Layout", "Eye",
    "Briefcase", "BarChart3", "DollarSign", "Users", "Building2",
    "Calendar", "Clock", "Timer", "Hourglass", "History",
    "Book", "BookOpen", "Notebook", "FileText", "Newspaper",
    "Rocket", "Lightbulb", "PuzzlePiece", "Trophy", "Flag",
    "Target", "Compass", "Map", "MapPin", "Navigation",
    "Mail", "MessageCircle", "Phone", "Bell", "Megaphone",
    "Music", "Video", "Camera", "Headphones", "Play",
    "Heart", "Star", "Zap", "Flame", "Sparkles",
    "Cloud", "Sun", "Moon", "Mountain", "Trees",
    "Leaf", "Flower2", "Atom", "FlaskConical", "Microscope",
    "Car", "Plane", "Ship", "Train", "Bike",
    "Home", "Store", "Hospital", "School", "Library",
    "Cpu", "Wifi", "Bluetooth", "Radio", "Satellite",
    "Gamepad2", "Dice5", "Crown", "Gem", "Coins",
  ];

  // ── Filtered results ─────────────────────────────────
  const suggested = [...new Set([...POPULAR_ICONS.filter((name) => Object.hasOwn(lucideIcons, name)), ...allIconNames])];
  let filteredIcons = $derived.by(() => {
    if (!search.trim()) return anchor ? suggested : allIconNames;
    const q = search.trim().toLowerCase();
    return allIconNames.filter((name) => name.toLowerCase().includes(q));
  });

  let filteredEmojis = $derived.by(() => {
    if (!search.trim()) return sortedEmojis;
    const q = search.trim().toLowerCase();
    return sortedEmojis.filter((e: EmojiEntry) => e.name.includes(q));
  });

  // ── Virtual scroll ───────────────────────────────────
  // Only kicks in when the result set overflows the viewport.
  const COLS = 8;
  const ROW_H = 36;
  const VIEWPORT_H = 280;
  const OVERSCAN = 2;

  function virtualRows(itemCount: number): {
    totalH: number; needsVirt: boolean;
    startIdx: number; endIdx: number; offsetY: number;
  } {
    const totalRows = Math.ceil(itemCount / COLS);
    const totalH = totalRows * ROW_H;
    if (totalH <= VIEWPORT_H) {
      // Fits without scrolling — render everything, no virtualization
      return { totalH, needsVirt: false, startIdx: 0, endIdx: itemCount, offsetY: 0 };
    }
    const startRow = Math.max(0, Math.floor(scrollTop / ROW_H) - OVERSCAN);
    const endRow = Math.min(totalRows, Math.ceil((scrollTop + VIEWPORT_H) / ROW_H) + OVERSCAN);
    return { totalH, needsVirt: true, startIdx: startRow * COLS, endIdx: endRow * COLS, offsetY: startRow * ROW_H };
  }

  let iconVirt = $derived(virtualRows(filteredIcons.length));
  let emojiVirt = $derived(virtualRows(filteredEmojis.length));

  // Reset scroll when search or tab changes
  $effect(() => {
    search; tab;
    scrollTop = 0;
    if (scrollContainer) scrollContainer.scrollTop = 0;
  });

  function onScroll(e: Event) {
    scrollTop = (e.target as HTMLElement).scrollTop;
  }

  // ── Actions ──────────────────────────────────────────
  function select(val: string) {
    onchange?.(val);
    close(true);
  }

  function toggle(e: Event) {
    e.stopPropagation();
    open = !open;
    if (open) {
      search = "";
      scrollTop = 0;
    }
  }

  function close(restoreFocus = false) {
    if (!open && !anchor) return;
    open = false;
    search = "";
    if (restoreFocus) (anchor ?? trigger)?.focus({ preventScroll: true });
    onclose?.();
  }

  function mountPanel(node: HTMLElement) {
    const button = anchor ?? trigger;
    // Keep inline pickers inside their form for blur handling. A feature
    // row may itself be clipped, so its picker uses the body portal.
    const layer = anchor ? portal(node) : null;
    const dock = document.querySelector<HTMLElement>("[data-mobile-dock]");
    const viewport = window.visualViewport;
    function place() {
      const rect = button.getBoundingClientRect();
      const start = (viewport?.offsetTop ?? 0) + 10;
      const bottom = Math.min(start + (viewport?.height ?? innerHeight) - 20,
        dock?.offsetHeight ? dock.getBoundingClientRect().top - 10 : Infinity);
      node.style.maxHeight = `${Math.max(0, bottom - start)}px`;
      const height = node.offsetHeight;
      const top = rect.bottom + 6 + height <= bottom ? rect.bottom + 6 : rect.top - height - 6;
      node.style.top = `${Math.max(start, Math.min(top, bottom - height))}px`;
      node.style.left = `${Math.max(10, Math.min(rect.left, innerWidth - node.offsetWidth - 10))}px`;
    }
    const observer = new ResizeObserver(place);
    observer.observe(node);
    if (dock) observer.observe(dock);
    place();
    // A settling flick can still move the list after the tap that opened
    // the picker. Track its trigger instead of dismissing the dialog.
    const scrolled = (e: Event) => {
      if (e.target instanceof Node && e.target.contains(button)) place();
    };
    window.addEventListener("scroll", scrolled, true);
    window.addEventListener("resize", place);
    viewport?.addEventListener("resize", place);
    viewport?.addEventListener("scroll", place);
    if (innerWidth >= 640) searchEl?.focus({ preventScroll: true });
    else node.focus({ preventScroll: true });
    return {
      destroy() {
        observer.disconnect();
        window.removeEventListener("scroll", scrolled, true);
        window.removeEventListener("resize", place);
        viewport?.removeEventListener("resize", place);
        viewport?.removeEventListener("scroll", place);
        layer?.destroy();
      },
    };
  }
</script>

<svelte:window onclick={() => close()} />

<div class={anchor ? "contents" : "relative"}>
  <!-- Trigger button -->
  {#if !anchor}
    <button
      bind:this={trigger}
      type="button"
      class="{size === 'lg' ? 'size-12 rounded-xl' : 'size-10 rounded-lg'} border border-[var(--border)] bg-[var(--bg-subtle)]
             flex items-center justify-center text-title
             hover:border-[var(--accent)] transition-colors"
      onclick={toggle}
      title="Choose icon"
      aria-label="Choose icon"
      aria-expanded={open}
    >
      {#if value}
        <ProjectIcon {value} size={size === "lg" ? 22 : 20} class="text-[var(--text)]" />
      {:else if empty}
        {@render empty()}
      {:else}
        <span class="text-[var(--text-faint)] text-body">+</span>
      {/if}
    </button>
  {/if}

  <!-- Picker dropdown -->
  {#if open || anchor}
    <div
      use:mountPanel
      role="dialog"
      tabindex="-1"
      aria-label="Choose icon"
      class="icon-panel fixed z-[100] max-w-[calc(100vw-20px)] flex flex-col w-[320px]
              bg-[var(--surface)] border border-[var(--border)]
              rounded-xl shadow-lg overflow-hidden"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => {
        e.stopPropagation();
        if (e.key === "Escape") {
          e.preventDefault();
          close(true);
        }
      }}
      onfocusout={(e) => {
        if (anchor && e.relatedTarget instanceof Node && e.relatedTarget !== anchor && !e.currentTarget.contains(e.relatedTarget)) close();
      }}
    >
      <!-- Tabs -->
      <div class="flex border-b border-[var(--border)]">
        <button
          class="flex-1 text-body-sm py-2 transition-colors
                 {tab === 'icons'
            ? 'text-[var(--accent)] border-b-2 border-[var(--accent)] font-medium'
            : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
          onclick={() => { tab = "icons"; }}
        >
          Icons
        </button>
        <button
          class="flex-1 text-body-sm py-2 transition-colors
                 {tab === 'emoji'
            ? 'text-[var(--accent)] border-b-2 border-[var(--accent)] font-medium'
            : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
          onclick={() => { tab = "emoji"; }}
        >
          Emoji
        </button>
      </div>

      <!-- Search (always shown) -->
      <div class="p-2 border-b border-[var(--border)]">
        <input
          type="text"
          bind:value={search}
          bind:this={searchEl}
          aria-label={tab === "icons" ? "Search icons" : "Search emojis"}
          class="w-full px-2.5 py-1.5 text-body-sm rounded-md
                 border border-[var(--border)] bg-[var(--bg)]
                 text-[var(--text)] placeholder:text-[var(--text-faint)]
                 outline-none focus:border-[var(--accent)]"
          placeholder={tab === "icons" ? "Search 1,900+ icons..." : "Search emojis..."}
        />
      </div>

      <!-- Virtualized grid -->
      <div
        class="icon-grid overflow-y-auto overscroll-contain"
        style="height: {Math.min(VIEWPORT_H, tab === 'icons' ? iconVirt.totalH + 16 : emojiVirt.totalH + 16)}px;"
        bind:this={scrollContainer}
        onscroll={onScroll}
      >
        {#if tab === "icons"}
          {#if filteredIcons.length === 0}
            <p class="text-body-sm text-[var(--text-faint)] text-center py-4">
              No icons match "{search}"
            </p>
          {:else if iconVirt.needsVirt}
            <!-- Virtualized: large result set -->
            <div class="relative p-2" style="height: {iconVirt.totalH}px;">
              <div
                class="absolute left-2 right-2 grid grid-cols-8 gap-0.5"
                style="top: {iconVirt.offsetY}px;"
              >
                {#each filteredIcons.slice(iconVirt.startIdx, iconVirt.endIdx) as iconName (iconName)}
                  {@const node = (lucideIcons as Record<string, IconNode>)[iconName]}
                  {#if node}
                    <button
                      class="size-9 rounded-md flex items-center justify-center
                             transition-colors hover:bg-[var(--bg-subtle)]
                             {value === `lucide:${iconName}` ? 'bg-[var(--accent-subtle)] text-[var(--accent)]' : 'text-[var(--text)]'}"
                      title={iconName}
                      onclick={() => select(`lucide:${iconName}`)}
                    >
                      <LucideIcon iconNode={node} size={18} />
                    </button>
                  {/if}
                {/each}
              </div>
            </div>
          {:else}
            <!-- Small set: render directly -->
            <div class="p-2 grid grid-cols-8 gap-0.5">
              {#each filteredIcons as iconName (iconName)}
                {@const node = (lucideIcons as Record<string, IconNode>)[iconName]}
                {#if node}
                  <button
                    class="size-9 rounded-md flex items-center justify-center
                           transition-colors hover:bg-[var(--bg-subtle)]
                           {value === `lucide:${iconName}` ? 'bg-[var(--accent-subtle)] text-[var(--accent)]' : 'text-[var(--text)]'}"
                    title={iconName}
                    onclick={() => select(`lucide:${iconName}`)}
                  >
                    <LucideIcon iconNode={node} size={18} />
                  </button>
                {/if}
              {/each}
            </div>
          {/if}
        {:else}
          {#if filteredEmojis.length === 0}
            <p class="text-body-sm text-[var(--text-faint)] text-center py-4">
              No emojis match "{search}"
            </p>
          {:else if emojiVirt.needsVirt}
            <!-- Virtualized: full emoji set -->
            <div class="relative p-2" style="height: {emojiVirt.totalH}px;">
              <div
                class="absolute left-2 right-2 grid grid-cols-8 gap-0.5"
                style="top: {emojiVirt.offsetY}px;"
              >
                {#each filteredEmojis.slice(emojiVirt.startIdx, emojiVirt.endIdx) as item (item.emoji)}
                  <button
                    class="size-9 rounded-md flex items-center justify-center text-heading
                           transition-colors hover:bg-[var(--bg-subtle)]
                           {value === item.emoji ? 'bg-[var(--accent-subtle)]' : ''}"
                    title={item.name}
                    onclick={() => select(item.emoji)}
                  >
                    {@render emojiCell(item.emoji)}
                  </button>
                {/each}
              </div>
            </div>
          {:else}
            <!-- Small filtered set: render directly -->
            <div class="p-2 grid grid-cols-8 gap-0.5">
              {#each filteredEmojis as item (item.emoji)}
                <button
                  class="size-9 rounded-md flex items-center justify-center text-heading
                         transition-colors hover:bg-[var(--bg-subtle)]
                         {value === item.emoji ? 'bg-[var(--accent-subtle)]' : ''}"
                  title={item.name}
                  onclick={() => select(item.emoji)}
                >
                  {@render emojiCell(item.emoji)}
                </button>
              {/each}
            </div>
          {/if}
        {/if}
      </div>

      <!-- Clear -->
      {#if value}
        <div class="border-t border-[var(--border)] p-2">
          <button
            class="w-full text-body-sm text-[var(--text-muted)] py-1.5
                   rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
            onclick={() => select("")}
          >
            Remove icon
          </button>
        </div>
      {/if}
    </div>
  {/if}
</div>

{#snippet emojiCell(emoji: string)}
  {#if emoji === LIFIC_LOGO}
    <img src="/logo.webp" alt="Lific" width="20" height="20" class="object-contain" />
  {:else}
    {emoji}
  {/if}
{/snippet}

<style>
  /* The virtualizer advances exactly ROW_H pixels per row, independent
     of font scale. Let all eight columns narrow on small screens. */
  .icon-grid .grid { row-gap: 0; }
  .icon-grid .grid button { width: 100%; height: 36px; }
  .icon-panel { overflow-y: auto; overscroll-behavior: contain; }
  .icon-grid { min-height: 52px; }
</style>
