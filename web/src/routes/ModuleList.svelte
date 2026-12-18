<script lang="ts">
  // LIF-121 — Modules list view.
  //
  // Mirrors the shape of PageList: a top-level browsing surface within
  // a project. Modules are grouped by their lifecycle status (active /
  // planned / paused / done / cancelled / backlog) so the user can see
  // what's in flight vs. parked at a glance. Within each group, modules
  // are alpha-sorted (backend already does this in list_modules).
  //
  // Read this with PageList.svelte side-by-side — the routing
  // surfaces and topbar pattern are intentionally parallel.

  import {
    listModules,
    listProjects,
    createModule,
    type Module,
    type Project,
  } from "../lib/api";
  // LIF-442: the per-module issue tallies come from the project's delta read
  // model rather than a bounded `listIssues` fetch, so they stay live and a
  // revisit renders them with no round trip.
  import {
    cacheProjects,
    cachedProject,
    ensureProjectModel,
    setActiveProject,
    type ProjectReadModel,
  } from "../lib/sync/readModel.svelte";
  import { Layers, Plus, ChevronRight, CircleDot, Pause, CircleCheck, CircleX, CircleDashed, Circle } from "lucide-svelte";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import IconPicker from "../lib/IconPicker.svelte";
  import ProgressRing from "../lib/ProgressRing.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import SubTabs from "../lib/SubTabs.svelte";
  import { loadSubTab, saveSubTab } from "../lib/subtab";
  import { getContext } from "svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234

  // LIF-234: modules are project structure — create/edit is maintainer-gated
  // (require_structure_role). A viewer sees them read-only.
  const canEdit = $derived(projectRole.canEdit);

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  let project = $state<Project | null>(null);
  let modules = $state<Module[]>([]);
  let model = $state<ProjectReadModel | null>(null);
  /** Skinny issue rows. Only `module_id` and `status` are read here, both of
   *  which the sync wire shape carries, so no adaptation is needed. */
  let issues = $derived(model?.issueList ?? []);
  let projectLoading = $state(true);
  /** Cold start only — a warm project shows its counts immediately. */
  let loading = $derived(model === null ? projectLoading : model.coldStart);
  let error = $state("");

  // Inline create. Live alongside the existing modules in the list —
  // pressing the toolbar "+ Module" button opens a row at the top of
  // the Active section (the most common destination for a newly
  // declared module).
  let creating = $state(false);
  let createName = $state("");
  let createEmoji = $state("");
  let createError = $state("");
  let createSaving = $state(false);
  // Ref to the inline-create card so a blur that lands on the icon picker
  // (also inside the card) doesn't trip the empty-name auto-cancel.
  let createRowEl = $state<HTMLElement | null>(null);

  // Display order across status groups. Matches the natural lifecycle
  // (active → planned → paused → backlog → done → cancelled) so users
  // looking at "what's happening now" see it at the top.
  const STATUS_ORDER = ["active", "planned", "paused", "backlog", "done", "cancelled"];

  const STATUS_LABEL: Record<string, string> = {
    active: "Active",
    planned: "Planned",
    paused: "Paused",
    backlog: "Backlog",
    done: "Done",
    cancelled: "Cancelled",
  };

  type ModuleTab = "active" | "backlog" | "archive" | "all";
  const MODULE_TAB_IDS = ["active", "backlog", "archive", "all"] as const;
  const TAB_STATUSES: Record<Exclude<ModuleTab, "all">, readonly string[]> = {
    active: ["active", "planned", "paused"],
    backlog: ["backlog"],
    archive: ["done", "cancelled"],
  };

  // LIF-305: persist each project's Modules content slice independently.
  let activeTab = $state<ModuleTab>("active");

  $effect(() => {
    const id = projectIdentifier;
    const savedTab = loadSubTab("modules", id, MODULE_TAB_IDS);
    activeTab = (savedTab ?? "active") as ModuleTab;
    loadData(id, savedTab === null);
  });

  async function loadData(ident: string, applyTabFallback = false) {
    projectLoading = true;
    error = "";
    creating = false;

    // LIF-442: attach to the read model synchronously on a revisit so the
    // counts paint on the first frame instead of waiting for listProjects.
    const cached = cachedProject(ident);
    if (cached) {
      project = cached;
      model = ensureProjectModel(cached.id);
      setActiveProject(cached.id);
    } else {
      project = null;
      model = null;
    }

    const projRes = await listProjects();
    if (!projRes.ok) {
      if (!cached) { error = projRes.error; projectLoading = false; return; }
    } else {
      cacheProjects(projRes.data);
      const found = projRes.data.find((p) => p.identifier === ident);
      if (!found) { error = `Project ${ident} not found`; projectLoading = false; return; }
      if (ident !== projectIdentifier) return;
      project = found;
      model = ensureProjectModel(found.id);
      setActiveProject(found.id);
    }

    const resolved = project;
    if (!resolved) { projectLoading = false; return; }
    loadProjectRole(resolved.id); // LIF-234

    // Modules are project structure, not part of the sync stream, so they
    // stay an ordinary per-navigation fetch. The issue rows behind the
    // per-module counts come from the read model.
    const modRes = await listModules(resolved.id);
    // A slower answer for the project we just left must not replace this one.
    if (ident !== projectIdentifier) return;
    if (modRes.ok) {
      modules = modRes.data;
      if (
        applyTabFallback
        && modRes.data.length > 0
        && !modRes.data.some((m) => TAB_STATUSES.active.includes(m.status))
      ) {
        activeTab = "all";
      }
    }

    projectLoading = false;
  }

  function selectTab(id: string) {
    activeTab = id as ModuleTab;
    saveSubTab("modules", projectIdentifier, id);
  }

  let moduleTabs = $derived.by(() => [
    {
      id: "active",
      label: "Active",
      count: modules.filter((m) => TAB_STATUSES.active.includes(m.status)).length,
    },
    {
      id: "backlog",
      label: "Backlog",
      count: modules.filter((m) => TAB_STATUSES.backlog.includes(m.status)).length,
    },
    {
      id: "archive",
      label: "Archive",
      count: modules.filter((m) => TAB_STATUSES.archive.includes(m.status)).length,
    },
    { id: "all", label: "All", count: modules.length },
  ]);

  let visibleModules = $derived.by(() => {
    if (activeTab === "all") return modules;
    const statuses = TAB_STATUSES[activeTab as Exclude<ModuleTab, "all">];
    return modules.filter((m) => statuses.includes(m.status));
  });

  let emptyTabLabel = $derived(
    activeTab === "active" ? "active" : activeTab === "archive" ? "archived" : "backlog",
  );

  // Modules grouped by status in display order. Each entry is non-empty;
  // empty groups are dropped so the list doesn't look like a settings
  // page full of section headers.
  let grouped = $derived.by(() => {
    const groups: { status: string; mods: Module[] }[] = [];
    for (const s of STATUS_ORDER) {
      const matching = visibleModules
        .filter((m) => m.status === s)
        .sort((a, b) => a.name.localeCompare(b.name));
      if (matching.length > 0) groups.push({ status: s, mods: matching });
    }
    // Surface unknown statuses (forward-compat) at the end.
    const known = new Set(STATUS_ORDER);
    const leftover = visibleModules
      .filter((m) => !known.has(m.status))
      .sort((a, b) => a.name.localeCompare(b.name));
    if (leftover.length > 0) groups.push({ status: "other", mods: leftover });
    return groups;
  });

  function issueCount(moduleId: number): number {
    return issues.filter((i) => i.module_id === moduleId).length;
  }

  // Completion for a single module. Numerator = done-status issues only;
  // denominator = every issue assigned to the module (cancelled counts in
  // the total, per the chosen metric). frac is 0..1, guarded against /0.
  function moduleProgress(moduleId: number): { done: number; total: number; frac: number } {
    const mine = issues.filter((i) => i.module_id === moduleId);
    const done = mine.filter((i) => i.status === "done").length;
    const total = mine.length;
    return { done, total, frac: total > 0 ? done / total : 0 };
  }

  // Portfolio rollup across every module-assigned issue — drives the hero
  // gauge. "In flight" = modules whose lifecycle status is active.
  let portfolio = $derived.by(() => {
    const assigned = issues.filter((i) => i.module_id != null);
    const total = assigned.length;
    const done = assigned.filter((i) => i.status === "done").length;
    const inFlight = modules.filter((m) => m.status === "active").length;
    return {
      total,
      done,
      frac: total > 0 ? done / total : 0,
      inFlight,
      moduleCount: modules.length,
    };
  });

  // Cheap markdown stripper: takes the first non-empty non-heading line
  // and clears the obvious inline markers. Same heuristic as PageList's
  // contentPreview so the visual texture matches.
  function descriptionPreview(content: string): string {
    if (!content.trim()) return "";
    const lines = content.split("\n").filter((l) => l.trim() && !l.startsWith("#"));
    return (lines[0] ?? "").replace(/[*_`\[\]]/g, "").trim().slice(0, 120);
  }

  // ── Inline create ─────────────────────────────────────

  function startCreate() {
    if (!canEdit) return; // LIF-234: module creation is maintainer-gated
    creating = true;
    createName = "";
    createEmoji = "";
    createError = "";
  }

  function cancelCreate() {
    creating = false;
    createName = "";
    createEmoji = "";
    createError = "";
  }

  // Cancel only when the focus is leaving the create card entirely AND
  // nothing's been entered. Clicking the icon picker keeps focus inside
  // the card, so it won't cancel.
  function handleCreateBlur(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    if (next && createRowEl?.contains(next)) return;
    if (!createName.trim() && !createEmoji) cancelCreate();
  }

  async function commitCreate() {
    // A second Enter or tap while the first create is in flight would
    // otherwise make a duplicate module.
    if (!project || createSaving) return;
    const name = createName.trim();
    if (!name) { cancelCreate(); return; }
    createSaving = true;
    createError = "";
    const res = await createModule({
      project_id: project.id,
      name,
      status: "active",
      ...(createEmoji ? { emoji: createEmoji } : {}),
    });
    createSaving = false;
    if (res.ok) {
      modules = [...modules, res.data];
      creating = false;
      createName = "";
      createEmoji = "";
      navigate(`/${projectIdentifier}/modules/${res.data.id}`);
    } else {
      createError = res.error;
    }
  }
</script>

{#snippet topbarContent()}
  <div class="flex items-center gap-3 px-3 sm:px-6 py-2 w-full">
    <!-- Breadcrumb: Project > Modules -->
    <div class="flex min-w-0 items-center gap-1.5">
      <button
        class="hidden sm:block truncate text-body-sm font-mono font-medium text-[var(--text-muted)]
               hover:text-[var(--text)] transition-colors"
        onclick={() => navigate(`/${projectIdentifier}/overview`)}
      >
        {projectIdentifier}
      </button>
      <ChevronRight size={12} class="hidden sm:block text-[var(--text-faint)]" />
      <span class="text-body-sm font-medium text-[var(--text)]">
        Modules
      </span>
      {#if !loading}
        <span
          class="ml-1 text-micro text-[var(--text-faint)] font-medium
                 tabular-nums"
        >
          {modules.length}
        </span>
      {/if}
    </div>

    <!-- Right zone: action -->
    <div class="ml-auto flex items-center gap-1.5 shrink-0">
      {#if canEdit}
        <button
          class="flex items-center gap-1 text-body-sm font-medium
                 text-[var(--btn-success-text)] bg-[var(--btn-success)]
                 px-2.5 py-1 rounded-md hover:bg-[var(--btn-success-hover)]
                 transition-[background-color,transform] duration-150
                 focus-visible:outline-2 focus-visible:outline-offset-2
                 focus-visible:outline-[var(--accent)]
                 motion-safe:active:scale-[0.97] touch-target"
          onclick={startCreate}
          aria-label="New module"
        >
          <Plus size={14} aria-hidden="true" />
          Module
        </button>
      {/if}
    </div>
  </div>
{/snippet}

<!-- Layout follows the space this route actually gets, not the viewport:
     the outer scroller and the centred column are both size containers,
     so an open or collapsed sidebar reflows the hero and the tile grid. -->
<div class="h-full flex flex-col">
  <div class="flex-1 min-h-0 overflow-y-auto @container">
    {#if loading}
      <!-- LIF-281: structural skeleton mirroring the loaded layout — the
           centred column, sub tabs, portfolio hero card (compact ring and
           summary when narrow, ring + four stat blocks when wide), then an
           Active status group of bento tiles. Replaces a bare centered
           spinner so the frame doesn't shift when data arrives. -->
      <div class="max-w-[1100px] mx-auto px-4 py-4 @2xl:px-6 @2xl:py-6 @container">
        <div class="mb-6 flex items-center gap-5 border-b border-[var(--border)] pb-2">
          {#each Array(4) as _, i (i)}
            <Skeleton variant="bar" class="h-3 w-14" />
          {/each}
        </div>

        <!-- Portfolio hero: mirrors the loaded card at both sizes. -->
        <div
          class="mb-6 @2xl:mb-7 rounded-xl bg-[var(--surface)] p-4 @lg:p-5
                 shadow-[0_1px_2px_rgba(0,0,0,0.06)]
                 flex items-center gap-4 @lg:gap-6"
        >
          <Skeleton variant="circle" class="size-16 @lg:size-[116px] shrink-0" />
          <div class="flex flex-col gap-2 flex-1 min-w-0 @lg:hidden">
            <Skeleton variant="bar" class="h-3.5 w-32" />
            <Skeleton variant="bar" class="h-2.5 w-24" />
          </div>
          <div class="hidden @lg:grid grid-cols-2 @2xl:grid-cols-4 gap-x-8 gap-y-3 flex-1 min-w-0">
            {#each Array(4) as _, i (i)}
              <div class="flex flex-col gap-1.5">
                <Skeleton variant="bar" class="h-6 w-12" />
                <Skeleton variant="bar" class="h-2.5 w-16" />
              </div>
            {/each}
          </div>
        </div>

        <!-- One status group (Active): header + two-up tile grid. -->
        <section class="mb-8">
          <div class="flex items-center gap-2 mb-3 px-1">
            <Skeleton variant="circle" class="size-3" />
            <Skeleton variant="bar" class="h-2.5 w-16" />
          </div>
          <div class="grid grid-cols-1 @xl:grid-cols-2 gap-3">
            {#each Array(4) as _, i (i)}
              <div class="rounded-xl bg-[var(--surface)] p-4 shadow-[0_1px_2px_rgba(0,0,0,0.06)]">
                <div class="flex items-start gap-3.5">
                  <Skeleton variant="circle" class="size-[60px]" />
                  <div class="flex-1 min-w-0 flex flex-col gap-2">
                    <Skeleton variant="bar" class="h-4 w-1/2" />
                    <Skeleton variant="bar" class="h-2.5 w-20" />
                    <Skeleton variant="bar" class="h-3 w-4/5 mt-0.5" />
                  </div>
                </div>
              </div>
            {/each}
          </div>
        </section>
      </div>
    {:else if error}
      <ErrorState title="Couldn't load modules" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => loadData(projectIdentifier)}
        >
          Try again
        </button>
        <button
          class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
          onclick={() => navigate(`/${projectIdentifier}/overview`)}
        >
          Project overview
        </button>
      </ErrorState>
    {:else if modules.length === 0 && !creating}
      <!-- Empty state — mascot + charming copy + green CTA, matching the
           issue-list empty state vocabulary. -->
      <div class="max-w-[1100px] mx-auto px-4 py-4 @2xl:px-6 @2xl:py-6">
        <div class="mb-6">
          <SubTabs tabs={moduleTabs} active={activeTab} onselect={selectTab} />
        </div>
        <div class="flex flex-col items-center py-12 @lg:py-20 gap-4 px-2 @lg:px-6 max-w-[480px] mx-auto text-center">
          <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.25} />
          <div class="flex flex-col items-center gap-1.5">
            <p class="text-heading font-medium text-[var(--text)]">No moving parts yet</p>
            <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
              Modules gather related issues into a single arc of work: a feature,
              a release, an effort. Spin one up to start organizing.
            </p>
          </div>
          {#if canEdit}
            <button
              class="flex items-center gap-1.5 mt-1 text-body-sm font-medium
                     text-[var(--btn-success-text)] bg-[var(--btn-success)]
                     px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)]
                     transition-colors"
              onclick={startCreate}
            >
              <Plus size={15} />
              Create a module
            </button>
          {/if}
        </div>
      </div>
    {:else}
      <div class="max-w-[1100px] mx-auto px-4 py-4 @2xl:px-6 @2xl:py-6 @container">
        <div class="mb-6">
          <SubTabs tabs={moduleTabs} active={activeTab} onselect={selectTab} />
        </div>

        <!-- Portfolio hero: aggregate completion gauge + headline tallies.
             The dashboard "moment" unique to the Modules surface. A narrow
             column gets a small ring and a two-line summary of the same
             four numbers, so the modules themselves start above the fold. -->
        <div
          class="mb-6 @2xl:mb-7 rounded-xl bg-[var(--surface)] p-4 @lg:p-5
                 shadow-[0_1px_2px_rgba(0,0,0,0.06)]
                 flex items-center gap-4 @lg:gap-6"
        >
          <span class="contents @lg:hidden">
            <ProgressRing value={portfolio.frac} size={64} stroke={6} color="var(--success)" />
          </span>
          <span class="hidden @lg:contents">
            <ProgressRing value={portfolio.frac} size={116} stroke={9} color="var(--success)" />
          </span>
          <div class="@lg:hidden flex-1 min-w-0">
            <p class="text-body font-medium text-[var(--text)] tabular-nums">
              {#if portfolio.total > 0}
                {portfolio.done} of {portfolio.total} {portfolio.total === 1 ? "issue" : "issues"} done
              {:else}
                No issues in modules yet
              {/if}
            </p>
            <p class="text-caption text-[var(--text-muted)] tabular-nums mt-0.5">
              {portfolio.moduleCount} {portfolio.moduleCount === 1 ? "module" : "modules"} · {portfolio.inFlight} in flight
            </p>
          </div>
          <div class="hidden @lg:grid grid-cols-2 @2xl:grid-cols-4 gap-x-8 gap-y-3 flex-1 min-w-0">
            {@render heroStat(portfolio.moduleCount, "Modules")}
            {@render heroStat(portfolio.inFlight, "In flight")}
            {@render heroStat(portfolio.total, "Issues")}
            {@render heroStat(portfolio.done, "Completed")}
          </div>
        </div>

        <!-- Inline-create row. Lives outside any status group because the
             user hasn't picked a status yet — defaults to Active on commit. -->
        {#if creating}
          <!-- Explicit Create and Cancel buttons sit beside the keyboard
               path so a touch keyboard without a reliable Enter can still
               finish. They wrap under the field when the column is narrow. -->
          <div
            bind:this={createRowEl}
            class="mb-6 flex flex-wrap items-center gap-x-3 gap-y-2 p-3 rounded-xl
                   border-l-2 border-l-[var(--btn-success)]
                   bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]"
          >
            <IconPicker
              value={createEmoji}
              onchange={(v) => { createEmoji = v; }}
            />
            <div class="flex-1 basis-48 min-w-0">
              <!-- svelte-ignore a11y_autofocus -->
              <input
                type="text"
                bind:value={createName}
                class="w-full text-body-lg font-medium bg-transparent
                       border-none outline-none text-[var(--text)]
                       placeholder:text-[var(--text-faint)]"
                placeholder="Module name (e.g. Q1 Launch, Auth, Search rework)"
                aria-label="Module name"
                enterkeyhint="done"
                autofocus
                onkeydown={(e) => {
                  if (e.isComposing) return;
                  if (e.key === "Enter") { e.preventDefault(); commitCreate(); }
                  if (e.key === "Escape") cancelCreate();
                }}
                onblur={handleCreateBlur}
              />
              {#if createError}
                <p class="text-caption text-[var(--error)] mt-1" role="alert">{createError}</p>
              {/if}
              <p class="text-micro text-[var(--text-faint)] mt-1">
                <span class="pointer-coarse:hidden">Enter to create · Esc to cancel · </span>Starts as Active
              </p>
            </div>
            <div class="ml-auto flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                class="text-body-sm text-[var(--text-muted)] px-2.5 py-1 rounded-md
                       hover:bg-[var(--bg-subtle)] hover:text-[var(--text)]
                       transition-colors touch-target"
                onclick={cancelCreate}
              >
                Cancel
              </button>
              <button
                type="button"
                class="text-body-sm font-medium text-[var(--btn-success-text)]
                       bg-[var(--btn-success)] px-2.5 py-1 rounded-md
                       hover:bg-[var(--btn-success-hover)] transition-colors
                       disabled:opacity-50 disabled:cursor-default touch-target"
                disabled={createSaving || !createName.trim()}
                onclick={commitCreate}
              >
                {createSaving ? "Saving…" : "Create"}
              </button>
            </div>
          </div>
        {/if}

        {#if grouped.length === 0 && creating}
          <!-- The create row above is the next action; no empty-state
               prompt to make the same thing twice. -->
        {:else if grouped.length === 0}
          <div class="flex flex-col items-center py-10 @lg:py-14 gap-4 px-2 @lg:px-6 max-w-[480px] mx-auto text-center">
            <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.25} />
            <div class="flex flex-col items-center gap-1.5">
              <p class="text-heading font-medium text-[var(--text)]">No {emptyTabLabel} modules</p>
              <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
                Create a module to start organizing this slice of work.
              </p>
            </div>
            {#if canEdit}
              <button
                class="flex items-center gap-1.5 mt-1 text-body-sm font-medium
                       text-[var(--btn-success-text)] bg-[var(--btn-success)]
                       px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)]
                       transition-colors"
                onclick={startCreate}
              >
                <Plus size={15} />
                Create a module
              </button>
            {/if}
          </div>
        {:else}
          {#each grouped as group (group.status)}
            {@const isActive = group.status === "active"}
            <section class="mb-8 last:mb-0">
              <!-- Group header. Same uppercase-tracking treatment used by
                   IssueList's status group headers and the sidebar section
                   labels for visual continuity. -->
              <div class="flex items-center gap-2 mb-3 px-1">
                {@render statusIcon(group.status, 13)}
                <h2
                  class="text-micro font-semibold uppercase tracking-widest
                         text-[var(--text-muted)]"
                >
                  {STATUS_LABEL[group.status] ?? group.status}
                </h2>
                <span class="text-micro text-[var(--text-faint)] tabular-nums">
                  {group.mods.length}
                </span>
              </div>

              <!-- Bento grid of ring-tiles. The Active group reads as the
                   focal lane: larger rings, two-up at most so each tile has
                   room; other lifecycle groups pack three-up. -->
              <div
                class="grid grid-cols-1 @xl:grid-cols-2 gap-3
                       {isActive ? '' : '@4xl:grid-cols-3'}"
              >
                {#each group.mods as mod (mod.id)}
                  {@const prog = moduleProgress(mod.id)}
                  {@const preview = descriptionPreview(mod.description)}
                  {@const ringSize = isActive ? 60 : 48}
                  <button
                    class="group min-w-0 text-left rounded-xl bg-[var(--surface)] p-4
                           shadow-[0_1px_2px_rgba(0,0,0,0.06)]
                           hover:shadow-[0_6px_16px_rgba(0,0,0,0.10)]
                           transition-[transform,box-shadow] duration-150 ease-[var(--ease-out-expo)]
                           motion-safe:hover:-translate-y-0.5 motion-safe:active:translate-y-0
                           focus-visible:outline-2 focus-visible:outline-offset-2
                           focus-visible:outline-[var(--accent)]"
                    onclick={() =>
                      navigate(`/${projectIdentifier}/modules/${mod.id}`)}
                  >
                    <div class="flex items-start gap-3.5">
                      <ProgressRing
                        value={prog.frac}
                        size={ringSize}
                        stroke={isActive ? 5 : 4}
                        color="var(--success)"
                      >
                        {#snippet label()}
                          {#if prog.total > 0}
                            <span
                              class="font-semibold tabular-nums text-[var(--text)] leading-none"
                              style="font-size: {Math.round(ringSize * 0.26)}px;"
                            >
                              {Math.round(prog.frac * 100)}<span class="text-[0.7em] text-[var(--text-muted)]">%</span>
                            </span>
                          {:else if mod.emoji}
                            <ProjectIcon value={mod.emoji} size={isActive ? 22 : 18} class="text-[var(--text-faint)]" />
                          {:else}
                            <Layers size={isActive ? 20 : 16} class="text-[var(--text-faint)]" />
                          {/if}
                        {/snippet}
                      </ProgressRing>

                      <div class="flex-1 min-w-0">
                        <!-- Long names get two lines, then an ellipsis
                             with the full name on hover; unbroken strings
                             break instead of widening the tile. -->
                        <div class="flex items-start gap-1.5 text-body-lg">
                          {#if mod.emoji}
                            <span class="shrink-0 flex h-[1lh] items-center text-[var(--text-muted)]">
                              <ProjectIcon value={mod.emoji} size={15} />
                            </span>
                          {/if}
                          <span
                            class="min-w-0 font-medium text-[var(--text)] line-clamp-2 [overflow-wrap:anywhere]"
                            title={mod.name}
                          >
                            {mod.name}
                          </span>
                        </div>
                        <p class="text-caption text-[var(--text-muted)] tabular-nums mt-1">
                          {#if prog.total > 0}
                            {prog.done}/{prog.total} done
                          {:else}
                            No issues yet
                          {/if}
                        </p>
                        {#if preview}
                          <p class="text-body-sm text-[var(--text-faint)] line-clamp-2 mt-1.5 leading-snug [overflow-wrap:anywhere]">
                            {preview}
                          </p>
                        {/if}
                      </div>
                    </div>
                  </button>
                {/each}
              </div>
            </section>
          {/each}
        {/if}
      </div>
    {/if}
  </div>
</div>

<!--
  Status icon snippet. The vocabulary is shared with IssueList /
  IssueDetail's status icons — same shapes for done/cancelled/active
  so modules and issues read as part of the same lifecycle language,
  with planned/paused added for module-specific states.
-->
<!-- Portfolio hero stat: big number over an uppercase label. -->
{#snippet heroStat(value: number, label: string)}
  <div>
    <p class="text-title font-display tracking-tight tabular-nums text-[var(--text)] leading-none">
      {value}
    </p>
    <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mt-1">
      {label}
    </p>
  </div>
{/snippet}

{#snippet statusIcon(status: string, size: number)}
  {#if status === "active"}
    <CircleDot {size} class="text-[var(--accent)]" />
  {:else if status === "planned"}
    <Circle {size} class="text-[var(--text-muted)]" />
  {:else if status === "paused"}
    <Pause {size} class="text-[var(--text-muted)]" />
  {:else if status === "done"}
    <CircleCheck {size} class="text-[var(--success)]" />
  {:else if status === "cancelled"}
    <CircleX {size} class="text-[var(--text-faint)]" />
  {:else if status === "backlog"}
    <CircleDashed {size} class="text-[var(--text-faint)]" />
  {:else}
    <Circle {size} class="text-[var(--text-faint)]" />
  {/if}
{/snippet}
