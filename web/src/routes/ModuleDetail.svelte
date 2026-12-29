<script lang="ts">
  // LIF-121 — Module detail view.
  //
  // Surfaces a single module as a focused workspace: editable name +
  // markdown description (via the shared EditableMarkdown), a status
  // dropdown driving the lifecycle column on the list view, and a list
  // of every issue assigned to this module. From here you can create
  // new issues that land pre-assigned to the module, click into any
  // existing one, or delete the module entirely.
  //
  // Reads as a sibling of PageDetail / IssueDetail. Topbar lives in
  // the chrome zone via the same context slot, sidebar carries the
  // metadata (status, dates, dangerous actions).

  import {
    getModule,
    updateModule,
    deleteModule,
    getProjectIndex,
    type Issue,
    type Module,
  } from "../lib/api";
  import { toIssue } from "../lib/sync/adapt";
  import { isGone } from "../lib/sync/failure";
  import { groupByOpenStatus, serverTime } from "../lib/workspace/issues";
  import { EMPTY_TALLY, progressOf, tallyByModule } from "../lib/modules/progress";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import EditableMarkdown from "../lib/EditableMarkdown.svelte";
  import type { BodySaveResult } from "../lib/editor/bodySync";
  import DeleteMenu from "../lib/DeleteMenu.svelte";
  import IconPicker from "../lib/IconPicker.svelte";
  import Breadcrumbs from "../lib/Breadcrumbs.svelte";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import PriorityIcon from "../lib/PriorityIcon.svelte";
  import StatusIcon from "../lib/StatusIcon.svelte";
  import WaitChip from "../lib/issues/WaitChip.svelte";
  import ProgressRing from "../lib/ProgressRing.svelte";
  import Mascot from "../lib/Mascot.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { formatDate } from "../lib/format";
  import { peekState } from "../lib/issues/peek.svelte"; // LIF-248
  import { idColumnWidth } from "../lib/issues/idColumn";
  import { contextMenuState } from "../lib/contextMenuState.svelte"; // LIF-248
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234
  import { toast } from "../lib/toast/toast.svelte"; // LIF-284
  import {
    Plus, ChevronDown, PanelRight, X,
    CircleDot, Pause, CircleCheck, CircleX, CircleDashed, Circle,
  } from "lucide-svelte";
  import { getContext } from "svelte";
  import { pageTitle, PAGE_TITLE_CONTEXT } from "../lib/pageTitle";
  import ModuleFeatures from "../lib/planning/shared/ModuleFeatures.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import { isSignedOut } from "../lib/signedOut";

  // LIF-226: metadata sidebar is an off-canvas panel toggled from the
  // topbar, docked beside the content when there is room. "Room" is the
  // width this route gets, not the viewport: a tablet with the sidebar open
  // leaves too little beside a docked panel for readable issue titles.
  // Seeded from the viewport so the first frame is usually right; the
  // bound width corrects it before the user can act.
  const DOCK_MIN_WIDTH = 720;
  let bodyWidth = $state(typeof window === "undefined" ? 0 : window.innerWidth);
  const docked = $derived(bodyWidth >= DOCK_MIN_WIDTH);
  let propsOpen = $state(false);
  let propsToggleEl = $state<HTMLButtonElement | null>(null);
  let propsCloseEl = $state<HTMLButtonElement | null>(null);
  let statusTriggerEl = $state<HTMLButtonElement | null>(null);
  let statusMenuEl = $state<HTMLElement | null>(null);

  let asideEl = $state<HTMLElement | null>(null);

  function openProps() {
    propsOpen = true;
  }
  // The open drawer is modal: Tab cycles inside it instead of reaching the
  // page behind the scrim.
  function drawerKey(e: KeyboardEvent) {
    if (docked || !propsOpen || e.key !== "Tab" || !asideEl) return;
    const nodes = [...asideEl.querySelectorAll<HTMLElement>("button:enabled, a[href], input:enabled, [tabindex='0']")]
      .filter((node) => node.getClientRects().length && node.tabIndex >= 0);
    const first = nodes[0], last = nodes.at(-1);
    const at = document.activeElement;
    if (e.shiftKey && at === first) { e.preventDefault(); last?.focus(); }
    else if (!e.shiftKey && at === last) { e.preventDefault(); first?.focus(); }
  }
  function closeProps() {
    if (!propsOpen) return;
    propsOpen = false;
    statusOpen = false;
    propsToggleEl?.focus({ preventScroll: true });
  }
  // Opening moves focus into the drawer; a resize that docks the panel
  // retires the drawer so it can't come back stale.
  $effect(() => {
    if (propsOpen && !docked) propsCloseEl?.focus({ preventScroll: true });
  });
  $effect(() => {
    if (docked && propsOpen) propsOpen = false;
  });
  $effect(() => {
    function onKey(e: KeyboardEvent) {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      // Innermost first: the status menu, then the drawer it may sit in.
      if (statusOpen) {
        e.preventDefault();
        closeStatus(true);
      } else if (propsOpen) {
        e.preventDefault();
        closeProps();
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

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
    moduleId,
    editable: editableProp,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    moduleId: number;
    editable?: boolean;
  } = $props();

  // LIF-234: modules are structure — edits are maintainer-gated
  // (require_structure_role). A viewer sees the module read-only.
  const editable = $derived(editableProp ?? projectRole.canEdit);

  let mod = $state<Module | null>(null);

  // Tab title: real module name once loaded; nothing to clear — App resets the slot on route change.
  const titleCtx = getContext<{ set: (title?: string) => void } | undefined>(PAGE_TITLE_CONTEXT);
  $effect(() => {
    if (!mod) return;
    titleCtx?.set(pageTitle(mod.name, projectIdentifier));
  });
  let issues = $state.raw<Issue[]>([]);
  let loading = $state(true);
  let error = $state("");
  let missing = $state(false);

  // Editing
  let editingName = $state(false);
  let draftName = $state("");
  let descriptionRef = $state<EditableMarkdown | null>(null);

  // Save indicator
  let saving = $state(false);
  let lastSaved = $state<string | null>(null);

  // Status dropdown
  let statusOpen = $state(false);

  const STATUSES: { value: string; label: string }[] = [
    { value: "active", label: "Active" },
    { value: "planned", label: "Planned" },
    { value: "paused", label: "Paused" },
    { value: "backlog", label: "Backlog" },
    { value: "done", label: "Done" },
    { value: "cancelled", label: "Cancelled" },
  ];

  // Closed issues stay folded until asked for.
  let closedOpen = $state(false);

  $effect(() => {
    const id = moduleId;
    // Reset volatile state when navigating between modules.
    editingName = false;
    statusOpen = false;
    closedOpen = false;
    lastSaved = null;
    loadModule(id);
  });

  async function loadModule(id: number) {
    loading = true;
    error = "";
    missing = false;
    issues = [];
    mod = null;

    const res = await getModule(id);
    if (id !== moduleId) return;
    if (!res.ok) {
      error = res.error;
      missing = isGone(res.status);
      loading = false;
      return;
    }
    loadProjectRole(res.data.project_id);
    await loadMembers(res.data);
    if (id !== moduleId) return;
    mod = res.data;
    loading = false;
  }

  async function loadMembers(module: Module) {
    const res = await getProjectIndex(module.project_id);
    if (module.id !== moduleId) return;
    if (!res.ok) {
      // A refresh that failed on the way leaves what is on screen.
      if (mod && !isGone(res.status)) return;
      error = res.error;
      missing = isGone(res.status);
      return;
    }
    issues = res.data.issues
      .filter((i) => i.module_id === module.id)
      .map((i) => toIssue(i, module.project_id));
    error = "";
    missing = false;
  }

  $effect(() => startAutoRefresh({
    refresh: () => mod ? loadMembers(mod) : undefined,
    isBusy: () => loading || editingName,
    shouldRefresh: (event) => event.type === "resync.required" || event.project_id === mod?.project_id,
    realtimeDebounceMs: 750,
    realtimeMaxWaitMs: 5000,
  }));

  function handleWindowClick() {
    statusOpen = false;
  }

  // ── Save helpers ─────────────────────────────────────

  async function saveField(field: string, value: unknown) {
    if (!mod) return;
    saving = true;
    const res = await updateModule(mod.id, { [field]: value });
    if (res.ok) {
      mod = res.data;
      lastSaved = new Date().toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
      });
    } else {
      // Error-only: name/description/status/emoji are optimistic inline edits;
      // surface the failure so it can't vanish silently (LIF-284).
      toast(`Couldn't save module: ${res.error}`, { kind: "error" });
    }
    saving = false;
  }

  // ── Name editing ─────────────────────────────────────

  function startEditName() {
    if (!editable || !mod) return;
    draftName = mod.name;
    editingName = true;
  }

  async function commitName() {
    if (!mod) return;
    editingName = false;
    const trimmed = draftName.trim();
    if (trimmed && trimmed !== mod.name) {
      await saveField("name", trimmed);
    }
  }

  // ── Description (delegated to EditableMarkdown) ──────

  /** Modules carry no write sequence, so the last save wins. `moduleId` is
   *  the module the editor was opened for. */
  async function saveDescription(
    next: string,
    _expectedSeq: number | null,
    moduleIdAtOpen: number | null,
  ): Promise<BodySaveResult> {
    const id = moduleIdAtOpen ?? mod?.id;
    if (id == null) return { ok: false, error: "No module loaded" };
    saving = true;
    const res = await updateModule(id, { description: next });
    saving = false;
    if (!res.ok) return { ok: false, error: res.error };
    if (mod?.id === id) {
      mod = res.data;
      lastSaved = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    }
    return { ok: true, body: res.data.description, seq: null };
  }

  // ── Status ───────────────────────────────────────────

  async function setStatus(value: string) {
    closeStatus(true);
    if (mod && value !== mod.status) await saveField("status", value);
  }

  function closeStatus(restoreFocus = false) {
    statusOpen = false;
    if (restoreFocus) statusTriggerEl?.focus({ preventScroll: true });
  }

  function statusOptions(): HTMLElement[] {
    return [...(statusMenuEl?.querySelectorAll<HTMLElement>('[role="option"]') ?? [])];
  }

  // Opening the menu puts focus on the current status, so the arrows start
  // from where the module is and Enter on it changes nothing.
  $effect(() => {
    if (!statusOpen || !statusMenuEl) return;
    const items = statusOptions();
    const current = items.find((el) => el.getAttribute("aria-selected") === "true");
    (current ?? items[0])?.focus({ preventScroll: true });
  });

  function statusTriggerKey(e: KeyboardEvent) {
    if (!editable || statusOpen) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      statusOpen = true;
    }
  }

  function statusMenuKey(e: KeyboardEvent) {
    const items = statusOptions();
    const at = items.indexOf(document.activeElement as HTMLElement);
    let next = -1;
    if (e.key === "ArrowDown") next = (at + 1) % items.length;
    else if (e.key === "ArrowUp") next = (at - 1 + items.length) % items.length;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = items.length - 1;
    // Tab leaves from the trigger, so focus continues in page order
    // instead of falling to <body> when the menu unmounts.
    else if (e.key === "Tab") closeStatus(true);
    if (next < 0) return;
    e.preventDefault();
    items[next]?.focus();
  }

  // ── Delete ───────────────────────────────────────────

  async function handleDelete(): Promise<boolean> {
    if (!mod) return false;
    const res = await deleteModule(mod.id);
    if (res.ok) {
      navigate(`/${projectIdentifier}/modules`);
      return true;
    }
    toast(`Couldn't delete module: ${res.error}`, { kind: "error" });
    return false;
  }

  // ── Keyboard shortcuts ───────────────────────────────

  function handleKeydown(e: KeyboardEvent) {
    if (e.key !== "e" && e.key !== "E") return;
    if (!editable || !mod) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    // LIF-248: the module description renders via Markdown, whose
    // identifier links can now shift-click-open the peek panel (globally
    // mounted, not just inside IssueList) — without this guard, pressing
    // "e" while that peek is open over this page would silently start
    // editing the module's own description behind the scrim.
    if (peekState.open || contextMenuState.open) return;
    // Same for the status menu and the details drawer: "e" there must not
    // start editing the description underneath.
    if (statusOpen || (propsOpen && !docked)) return;
    const el = document.activeElement;
    if (el) {
      const tag = el.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        (el as HTMLElement).isContentEditable
      ) {
        return;
      }
    }
    e.preventDefault();
    descriptionRef?.focus();
  }

  function newIssueInModule() {
    if (!mod) return;
    navigate(`/${projectIdentifier}/issues/new?module=${mod.id}`);
  }

  function statusLabel(value: string): string {
    return STATUSES.find((s) => s.value === value)?.label ?? value;
  }

  // Open work first: Active, Todo, Backlog, each by priority then recency.
  // Closed work is history, so it reads newest first whatever its priority.
  let openGroups = $derived(groupByOpenStatus(issues));
  let closedIssues = $derived(
    issues
      .filter((i) => i.status === "done" || i.status === "cancelled")
      .sort((a, b) => serverTime(b.updated_at) - serverTime(a.updated_at)),
  );

  let tally = $derived((mod && tallyByModule(issues).get(mod.id)) ?? EMPTY_TALLY);
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleKeydown} />

{#snippet topbarContent()}
    {@const ready = mod !== null && !error && !loading}
    <!-- Up from the first frame at its final height. A long name is cut
         short in the trail, never wrapped: it reads in full just below. -->
    <div class="flex items-center gap-x-2 sm:gap-3 px-3 sm:px-6 py-2 w-full min-h-[2.8rem] pointer-coarse:min-h-[3.25rem]">
      <!-- LIF-286: shared breadcrumb trail replaces the back-arrow + name.
           The Modules segment links where the back-arrow used to go. -->
      <div class="flex items-center gap-1.5 min-w-0">
        <Breadcrumbs
          segments={[
            { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true, copy: projectIdentifier },
            { label: "Modules", href: `#/${projectIdentifier}/modules` },
            { label: mod?.name ?? "Module" },
          ]}
        />
      </div>

      <div class="ml-auto flex items-center gap-1 sm:gap-2 shrink-0">
        <span class="hidden sm:inline text-caption text-[var(--text-faint)] sm:min-w-[5rem] text-right">
          {#if saving}
            <span class="animate-pulse">Saving...</span>
          {:else if lastSaved}
            Saved at {lastSaved}
          {/if}
        </span>

        {#if ready && mod && editable}
          <button
            class="inline-flex items-center gap-1 text-body-sm font-medium
                   text-[var(--btn-success-text)] bg-[var(--btn-success)]
                   px-2 sm:px-2.5 py-1 rounded-md hover:bg-[var(--btn-success-hover)]
                   transition-[background-color,transform] duration-150
                   focus-visible:outline-2 focus-visible:outline-offset-2
                   focus-visible:outline-[var(--accent)]
                   motion-safe:active:scale-[0.97] pointer-coarse:min-h-9 pointer-coarse:min-w-9 justify-center"
            onclick={newIssueInModule}
            aria-label="New issue in this module"
            title="New issue in this module"
          >
            <Plus size={13} class="shrink-0" aria-hidden="true" />
            <span class="hidden sm:inline">Issue</span>
          </button>

          <DeleteMenu
            noun="module"
            label={mod.name}
            confirmBody={issues.length === 0
              ? "This module is empty. It will be removed."
              : `${issues.length} issue${issues.length === 1 ? "" : "s"} will be unassigned from this module but not deleted.`}
            onDelete={handleDelete}
            align="right"
          />
        {:else if isSignedOut()}
          <SignInButton />
        {/if}

        <!-- Show the properties toggle when the panel isn't docked. -->
        {#if !docked}
        <button
          bind:this={propsToggleEl}
          class:invisible={!ready}
          class="size-9 grid place-items-center rounded-md
                 text-[var(--text-muted)] hover:text-[var(--text)]
                 hover:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Show details"
          aria-expanded={propsOpen}
          aria-controls="module-details"
          onclick={openProps}
        >
          <PanelRight size={16} />
        </button>
        {/if}
      </div>
    </div>
{/snippet}

{#if loading}
  <!-- LIF-281: structural skeleton mirroring the loaded module layout — the
       full-width flex wrapper, the main column (px-4 py-5 sm:px-8 sm:py-6) with
       its icon+name header, description block, and issues list, plus the
       docked sidebar when there is room. Replaces a bare centered spinner so
       the frame holds steady when the module resolves. -->
  <div class="h-full flex flex-col" bind:clientWidth={bodyWidth}>
    <div class="flex-1 min-h-0 overflow-y-auto">
      <div class="flex gap-0 min-h-full">
        <!-- Main column -->
        <div class="flex-1 min-w-0 px-4 py-5 sm:px-8 sm:py-6">
          <!-- Icon (size-10 IconPicker box) + name (text-display line). -->
          <div class="flex items-center gap-3 mb-3">
            <Skeleton variant="block" class="size-10 rounded-lg shrink-0" />
            <div class="flex-1 min-w-0">
              <Skeleton variant="bar" class="h-8 w-1/2" />
            </div>
          </div>

          <!-- Description (a few markdown lines). -->
          <section class="mb-10 flex flex-col gap-2">
            <Skeleton variant="bar" class="h-3.5 w-full" />
            <Skeleton variant="bar" class="h-3.5 w-11/12" />
            <Skeleton variant="bar" class="h-3.5 w-3/4" />
          </section>

          <!-- Issues section: header + a handful of rows. -->
          <section>
            <div class="flex items-baseline gap-2 mb-3 pb-2">
              <Skeleton variant="bar" class="h-2.5 w-12" />
              <Skeleton variant="bar" class="h-2.5 w-5" />
            </div>
            <div class="flex flex-col -mx-2">
              {#each Array(5) as _, i (i)}
                <div class="flex items-center gap-3 px-2 py-2">
                  <Skeleton variant="circle" class="size-3.5" />
                  <Skeleton variant="bar" class="h-3 w-[8ch] shrink-0 font-mono text-caption" />
                  <Skeleton variant="bar" class="h-3.5 flex-1 max-w-[360px]" />
                </div>
              {/each}
            </div>
          </section>
        </div>

        <!-- Sidebar (docked when there is room): status field + date fields. -->
        <aside
          class="{docked ? 'block' : 'hidden'} w-[236px] shrink-0 self-start
                 bg-[var(--bg-subtle)] py-5 px-5 rounded-xl my-6 mr-2"
        >
          <div class="mb-5 flex flex-col gap-2">
            <Skeleton variant="bar" class="h-2.5 w-12" />
            <Skeleton variant="bar" class="h-3.5 w-24" />
          </div>
          <div class="border-t border-[var(--border)] -mx-5 my-4"></div>
          <div class="flex flex-col gap-4">
            {#each Array(2) as _, i (i)}
              <div class="flex flex-col gap-1.5">
                <Skeleton variant="bar" class="h-2.5 w-14" />
                <Skeleton variant="bar" class="h-3.5 w-28" />
              </div>
            {/each}
          </div>
        </aside>
      </div>
    </div>
  </div>
{:else if error && missing}
  <ErrorState title="Couldn't find this module" message="It may have been deleted, or you may not have access to it.">
    <button
      class="touch-target text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => navigate(`/${projectIdentifier}/modules`)}
    >
      Back to modules
    </button>
  </ErrorState>
{:else if error}
  <ErrorState title="Couldn't load this module" message={error}>
    <button
      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => loadModule(moduleId)}
    >
      Try again
    </button>
    <button
      class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => navigate(`/${projectIdentifier}/modules`)}
    >
      Back to modules
    </button>
  </ErrorState>
{:else if mod}
  <div class="h-full flex flex-col" bind:clientWidth={bodyWidth}>
    <div class="flex-1 min-h-0 overflow-y-auto">
      <div class="flex gap-0 min-h-full">
        <!-- Main column. A size container, so the header and rows follow
             the width left beside the docked panel. -->
        <div class="flex-1 min-w-0 px-4 py-5 sm:px-8 sm:py-6 @container">
          <!-- Name + icon. The icon mirrors projects (LIF-124): same
               IconPicker, same lucide/emoji vocabulary. Top-aligned so a
               name that wraps keeps the icon beside its first line. -->
          <div class="flex items-start gap-3 mb-3">
            {#if editable}
              <div class="shrink-0">
                <IconPicker
                  value={mod.emoji ?? ""}
                  onchange={(v) => saveField("emoji", v || null)}
                />
              </div>
            {:else if mod.emoji}
              <div
                class="shrink-0 size-10 rounded-lg border border-[var(--border)]
                       bg-[var(--bg-subtle)] flex items-center justify-center"
              >
                <ProjectIcon value={mod.emoji} size={20} class="text-[var(--text)]" />
              </div>
            {/if}

            <div class="flex-1 min-w-0">
              {#if editingName}
                <!-- svelte-ignore a11y_autofocus -->
                <input
                  type="text"
                  bind:value={draftName}
                  aria-label="Module name"
                  enterkeyhint="done"
                  class="w-full text-title @lg:text-display font-display tracking-tight
                         bg-transparent border-none outline-none
                         text-[var(--text)] py-1"
                  onblur={commitName}
                  onkeydown={(e) => {
                    if (e.key === "Enter") commitName();
                    if (e.key === "Escape") { editingName = false; }
                  }}
                  autofocus
                />
              {:else if editable}
                <button
                  type="button"
                  class="text-title @lg:text-display font-display tracking-tight text-[var(--text)]
                         py-1 rounded transition-colors w-full text-left [overflow-wrap:anywhere]
                         bg-transparent border-0 p-0 cursor-text hover:bg-[var(--bg-subtle)]"
                  onclick={startEditName}
                  onkeydown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      startEditName();
                    }
                  }}
                >
                  {mod.name}
                </button>
              {:else}
                <h1 class="text-title @lg:text-display font-display tracking-tight text-[var(--text)] py-1 [overflow-wrap:anywhere]">
                  {mod.name}
                </h1>
              {/if}
            </div>

            <!-- Completion ring. The module's branding anchor: done ÷ total
                 of its issues. Hidden without issues to count so the header
                 doesn't show a meaningless 0%. Cancelled issues are left
                 out of the total, so they are named, also on their own. -->
            {#if tally.total > 0 || tally.cancelled > 0}
              <div class="shrink-0 flex flex-col items-center gap-1 @lg:pl-2">
                {#if tally.total > 0}
                  <span class="contents @lg:hidden">
                    <ProgressRing value={progressOf(tally)} size={48} stroke={4} color="var(--success)" />
                  </span>
                  <span class="hidden @lg:contents">
                    <ProgressRing value={progressOf(tally)} size={56} stroke={5} color="var(--success)" />
                  </span>
                  <span class="text-micro text-[var(--text-muted)] tabular-nums">
                    {tally.done}/{tally.total} done
                  </span>
                {/if}
                {#if tally.cancelled > 0}
                  <span class="text-micro text-[var(--text-muted)] tabular-nums">
                    {tally.cancelled} cancelled
                  </span>
                {/if}
              </div>
            {/if}
          </div>

          <!-- Description -->
          <section class="mb-10">
            {#key mod.id}
              <EditableMarkdown
                bind:this={descriptionRef}
                value={mod.description}
                docId={mod.id}
                noun="The description"
                {editable}
                placeholder="Describe this module…  Type / for headings, lists and more."
                emptyReadText="No description"
                proseMinHeight="60px"
                onSave={saveDescription}
              />
            {/key}
          </section>

          <!-- Issues section -->
          <section>
            <div class="flex items-baseline gap-2 mb-3 pb-2">
              <h2 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-muted)]">
                Issues
              </h2>
              <span class="text-micro text-[var(--text-faint)] tabular-nums">
                {issues.length}
              </span>
            </div>

            {#if issues.length === 0}
              <div class="py-10 flex flex-col items-center gap-3">
                <Mascot src="/LizzySleep2.png" nativeW={1000} nativeH={420} scale={0.18} />
                <p class="text-body text-[var(--text-muted)]">
                  Nothing assigned here yet
                </p>
                {#if editable}
                  <button
                    class="flex items-center gap-1.5 text-body-sm font-medium
                           text-[var(--btn-success-text)] bg-[var(--btn-success)]
                           px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)]
                           transition-colors touch-target"
                    onclick={newIssueInModule}
                  >
                    <Plus size={14} />
                    Add the first issue
                  </button>
                {/if}
              </div>
            {:else}
              {@const idWidth = idColumnWidth(issues.map((i) => i.identifier))}
              <div class="flex flex-col gap-5 -mx-2">
                {#each openGroups as group (group.status)}
                  <section class="flex flex-col" data-group={group.status}>
                    <h3 class="flex items-baseline gap-2 px-2 pb-1 font-body font-normal tracking-normal">
                      <span class="text-caption font-medium text-[var(--text-muted)]">{group.label}</span>
                      <span class="text-micro text-[var(--text-faint)] tabular-nums">{group.items.length}</span>
                    </h3>
                    {#each group.items as issue (issue.id)}
                      {@render issueRow(issue, idWidth)}
                    {/each}
                  </section>
                {:else}
                  <p class="px-2 text-body-sm text-[var(--text-muted)]">Every issue here is closed.</p>
                {/each}
                {#if closedIssues.length > 0}
                  <section class="flex flex-col" data-group="closed">
                    <h3 class="font-body font-normal tracking-normal">
                      <button
                        type="button"
                        class="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left touch-target pointer-coarse:min-h-11
                               hover:bg-[var(--bg-subtle)] transition-colors
                               focus-visible:outline-2 focus-visible:outline-[var(--accent)]"
                        aria-expanded={closedOpen}
                        aria-controls="module-closed-issues"
                        onclick={() => { closedOpen = !closedOpen; }}
                      >
                        <span class="text-caption font-medium text-[var(--text-muted)]">Closed</span>
                        <span class="text-micro text-[var(--text-faint)] tabular-nums">{closedIssues.length}</span>
                        <ChevronDown
                          size={13}
                          class="shrink-0 text-[var(--text-faint)] transition-transform duration-150 motion-reduce:transition-none
                                 {closedOpen ? 'rotate-180' : ''}"
                          aria-hidden="true"
                        />
                      </button>
                    </h3>
                    <div id="module-closed-issues" class="flex flex-col" hidden={!closedOpen}>
                      {#if closedOpen}
                        {#each closedIssues as issue (issue.id)}
                          {@render issueRow(issue, idWidth)}
                        {/each}
                      {/if}
                    </div>
                  </section>
                {/if}
              </div>
            {/if}
          </section>
        </div>

        <!-- Backdrop for the off-canvas props panel. -->
        {#if propsOpen && !docked}
          <button
            class="fixed inset-0 z-40 bg-black/40 backdrop-blur-[1px]"
            aria-label="Close details"
            tabindex="-1"
            onclick={closeProps}
          ></button>
        {/if}
        <!-- Sidebar. Softly set apart by a subtle panel tint instead of a
             hard rule (shadow/elevation language used across the app).
             Off-canvas drawer when the route is narrow, docked card when
             there is room (LIF-226). The drawer is a modal over the page
             and any bottom bar, so it pads for the safe areas itself; a
             closed drawer is inert so Tab can't wander into it. The docked
             card doesn't clip, so the status menu can hang below it.
             self-start is for the docked card only: on the fixed drawer it
             shrank the panel to its content and cut off the status menu. -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <aside
          bind:this={asideEl}
          onkeydown={drawerKey}
          id="module-details"
          aria-label="Module details"
          inert={!docked && !propsOpen}
          role={docked ? undefined : "dialog"}
          aria-modal={docked || !propsOpen ? undefined : "true"}
          class="shrink-0 bg-[var(--bg-subtle)] px-5
                 {docked
                   ? 'self-start w-[236px] py-5 rounded-xl my-6 mr-2'
                   : `fixed inset-y-0 right-0 z-50 w-[min(300px,calc(100vw-3rem))] overflow-y-auto overscroll-contain
                      pt-[max(1.25rem,env(safe-area-inset-top))] pb-[max(1.25rem,env(safe-area-inset-bottom))]
                      transition-transform duration-200 ease-[var(--ease-out-expo)] motion-reduce:transition-none
                      ${propsOpen ? 'translate-x-0 shadow-2xl' : 'translate-x-full'}`}"
        >
          <!-- In-drawer close, whenever the panel is a drawer. -->
          {#if !docked}
          <div class="flex justify-end -mt-2 -mr-1 mb-1">
            <button
              bind:this={propsCloseEl}
              class="size-9 grid place-items-center rounded-md text-[var(--text-muted)]
                     hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
              aria-label="Close details"
              onclick={closeProps}
            >
              <X size={18} />
            </button>
          </div>
          {/if}
          <!-- Status -->
          <div class="mb-5">
            <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-2">
              Status
            </p>
            <div class="relative">
              <button
                bind:this={statusTriggerEl}
                class="flex items-center gap-2 text-body-sm rounded-md
                       px-2 py-1 pointer-coarse:py-2 -mx-2 transition-colors w-full text-left
                       {editable ? 'hover:bg-[var(--bg-subtle)] cursor-pointer' : 'cursor-default'}"
                aria-haspopup={editable ? "listbox" : undefined}
                aria-expanded={editable ? statusOpen : undefined}
                aria-label="Status: {statusLabel(mod.status)}"
                onclick={(e) => {
                  if (!editable) return;
                  e.stopPropagation();
                  statusOpen = !statusOpen;
                }}
                onkeydown={statusTriggerKey}
              >
                {@render moduleStatusIcon(mod.status, 14)}
                <span class="text-[var(--text)] flex-1">{statusLabel(mod.status)}</span>
                {#if editable}
                  <ChevronDown
                    size={12}
                    class="text-[var(--text-faint)] transition-transform duration-150 motion-reduce:transition-none
                           {statusOpen ? 'rotate-180' : ''}"
                  />
                {/if}
              </button>
              {#if statusOpen}
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <div
                  bind:this={statusMenuEl}
                  role="listbox"
                  tabindex="-1"
                  aria-label="Module status"
                  class="popover-in absolute left-0 top-full mt-1 z-30 w-[min(180px,100%)] min-w-[160px]
                         bg-[var(--surface)] border border-[var(--border)]
                         rounded-md shadow-lg py-1"
                  onclick={(e) => e.stopPropagation()}
                  onkeydown={statusMenuKey}
                >
                  {#each STATUSES as s}
                    <button
                      role="option"
                      aria-selected={s.value === mod.status}
                      tabindex="-1"
                      class="w-full flex items-center gap-2 px-3 py-1.5 pointer-coarse:py-2.5 text-left
                             text-body-sm transition-colors outline-none
                             focus-visible:bg-[var(--bg-subtle)] focus-visible:shadow-[inset_2px_0_0_var(--accent)]
                             {s.value === mod.status
                        ? 'text-[var(--accent)] bg-[var(--accent-subtle)]'
                        : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                      onclick={() => setStatus(s.value)}
                    >
                      {@render moduleStatusIcon(s.value, 14)}
                      {s.label}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          </div>

          <!-- 4.0: Features that call this Module home, only when any. -->
          <ModuleFeatures projectId={mod.project_id} moduleId={mod.id} project={projectIdentifier} {navigate} />

          <div class="border-t border-[var(--border)] -mx-5 my-4"></div>

          <!-- Dates -->
          <div class="flex flex-col gap-4">
            <div>
              <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-0.5">
                Created
              </p>
              <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">
                {formatDate(mod.created_at)}
              </p>
            </div>
            <div>
              <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-0.5">
                Updated
              </p>
              <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">
                {formatDate(mod.updated_at)}
              </p>
            </div>
          </div>
        </aside>
      </div>
    </div>
  </div>
{/if}

{#snippet issueRow(issue: Issue, idWidth: string)}
  <!-- Titles get two lines, then an ellipsis with the
       full title on hover. The icons, id and priority sit
       on the first line's centre whatever the wrap. -->
  <button
    data-identifier={issue.identifier}
    class="flex items-start gap-3 px-2 py-2 -mx-0 rounded-md
           text-left text-body hover:bg-[var(--bg-subtle)]
           transition-colors group"
    onclick={() => navigate(`/${projectIdentifier}/issues/${issue.identifier}`)}
  >
    <span class="flex h-[1lh] shrink-0 items-center">
      <StatusIcon status={issue.status} size={14} />
    </span>
    <span class="flex h-[1lh] shrink-0 items-center" style:width={idWidth}>
      <span class="text-caption font-mono text-[var(--text-faint)] tabular-nums whitespace-nowrap">
        {issue.identifier}
      </span>
    </span>
    <!-- A wait sits under the title in a narrow column and
         beside it once there is room. -->
    <span class="flex flex-1 min-w-0 flex-col items-start gap-1 @lg:flex-row @lg:gap-3">
      <span
        class="text-[var(--text)] min-w-0 @lg:flex-1 line-clamp-2 [overflow-wrap:anywhere]"
        title={issue.title}
      >
        {issue.title}
      </span>
      {#if issue.waits?.length}
        <span class="flex shrink-0 items-center @lg:h-[1lh]">
          <WaitChip waits={issue.waits} />
        </span>
      {/if}
    </span>
    {#if issue.priority && issue.priority !== "none"}
      <span class="flex h-[1lh] shrink-0 items-center">
        <PriorityIcon priority={issue.priority} size={13} />
      </span>
    {/if}
  </button>
{/snippet}

{#snippet moduleStatusIcon(status: string, size: number)}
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


