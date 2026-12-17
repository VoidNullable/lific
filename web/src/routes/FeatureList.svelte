<script lang="ts">
  // Features index at /{PROJECT}/features (LIF-506), dashboard family:
  // which capabilities exist, where each lives and how much work is open.
  //
  // One row per Feature (FeatureRows), active ones first and archived ones
  // under their own label. `+ Feature` in the topbar (or C) opens a name
  // row at the top of the list; Enter creates it and opens its page with
  // the caret in the statement. J and K move between rows, Enter opens.
  // Reaching this page with no Features is deliberate (the palette, a
  // direct link), so the empty state says what a Feature is and offers one.

  import { getContext, tick, type Snippet } from "svelte";
  import { Plus } from "lucide-svelte";
  import Breadcrumbs from "../lib/Breadcrumbs.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import KeyHints from "../lib/planning/shared/KeyHints.svelte";
  import { listFeatures, listProjects, type Feature, type Project } from "../lib/api";
  import { cacheProjects, cachedProject } from "../lib/sync/readModel.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { isTypingContext } from "../lib/shortcuts";
  import { idColumnWidth } from "../lib/issues/idColumn";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { createFeatureNamed } from "../lib/planning/shared/create";
  import { FeatureMark } from "../lib/planning/shared/marks";
  import FeatureRows from "../lib/planning/features/FeatureRows.svelte";
  import { indexNote, splitIndex } from "../lib/planning/features/model";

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
  let createError = $state("");
  let createBusy = $state(false);
  let createInput = $state<HTMLInputElement | null>(null);
  let createOpener: HTMLElement | null = null;
  let listEl = $state<HTMLElement | null>(null);
  let generation = 0;

  const canEdit = $derived(projectRole.canEdit && !isSignedOut());
  const groups = $derived(splitIndex(features));
  const idWidth = $derived(idColumnWidth(features.map((f) => f.identifier)));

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
      isBusy: () => creating,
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
    const res = await listFeatures({ project_id: found.id, limit: 500 });
    if (gen !== generation) return;
    if (res.ok) features = res.data;
    else error = res.error;
    loading = false;
  }

  async function refresh(projectId: number) {
    const gen = generation;
    const res = await listFeatures({ project_id: projectId, limit: 500 });
    if (gen === generation && res.ok) features = res.data;
  }

  async function startCreate() {
    if (!canEdit) return;
    createOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    creating = true;
    createError = "";
    await tick();
    createInput?.focus();
  }

  function cancelCreate() {
    creating = false;
    createName = "";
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
    const res = await createFeatureNamed(project, name);
    createBusy = false;
    if (!res.ok) {
      createError = res.error;
      return;
    }
    creating = false;
    createName = "";
    if (res.route) navigate(res.route);
  }

  function rows(): HTMLAnchorElement[] {
    return [...(listEl?.querySelectorAll<HTMLAnchorElement>("[data-feature-row]") ?? [])];
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || isTypingContext() || e.defaultPrevented) return;
    if (e.key === "c" && canEdit && !creating && !loading && !error) {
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
  <div class="flex items-center gap-3 px-3 sm:px-6 py-2 w-full">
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

<div class="features h-full overflow-y-auto">
  <div class="max-w-[1320px] mx-auto px-4 sm:px-6 md:px-10 pt-7 pb-12">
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
      <header class="pb-5 border-b border-[var(--border)]">
        <h1 class="text-[1.9rem] font-semibold tracking-tight leading-tight text-[var(--text)]">Features</h1>
        <p class="text-[0.95rem] text-[var(--text-muted)] mt-1" data-testid="features-note">
          {features.length > 0
            ? indexNote(features)
            : "What the product does today, and the work that changes it."}
        </p>
      </header>

      <div bind:this={listEl}>
        {#if creating}
          <form
            class="create flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 px-2 border-b border-[var(--border)]"
            onsubmit={(e) => {
              e.preventDefault();
              void submitCreate();
            }}
          >
            <FeatureMark size={15} class="shrink-0 text-[var(--text-muted)]" />
            <label for="feature-create-name" class="sr-only">Feature name</label>
            <input
              id="feature-create-name"
              bind:this={createInput}
              bind:value={createName}
              class="flex-1 min-w-[12rem] bg-transparent outline-none text-body-sm font-medium text-[var(--text)]
                     placeholder:text-[var(--text-faint)] placeholder:font-normal"
              placeholder="Name a capability, like Refunds"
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
              class="text-caption font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-2.5 py-1 rounded-md
                     hover:bg-[var(--btn-success-hover)] transition-colors disabled:opacity-50"
              disabled={!createName.trim() || createBusy}
            >
              {createBusy ? "Creating…" : "Create"}
            </button>
            <button
              type="button"
              class="text-caption text-[var(--text-muted)] px-2 py-1 rounded-md hover:bg-[var(--bg-subtle)] hover:text-[var(--text)] transition-colors"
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
        {:else}
          <div data-testid="features-active">
            {#if groups.active.length > 0}
              <FeatureRows features={groups.active} project={projectIdentifier} {navigate} {idWidth} topRule={false} />
            {/if}
          </div>
          {#if groups.archived.length > 0}
            <section class="mt-9" aria-labelledby="features-archived" data-testid="features-archived">
              <h2 id="features-archived" class="flex items-center gap-2 mb-2 text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)]">
                Archived <span class="tabular-nums">{groups.archived.length}</span>
              </h2>
              <FeatureRows features={groups.archived} project={projectIdentifier} {navigate} {idWidth} muted />
            </section>
          {/if}
          <KeyHints
            hints={[
              { keys: ["J", "K"], label: "move" },
              { keys: ["Enter"], label: "open" },
              ...(canEdit ? [{ keys: ["C"], label: "new feature" }] : []),
            ]}
          />
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .features {
    --chart-hover: color-mix(in oklab, var(--text) 4.5%, transparent);
  }
</style>
