<script lang="ts">
  /*
   * LIF-553: the phone header (below md). It says where you are and is the
   * way into the full-screen Projects panel: the current project's icon and
   * name with a down chevron. On a project's Overview the identifier rides
   * along, since Overview has no record breadcrumb to carry it. Outside a
   * project the workspace view's title takes the same place, behind the
   * Lific mark, so Inbox or Home never reads as a project.
   *
   * Search and Inbox sit at the right. Neither exists for a signed-out
   * reader (no palette, no inbox), so both are left out rather than shown
   * dead. Inside the workspace the dock already carries Inbox with its
   * count, so the header leaves it to the dock instead of repeating it.
   *
   * LIF-574: inside a project a gear at the far right opens the project's
   * settings, since the phone dock has no room for them. A signed-out
   * reader cannot change settings, so it is left out for them.
   */
  import { ChevronDown, Inbox, Search, Settings } from "lucide-svelte";
  import OpenCountChip from "../OpenCountChip.svelte";
  import ProjectIcon from "../ProjectIcon.svelte";
  import { navLink } from "../navLink";
  import type { Project } from "../api";

  let {
    route,
    navigate,
    project,
    section = null,
    signedOut = false,
    onProjects,
    onSearch,
    open = false,
    inboxCount = null,
  }: {
    route: string;
    navigate: (path: string) => void;
    project: Project | null;
    /** The current view's name ("Issues", "Inbox"), or null. */
    section?: string | null;
    signedOut?: boolean;
    onProjects: () => void;
    onSearch: () => void;
    /** Whether the Projects panel is open. */
    open?: boolean;
    inboxCount?: number | null;
    assignedCount?: number | null;
    activeAgents?: number | null;
  } = $props();

  let slug = $derived.by(() => {
    if (!project) return null;
    const prefix = `/${project.identifier}`.toLowerCase();
    const lower = route.toLowerCase();
    if (lower !== prefix && !lower.startsWith(prefix + "/")) return null;
    return lower.slice(prefix.length + 1).split(/[/?]/)[0] || "overview";
  });
  let onOverview = $derived(slug === "overview");
  let workspaceTitle = $derived(section ?? (route === "/" ? "Home" : "Lific"));
  let showInbox = $derived(!signedOut && project !== null);
  let settingsHref = $derived(project && !signedOut ? `/${project.identifier}/settings` : null);
  let onSettings = $derived(
    settingsHref !== null &&
      (route.toLowerCase() === settingsHref.toLowerCase() ||
        route.toLowerCase().startsWith(settingsHref.toLowerCase() + "/")),
  );
  let inboxLabel = $derived(
    inboxCount ? `Inbox, ${inboxCount >= 50 ? "50 or more" : inboxCount} waiting` : "Inbox",
  );
</script>

<header
  class="mobile-header sidebar-theme md:hidden shrink-0 flex items-center gap-0.5 h-12 pl-1 pr-1
         pt-[env(safe-area-inset-top)] box-content bg-[var(--chrome)]"
  data-mobile-header
>
  <button
    type="button"
    class="header-switch min-w-0 flex-1 min-h-11 flex items-center gap-2 pl-2 pr-1.5 rounded-lg text-left"
    data-open-navigation
    aria-label={`Open navigation: ${project?.name ?? workspaceTitle}${project && onOverview ? ` (${project.identifier})` : ""}`}
    aria-haspopup="dialog"
    aria-expanded={open}
    onclick={onProjects}
  >
    {#if project}
      {#if project.emoji}
        <span class="header-icon grid place-items-center shrink-0" aria-hidden="true">
          <ProjectIcon value={project.emoji} size={20} />
        </span>
      {:else}
        <span
          class="header-icon sidebar-initials rounded-md grid place-items-center shrink-0
                 text-micro font-medium tracking-tight"
          aria-hidden="true"
        >
          {project.identifier.slice(0, 2)}
        </span>
      {/if}
      <!-- On Overview the identifier sits under the name, so a long name
           can't push it out of reach or strand it beside a wrapped line. -->
      <span class="min-w-0 flex flex-col gap-0.5">
        <span
          class="header-title font-display text-body-lg font-semibold tracking-tight text-[var(--text)]"
          data-lines={onOverview ? 1 : 2}
        >
          {project.name}
        </span>
        {#if onOverview}
          <span class="font-mono text-micro leading-none text-[var(--text-faint)]">{project.identifier}</span>
        {/if}
      </span>
      <OpenCountChip projectId={project.id} />
    {:else}
      <img src="/logo.webp" alt="" width="20" height="20" class="header-icon rounded-md shrink-0" />
      <span
        class="header-title min-w-0 font-display text-heading font-semibold tracking-tight text-[var(--text)]"
      >
        {workspaceTitle}
      </span>
    {/if}
    <ChevronDown size={16} class="header-chevron shrink-0 text-[var(--text-faint)]" aria-hidden="true" />
  </button>

  {#if !signedOut}
    <button
      type="button"
      class="header-action shrink-0 grid place-items-center rounded-lg"
      aria-label="Search"
      onclick={onSearch}
    >
      <Search size={20} />
    </button>
  {/if}
  {#if showInbox}
    <a
      class="header-action relative shrink-0 grid place-items-center rounded-lg"
      href="#/inbox"
      aria-label={inboxLabel}
      aria-current={route === "/inbox" ? "page" : undefined}
      use:navLink={navigate}
    >
      <Inbox size={20} />
      {#if inboxCount}
        <span class="header-dot" aria-hidden="true"></span>
      {/if}
    </a>
  {/if}
  {#if settingsHref}
    <a
      class="header-action shrink-0 grid place-items-center rounded-lg"
      href={`#${settingsHref}`}
      aria-label="Project settings"
      aria-current={onSettings ? "page" : undefined}
      data-project-settings
      use:navLink={navigate}
    >
      <Settings size={20} />
    </a>
  {/if}
</header>

<style>
  .mobile-header {
    -webkit-tap-highlight-color: transparent;
  }
  .header-switch,
  .header-action {
    color: var(--text-muted);
    transition: background-color 150ms var(--ease-out-expo), color 150ms var(--ease-out-expo);
    touch-action: manipulation;
  }
  .header-switch:active,
  .header-action:active {
    background: var(--sidebar-hover);
  }
  @media (hover: hover) {
    .header-action:hover {
      color: var(--text);
      background: var(--sidebar-hover);
    }
    .header-switch:hover {
      background: var(--sidebar-hover);
    }
  }
  /* Three actions sit beside the title in a project. At large text sizes a
     rem-sized target would starve the title, so each stays between 44px and
     48px: always a full thumb target, never more than one needs. */
  .header-action {
    width: clamp(44px, 2.75rem, 48px);
    height: clamp(44px, 2.75rem, 48px);
  }
  .header-action[aria-current="page"] {
    color: var(--sidebar-accent);
  }
  .header-icon {
    width: 1.5rem;
    height: 1.5rem;
  }
  /* A long project name gets a second line before it is cut (one on
     Overview, where the identifier takes the second), which is enough for
     nearly every real name; the Projects panel shows it whole. */
  .header-title {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
    line-height: 1.15;
  }
  /* One line cuts mid-word: a clamp would stop before a long first word and
     leave only "An…". */
  .header-title[data-lines="1"] {
    display: block;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .header-switch :global(.header-chevron) {
    transition: transform 180ms var(--ease-out-expo);
  }
  .header-switch[aria-expanded="true"] :global(.header-chevron) {
    transform: rotate(180deg);
  }
  .header-dot {
    position: absolute;
    top: 0.6875rem;
    right: 0.625rem;
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 999px;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--chrome);
  }
  @media (prefers-reduced-motion: reduce) {
    .header-switch,
    .header-action,
    .header-switch :global(.header-chevron) {
      transition: none;
    }
  }
</style>
