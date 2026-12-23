<script lang="ts">
  // Features index at /{PROJECT}/features (LIF-506), dashboard family:
  // which capabilities exist, where each lives and how much work is open.
  //
  // Filter before splitting active from archived. The module index counts
  // matching Features across both sections, including those without a home.

  import { getContext, tick, type Snippet } from "svelte";
  import { CircleDot, Layers, Plus, Search, X } from "lucide-svelte";
  import Breadcrumbs from "../lib/Breadcrumbs.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import KeyHints from "../lib/planning/shared/KeyHints.svelte";
  import { listFeatures, listProjects, updateFeature, type Feature, type Project } from "../lib/api";
  import { cacheProjects, cachedProject } from "../lib/sync/readModel.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { isTypingContext } from "../lib/shortcuts";
  import { colorForName } from "../lib/labelColors";
  import { toast } from "../lib/toast/toast.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { createFeatureNamed } from "../lib/planning/shared/create";
  import FeatureIcon from "../lib/planning/features/FeatureIcon.svelte";
  import FeatureRows from "../lib/planning/features/FeatureRows.svelte";
  import { groupByHome, matchingFeatures, splitIndex } from "../lib/planning/features/model";

  let {
    navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  let project = $state<Project | null>(null);
  let features = $state<Feature[]>([]);
  let loading = $state(true);
  let error = $state("");
  let creating = $state(false);
  let createName = $state("");
  let createIcon = $state("");
  let createError = $state("");
  let createBusy = $state(false);
  let createInput = $state<HTMLInputElement | null>(null);
  let createOpener: HTMLElement | null = null;
  let listEl = $state<HTMLElement | null>(null);
  let scrollEl: HTMLDivElement;
  let searchEl = $state<HTMLInputElement>();
  let search = $state("");
  let openOnly = $state(false);
  let selected = $state<number | null | "all">("all");
  let savingIcons = $state(0);
  let generation = 0;
  let revision = 0;

  const canEdit = $derived(projectRole.canEdit && !isSignedOut());
  const modules = $derived(groupByHome(features));
  const hasModules = $derived(modules.length > 1);
  const current = $derived(modules.find((m) => m.id === selected));
  const matches = $derived(matchingFeatures(features, search, openOnly));
  const counts = $derived(new Map(groupByHome(matches).map((m) => [m.id, m.rows.length])));
  const visible = $derived(current ? matches.filter((f) => f.module_id === current?.id) : matches);
  const groups = $derived(splitIndex(visible));
  const filtered = $derived(!!search.trim() || openOnly || !!current);

  const topbarCtx = getContext<{ set: (s: Snippet | undefined) => void } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbar);
    return () => topbarCtx?.set(undefined);
  });

  $effect(() => {
    void load(projectIdentifier);
  });

  $effect(() =>
    startAutoRefresh({
      refresh: () => (project ? refresh(project.id) : undefined),
      isBusy: () => creating || savingIcons > 0,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (event.type === "project.updated" && project !== null && event.project_id === project.id),
      realtimeDebounceMs: 400,
    }),
  );

  async function load(identifier: string) {
    const gen = ++generation;
    loading = true;
    error = "";
    creating = false;
    createName = "";
    createIcon = "";
    createError = "";
    search = "";
    openOnly = false;
    selected = "all";
    project = null;
    features = [];
    let found = cachedProject(identifier);
    if (!found) {
      const res = await listProjects();
      if (gen !== generation) return;
      if (!res.ok) {
        error = res.error;
        loading = false;
        return;
      }
      cacheProjects(res.data);
      found = res.data.find((p) => p.identifier === identifier) ?? null;
    }
    if (!found) {
      error = `Project ${identifier} not found`;
      loading = false;
      return;
    }
    project = found;
    void loadProjectRole(found.id);
    const res = await directory(found.id);
    if (gen !== generation) return;
    if (res.ok) features = res.data;
    else error = res.error;
    loading = false;
  }

  async function directory(projectId: number) {
    const items: Feature[] = [];
    const limit = 500;
    for (;;) {
      const res = await listFeatures({ project_id: projectId, limit, offset: items.length });
      if (!res.ok) return res;
      items.push(...res.data);
      if (res.data.length < limit) return { ...res, data: items };
    }
  }

  async function refresh(projectId: number) {
    const rev = ++revision;
    const res = await directory(projectId);
    if (project?.id === projectId && rev === revision && res.ok) features = res.data;
  }

  async function setIcon(feature: Feature, value: string) {
    if (!canEdit || (feature.emoji ?? "") === value) return;
    revision++;
    savingIcons++;
    const res = await updateFeature(feature.id, { emoji: value || null });
    savingIcons--;
    if (project?.id !== feature.project_id) return;
    if (res.ok) feature.emoji = res.data.emoji;
    else toast(`Couldn't change the icon: ${res.error}`, { kind: "error" });
  }

  function selectModule(id: typeof selected) {
    selected = id;
    scrollEl.scrollTop = 0;
  }

  function resetFilters() {
    search = "";
    openOnly = false;
    selectModule("all");
    searchEl?.focus();
  }

  async function startCreate() {
    if (!canEdit) return;
    createOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    creating = true;
    createError = "";
    scrollEl.scrollTop = 0;
    await tick();
    createInput?.focus();
  }

  function cancelCreate() {
    creating = false;
    createName = "";
    createIcon = "";
    createError = "";
    const back = createOpener;
    createOpener = null;
    if (back?.isConnected) back.focus();
  }

  async function submitCreate() {
    const name = createName.trim();
    if (!project || !name || createBusy) return;
    createBusy = true;
    createError = "";
    const gen = generation;
    const res = await createFeatureNamed(project, name, {
      emoji: createIcon || undefined,
      module_id: current?.id ?? undefined,
    });
    createBusy = false;
    if (gen !== generation) return;
    if (!res.ok) {
      createError = res.error;
      return;
    }
    creating = false;
    createName = "";
    createIcon = "";
    if (res.route) navigate(res.route);
  }

  function rows(): HTMLAnchorElement[] {
    return [...(listEl?.querySelectorAll<HTMLAnchorElement>("[data-feature-row]") ?? [])]
      .filter((row) => !row.closest("details:not([open])"));
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || isTypingContext() || e.defaultPrevented || creating) return;
    if (e.key === "/" && features.length) {
      e.preventDefault();
      searchEl?.select();
      return;
    }
    if (e.key === "c" && canEdit && !loading && !error) {
      e.preventDefault();
      void startCreate();
      return;
    }
    if (e.key !== "j" && e.key !== "k") return;
    const list = rows();
    if (list.length === 0) return;
    e.preventDefault();
    const at = list.indexOf(document.activeElement as HTMLAnchorElement);
    const next = at < 0 ? 0 : Math.max(0, Math.min(list.length - 1, at + (e.key === "j" ? 1 : -1)));
    list[next].focus();
    list[next].scrollIntoView({ block: "nearest" });
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet topbar()}
  <div class="flex items-center gap-3 px-3 sm:px-6 py-2 w-full min-h-12">
    <div class="flex items-center gap-1.5 min-w-0">
      <Breadcrumbs
        segments={[
          { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true },
          { label: "Features" },
        ]}
      />
    </div>
    {#if isSignedOut()}
      <div class="ml-auto shrink-0"><SignInButton /></div>
    {:else if canEdit && !error && !loading && features.length > 0}
      <div class="ml-auto shrink-0">
        <button
          type="button"
          class="inline-flex items-center gap-1 h-8 px-3 rounded-md text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                 hover:bg-[var(--btn-success-hover)] transition-colors motion-safe:active:scale-[0.97]
                 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
          title="New feature (C)"
          onclick={startCreate}
        >
          <Plus size={14} /> Feature
        </button>
      </div>
    {/if}
  </div>
{/snippet}

<div class="features h-full overflow-y-auto" bind:this={scrollEl}>
  <div class="max-w-[1320px] mx-auto px-4 sm:px-6 md:px-10 pb-12" class:pt-7={loading || !!error}>
    {#if loading}
      <div class="pb-5 border-b border-[var(--border)] flex flex-col gap-2.5">
        <Skeleton variant="bar" class="h-7 w-40" />
        <Skeleton variant="bar" class="h-3.5 w-72" />
      </div>
      <div class="pt-6 flex flex-col">
        {#each [0, 1, 2] as row (row)}
          <div class="flex items-center gap-4 py-3.5 border-b border-[var(--border)]">
            <Skeleton variant="bar" class="h-3 w-[9ch] shrink-0" />
            <Skeleton variant="bar" class="h-3.5 w-36 shrink-0" />
            <Skeleton variant="bar" class="h-3 flex-1 max-w-[420px]" />
          </div>
        {/each}
      </div>
    {:else if error}
      <ErrorState title="Couldn't load features" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => load(projectIdentifier)}
        >
          Try again
        </button>
      </ErrorState>
    {:else}
      <header>
        <div class="flex items-center gap-3">
          <h1 class="text-[1.9rem] font-semibold tracking-tight leading-tight text-[var(--text)]">Features</h1>
          {#if features.length}
            <span class="result-count" data-testid="features-note" aria-live="polite">
              {filtered ? `${visible.length} of ${features.length}` : features.length}
            </span>
          {/if}
        </div>
        {#if features.length}
          <div class="tools">
            <label class="search">
              <Search size={16} />
              <input
                bind:this={searchEl} bind:value={search}
                placeholder="Find a feature…" aria-label="Search features by name, ID or module"
                oninput={() => (scrollEl.scrollTop = 0)}
                onkeydown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    if (search) search = "";
                    else searchEl?.blur();
                  } else if (e.key === "Enter") {
                    e.preventDefault();
                    rows()[0]?.click();
                  }
                }}
              />
              {#if search}
                <button type="button" aria-label="Clear search" onclick={() => { search = ""; searchEl?.focus(); }}><X size={15} /></button>
              {:else}
                <kbd class="pointer-coarse:hidden">/</kbd>
              {/if}
            </label>
            {#if hasModules}
              <select aria-label="Filter by module" value={current?.id === null ? "none" : current?.id ?? "all"}
                onchange={(e) => {
                  const id = e.currentTarget.value;
                  selectModule(id === "all" ? "all" : id === "none" ? null : Number(id));
                }}
              >
                <option value="all">All modules</option>
                {#each modules as m (m.id)}
                  <option value={m.id ?? "none"}>{m.name}</option>
                {/each}
              </select>
            {/if}
            <button class="toggle" type="button" aria-pressed={openOnly}
              onclick={() => { openOnly = !openOnly; scrollEl.scrollTop = 0; }}>
              <CircleDot size={15} /> Open issues
            </button>
          </div>
        {/if}
      </header>

      <div class="directory" class:with-modules={hasModules}>
        {@render results()}
        {#if hasModules}
          <nav class="modules" aria-label="Filter features by module">
            <h2>Modules</h2>
            <button type="button" aria-pressed={!current} onclick={() => selectModule("all")}>
              <Layers size={15} /> All modules <span class="amount">{matches.length}</span>
            </button>
            {#each modules as m (m.id)}
              <button type="button" aria-pressed={current?.id === m.id} onclick={() => selectModule(m.id)}>
                <span class="marker" style:background={m.id === null ? "var(--text-faint)" : colorForName(m.name)}></span>
                <span class="truncate" title={m.name}>{m.name}</span>
                <span class="amount">{counts.get(m.id) ?? 0}</span>
              </button>
            {/each}
          </nav>
        {/if}
      </div>
    {/if}

    {#snippet results()}
      <div class="min-w-0" bind:this={listEl}>
        {#if creating}
          <form
            class="create flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 px-2 border-b border-[var(--border)]"
            onsubmit={(e) => {
              e.preventDefault();
              void submitCreate();
            }}
          >
            <FeatureIcon tile title={createName} value={createIcon}
              onchange={(value) => { createIcon = value; void tick().then(() => createInput?.focus()); }} />
            <label for="feature-create-name" class="sr-only">Feature name</label>
            <input
              id="feature-create-name"
              bind:this={createInput}
              bind:value={createName}
              class="flex-1 min-w-[12rem] bg-transparent outline-none text-body-sm font-medium text-[var(--text)]
                     placeholder:text-[var(--text-faint)] placeholder:font-normal"
              placeholder={current?.id ? `New feature in ${current.name}` : "Name a capability, like Refunds"}
              autocomplete="off"
              maxlength="200"
              aria-invalid={createError ? "true" : undefined}
              aria-describedby={createError ? "feature-create-error" : "feature-create-hint"}
              disabled={createBusy}
              onkeydown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  e.stopPropagation();
                  cancelCreate();
                }
              }}
            />
            <span id="feature-create-hint" class="pointer-coarse:hidden text-micro text-[var(--text-faint)]">
              Enter to create · Esc to cancel
            </span>
            <button
              type="submit"
              class="text-caption font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-2.5 py-1 rounded-md pointer-coarse:min-h-10 pointer-coarse:px-3.5
                     hover:bg-[var(--btn-success-hover)] transition-colors disabled:opacity-50"
              disabled={!createName.trim() || createBusy}
            >
              {createBusy ? "Creating…" : "Create"}
            </button>
            <button
              type="button"
              disabled={createBusy}
              class="text-caption text-[var(--text-muted)] px-2 py-1 rounded-md pointer-coarse:min-h-10 pointer-coarse:px-3 hover:bg-[var(--bg-subtle)] hover:text-[var(--text)] transition-colors"
              onclick={cancelCreate}
            >
              Cancel
            </button>
            {#if createError}
              <p id="feature-create-error" class="basis-full m-0 text-caption text-[var(--error)]" role="alert">{createError}</p>
            {/if}
          </form>
        {/if}

        {#if features.length === 0}
          {#if !creating}
            <div class="empty py-10 flex flex-col items-start gap-2 max-w-[56ch]" data-testid="features-empty">
              <p class="text-heading font-medium text-[var(--text)]">No features in {projectIdentifier} yet</p>
              <p class="text-[0.95rem] text-[var(--text-muted)] leading-relaxed">
                Make one when a capability keeps coming back, like refunds, to keep its Plans and Issues in one place.
                Issues and Plans work the same without it.
              </p>
              {#if canEdit}
                <button
                  type="button"
                  class="mt-2 inline-flex items-center gap-1.5 h-8 px-3 rounded-md text-body-sm text-[var(--text-muted)] border border-[var(--border)]
                         hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
                  onclick={startCreate}
                >
                  <Plus size={14} /> New feature
                </button>
              {/if}
            </div>
          {/if}
        {:else if visible.length === 0}
          <div class="py-10 flex flex-col items-start gap-2">
            <p class="text-heading font-medium text-[var(--text)]">No matching features</p>
            <button type="button" class="text-body-sm text-[var(--accent)] hover:underline" onclick={resetFilters}>Clear filters</button>
          </div>
        {:else}
          {#key [projectIdentifier, search, selected, openOnly].join(":")}
            <div data-testid="features-active">
              {#if groups.active.length > 0}
                <FeatureRows features={groups.active} project={projectIdentifier} {navigate} onIcon={canEdit ? setIcon : undefined} />
              {/if}
            </div>
            {#if groups.archived.length > 0}
              <section class:mt-9={groups.active.length > 0} aria-labelledby="features-archived" data-testid="features-archived">
                <h2 id="features-archived" class="flex items-center gap-2 mb-2 text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)]">
                  Archived <span class="tabular-nums">{groups.archived.length}</span>
                </h2>
                <FeatureRows features={groups.archived} project={projectIdentifier} {navigate} onIcon={canEdit ? setIcon : undefined} muted />
              </section>
            {/if}
          {/key}
          <KeyHints
            hints={[
              { keys: ["J", "K"], label: "move" },
              { keys: ["Enter"], label: "open" },
              ...(canEdit ? [{ keys: ["C"], label: "new feature" }] : []),
            ]}
          />
        {/if}
      </div>
    {/snippet}
  </div>
</div>

<style>
  .features {
    --chart-hover: color-mix(in oklab, var(--text) 4.5%, transparent);
    container-type: inline-size;
    scroll-padding-top: 6.5rem;
  }
  header, .tools, .toggle, .search, .modules button {
    display: flex;
    align-items: center;
  }
  header {
    position: sticky;
    top: 0;
    z-index: 5;
    background: var(--bg);
    justify-content: space-between;
    gap: 1rem;
    padding: 1.6rem 0 1.3rem;
  }
  .result-count, .amount { font-variant-numeric: tabular-nums; color: var(--text-faint); }
  .result-count { font-size: 1rem; }
  .tools { gap: 0.6rem; }
  .toggle, .search, select {
    height: 2.25rem;
    padding: 0 0.75rem;
    gap: 0.5rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text-muted);
    font-size: 0.85rem;
    background: var(--bg);
  }
  .toggle { white-space: nowrap; }
  .toggle:hover, .modules button:hover { background: var(--bg-subtle); color: var(--text); }
  .toggle[aria-pressed="true"], .modules button[aria-pressed="true"] {
    color: var(--accent);
    background: var(--accent-subtle);
    border-color: color-mix(in oklab, var(--accent) 50%, transparent);
  }
  .search { width: 17rem; min-width: 0; background: var(--bg-subtle); }
  .search:focus-within { border-color: var(--accent); }
  .search input { min-width: 0; flex: 1; outline: none; color: var(--text); }
  .search input::placeholder { color: var(--text-faint); }
  .search kbd { border: 1px solid var(--border); padding: 0 0.3rem; border-radius: 4px; font-size: 0.72rem; }
  select { display: none; max-width: 12rem; }
  .directory.with-modules {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 13.5rem;
    align-items: start;
    gap: clamp(1.5rem, 3cqi, 3rem);
  }
  .modules {
    position: sticky;
    top: 5.75rem;
    max-height: calc(100dvh - 11rem);
    overflow-y: auto;
    border-left: 1px solid var(--border);
    padding-left: 1.25rem;
  }
  .modules h2 {
    margin: 0.5rem 0.65rem 0.7rem;
    color: var(--text-faint);
    font-size: 0.7rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.1em;
  }
  .modules button {
    width: 100%;
    gap: 0.65rem;
    padding: 0.5rem 0.65rem;
    border-radius: 0.4rem;
    margin: 0.1rem 0;
    font-size: 0.85rem;
    color: var(--text-muted);
  }
  .modules .marker { flex: none; width: 0.5rem; height: 0.5rem; border-radius: 2px; margin-inline: 0.2rem; }
  .amount { margin-left: auto; font-size: 0.77rem; }
  .modules button[aria-pressed="true"] .amount { color: inherit; }
  .create { margin-bottom: 1rem; }
  @container (max-width: 990px) {
    .modules { display: none; }
    .directory.with-modules { display: block; }
    select { display: block; min-width: 0; }
    .search { width: 13.5rem; }
  }
  /* Search keeps a readable width: the module select (as wide as its
     longest name) and the toggle wrap under it before squeezing it. */
  @container (max-width: 795px) {
    header { flex-wrap: wrap; padding: 1.05rem 0; gap: 0.8rem; }
    .tools { width: 100%; flex-wrap: wrap; }
    .search { flex: 1 1 12rem; }
    select { flex: 0 1 auto; min-width: 8rem; max-width: 13rem; }
  }
  @container (max-width: 640px) {
    .tools:has(select) .search { flex-basis: 100%; }
    select { flex: 1 1 0; max-width: none; }
    header { position: static; }
  }
  @container (max-width: 520px) {
    .toggle, .search, select { height: 2.5rem; }
    .search input, select { font-size: 1rem; }
  }
  @media (max-height: 520px) {
    header { position: static; }
    .modules { position: static; max-height: none; }
  }
</style>
