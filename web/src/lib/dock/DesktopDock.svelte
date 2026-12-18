<script lang="ts">
  // LIF-552: the desktop Dock. A fixed icon strip (workspace and project
  // shortcuts) beside a column of the current project's views. Collapsed, the
  // column folds into the strip, so every view stays one click away. Layout
  // owns the aside, its width, the resize handle and every menu this opens.
  import { untrack, type Snippet } from "svelte";
  import {
    Bot, ChevronsUpDown, Ellipsis, HelpCircle, Home, Inbox, LogIn, Monitor, Moon,
    PanelLeftClose, PanelLeftOpen, Plus, Search, Settings, Sun, UserCheck,
  } from "lucide-svelte";
  import type { AuthUser, Project } from "../api";
  import ProjectIcon from "../ProjectIcon.svelte";
  import { navLink } from "../navLink";
  import { portal } from "../actions/portal";
  import { loginRouteFor } from "../loginRedirect";
  import { themePreference, resolvedTheme } from "../theme";
  import { toggleShortcutHelp } from "../shortcutHelpState.svelte";
  import { projectViews, type ProjectView } from "./views";

  let {
    route,
    navigate,
    user,
    signedOut,
    project,
    shortcuts,
    projectHref,
    collapsed,
    onToggle,
    onProjects,
    onSearch,
    onTheme,
    onProjectMenu,
    onCreate,
    inboxCount,
    assignedCount,
    activeAgents,
    recents,
  }: {
    route: string;
    navigate: (path: string) => void;
    user: AuthUser | null;
    signedOut: boolean;
    project: Project | null;
    shortcuts: Project[];
    projectHref: (p: Project) => string;
    collapsed: boolean;
    onToggle: () => void;
    onProjects: (trigger: HTMLElement) => void;
    onSearch: () => void;
    onTheme: (e: MouseEvent) => void;
    onProjectMenu: (e: MouseEvent, p: Project) => void;
    onCreate: (e: MouseEvent) => void;
    inboxCount: number | null;
    assignedCount: number | null;
    activeAgents: number | null;
    recents?: Snippet;
  } = $props();

  const modKey = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";

  // Query strings (a milestone's ?check=) never change which view is current.
  let path = $derived((route.split("?")[0] || "/").toLowerCase());
  function on(target: string): boolean {
    const t = target.toLowerCase();
    return path === t || path.startsWith(t + "/");
  }
  function viewHref(p: Project, slug: string): string {
    return `/${p.identifier}/${slug}`;
  }

  let views = $derived(project ? projectViews(project) : []);
  const groupLabels: Record<ProjectView["group"], string | null> = {
    work: null,
    planning: "Planning",
    library: "Library",
    activity: null,
  };
  let groups = $derived(
    (["work", "planning", "library", "activity"] as const)
      .map((group) => ({ group, items: views.filter((v) => v.group === group) }))
      .filter((g) => g.items.length > 0),
  );

  let themePref = $derived($themePreference);
  let themeResolved = $derived($resolvedTheme);
  let userName = $derived(user ? user.display_name || user.username : "");

  function countLabel(n: number): string {
    return n >= 50 ? "50+" : String(n);
  }
  function initials(name: string): string {
    return name.split(/[\s_-]+/).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("");
  }
  function counted(label: string, n: number | null): string {
    return n ? `${label}, ${countLabel(n)}` : label;
  }

  // ── Tooltip ────────────────────────────────────────────────
  // The strip scrolls, and the aside is a size container, so a tooltip
  // positioned inside either would be clipped or trapped. One tooltip lives
  // at the end of <body> and follows the hovered or focused strip control.
  // Touch taps skip it: the tap itself navigates.
  let tipState = $state<{ text: string; top: number; left: number } | null>(null);
  function tip(node: HTMLElement, text: string) {
    let label = text;
    const show = () => {
      const r = node.getBoundingClientRect();
      tipState = { text: label, top: r.top + r.height / 2, left: r.right + 8 };
    };
    const hide = () => { if (tipState !== null) tipState = null; };
    // Blur and destroy can run inside Svelte's teardown, where writing state
    // is forbidden, so they hide on the next microtask.
    const later = () => queueMicrotask(hide);
    const enter = (e: PointerEvent) => { if (e.pointerType !== "touch") show(); };
    const focus = () => { if (node.matches(":focus-visible")) show(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape" && tipState) { hide(); } };
    node.addEventListener("pointerenter", enter);
    node.addEventListener("pointerleave", hide);
    node.addEventListener("focus", focus);
    node.addEventListener("blur", later);
    node.addEventListener("click", hide);
    node.addEventListener("keydown", key);
    return {
      update(next: string) { label = next; },
      destroy() {
        node.removeEventListener("pointerenter", enter);
        node.removeEventListener("pointerleave", hide);
        node.removeEventListener("focus", focus);
        node.removeEventListener("blur", later);
        node.removeEventListener("click", hide);
        node.removeEventListener("keydown", key);
        later();
      },
    };
  }
  // A strip that scrolls under a still pointer would leave the tip behind.
  function hideTip() { if (tipState !== null) tipState = null; }

  // The column eases in when the dock expands, not on every page load.
  let enter = $state(false);
  let wasCollapsed = untrack(() => collapsed);
  $effect(() => {
    if (wasCollapsed && !collapsed) enter = true;
    wasCollapsed = collapsed;
  });
</script>

{#snippet stripLink(href: string, label: string, Icon: typeof Home, active: boolean, count: number | null, dot: boolean, key: string)}
  <a href={`#${href}`} use:navLink={navigate} use:tip={count ? `${label} · ${countLabel(count)}` : label}
    aria-label={counted(label, count)} aria-current={active ? "page" : undefined}
    data-dock-workspace={key}
    class="dock-tile sidebar-destination">
    <Icon size={18} />
    {#if dot && count}<span class="dock-dot" aria-hidden="true"></span>{/if}
  </a>
{/snippet}

{#snippet projectMark(p: Project, size: number)}
  {#if p.emoji}
    <ProjectIcon value={p.emoji} {size} />
  {:else}
    <span class="dock-initials" aria-hidden="true">{p.identifier.slice(0, 2)}</span>
  {/if}
{/snippet}

{#snippet viewRow(v: ProjectView, p: Project)}
  {@const href = viewHref(p, v.slug)}
  <a href={`#${href}`} use:navLink={navigate} aria-current={on(href) ? "page" : undefined}
    data-dock-view={v.slug}
    class="dock-row sidebar-destination">
    <v.icon size={16} class="shrink-0" />
    <span class="min-w-0 flex-1 truncate">{v.label}</span>
  </a>
{/snippet}

<div class="dock sidebar-theme" data-dock data-collapsed={collapsed || undefined}>
  <!-- ── Strip ─────────────────────────────────────────────── -->
  <div class="dock-strip">
    <div class="dock-stack shrink-0 pt-3">
      <a href="#/" use:navLink={navigate} use:tip={"Home"} aria-label="Lific home"
        aria-current={path === "/" ? "page" : undefined} data-dock-workspace="home"
        class="dock-tile dock-home sidebar-destination">
        <img src="/logo.webp" alt="" width="28" height="28" class="dock-logo" />
      </a>
      {#if collapsed}
        <button type="button" class="dock-tile dock-plain" onclick={onToggle}
          use:tip={`Expand sidebar · ${modKey} \\`} aria-label="Expand sidebar" data-dock-toggle>
          <PanelLeftOpen size={18} />
        </button>
      {/if}
      {#if !signedOut}
        <button type="button" class="dock-tile dock-plain" onclick={onSearch}
          use:tip={`Search · ${modKey} K`} aria-label="Search or jump to" data-dock-search>
          <Search size={18} />
        </button>
        {@render stripLink("/inbox", "Inbox", Inbox, path === "/inbox", inboxCount, true, "inbox")}
        {@render stripLink("/assigned", "Assigned to me", UserCheck, path === "/assigned", assignedCount, false, "assigned")}
        {@render stripLink("/agents", "Agent activity", Bot, path === "/agents", activeAgents, true, "agents")}
      {/if}
    </div>
    <hr class="dock-rule" />

    <!-- Scrolls only when the window is short. The way to every project
         stays pinned below it, never scrolled out of reach. -->
    <div class="dock-stack dock-strip-scroll" onscroll={hideTip}>
      {#if collapsed && project}
        <!-- The column, folded: the current project's views as icons. -->
        <nav class="dock-stack" aria-label={`${project.name} views`}>
          {#each groups as g, i (g.group)}
            {#if i > 0}<span class="dock-gap" aria-hidden="true"></span>{/if}
            {#each g.items as v (v.slug)}
              {@const href = viewHref(project, v.slug)}
              <a href={`#${href}`} use:navLink={navigate} use:tip={v.label} aria-label={v.label}
                aria-current={on(href) ? "page" : undefined} data-dock-view={v.slug}
                class="dock-tile sidebar-destination">
                <v.icon size={18} />
              </a>
            {/each}
          {/each}
          {#if !signedOut}
            {@const href = `/${project.identifier}/settings`}
            <a href={`#${href}`} use:navLink={navigate} use:tip={"Project settings"} aria-label="Project settings"
              aria-current={on(href) ? "page" : undefined} data-dock-view="settings"
              class="dock-tile sidebar-destination">
              <Settings size={18} />
            </a>
          {/if}
        </nav>
        <hr class="dock-rule" />
      {/if}

      <nav class="dock-stack" aria-label="Projects">
        {#each shortcuts as p (p.id)}
          {@const current = project?.id === p.id}
          <a href={`#${projectHref(p)}`} use:navLink={navigate} use:tip={p.name}
            aria-label={p.name} aria-current={current ? "true" : undefined}
            data-dock-project={p.id}
            class="dock-tile dock-project sidebar-destination"
            oncontextmenu={signedOut ? undefined : (e) => onProjectMenu(e, p)}>
            {@render projectMark(p, 20)}
          </a>
        {/each}
      </nav>
    </div>
    <div class="dock-stack shrink-0 pt-1.5">
        <button type="button" class="dock-tile dock-plain" aria-haspopup="dialog"
          use:tip={"All projects"} aria-label="All projects" data-dock-browse
          onclick={(e) => onProjects(e.currentTarget)}>
          <Ellipsis size={18} />
        </button>
        {#if !signedOut}
          <button type="button" class="dock-tile dock-plain" aria-haspopup="menu"
            use:tip={"New project or folder"} aria-label="New project or folder" data-dock-create
            onclick={onCreate}>
            <Plus size={18} />
          </button>
        {/if}
    </div>
    <span class="flex-1" aria-hidden="true"></span>

    <div class="dock-stack shrink-0 pt-2 pb-3">
      <button type="button" class="dock-tile dock-plain" onclick={onTheme}
        use:tip={`Theme: ${themePref}`} aria-label={`Choose theme, current: ${themePref}`} aria-haspopup="menu">
        {#if themePref === "system"}
          <Monitor size={17} />
        {:else if themeResolved === "dark"}
          <Moon size={17} />
        {:else}
          <Sun size={17} />
        {/if}
      </button>
      {#if signedOut || !user}
        <a href={`#${loginRouteFor(route)}`} use:navLink={navigate} use:tip={"Sign in"}
          aria-label="Sign in" data-sign-in class="dock-tile sidebar-destination">
          <LogIn size={18} />
        </a>
      {:else}
        <a href="#/settings" use:navLink={navigate} use:tip={`${userName} · Settings`}
          aria-label="Account settings" aria-current={on("/settings") ? "page" : undefined}
          data-dock-account class="dock-tile dock-account sidebar-destination">
          <span class="dock-avatar">{initials(userName)}</span>
        </a>
      {/if}
    </div>
  </div>

  <!-- ── Column ────────────────────────────────────────────── -->
  {#if !collapsed}
    <div class="dock-column" data-enter={enter || undefined}>
      <div class="dock-head">
        <button type="button" class="dock-switch" data-dock-switch aria-haspopup="dialog"
          aria-label={project ? `Switch project, current: ${project.name}` : "Choose a project"}
          title={project?.name}
          onclick={(e) => onProjects(e.currentTarget)}>
          {#if project}
            <span class="dock-switch-mark">{@render projectMark(project, 18)}</span>
            <span class="dock-switch-name">{project.name}</span>
          {:else}
            <span class="dock-switch-name dock-switch-empty">Choose a project</span>
          {/if}
          <ChevronsUpDown size={15} class="dock-switch-chevron shrink-0" />
        </button>
        <button type="button" class="dock-icon-button" onclick={onToggle} data-dock-toggle
          title={`Collapse sidebar · ${modKey} \\`} aria-label="Collapse sidebar">
          <PanelLeftClose size={16} />
        </button>
      </div>

      <div class="dock-scroll">
        {#if project}
          <nav aria-label={`${project.name} views`}>
            {#each groups as g (g.group)}
              {#if g.group === "activity"}<hr class="dock-column-rule" />{/if}
              {#if groupLabels[g.group]}
                <div class="dock-label">{groupLabels[g.group]}</div>
              {/if}
              {#each g.items as v (v.slug)}{@render viewRow(v, project)}{/each}
            {/each}
          </nav>
          {#if recents}{@render recents()}{/if}
        {:else}
          {#if !signedOut}
            <nav aria-label="Workspace">
              <div class="dock-label dock-label-first">Workspace</div>
              {#each [
                { href: "/", label: "Home", icon: Home, count: null, tone: "plain" },
                { href: "/inbox", label: "Inbox", icon: Inbox, count: inboxCount, tone: "accent" },
                { href: "/assigned", label: "Assigned to me", icon: UserCheck, count: assignedCount, tone: "plain" },
                { href: "/agents", label: "Agent activity", icon: Bot, count: activeAgents, tone: "plain" },
              ] as w (w.href)}
                <a href={`#${w.href}`} use:navLink={navigate} aria-current={path === w.href ? "page" : undefined}
                  title={w.label} class="dock-row sidebar-destination">
                  <w.icon size={16} class="shrink-0" />
                  <span class="min-w-0 flex-1 truncate">{w.label}</span>
                  {#if w.count}<span class="sidebar-count" data-tone={w.tone}>{countLabel(w.count)}</span>{/if}
                </a>
              {/each}
            </nav>
          {/if}
          <nav aria-label="Project shortcuts">
            <div class="dock-label" class:dock-label-first={signedOut}>Projects</div>
            {#each shortcuts as p (p.id)}
              <a href={`#${projectHref(p)}`} use:navLink={navigate} title={p.name} data-dock-project-row={p.id}
                class="dock-row sidebar-destination"
                oncontextmenu={signedOut ? undefined : (e) => onProjectMenu(e, p)}>
                <span class="dock-row-mark">{@render projectMark(p, 16)}</span>
                <span class="min-w-0 flex-1 truncate">{p.name}</span>
              </a>
            {:else}
              <p class="dock-empty">
                {#if signedOut}No published projects yet.{:else}No projects yet. Create one to start tracking work.{/if}
              </p>
            {/each}
            <button type="button" class="dock-row sidebar-destination" aria-haspopup="dialog"
              onclick={(e) => onProjects(e.currentTarget)}>
              <Ellipsis size={16} class="shrink-0" />
              <span class="min-w-0 flex-1 truncate">Browse projects</span>
            </button>
            {#if !signedOut}
              <button type="button" class="dock-row sidebar-destination" aria-haspopup="menu" onclick={onCreate}>
                <Plus size={16} class="shrink-0" />
                <span class="min-w-0 flex-1 truncate">New project or folder</span>
              </button>
            {/if}
          </nav>
        {/if}
      </div>

      <div class="dock-foot">
        {#if project && !signedOut}
          {@const href = `/${project.identifier}/settings`}
          <a href={`#${href}`} use:navLink={navigate} aria-current={on(href) ? "page" : undefined}
            data-dock-view="settings" aria-label="Project settings" class="dock-row sidebar-destination min-w-0 flex-1">
            <Settings size={16} class="shrink-0" />
            <span class="min-w-0 flex-1 truncate">Settings</span>
          </a>
        {:else}
          <span class="flex-1"></span>
        {/if}
        <button type="button" class="dock-icon-button" onclick={() => toggleShortcutHelp()}
          title="Keyboard shortcuts · ?" aria-label="Keyboard shortcuts">
          <HelpCircle size={16} />
        </button>
      </div>
    </div>
  {/if}
</div>

{#if tipState}
  <div use:portal role="tooltip" class="dock-tip"
    style={`top: ${tipState.top}px; left: ${tipState.left}px`}>{tipState.text}</div>
{/if}

<style>
  .dock {
    flex: 1 1 auto;
    min-height: 0;
    min-width: 0;
    display: flex;
    --dock-strip: 3.5rem;
  }

  /* ── Strip ── */
  .dock-strip {
    width: var(--dock-strip);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-subtle);
    border-right: 1px solid var(--sidebar-guide);
  }
  .dock[data-collapsed] .dock-strip { width: 100%; border-right: 0; }
  .dock-stack {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.375rem;
  }
  .dock-strip-scroll {
    flex: 0 1 auto;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    scrollbar-width: none;
    /* Room for the current-project bar and focus rings at the scroll edges. */
    padding-block: 0.125rem;
  }
  .dock-strip-scroll::-webkit-scrollbar { display: none; }
  .dock-gap { height: 0.375rem; flex: none; }
  .dock-rule {
    width: 1.75rem;
    flex: none;
    margin: 0.5rem auto;
    border: 0;
    border-top: 1px solid var(--sidebar-guide);
  }
  .dock-tile {
    position: relative;
    flex: none;
    width: 2.25rem;
    height: 2.25rem;
    display: grid;
    place-items: center;
    border-radius: 0.5625rem;
    color: var(--text-muted);
    transition: transform 120ms var(--ease-out-expo), background-color 120ms, color 120ms;
  }
  .dock-tile:active { transform: scale(0.94); }
  .dock-plain { color: var(--text-faint); }
  @media (hover: hover) {
    .dock-plain:hover { color: var(--text); background: var(--sidebar-hover); }
  }
  .dock .dock-tile[aria-current] {
    color: var(--sidebar-accent);
    background: var(--sidebar-selected);
  }
  .dock .dock-tile[aria-current] > :global(svg) { color: var(--sidebar-accent); }
  /* The current project carries a bar at the strip's edge. */
  .dock .dock-project[aria-current]::before {
    content: "";
    position: absolute;
    left: calc((var(--dock-strip) - 2.25rem) / -2);
    top: 0.375rem;
    bottom: 0.375rem;
    width: 3px;
    border-radius: 0 3px 3px 0;
    background: var(--sidebar-accent);
  }
  .dock-home { width: 2.5rem; height: 2.5rem; }
  .dock-logo { width: 1.75rem; height: 1.75rem; border-radius: 23%; }
  .dock-dot {
    position: absolute;
    top: 0.3125rem;
    right: 0.3125rem;
    width: 0.4375rem;
    height: 0.4375rem;
    border-radius: 999px;
    background: var(--accent);
    box-shadow: 0 0 0 2px var(--bg-subtle);
  }
  .dock-initials {
    width: 1.375rem;
    height: 1.375rem;
    display: grid;
    place-items: center;
    border-radius: 0.375rem;
    background: var(--sidebar-hover);
    color: var(--text-muted);
    font-size: var(--text-micro);
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .dock-avatar {
    width: 1.75rem;
    height: 1.75rem;
    display: grid;
    place-items: center;
    border-radius: 999px;
    background: var(--sidebar-selected);
    color: var(--sidebar-accent);
    font-size: var(--text-caption);
    font-weight: 600;
  }
  .dock .dock-account[aria-current] { background: transparent; }
  .dock .dock-account[aria-current] .dock-avatar { box-shadow: 0 0 0 2px var(--sidebar-accent); }

  /* ── Column ── */
  .dock-column {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 0 0.5rem 0.5rem;
    container: dock-column / inline-size;
  }
  .dock-column[data-enter] { animation: dock-in 180ms var(--ease-out-expo); }
  @keyframes dock-in {
    from { opacity: 0; transform: translateX(-0.375rem); }
  }
  .dock-head {
    display: flex;
    align-items: center;
    gap: 0.125rem;
    min-height: 3.75rem;
    padding-block: 0.375rem;
  }
  .dock-switch {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.5625rem;
    padding: 0.375rem 0.375rem 0.375rem 0.4375rem;
    border-radius: 0.4375rem;
    text-align: left;
    color: var(--text);
    font-weight: 600;
    font-size: var(--text-body-sm);
    letter-spacing: -0.01em;
    line-height: 1.25;
    transition: background-color 120ms;
  }
  @media (hover: hover) {
    .dock-switch:hover { background: var(--sidebar-hover); }
    .dock-switch:hover :global(.dock-switch-chevron) { color: var(--text-muted); }
  }
  .dock-switch-mark { flex: none; display: grid; place-items: center; width: 1.375rem; min-height: 1.375rem; }
  .dock-switch-name {
    flex: 1 1 auto;
    min-width: 0;
    /* Two lines, then an ellipsis; the full name is in the title and label. */
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    /* Breaks a word only when it cannot fit a line of its own, so a short
       name never splits at large text sizes. */
    overflow-wrap: break-word;
  }
  .dock-switch-empty { color: var(--text-muted); font-weight: 500; }
  .dock-switch :global(.dock-switch-chevron) { color: var(--text-faint); }
  /* Large text in a narrow column: the name needs the chevron's room more
     than the button needs the hint. It still reads as a menu on hover. */
  @container dock-column (max-width: 11rem) {
    .dock-switch :global(.dock-switch-chevron) { display: none; }
  }
  .dock-icon-button {
    flex: none;
    width: 1.75rem;
    height: 1.75rem;
    display: grid;
    place-items: center;
    border-radius: 0.375rem;
    color: var(--text-faint);
    transition: transform 120ms var(--ease-out-expo), background-color 120ms, color 120ms;
  }
  .dock-icon-button:active { transform: scale(0.94); }
  @media (hover: hover) {
    .dock-icon-button:hover { color: var(--text); background: var(--sidebar-hover); }
  }
  .dock-scroll {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    scrollbar-width: thin;
    scrollbar-color: var(--sidebar-guide) transparent;
  }
  .dock-row {
    width: 100%;
    min-height: 2.1875rem;
    display: flex;
    align-items: center;
    gap: 0.6875rem;
    padding: 0.375rem 0.625rem;
    margin-block: 1px;
    border-radius: 0.375rem;
    text-align: left;
    font-size: var(--text-body-sm);
    font-weight: 475;
  }
  :global(.density-compact) .dock-row { min-height: 1.875rem; padding-block: 0.25rem; }
  .dock-row > :global(svg) { color: var(--text-faint); }
  .dock .dock-row[aria-current="page"] { color: var(--sidebar-accent); font-weight: 600; }
  .dock .dock-row[aria-current="page"] > :global(svg) { color: var(--sidebar-accent); }
  .dock-row-mark { flex: none; display: grid; place-items: center; width: 1rem; min-height: 1rem; }
  .dock-row-mark .dock-initials { width: 1.125rem; height: 1.125rem; font-size: 0.5625rem; }
  .dock-label {
    padding: 1.0625rem 0.625rem 0.3125rem;
    font-size: var(--text-micro);
    font-weight: 600;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  .dock-label-first { padding-top: 0.25rem; }
  .dock-column-rule {
    margin: 0.625rem 0.5rem;
    border: 0;
    border-top: 1px solid var(--sidebar-guide);
  }
  .dock-empty {
    padding: 0.25rem 0.625rem 0.5rem;
    font-size: var(--text-caption);
    color: var(--text-faint);
  }
  .dock-foot {
    flex: none;
    display: flex;
    align-items: center;
    gap: 0.125rem;
    padding-top: 0.375rem;
    border-top: 1px solid var(--sidebar-guide);
  }

  /* ── Tooltip (portaled to <body>) ── */
  .dock-tip {
    position: fixed;
    z-index: 60;
    transform: translateY(-50%);
    pointer-events: none;
    max-width: min(18rem, calc(100vw - 5rem));
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-caption);
    line-height: 1.35;
    overflow-wrap: anywhere;
    background: var(--text);
    color: var(--chrome);
    box-shadow: 0 4px 12px rgb(0 0 0 / 0.18);
    animation: dock-tip-in 120ms var(--ease-out-expo);
  }
  @keyframes dock-tip-in {
    from { opacity: 0; }
  }

  @media (prefers-reduced-motion: reduce) {
    .dock-tile, .dock-icon-button { transition: none; }
    .dock-tile:active, .dock-icon-button:active { transform: none; }
    .dock-column[data-enter], .dock-tip { animation: none; }
  }
  :global(html[data-motion="reduced"]) .dock-tile:active,
  :global(html[data-motion="reduced"]) .dock-icon-button:active { transform: none; }
</style>
