<script lang="ts">
  /*
   * LIF-553: the phone's thumb dock (below md). It sits in flow at the
   * bottom of the app column, under the content, so nothing scrolls behind
   * it and nothing needs padding to clear it.
   *
   * Projects is always first, set apart by a hairline: it opens the
   * full-screen Projects panel and stays selected while that panel is up.
   * Inside a project the rest are Overview, Issues, Plans and More; More
   * opens the project's other views and is the selected tab whenever you
   * are on one of them (Board, Pages, a Feature...). In the workspace the
   * rest are Home, Inbox, Assigned and Agents; a signed-out reader has no
   * inbox, assignments or agents, so only Home remains.
   *
   * Height comes from --dock-bottom (66px plus the bottom safe area, or 0
   * when the keyboard is up or on wider screens). At 0 the dock collapses
   * and goes inert so its links leave the tab order too.
   */
  import {
    Bot,
    Ellipsis,
    FolderKanban,
    Home,
    Inbox,
    LayoutDashboard,
    List,
    ListChecks,
    UserCheck,
  } from "lucide-svelte";
  import { navLink } from "../navLink";
  import type { Project } from "../api";

  let {
    route,
    navigate,
    project,
    section = null,
    signedOut = false,
    onProjects,
    onMore,
    open = false,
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
    onMore: () => void;
    onSearch?: () => void;
    /** Whether the Projects panel is open. */
    open?: boolean;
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

  // Where the route sits inside the current project, or null outside it.
  let slug = $derived.by(() => {
    if (!project) return null;
    const prefix = `/${project.identifier}`.toLowerCase();
    const lower = route.toLowerCase();
    if (lower !== prefix && !lower.startsWith(prefix + "/")) return null;
    return lower.slice(prefix.length + 1).split(/[/?]/)[0] || "overview";
  });

  let tabs = $derived.by<Tab[]>(() => {
    if (project) {
      const base = `/${project.identifier}`;
      return [
        { id: "overview", label: "Overview", href: `${base}/overview`, icon: LayoutDashboard },
        { id: "issues", label: "Issues", href: `${base}/issues`, icon: List },
        { id: "plans", label: "Plans", href: `${base}/plans`, icon: ListChecks },
      ];
    }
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

  // Projects and More open the same panel (at its root, or at this
  // project's views), so remember which tab opened it while it is up.
  let opener = $state<"projects" | "more" | null>(null);
  $effect(() => {
    if (!open) opener = null;
  });
  let openedBy = $derived(open ? (opener ?? "projects") : null);

  // The selected tab. The open panel takes the selection; inside a project
  // anything that is not Overview, Issues or Plans belongs to More.
  let routeTab = $derived.by<string | null>(() => {
    if (project) {
      if (slug === null) return null;
      if (slug === "overview" || slug === "issues" || slug === "plans") return slug;
      return "more";
    }
    if (route === "/" || route === "") return "home";
    for (const id of ["inbox", "assigned", "agents"]) if (under(`/${id}`)) return id;
    return null;
  });
  let current = $derived(openedBy ?? routeTab);

  let moreLabel = $derived(
    routeTab === "more" && section ? `More views, now on ${section}` : "More views",
  );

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
>
  <div class="dock-row">
    <button
      type="button"
      class="dock-tab"
      data-dock-tab="projects"
      data-selected={current === "projects" || undefined}
      aria-haspopup="dialog"
      aria-expanded={openedBy === "projects"}
      onclick={() => {
        opener = "projects";
        onProjects();
      }}
    >
      <span class="dock-pill"><FolderKanban size={20} aria-hidden="true" /></span>
      <span class="dock-label">Projects</span>
    </button>

    <span class="dock-divider" aria-hidden="true"></span>

    {#each tabs as tab (tab.id)}
      <a
        class="dock-tab"
        data-dock-tab={tab.id}
        data-selected={current === tab.id || undefined}
        href={`#${tab.href}`}
        aria-current={current === tab.id ? "page" : undefined}
        use:navLink={navigate}
      >
        <span class="dock-pill">
          <tab.icon size={20} aria-hidden="true" />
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

    {#if project}
      <button
        type="button"
        class="dock-tab"
        data-dock-tab="more"
        data-selected={current === "more" || undefined}
        aria-haspopup="dialog"
        aria-expanded={openedBy === "more"}
        aria-label={moreLabel}
        onclick={() => {
          opener = "more";
          onMore();
        }}
      >
        <span class="dock-pill"><Ellipsis size={20} aria-hidden="true" /></span>
        <span class="dock-label">More</span>
      </button>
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
  }
  .dock-tab:hover {
    text-decoration: none;
  }

  /* The icon sits on a pill that fills in when the tab is selected. The fill
     is a pseudo-element so selection animates on transform and opacity only. */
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
  .dock-pill::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    background: var(--sidebar-selected);
    opacity: 0;
    transform: scaleX(0.5);
    transition:
      opacity 160ms var(--ease-out-expo),
      transform 200ms var(--ease-out-expo);
  }
  .dock-tab:active .dock-pill::before {
    background: var(--sidebar-hover);
    opacity: 1;
    transform: scaleX(0.9);
  }
  @media (hover: hover) {
    .dock-tab:hover {
      color: var(--text);
    }
  }
  .dock-tab[data-selected] {
    color: var(--text);
  }
  .dock-tab[data-selected] .dock-pill {
    color: var(--sidebar-accent);
  }
  .dock-tab[data-selected] .dock-pill::before,
  .dock-tab[data-selected]:active .dock-pill::before {
    background: var(--sidebar-selected);
    opacity: 1;
    transform: none;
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
    .dock-pill,
    .dock-pill::before {
      transition: none;
    }
  }
</style>
