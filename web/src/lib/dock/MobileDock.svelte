<script lang="ts">
  /*
   * LIF-553, LIF-574: the phone's thumb dock (below md). It sits in flow at
   * the bottom of the app column, under the content, so nothing scrolls
   * behind it and nothing needs padding to clear it.
   *
   * Projects is always first, set apart by a hairline: it opens the
   * full-screen Projects panel. Inside a project the rest are Overview (a
   * direct link) and Issues, Planning and Library, which each open a small
   * menu just above the tab (Layout mounts it). Those three carry an up
   * caret beside their mark so they read as menus, not destinations. In the
   * workspace the rest are Home, Inbox, Assigned and Agents; a signed-out
   * reader has no inbox, assignments or agents, so only Home remains.
   *
   * Two states stay apart: the filled pill marks where you are (the route),
   * an outlined pill and a flipped caret mark the menu or panel that is open.
   *
   * Height comes from --dock-bottom (4.125rem plus the bottom safe area, or 0
   * when the keyboard is up or on wider screens). At 0 the dock collapses
   * and goes inert so its links leave the tab order too.
   */
  import { Bot, ChevronUp, FolderKanban, Home, Inbox, UserCheck } from "lucide-svelte";
  import { navLink } from "../navLink";
  import type { Project } from "../api";
  import { dockPress } from "./press";
  import { dockItems, dockSection, type DockSection, type OpenDockMenu } from "./views";

  let {
    route,
    navigate,
    project,
    signedOut = false,
    onProjects,
    open = false,
    openMenu = null,
    onMenu,
    inboxCount = null,
    assignedCount = null,
    activeAgents = null,
  }: {
    route: string;
    navigate: (path: string) => void;
    project: Project | null;
    /** The current view's name ("Board", "Inbox"), or null. */
    section?: string | null;
    signedOut?: boolean;
    onProjects: () => void;
    onSearch?: () => void;
    /** Whether the Projects panel is open. */
    open?: boolean;
    /** The section whose menu is open, or null. */
    openMenu?: DockSection | null;
    onMenu: OpenDockMenu;
    inboxCount?: number | null;
    assignedCount?: number | null;
    activeAgents?: number | null;
  } = $props();

  type Tab = {
    id: string;
    label: string;
    href: string;
    icon: typeof Home;
    count?: number | null;
    tone?: "accent" | "plain";
    live?: number | null;
  };

  // Whether the route sits inside the current project.
  let inProject = $derived.by(() => {
    if (!project) return false;
    const prefix = `/${project.identifier}`.toLowerCase();
    const lower = route.toLowerCase();
    return lower === prefix || lower.startsWith(prefix + "/") || lower.startsWith(prefix + "?");
  });

  let workspaceTabs = $derived.by<Tab[]>(() => {
    const home: Tab = { id: "home", label: "Home", href: "/", icon: Home };
    if (signedOut) return [home];
    return [
      home,
      { id: "inbox", label: "Inbox", href: "/inbox", icon: Inbox, count: inboxCount, tone: "accent" },
      { id: "assigned", label: "Assigned", href: "/assigned", icon: UserCheck, count: assignedCount, tone: "plain" },
      { id: "agents", label: "Agents", href: "/agents", icon: Bot, live: activeAgents },
    ];
  });

  function under(path: string) {
    return route === path || route.startsWith(path + "/") || route.startsWith(path + "?");
  }

  // The tab the route belongs to. Menus and the Projects panel never take
  // it: they show as open instead.
  let current = $derived.by<string | null>(() => {
    // A bare project route ("/LIF") lands on Overview.
    if (project) return inProject ? (dockSection(route) ?? (/^\/[^/?#]+\/?(?:[?#]|$)/.test(route) ? "overview" : null)) : null;
    if (route === "/" || route === "") return "home";
    for (const id of ["inbox", "assigned", "agents"]) if (under(`/${id}`)) return id;
    return null;
  });

  function countText(n: number) {
    return n >= 50 ? "50+" : String(n);
  }

  // Collapsed (--dock-bottom is 0): take the links out of the tab order.
  let height = $state(1);
  let collapsed = $derived(height < 1);
</script>

<nav
  class="mobile-dock sidebar-theme md:hidden shrink-0"
  data-mobile-dock
  data-collapsed={collapsed || undefined}
  aria-label="Primary"
  aria-hidden={collapsed || undefined}
  inert={collapsed}
  bind:clientHeight={height}
  onpointerdown={dockPress}
>
  <div class="dock-row">
    <button
      type="button"
      class="dock-tab"
      data-dock-tab="projects"
      data-open={open || undefined}
      aria-haspopup="dialog"
      aria-expanded={open}
      onclick={onProjects}
    >
      <span class="dock-pill"><FolderKanban size={20} class="dock-mark" aria-hidden="true" /></span>
      <span class="dock-label">Projects</span>
    </button>

    <span class="dock-divider" aria-hidden="true"></span>

    {#if project}
      {@const base = `/${project.identifier}`}
      {#each dockItems as item (item.slug)}
        {@const selected = current === item.slug}
        {#if item.slug === "overview"}
          <a
            class="dock-tab"
            data-dock-tab="overview"
            data-selected={selected || undefined}
            href={`#${base}/overview`}
            aria-current={selected ? "page" : undefined}
            use:navLink={navigate}
          >
            <span class="dock-pill"><item.icon size={20} class="dock-mark" aria-hidden="true" /></span>
            <span class="dock-label">{item.label}</span>
          </a>
        {:else}
          {@const menu = item.slug}
          {@const expanded = openMenu === menu}
          <button
            type="button"
            class="dock-tab"
            data-dock-tab={menu}
            data-dock-menu-trigger={menu}
            data-selected={selected || undefined}
            data-open={expanded || undefined}
            aria-haspopup="menu"
            aria-expanded={expanded}
            aria-current={selected ? "page" : undefined}
            onclick={(e) => onMenu(menu, e.currentTarget)}
          >
            <span class="dock-pill">
              <item.icon size={20} class="dock-mark" aria-hidden="true" />
              <ChevronUp size={12} strokeWidth={2.5} class="dock-caret" aria-hidden="true" />
            </span>
            <span class="dock-label">{item.label}</span>
          </button>
        {/if}
      {/each}
    {:else}
      {#each workspaceTabs as tab (tab.id)}
        <a
          class="dock-tab"
          data-dock-tab={tab.id}
          data-selected={current === tab.id || undefined}
          href={`#${tab.href}`}
          aria-current={current === tab.id ? "page" : undefined}
          use:navLink={navigate}
        >
          <span class="dock-pill">
            <tab.icon size={20} class="dock-mark" aria-hidden="true" />
            {#if tab.count}
              <span class="dock-badge" data-tone={tab.tone} aria-hidden="true">{countText(tab.count)}</span>
            {/if}
            {#if tab.live}
              <span class="dock-live" aria-hidden="true"></span>
            {/if}
          </span>
          <span class="dock-label">{tab.label}</span>
          {#if tab.count}
            <span class="sr-only">, {tab.count >= 50 ? "50 or more" : tab.count} waiting</span>
          {/if}
          {#if tab.live}
            <span class="sr-only">, {tab.live} active</span>
          {/if}
        </a>
      {/each}
    {/if}
  </div>
</nav>

<style>
  .mobile-dock {
    position: relative;
    height: var(--dock-bottom, 0px);
    overflow: hidden;
    background: var(--chrome);
    box-shadow: inset 0 1px 0 var(--sidebar-guide);
    -webkit-tap-highlight-color: transparent;
    user-select: none;
    -webkit-user-select: none;
  }
  .mobile-dock[data-collapsed] {
    box-shadow: none;
  }
  .dock-row {
    box-sizing: border-box;
    height: 100%;
    display: flex;
    align-items: stretch;
    justify-content: center;
    padding: 0.25rem max(0.25rem, env(safe-area-inset-right)) env(safe-area-inset-bottom)
      max(0.25rem, env(safe-area-inset-left));
  }

  .dock-tab {
    --mark-x: 0px;
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    max-width: 6.5rem;
    min-height: 2.75rem;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.1875rem;
    padding: 0 0.125rem;
    border-radius: 0.75rem;
    color: var(--text-muted);
    text-decoration: none;
    touch-action: manipulation;
    transition: color 140ms var(--ease-out-expo);
  }
  .dock-tab:hover {
    text-decoration: none;
  }

  /* The route fill and the open ring can change independently, including
     when the user opens the menu of the page they are already on. */
  .dock-pill {
    position: relative;
    display: grid;
    place-items: center;
    width: 100%;
    max-width: 3.25rem;
    height: 1.875rem;
    border-radius: 999px;
    isolation: isolate;
    transition: color 160ms var(--ease-out-expo);
  }
  .dock-pill::before,
  .dock-pill::after {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    opacity: 0;
    transform: scale(0.78, 0.9);
    transition:
      opacity 125ms ease-out,
      transform 185ms var(--ease-out-expo);
  }
  .dock-pill::before { background: var(--sidebar-selected); }
  .dock-pill::after {
    background: var(--sidebar-hover);
    box-shadow: inset 0 0 0 1.5px color-mix(in oklab, currentColor 24%, transparent);
  }
  @media (hover: hover) {
    .dock-tab:hover {
      color: var(--text);
    }
  }
  .dock-tab[data-selected],
  .dock-tab[data-open] {
    color: var(--text);
  }
  .dock-tab[data-selected] .dock-pill {
    color: var(--sidebar-accent);
  }
  .dock-tab[data-selected] .dock-pill::before {
    opacity: 1;
    transform: none;
  }
  .dock-tab:global([data-dock-pressed]) .dock-pill::after {
    opacity: 0.6;
    transition-duration: 70ms;
    transform: scale(0.9);
  }
  .dock-tab[data-open] .dock-pill::after {
    opacity: 1;
    transform: none;
  }
  .dock-tab[data-open][data-selected] .dock-pill::after {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px color-mix(in oklab, var(--sidebar-accent) 55%, transparent);
  }

  /* Center the mark and caret together inside the ring. Keep the label,
     counters and hit target still while the mark responds to the thumb. */
  .dock-tab[data-dock-menu-trigger][data-open] { --mark-x: -4px; }
  .dock-pill :global(.dock-mark) {
    transform: translateX(var(--mark-x));
    transition: transform 190ms var(--ease-out-expo);
  }
  .dock-pill :global(.dock-caret) {
    position: absolute;
    top: 50%;
    left: calc(50% + 12px);
    margin-top: -6px;
    color: var(--text-faint);
    transition:
      transform 190ms var(--ease-out-expo),
      color 160ms var(--ease-out-expo);
  }
  .dock-tab[data-selected] .dock-pill :global(.dock-caret),
  .dock-tab[data-open] .dock-pill :global(.dock-caret) {
    color: currentColor;
  }
  .dock-tab[data-open] .dock-pill :global(.dock-caret) {
    transform: translateX(var(--mark-x)) rotate(180deg);
  }

  @media (prefers-reduced-motion: no-preference) {
    :global(html:not([data-motion="reduced"])) {
      .dock-tab[data-open] .dock-pill :global(.dock-mark) {
        transform: translate(var(--mark-x), -1px) scale(1.07);
      }
      .dock-tab:global([data-dock-pressed]) .dock-pill :global(.dock-mark) {
        transform: translate(var(--mark-x), 1px) scale(0.88);
        transition-duration: 75ms;
      }

      /* Shorten the last list line, step the Gantt bars and stand the
         leaning book upright. The third Gantt path is the fixed axis. */
      .dock-tab[data-dock-menu-trigger] :global(.dock-mark path) {
        transform-box: fill-box;
        transform-origin: left center;
        transition: transform 220ms var(--ease-out-expo);
      }
      .dock-tab[data-open][data-dock-tab="issues"] :global(.dock-mark path:last-of-type) {
        transform: scaleX(0.65);
      }
      .dock-tab[data-open][data-dock-tab="planning"] :global(.dock-mark path:first-of-type) {
        transform: translateX(-3px);
      }
      .dock-tab[data-open][data-dock-tab="planning"] :global(.dock-mark path:is(:nth-of-type(2), :last-of-type)) {
        transform: translateX(2px);
      }
      .dock-tab[data-dock-tab="library"] :global(.dock-mark path:first-of-type) {
        transform-origin: right bottom;
      }
      .dock-tab[data-open][data-dock-tab="library"] :global(.dock-mark path:first-of-type) {
        transform: translateX(-2px) rotate(16deg);
      }
    }
  }

  .dock-label {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: min(var(--text-caption), 3.7vw);
    line-height: 1.2;
    font-weight: 500;
    letter-spacing: -0.005em;
  }

  .dock-divider {
    flex: none;
    align-self: center;
    width: 1px;
    height: 1.75rem;
    margin: 0 0.125rem;
    background: var(--sidebar-guide);
  }

  /* Counts ride the icon's top-right corner, ringed in the dock colour so
     they stay legible where they overlap the selected pill. */
  .dock-badge {
    position: absolute;
    top: -0.1875rem;
    left: calc(50% + 0.3125rem);
    min-width: 1.125rem;
    height: 1.125rem;
    padding: 0 0.25rem;
    border-radius: 999px;
    display: grid;
    place-items: center;
    font-size: 0.625rem;
    font-weight: 600;
    line-height: 1;
    font-variant-numeric: tabular-nums;
    box-shadow: 0 0 0 2px var(--chrome);
    background: color-mix(in oklab, var(--text) 14%, var(--chrome));
    color: var(--text);
  }
  .dock-badge[data-tone="accent"] {
    background: var(--accent);
    color: var(--accent-text);
  }
  .dock-live {
    position: absolute;
    top: 0.125rem;
    left: calc(50% + 0.4375rem);
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 999px;
    background: var(--success);
    box-shadow: 0 0 0 2px var(--chrome);
  }

  @media (prefers-reduced-motion: reduce) {
    .dock-tab,
    .dock-pill,
    .dock-pill::before,
    .dock-pill::after,
    .dock-pill :global(.dock-mark),
    .dock-pill :global(.dock-caret) {
      transition: none;
    }
  }
</style>
