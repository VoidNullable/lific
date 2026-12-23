<script lang="ts">
  // LIF-173 — Plans list view. A first-class project surface alongside
  // Issues / Board / Modules / Pages. Plans are persisted step trees;
  // this lists them grouped by status (active / done / archived).

  import {
    listPlans,
    listProjects,
    createPlan,
    type Plan,
    type Project,
  } from "../lib/api";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { ListChecks, Plus, ChevronRight } from "lucide-svelte";
  import ProgressRing from "../lib/ProgressRing.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import SubTabs from "../lib/SubTabs.svelte";
  import TimeAgo from "../lib/TimeAgo.svelte";
  import { loadSubTab, saveSubTab } from "../lib/subtab";
  import { getContext, onDestroy } from "svelte";
  import { fly } from "svelte/transition";
  import { expoOut } from "svelte/easing";
  import { motionReduced } from "../lib/theme";
  import SignInButton from "../lib/SignInButton.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234

  // LIF-234: plans are content — creation is maintainer-gated.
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
  let plans = $state<Plan[]>([]);
  let loading = $state(true);
  let error = $state("");
  let projectRequest = 0;
  let reloadRequest = 0;

  let creating = $state(false);
  let createTitle = $state("");
  let createSaving = $state(false);
  let createError = $state("");
  let createInput = $state<HTMLInputElement | null>(null);
  // A save that lands after the reader left must not pull them back here.
  let left = false;
  onDestroy(() => (left = true));

  const STATUS_ORDER = ["active", "done", "archived"];
  const PLAN_PAGE_SIZE = 500;
  const STATUS_LABEL: Record<string, string> = {
    active: "Active",
    done: "Done",
    archived: "Archived",
  };
  const TAB_IDS = ["active", "done", "archived", "all"] as const;
  type PlanTab = (typeof TAB_IDS)[number];

  // LIF-305: retain each project's selected plan slice between visits.
  let activeTab = $state<PlanTab>("active");

  $effect(() => {
    const id = projectIdentifier;
    void loadData(id);
  });

  $effect(() =>
    startAutoRefresh({
      refresh: async () => { await reload(); },
      isBusy: () => creating || createSaving,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.project_id === "number" && event.project_id === project?.id),
    }),
  );

  async function loadData(ident: string) {
    const request = ++projectRequest;
    loading = true;
    error = "";
    const projRes = await listProjects();
    if (!isCurrentProjectRequest(request, ident)) return;
    if (!projRes.ok) { error = projRes.error; loading = false; return; }
    const found = projRes.data.find((p) => p.identifier === ident);
    if (!found) { error = `Project ${ident} not found`; loading = false; return; }
    project = found;
    loadProjectRole(found.id); // LIF-234
    const savedTab = loadSubTab("plans", String(found.id), TAB_IDS);
    activeTab = isPlanTab(savedTab) ? savedTab : "active";
    const loaded = await reload(found.id, request);
    if (!isCurrentProjectRequest(request, ident)) return;
    if (loaded && savedTab === null && plans.length > 0 && !plans.some((p) => p.status === "active")) {
      activeTab = "all";
    }
    loading = false;
  }

  function isCurrentProjectRequest(request: number, ident: string) {
    return request === projectRequest && projectIdentifier === ident;
  }

  async function reload(projectId = project?.id, expectedProjectRequest = projectRequest) {
    if (projectId === undefined) return false;
    const request = ++reloadRequest;
    const isCurrent = () =>
      request === reloadRequest &&
      expectedProjectRequest === projectRequest &&
      project?.id === projectId;
    const allPlans: Plan[] = [];
    const seenIds = new Set<number>();
    let beforeId: number | undefined;

    while (true) {
      const res = await listPlans(projectId, undefined, PLAN_PAGE_SIZE, undefined, {
        order_by: "id",
        before_id: beforeId,
      });
      if (!isCurrent()) return false;
      if (!res.ok) {
        error = res.error;
        return false;
      }

      for (const plan of res.data) {
        if (!seenIds.has(plan.id)) {
          seenIds.add(plan.id);
          allPlans.push(plan);
        }
      }
      if (res.data.length < PLAN_PAGE_SIZE) {
        if (!isCurrent()) return false;
        allPlans.sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id - a.id);
        plans = allPlans;
        error = "";
        return true;
      }
      const last = res.data[res.data.length - 1];
      beforeId = last.id;
    }
  }

  let grouped = $derived.by(() => {
    const groups: { status: string; items: Plan[] }[] = [];
    for (const s of STATUS_ORDER) {
      const matching = plans.filter((p) => p.status === s);
      if (matching.length > 0) groups.push({ status: s, items: matching });
    }
    return groups;
  });

  let activePlans = $derived(plans.filter((plan) => plan.status === "active"));
  let donePlans = $derived(plans.filter((plan) => plan.status === "done"));
  let archivedPlans = $derived(plans.filter((plan) => plan.status === "archived"));
  let selectedPlans = $derived(
    activeTab === "active" ? activePlans
      : activeTab === "done" ? donePlans
      : activeTab === "archived" ? archivedPlans
      : plans,
  );
  let tabs = $derived([
    { id: "active", label: "Active", count: activePlans.length },
    { id: "done", label: "Done", count: donePlans.length },
    { id: "archived", label: "Archived", count: archivedPlans.length },
    { id: "all", label: "All", count: plans.length },
  ]);
  const canCreateInTab = $derived(activeTab === "active" || activeTab === "all");

  function isPlanTab(id: string | null): id is PlanTab {
    return id !== null && TAB_IDS.includes(id as PlanTab);
  }

  function selectTab(id: string) {
    if (!isPlanTab(id)) return;
    activeTab = id;
    if (id === "done" || id === "archived") creating = false;
    if (project) saveSubTab("plans", String(project.id), id);
  }

  // Svelte's `autofocus` skips a field while the "Plan" button that opened
  // it still has focus, so take focus explicitly once the field exists.
  function focusField(node: HTMLInputElement) {
    queueMicrotask(() => node.isConnected && node.focus());
  }

  function startCreate() {
    // Pressed again with the field open: keep what is typed.
    if (creating) { createInput?.focus(); return; }
    creating = true;
    createTitle = "";
    createError = "";
  }

  function cancelCreate() {
    if (!createSaving) creating = false;
  }

  async function commitCreate() {
    if (createSaving) return;
    if (!project || !createTitle.trim()) { creating = false; return; }
    const projectId = project.id;
    createSaving = true;
    createError = "";
    const res = await createPlan({ project_id: projectId, title: createTitle.trim() });
    createSaving = false;
    if (res.ok) {
      creating = false;
      if (!left && project?.id === projectId) navigate(`/${projectIdentifier}/plans/${res.data.id}`);
    } else {
      createError = res.error;
      createInput?.focus();
    }
  }
</script>

{#snippet topbarContent()}
  <div class="flex items-center gap-3 px-6 py-2 w-full">
    <div class="flex items-center gap-1.5 shrink-0">
      <button
        class="text-body-sm font-mono font-medium text-[var(--text-muted)]
               hover:text-[var(--text)] transition-colors"
        onclick={() => navigate(`/${projectIdentifier}/overview`)}
      >
        {projectIdentifier}
      </button>
      <ChevronRight size={12} class="text-[var(--text-faint)]" />
      <span class="text-body-sm font-medium text-[var(--text)]">Plans</span>
      {#if !loading}
        <span class="ml-1 text-micro text-[var(--text-faint)] font-medium tabular-nums">
          {plans.length}
        </span>
      {/if}
    </div>
    <div class="ml-auto flex items-center gap-1.5 shrink-0">
      {#if canEdit && canCreateInTab}
        <button
          class="flex items-center gap-1 text-body-sm font-medium
                 text-[var(--btn-success-text)] bg-[var(--btn-success)]
                 px-2.5 py-1 rounded-md hover:bg-[var(--btn-success-hover)]
                 transition-colors focus:outline-none
                 motion-safe:active:scale-[0.97]"
          onclick={startCreate}
        >
          <Plus size={14} />
          Plan
        </button>
      {:else if isSignedOut()}
        <SignInButton />
      {/if}
    </div>
  </div>
{/snippet}

{#snippet planCard(plan: Plan)}
  {@const frac = plan.step_count > 0 ? plan.done_count / plan.step_count : 0}
  <!-- Hairline rows, as on the project overview. A long title gets two lines
       before it clips; the full title is on hover and on the plan itself. -->
  <button
    class="plan-row group flex items-center gap-3 px-2 py-2.5 -mx-2 rounded-lg text-left
           hover:bg-[var(--bg-subtle)] transition-colors
           focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:outline-offset-[-2px]"
    style="width: calc(100% + 1rem)"
    title={plan.title}
    onclick={() => navigate(`/${projectIdentifier}/plans/${plan.id}`)}
  >
    <ProgressRing value={frac} size={34} stroke={3} color="var(--success)">
      {#snippet label()}
        {#if plan.step_count > 0}
          <span class="text-micro font-semibold tabular-nums text-[var(--text)] leading-none">
            {Math.round(frac * 100)}
          </span>
        {:else}
          <ListChecks size={14} class="text-[var(--text-faint)]" />
        {/if}
      {/snippet}
    </ProgressRing>
    <div class="flex-1 min-w-0">
      <div class="text-body text-[var(--text)] line-clamp-2 [overflow-wrap:anywhere]">{plan.title}</div>
      <div class="mt-0.5 flex flex-wrap gap-x-1.5 text-caption text-[var(--text-faint)] font-mono">
        <span>{plan.identifier}</span>
        {#if plan.anchor_identifier}<span>· anchor {plan.anchor_identifier}</span>{/if}
      </div>
    </div>
    <TimeAgo date={plan.updated_at} class="text-caption text-[var(--text-muted)] tabular-nums shrink-0" />
  </button>
{/snippet}

{#snippet planRows(items: Plan[])}
  <div class="flex flex-col border-t border-[var(--border)]">
    {#each items as plan (plan.id)}
      <div class="border-b border-[var(--border)]">
        {@render planCard(plan)}
      </div>
    {/each}
  </div>
{/snippet}

<div class="h-full flex flex-col">
  <div class="flex-1 overflow-y-auto">
    {#if loading}
      <!-- LIF-281: mirrors the plan row (34px ring + title/identifier
           + last change, hairline dividers) inside the exact loaded
           wrapper, so nothing shifts when the list lands. -->
      <div class="max-w-[860px] mx-auto px-4 sm:px-6 py-5 sm:py-6">
        <div class="mb-2 flex items-center gap-1.5">
          <Skeleton variant="bar" class="h-2.5 w-16" />
          <Skeleton variant="bar" class="h-2.5 w-4" />
        </div>
        <div class="flex flex-col border-t border-[var(--border)]">
          {#each [0, 1, 2] as i (i)}
            <div class="flex items-center gap-3 py-2.5 border-b border-[var(--border)]">
              <Skeleton variant="circle" class="size-[34px] shrink-0" />
              <div class="flex-1 min-w-0 flex flex-col gap-2">
                <Skeleton variant="bar" class="h-3.5 w-1/2" />
                <Skeleton variant="bar" class="h-2.5 w-24" />
              </div>
              <Skeleton variant="bar" class="h-3 w-12 shrink-0" />
            </div>
          {/each}
        </div>
      </div>
    {:else if error}
      <ErrorState title="Couldn't load plans" message={error}>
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
    {:else}
      <div class="max-w-[860px] mx-auto px-4 sm:px-6 py-5 sm:py-6">
        <SubTabs tabs={tabs} active={activeTab} onselect={selectTab} />

        <div class="pt-5 sm:pt-6">
          {#if creating && canCreateInTab}
            <div class="mb-5">
              <div
                class="flex items-center gap-2.5 py-2 pl-3 pr-2 rounded-lg border border-[var(--accent)] bg-[var(--surface)]"
                in:fly={{ y: -4, duration: motionReduced() ? 0 : 160, easing: expoOut }}
              >
                <ListChecks size={16} class="shrink-0 text-[var(--text-faint)]" />
                <input
                  class="flex-1 min-w-0 bg-transparent outline-none text-body text-[var(--text)]"
                  placeholder="Plan title…"
                  aria-label="New plan title"
                  bind:this={createInput}
                  bind:value={createTitle}
                  readonly={createSaving}
                  aria-invalid={createError ? "true" : undefined}
                  aria-describedby={createError ? "plan-create-error" : undefined}
                  use:focusField
                  onkeydown={(e) => {
                    if (e.isComposing) return;
                    if (e.key === "Enter") commitCreate();
                    if (e.key === "Escape") cancelCreate();
                  }}
                />
                <button
                  class="shrink-0 text-caption text-[var(--text-muted)] px-2 py-1 rounded-md hover:bg-[var(--bg-subtle)] transition-colors touch-target"
                  onclick={cancelCreate}
                >
                  Cancel
                </button>
                <button
                  class="shrink-0 text-caption font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                         px-2.5 py-1 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors
                         disabled:opacity-50 disabled:cursor-not-allowed touch-target"
                  disabled={createSaving || !createTitle.trim()}
                  onclick={commitCreate}
                >
                  {createSaving ? "Creating…" : "Create"}
                </button>
              </div>
              {#if createError}
                <p id="plan-create-error" class="m-0 mt-1.5 pl-3 text-body-sm text-[var(--error)]" role="alert">Couldn't create the plan. {createError}</p>
              {/if}
            </div>
          {/if}

          {#if plans.length === 0 && !creating && (activeTab === "active" || activeTab === "all")}
            <div class="flex flex-col items-center py-16 gap-4 px-6 max-w-[480px] mx-auto text-center">
              <Mascot src="/LizzyWriting.png" nativeW={603} nativeH={597} />
              <div class="flex flex-col items-center gap-1.5">
                <p class="text-heading font-medium text-[var(--text)]">The drawing board's empty</p>
                <p class="text-body-sm text-[var(--text-muted)] leading-relaxed">
                  A plan breaks a goal into a tree of steps that survives across
                  sessions. Steps can mirror issues, so closing an issue checks
                  off its step.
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
                  Create a plan
                </button>
              {/if}
            </div>
          {:else if activeTab !== "all" && selectedPlans.length === 0 && !creating}
            <div class="flex flex-col items-center py-14 gap-2 px-4 text-center">
              <p class="text-heading font-medium text-[var(--text)]">
                {activeTab === "active" ? "No active plans" : activeTab === "done" ? "No completed plans" : "No archived plans"}
              </p>
              <p class="text-body-sm text-[var(--text-muted)] max-w-[360px]">
                {activeTab === "active"
                  ? "Every plan here is done or archived. Start a new one for the next goal."
                  : activeTab === "done"
                    ? "A plan lands here once its last step is checked off."
                    : "Set a plan's status to Archived to put it aside without deleting it."}
              </p>
              {#if canEdit && activeTab === "active"}
                <button
                  class="flex items-center gap-1.5 mt-2 text-body-sm font-medium
                         text-[var(--btn-success-text)] bg-[var(--btn-success)]
                         px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
                  onclick={startCreate}
                >
                  <Plus size={15} />
                  New plan
                </button>
              {/if}
            </div>
          {:else if activeTab === "all"}
            {#each grouped as group (group.status)}
              <div class="mb-6">
                <h2 class="text-micro font-semibold uppercase tracking-wide text-[var(--text-faint)] mb-2">
                  {STATUS_LABEL[group.status] ?? group.status}
                  <span class="ml-1 tabular-nums">{group.items.length}</span>
                </h2>
                {@render planRows(group.items)}
              </div>
            {/each}
          {:else}
            {@render planRows(selectedPlans)}
          {/if}
        </div>
      </div>
    {/if}
  </div>
</div>
