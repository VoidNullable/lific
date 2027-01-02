<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { ChevronRight, Plus, RotateCw } from "lucide-svelte";
  import type { Project } from "../api";
  import { navLink } from "../navLink";
  import { DockPlanning } from "./planning.svelte";
  import {
    SIDEBAR_GROUPS, ensureOpen, loadOpenGroups, saveOpenGroups, toggleGroup,
    type SidebarGroup,
  } from "./sidebarGroups";
  import { currentLeaf, dockItems, groupForRoute, isPlanningSlug, menuItems, type PlanningSlug } from "./views";

  let { project, route, navigate, signedOut }: {
    project: Project;
    route: string;
    navigate: (path: string) => void;
    signedOut: boolean;
  } = $props();

  const GROUP_ITEMS: Record<SidebarGroup, (typeof dockItems)[number]> = {
    issues: dockItems[1],
    planning: dockItems[2],
    library: dockItems[3],
  };
  const OVERVIEW_ITEM = dockItems[0];
  const OverviewIcon = OVERVIEW_ITEM.icon;
  const NOUN: Record<PlanningSlug, string> = {
    plans: "plan",
    modules: "module",
    features: "feature",
    milestones: "milestone",
  };

  let rootEl = $state<HTMLElement | null>(null);
  let openGroups = $state<SidebarGroup[]>(loadOpenGroups());
  let desktop = $state(typeof window === "undefined" || window.matchMedia("(min-width: 48rem)").matches);

  $effect(() => {
    const media = window.matchMedia("(min-width: 48rem)");
    const update = () => { desktop = media.matches; };
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  });

  const leaf = $derived.by(() => {
    const id = route.split(/[/?#]/, 3)[1] ?? "";
    return id.toLowerCase() === project.identifier.toLowerCase() ? currentLeaf(route) : "";
  });
  const activeGroup = $derived(groupForRoute(route, project.identifier));

  $effect(() => {
    if (!desktop) return;
    const group = groupForRoute(route, project.identifier);
    if (!group) return;
    untrack(() => {
      const next = ensureOpen(openGroups, group);
      if (next === openGroups) return;
      openGroups = [...next];
      saveOpenGroups(openGroups);
    });
  });

  function toggle(group: SidebarGroup) {
    openGroups = toggleGroup(openGroups, group);
    saveOpenGroups(openGroups);
    if (group === "planning" && !openGroups.includes("planning")) closeCreate();
  }

  let planning = $state.raw<DockPlanning | null>(null);
  let alive = true;
  onDestroy(() => { alive = false; });

  $effect(() => {
    if (!desktop) return;
    const id = project.id;
    const identifier = project.identifier;
    const isSignedOut = signedOut;
    const instance = new DockPlanning({ id, identifier }, isSignedOut);
    planning = instance;
    return instance.connect();
  });

  const counts = $derived(planning?.counts ?? null);
  const canCreate = $derived(planning?.canCreate ?? false);
  const countsFailed = $derived(!!planning && !counts && !!planning.error);
  const countsLoading = $derived(!!planning && !counts && !planning.error);

  type RowKind = "link" | "populated" | "unused" | "create" | "unknown";
  function rowKind(slug: string): RowKind {
    if (!planning || !isPlanningSlug(slug)) return "link";
    if (!counts) return "unknown";
    if (counts[slug] > 0) return "populated";
    if (canCreate) return "create";
    return "unused";
  }

  const formatCount = (n: number) => n.toLocaleString();
  const titleNoun = (slug: PlanningSlug) => NOUN[slug][0].toUpperCase() + NOUN[slug].slice(1);

  let form = $state<PlanningSlug | null>(null);
  let draft = $state("");
  let formError = $state("");
  let saving = $state(false);
  let createInput = $state<HTMLInputElement | null>(null);

  async function openCreate(slug: PlanningSlug) {
    if (!planning || saving) return;
    form = slug;
    draft = "";
    formError = "";
    await tick();
    createInput?.focus({ preventScroll: true });
    createInput?.select();
  }

  async function cancelCreate() {
    if (saving) return;
    const slug = form;
    form = null;
    draft = "";
    formError = "";
    await tick();
    if (slug) rootEl?.querySelector<HTMLElement>(`[data-dock-leaf="${slug}"]`)?.focus({ preventScroll: true });
  }

  function closeCreate() {
    form = null;
    draft = "";
    formError = "";
  }

  function createKeydown(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    void cancelCreate();
  }

  async function submitCreate(e: SubmitEvent) {
    e.preventDefault();
    const slug = form;
    if (!slug || !planning || saving) return;
    saving = true;
    formError = "";
    let result: Awaited<ReturnType<DockPlanning["create"]>>;
    try {
      result = await planning.create(slug, draft);
    } catch {
      result = { ok: false, error: "" };
    }
    if (!alive) return;
    saving = false;
    if (form !== slug) return;
    if (result.ok) {
      closeCreate();
      navigate(result.path);
      return;
    }
    formError = result.error || `Couldn't create the ${NOUN[slug]}. Try again.`;
    await tick();
    if (alive && form === slug) createInput?.focus({ preventScroll: true });
  }

  $effect.pre(() => {
    if (!desktop || !planning || form || !rootEl) return;
    counts;
    canCreate;
    countsFailed;
    const focused = document.activeElement;
    if (!(focused instanceof HTMLElement) || !rootEl.contains(focused)) return;
    const slug = focused.dataset.dockLeaf;
    if (!slug || !isPlanningSlug(slug)) return;
    void tick().then(() => {
      if (!alive || form || focused.isConnected) return;
      rootEl?.querySelector<HTMLElement>(`[data-dock-leaf="${slug}"]`)?.focus({ preventScroll: true });
    });
  });
</script>

{#if desktop}
<nav class="dock-views" aria-label={`${project.name} views`} bind:this={rootEl}>
  <a href={`#/${project.identifier}/overview`} use:navLink={navigate}
    class="dock-row sidebar-destination"
    data-dock-view="overview"
    aria-current={leaf === "overview" ? "page" : undefined}>
    <OverviewIcon size={16} class="dock-row-icon shrink-0" aria-hidden="true" />
    <span class="min-w-0 flex-1 truncate">{OVERVIEW_ITEM.label}</span>
  </a>

  {#each SIDEBAR_GROUPS as group (group)}
    {@const item = GROUP_ITEMS[group]}
    {@const Icon = item.icon}
    {@const isOpen = openGroups.includes(group)}
    {@const current = activeGroup === group}
    <button type="button"
      class="dock-row dock-group-row sidebar-destination"
      data-dock-group={group}
      data-current={current ? "true" : undefined}
      aria-expanded={isOpen}
      aria-controls={`dock-group-${group}`}
      aria-current={current && !isOpen ? "page" : undefined}
      onclick={() => toggle(group)}>
      <Icon size={16} class="dock-row-icon shrink-0" aria-hidden="true" />
      <span class="min-w-0 flex-1 truncate">{item.label}</span>
      <ChevronRight size={14} class="dock-group-chevron shrink-0" aria-hidden="true" />
    </button>
    <div id={`dock-group-${group}`} class="dock-group-children" hidden={!isOpen}
      aria-busy={group === "planning" && countsLoading ? true : undefined}>
      {#if isOpen}
        {#each menuItems(group) as child (child.slug)}
          {@const ChildIcon = child.icon}
          {@const kind = rowKind(child.slug)}
          {@const isCurrent = leaf === child.slug}
          {@const count = counts && isPlanningSlug(child.slug) ? counts[child.slug] : null}
          {#if kind === "create" && isPlanningSlug(child.slug)}
            {@const slug = child.slug}
            <button type="button"
              class="dock-row dock-leaf is-unused sidebar-destination"
              data-dock-leaf={slug}
              aria-expanded={form === slug}
              aria-controls={`dock-create-${slug}`}
              aria-current={isCurrent ? "page" : undefined}
              aria-label={`${child.label}: none yet. Create the first ${NOUN[slug]}`}
              onclick={() => openCreate(slug)}>
              <ChildIcon size={15} class="dock-row-icon shrink-0" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate">{child.label}</span>
              <Plus size={14} class="dock-leaf-plus shrink-0" aria-hidden="true" />
            </button>
            {#if form === slug}
              <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
              <form id={`dock-create-${slug}`} class="dock-create" data-dock-create={slug}
                aria-label={`New ${NOUN[slug]}`}
                onsubmit={submitCreate} onkeydown={createKeydown}>
                <input bind:this={createInput} type="text" class="dock-create-input"
                  value={draft}
                  oninput={(e) => { draft = e.currentTarget.value; if (formError) formError = ""; }}
                  placeholder="Name" aria-label={`${titleNoun(slug)} name`}
                  aria-invalid={formError ? true : undefined}
                  aria-describedby={formError ? `dock-create-error-${slug}` : undefined}
                  readonly={saving} autocomplete="off" enterkeyhint="done" maxlength={500} />
                {#if formError}
                  <p id={`dock-create-error-${slug}`} class="dock-create-error" role="alert">{formError}</p>
                {/if}
                <div class="dock-create-actions">
                  <button type="button" class="dock-create-btn" disabled={saving} onclick={cancelCreate}>Cancel</button>
                  <button type="submit" class="dock-create-btn is-primary" disabled={saving} aria-busy={saving || undefined}>
                    {saving ? "Creating" : "Create"}
                  </button>
                </div>
              </form>
            {/if}
          {:else}
            <a href={`#/${project.identifier}/${child.slug}`} use:navLink={navigate}
              class="dock-row dock-leaf sidebar-destination"
              class:is-unused={kind === "unused"}
              data-dock-leaf={child.slug}
              aria-current={isCurrent ? "page" : undefined}>
              <ChildIcon size={15} class="dock-row-icon shrink-0" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate">{child.label}</span>
              {#if count !== null && count > 0}
                <span class="dock-group-count">{formatCount(count)}</span>
              {:else if kind === "unused"}
                <span class="sr-only">, none yet</span>
              {:else if kind === "unknown" && countsLoading}
                <span class="dock-leaf-pending" aria-hidden="true"></span>
              {/if}
            </a>
          {/if}
        {/each}
        {#if group === "planning" && countsFailed}
          <button type="button" class="dock-row dock-retry sidebar-destination" data-dock-retry
            aria-label="Counts didn't load. Retry" onclick={() => planning?.retry()}>
            <RotateCw size={14} class="dock-row-icon shrink-0" aria-hidden="true" />
            <span class="min-w-0 flex-1 truncate">Counts didn't load</span>
            <span class="dock-retry-action">Retry</span>
          </button>
        {/if}
      {/if}
    </div>
  {/each}
</nav>
{/if}

<style>
  .dock-views {
    display: flex;
    flex-direction: column;
    padding-top: 0.125rem;
  }
  .dock-row {
    width: 100%;
    min-height: 2.25rem;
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
  @media (prefers-reduced-motion: no-preference) {
    .dock-row {
      transition: background-color 120ms ease-out, color 120ms ease-out, box-shadow 135ms var(--ease-out-expo);
    }
    .dock-row > :global(.dock-group-chevron) {
      transition: transform 150ms var(--ease-out-expo), color 120ms ease-out;
    }
  }

  .dock-row > :global(.dock-row-icon) { color: var(--text-faint); }
  @media (hover: hover) {
    .dock-row:hover > :global(.dock-row-icon) { color: currentColor; }
  }
  .dock-views .dock-row.dock-leaf { color: var(--text); }
  .dock-views .dock-row.dock-leaf.is-unused:not([aria-current="page"]) { color: var(--text-muted); }
  @media (hover: hover) {
    .dock-views .dock-row.dock-leaf.is-unused:hover:not([aria-current="page"]) { color: var(--text); }
  }
  .dock-views :is(a, button).dock-row[aria-current="page"] {
    color: var(--sidebar-accent);
    background: var(--sidebar-selected);
    font-weight: 600;
  }
  .dock-views :is(a, button).dock-row[aria-current="page"] > :global(.dock-row-icon) { color: var(--sidebar-accent); }
  @media (hover: hover) {
    .dock-views :is(a, button).dock-row[aria-current="page"]:hover {
      background-color: color-mix(in oklab, var(--accent) 15%, var(--chrome));
    }
  }

  .dock-group-row[data-current]:not([aria-current]) { color: var(--text); }
  .dock-group-row[data-current]:not([aria-current]) > :global(.dock-row-icon) { color: var(--sidebar-accent); }
  .dock-row > :global(.dock-group-chevron) { color: var(--text-faint); margin-inline-end: -3px; }
  .dock-group-row[aria-expanded="true"] > :global(.dock-group-chevron) { transform: rotate(90deg); }
  .dock-group-row[data-current] > :global(.dock-group-chevron),
  .dock-row:hover > :global(.dock-group-chevron) { color: var(--text-muted); }
  .dock-views :is(a, button).dock-row[aria-current="page"] > :global(.dock-group-chevron) { color: var(--sidebar-accent); }

  .dock-group-children {
    display: flex;
    flex-direction: column;
    margin: 0.125rem 0 0.25rem 1.1875rem;
    padding-left: 0.375rem;
    border-left: 1px solid var(--sidebar-guide);
  }
  .dock-group-children[hidden] { display: none; }
  .dock-leaf { position: relative; }
  .dock-views :is(a, button).dock-leaf[aria-current="page"]::before {
    content: "";
    position: absolute;
    left: calc(-0.375rem - 2px);
    top: 0.375rem;
    bottom: 0.375rem;
    width: 3px;
    border-radius: 2px;
    background: var(--sidebar-accent);
  }
  .dock-group-count {
    flex-shrink: 0;
    font-variant-numeric: tabular-nums;
    color: color-mix(in oklab, var(--text) 60%, var(--text-muted));
    font-size: var(--text-caption);
  }
  .dock-leaf-pending {
    flex-shrink: 0;
    width: 14px;
    height: 6px;
    border-radius: 3px;
    background: color-mix(in oklab, var(--text) 12%, var(--chrome));
    animation: dock-group-pulse 1.2s ease-in-out infinite;
  }
  @keyframes dock-group-pulse {
    50% { opacity: 0.4; }
  }
  .dock-leaf > :global(.dock-leaf-plus) { color: var(--text-muted); }
  .dock-row:hover > :global(.dock-leaf-plus),
  .dock-leaf:focus-visible > :global(.dock-leaf-plus) { color: var(--text); }

  .dock-retry { color: var(--text-muted); }
  .dock-retry-action { flex-shrink: 0; color: var(--accent); font-weight: 500; }

  .dock-create {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    padding: 0.375rem 0.375rem 0.5rem;
  }
  .dock-create .dock-create-input {
    display: block;
    width: 100%;
    height: 1.875rem;
    padding: 0 0.5rem;
    border-radius: 0.375rem;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: var(--text-body-sm);
    outline: none;
  }
  .dock-create .dock-create-input::placeholder { color: var(--text-faint); }
  .dock-create .dock-create-input[readonly] { opacity: 0.7; }
  .dock-create-error {
    margin: 0;
    font-size: var(--text-caption);
    line-height: 1.35;
    color: var(--error);
    overflow-wrap: anywhere;
  }
  .dock-create-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.375rem;
  }
  .dock-create-btn {
    min-height: 1.75rem;
    padding: 0 0.625rem;
    border-radius: 0.375rem;
    color: var(--text-muted);
    font-size: var(--text-caption);
    transition: background-color 130ms ease, color 130ms ease;
  }
  .dock-create-btn:hover { background: var(--sidebar-hover); color: var(--text); }
  .dock-create-btn.is-primary {
    background: var(--btn-success);
    color: var(--btn-success-text);
    font-weight: 500;
  }
  .dock-create-btn.is-primary:hover { background: var(--btn-success-hover); color: var(--btn-success-text); }
  .dock-create-btn:disabled { opacity: 0.7; cursor: progress; }

  @container dock-column (max-width: 8rem) {
    .dock-row { padding-inline: 0.45rem; gap: 0.43rem; }
  }
</style>
