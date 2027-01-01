<script lang="ts">
  // What the icon button opens. In a file of its own with the emoji names,
  // because most visits never open it (see IconPicker).
  import { onDestroy } from "svelte";
  import { Icon as LucideIcon, type IconNode } from "lucide-svelte";
  import emoji from "virtual:emoji";
  import { portal } from "./actions/portal";
  import { uploadIcon } from "./api";

  let {
    icons,
    value,
    tab = $bindable(),
    button,
    inline,
    onselect,
    close,
  }: {
    /** Every icon by name. */
    icons: Record<string, IconNode>;
    value: string;
    /** Kept by the picker, so it opens where it was left. */
    tab: "icons" | "emoji";
    /** The trigger the panel sits against. */
    button: HTMLButtonElement;
    /** Drawn beside its own trigger, inside the form that holds it. */
    inline: boolean;
    onselect: (value: string) => void;
    close: (restoreFocus?: boolean) => void;
  } = $props();

  // A picture of the project's own, such as its app icon. The server shrinks
  // it and answers with the value to store.
  let fileInput = $state<HTMLInputElement | null>(null);
  let uploading = $state(false);
  let uploadError = $state("");
  let closed = false;
  onDestroy(() => { closed = true; });
  async function upload(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file || uploading) return;
    uploading = true;
    uploadError = "";
    const res = await uploadIcon(file);
    if (closed) return;
    uploading = false;
    if (res.ok) onselect(res.data.emoji);
    else uploadError = res.error;
  }

  let search = $state("");
  let searchEl = $state<HTMLInputElement | null>(null);
  let scrollContainer = $state<HTMLElement | null>(null);
  let scrollTop = $state(0);

  // Sentinel value for the Lific logo, smuggled into the emoji grid as if
  // it were just another emoji. Renderers special-case it to draw the
  // actual logo image. Not a real unicode char — purely a stored marker.
  const LIFIC_LOGO = "lific:logo";

  type EmojiEntry = { emoji: string; name: string; group: string };
  const ALL_EMOJIS: EmojiEntry[] = emoji.map(([emoji, name, group]) => ({ emoji, name, group }));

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
  const allIconNames = Object.keys(icons).sort();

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
  const suggested = [...new Set([...POPULAR_ICONS.filter((name) => Object.hasOwn(icons, name)), ...allIconNames])];
  let filteredIcons = $derived.by(() => {
    if (!search.trim()) return inline ? allIconNames : suggested;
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

  function mountPanel(node: HTMLElement) {
    // Keep inline pickers inside their form for blur handling. A feature
    // row may itself be clipped, so its picker uses the body portal.
    const layer = inline ? null : portal(node);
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
    if (!inline && e.relatedTarget instanceof Node && e.relatedTarget !== button && !e.currentTarget.contains(e.relatedTarget)) close();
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
              {@const node = icons[iconName]}
              {#if node}
                <button
                  class="size-9 rounded-md flex items-center justify-center
                         transition-colors hover:bg-[var(--bg-subtle)]
                         {value === `lucide:${iconName}` ? 'bg-[var(--accent-subtle)] text-[var(--accent)]' : 'text-[var(--text)]'}"
                  title={iconName}
                  onclick={() => onselect(`lucide:${iconName}`)}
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
            {@const node = icons[iconName]}
            {#if node}
              <button
                class="size-9 rounded-md flex items-center justify-center
                       transition-colors hover:bg-[var(--bg-subtle)]
                       {value === `lucide:${iconName}` ? 'bg-[var(--accent-subtle)] text-[var(--accent)]' : 'text-[var(--text)]'}"
                title={iconName}
                onclick={() => onselect(`lucide:${iconName}`)}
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
                onclick={() => onselect(item.emoji)}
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
              onclick={() => onselect(item.emoji)}
            >
              {@render emojiCell(item.emoji)}
            </button>
          {/each}
        </div>
      {/if}
    {/if}
  </div>

  <!-- Upload -->
  <div class="border-t border-[var(--border)] p-2">
    <input bind:this={fileInput} type="file" accept="image/png,image/jpeg,image/webp,image/gif" class="hidden" onchange={upload} />
    <button
      type="button"
      class="w-full text-body-sm text-[var(--text)] py-1.5
             rounded-md hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50"
      disabled={uploading}
      onclick={() => fileInput?.click()}
    >
      {uploading ? "Uploading…" : "Upload an image…"}
    </button>
    {#if uploadError}
      <p role="alert" class="px-2 pt-1 text-caption text-[var(--error)]">{uploadError}</p>
    {/if}
  </div>

  <!-- Clear -->
  {#if value}
    <div class="border-t border-[var(--border)] p-2">
      <button
        class="w-full text-body-sm text-[var(--text-muted)] py-1.5
               rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
        onclick={() => onselect("")}
      >
        Remove icon
      </button>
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
