<script lang="ts">
  // LIF-177 — Plan detail, brought up to Issue/Page parity. Uses the shared
  // DocumentDetail shell (editable title, metadata sidebar, Activity timeline,
  // delete kebab, chrome) with the step tree injected as the custom body.
  // Each step now has an expandable markdown description editor.

  import {
    getPlan,
    updatePlan,
    deletePlan,
    addPlanStep,
    updatePlanStep,
    deletePlanStep,
    listPlanActivity,
    type Plan,
    type PlanStep,
    type Activity,
    type Issue,
  } from "../lib/api";
  import { getContext, tick } from "svelte";
  import { pageTitle, PAGE_TITLE_CONTEXT } from "../lib/pageTitle";
  import DocumentDetail from "../lib/DocumentDetail.svelte";
  import PlanningLinks from "../lib/planning/shared/PlanningLinks.svelte";
  import { linkMenuItems } from "../lib/planning/shared/links";
  import type { PlanningKind } from "../lib/planning/shared/routes";
  import IssuePickerModal from "../lib/IssuePickerModal.svelte";
  import Markdown from "../lib/Markdown.svelte";
  import DeleteStepDialog from "../lib/plans/DeleteStepDialog.svelte";
  import { focusAfterDelete, locateStep } from "../lib/plans/steps";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { formatDate } from "../lib/format";
  import { recordRecent } from "../lib/home/recents"; // LIF-237
  import { openPeek } from "../lib/issues/peek.svelte"; // LIF-248
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234
  import { openContextMenu, type ContextMenuItem } from "../lib/contextMenuState.svelte";
  import { motionReduced } from "../lib/theme";
  import { fly } from "svelte/transition";
  import { expoOut } from "svelte/easing";
  import {
    Check,
    Plus,
    X,
    Trash2,
    ChevronRight,
    ChevronDown,
    ArrowUpRight,
    AlignLeft,
    Ellipsis,
    Link2,
    Pencil,
    Unlink,
  } from "lucide-svelte";

  let {
    navigate,
    projectIdentifier,
    planId,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    planId: number;
  } = $props();

  let plan = $state<Plan | null>(null);

  // Tab title: real plan title once loaded; nothing to clear — App resets the slot on route change.
  const titleCtx = getContext<{ set: (title?: string) => void } | undefined>(PAGE_TITLE_CONTEXT);
  $effect(() => {
    if (!plan) return;
    titleCtx?.set(pageTitle(plan.identifier, plan.title, projectIdentifier));
  });

  // LIF-234: plans are content — step edits, title, and delete are
  // maintainer-gated. A viewer sees the plan read-only.
  const canEdit = $derived(projectRole.canEdit);

  let activity = $state<Activity[]>([]);
  let loading = $state(true);
  let error = $state("");
  let notice = $state("");
  let saving = $state(false);
  let savedAt = $state<number | null>(null);

  // Inline UI state.
  let mutating = $state(false);
  let addingChildOf = $state<number | null>(null); // step id, -1 = root
  let childTitle = $state("");
  let editingTitleOf = $state<number | null>(null);
  let titleDraft = $state("");
  let editingDescOf = $state<number | null>(null);
  let descDraft = $state("");
  let collapsed = $state<Set<number>>(new Set());
  let statusOpen = $state(false);

  // Issue-picker modal (LIF-202): replaces the old window.prompt flow for
  // both anchoring a plan and linking a step to an issue.
  let pickerOpen = $state(false);
  // What the next selection should do — "anchor" mutates the plan, while a
  // step id links that step.
  let pickerTarget = $state<{ kind: "anchor" } | { kind: "step"; stepId: number } | null>(null);
  let pickerTitle = $state("Link an issue");
  let pickerCurrent = $state<string | null>(null);
  let pickerAllowClear = $state(false);

  const STATUSES = ["active", "done", "archived"];

  $effect(() => {
    const id = planId;
    load(id);
  });

  $effect(() =>
    startAutoRefresh({
      refresh: reload,
      isBusy: () =>
        mutating ||
        statusOpen ||
        pickerOpen ||
        addingChildOf !== null ||
        editingTitleOf !== null ||
        editingDescOf !== null,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (event.type.startsWith("project.") &&
          typeof event.project_id === "number" &&
          event.project_id === plan?.project_id),
    }),
  );

  async function load(id: number) {
    loading = true;
    error = "";
    const res = await getPlan(id);
    if (!res.ok) { error = res.error; loading = false; return; }
    plan = res.data;
    loadProjectRole(plan.project_id); // LIF-234
    recordRecent({ type: "plan", routeId: String(plan.id), identifier: plan.identifier, title: plan.title, project: projectIdentifier }); // LIF-237
    const act = await listPlanActivity(id);
    if (act.ok) activity = act.data.items;
    loading = false;
  }

  async function reload() {
    if (!plan) return;
    const [p, a] = await Promise.all([getPlan(plan.id), listPlanActivity(plan.id)]);
    if (p.ok) plan = p.data;
    if (a.ok) activity = a.data.items;
  }

  async function refreshActivity() {
    if (!plan) return;
    const a = await listPlanActivity(plan.id);
    if (a.ok) activity = a.data.items;
  }

  function flash(msg: string) {
    notice = msg;
    if (msg) setTimeout(() => (notice = ""), 4000);
  }

  function markSaved() {
    savedAt = Date.now();
  }

  // ── Plan-level ──

  async function saveTitle(next: string) {
    if (!plan || next === plan.title) return;
    saving = true;
    const res = await updatePlan(plan.id, { title: next });
    saving = false;
    if (res.ok) { plan = res.data; markSaved(); refreshActivity(); }
  }

  async function setStatus(status: string) {
    statusOpen = false;
    if (!plan || status === plan.status) return;
    mutating = true;
    const res = await updatePlan(plan.id, { status });
    mutating = false;
    if (res.ok) { plan = res.data; refreshActivity(); }
  }

  function setAnchor() {
    if (!plan) return;
    pickerTarget = { kind: "anchor" };
    pickerTitle = "Set anchor issue";
    pickerCurrent = plan.anchor_identifier ?? null;
    pickerAllowClear = true;
    pickerOpen = true;
  }

  async function applyAnchor(issueId: number | null) {
    if (!plan) return;
    mutating = true;
    const res = await updatePlan(plan.id, { issue_id: issueId });
    mutating = false;
    if (res.ok) plan = res.data;
    else error = res.error;
    refreshActivity();
  }

  async function removePlan(): Promise<boolean> {
    if (!plan) return false;
    const res = await deletePlan(plan.id);
    if (res.ok) { navigate(`/${projectIdentifier}/plans`); return true; }
    error = res.error;
    return false;
  }

  // ── Step-level ──

  async function toggleDone(step: PlanStep) {
    if (!plan) return;
    mutating = true;
    const res = await updatePlanStep(plan.id, step.id, { done: !step.done });
    mutating = false;
    if (res.ok) {
      plan = res.data.plan;
      const eff = res.data.effect;
      if (eff?.issue_status_changed && eff.issue_identifier) {
        flash(`${eff.issue_identifier} marked done`);
      }
      refreshActivity();
    } else error = res.error;
  }

  function startAddChild(stepId: number) {
    if (stepId !== -1) expand(stepId);
    addingChildOf = stepId;
    childTitle = "";
  }
  async function commitAddChild() {
    if (!plan || addingChildOf === null || !childTitle.trim()) { addingChildOf = null; return; }
    mutating = true;
    const parent = addingChildOf === -1 ? undefined : addingChildOf;
    const res = await addPlanStep(plan.id, { parent_step_id: parent, title: childTitle.trim() });
    mutating = false;
    addingChildOf = null;
    if (res.ok) { plan = res.data; refreshActivity(); }
    else error = res.error;
  }

  function startEditTitle(step: PlanStep) {
    editingTitleOf = step.id;
    titleDraft = step.title;
  }
  async function commitEditTitle() {
    if (!plan || editingTitleOf === null || !titleDraft.trim()) { editingTitleOf = null; return; }
    mutating = true;
    const res = await updatePlanStep(plan.id, editingTitleOf, { title: titleDraft.trim() });
    mutating = false;
    editingTitleOf = null;
    if (res.ok) { plan = res.data.plan; refreshActivity(); }
    else error = res.error;
  }

  function startEditDesc(step: PlanStep) {
    editingDescOf = step.id;
    descDraft = step.description;
    expand(step.id);
  }
  async function commitEditDesc() {
    if (!plan || editingDescOf === null) { editingDescOf = null; return; }
    const id = editingDescOf;
    mutating = true;
    const res = await updatePlanStep(plan.id, id, { description: descDraft });
    mutating = false;
    editingDescOf = null;
    if (res.ok) { plan = res.data.plan; refreshActivity(); }
    else error = res.error;
  }
  function cancelEditDesc() {
    editingDescOf = null;
  }

  // Every delete action opens the confirmation; only confirming sends one.
  // The step is looked up live, so the count it shows follows a refresh and
  // the dialog closes if someone else deletes the step first.
  let deletingId = $state<number | null>(null);
  let deleteBusy = $state(false);
  let deleteError = $state("");
  let deleteOpener: HTMLElement | null = null;
  const deletingStep = $derived(
    plan && deletingId !== null ? (locateStep(plan.steps, deletingId)?.step ?? null) : null,
  );

  function stepTitleEl(id: number | null): HTMLElement | null {
    return document.querySelector<HTMLElement>(id === null ? ".step-add" : `[data-step-title="${id}"]`);
  }

  function askRemoveStep(step: PlanStep) {
    const active = document.activeElement;
    deleteOpener = active instanceof HTMLElement && active.closest(".step-row") ? active : stepTitleEl(step.id);
    deleteError = "";
    deletingId = step.id;
  }

  async function cancelRemoveStep() {
    deletingId = null;
    await tick();
    deleteOpener?.focus({ preventScroll: true });
  }

  async function removeStep() {
    if (!plan || deletingId === null || deleteBusy) return;
    const id = deletingId;
    const next = focusAfterDelete(plan.steps, id);
    deleteBusy = true;
    deleteError = "";
    mutating = true;
    const res = await deletePlanStep(plan.id, id);
    mutating = false;
    deleteBusy = false;
    if (!res.ok) { deleteError = res.error; return; }
    deletingId = null;
    plan = res.data;
    refreshActivity();
    await tick();
    stepTitleEl(next)?.focus({ preventScroll: true });
  }

  async function detachIssue(step: PlanStep) {
    if (!plan) return;
    mutating = true;
    const res = await updatePlanStep(plan.id, step.id, { issue_id: null });
    mutating = false;
    if (res.ok) { plan = res.data.plan; refreshActivity(); }
  }
  function attachIssue(step: PlanStep) {
    if (!plan) return;
    pickerTarget = { kind: "step", stepId: step.id };
    pickerTitle = "Link an issue to this step";
    pickerCurrent = step.issue_identifier ?? null;
    pickerAllowClear = false;
    pickerOpen = true;
  }

  async function linkStepIssue(stepId: number, issueId: number) {
    if (!plan) return;
    mutating = true;
    const res = await updatePlanStep(plan.id, stepId, { issue_id: issueId });
    mutating = false;
    if (res.ok) { plan = res.data.plan; refreshActivity(); }
    else error = res.error;
  }

  // Dispatch a picker selection to whichever target opened it.
  function onPickerSelect(issue: Issue) {
    const t = pickerTarget;
    pickerTarget = null;
    if (!t) return;
    if (t.kind === "anchor") void applyAnchor(issue.id);
    else void linkStepIssue(t.stepId, issue.id);
  }

  function onPickerClear() {
    const t = pickerTarget;
    pickerTarget = null;
    if (t?.kind === "anchor") void applyAnchor(null);
  }

  // ── Expand/collapse ──

  function isExpanded(step: PlanStep): boolean {
    // Steps with content/children default open; user can collapse.
    if (collapsed.has(step.id)) return false;
    return true;
  }
  function toggleExpand(id: number) {
    const next = new Set(collapsed);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    collapsed = next;
  }
  function expand(id: number) {
    if (collapsed.has(id)) {
      const next = new Set(collapsed);
      next.delete(id);
      collapsed = next;
    }
  }

  function provenance(step: PlanStep): { text: string; tone: string } | null {
    if (!step.issue_identifier) return null;
    if (step.done && step.issue_status === "done") return { text: `via ${step.issue_identifier}`, tone: "muted" };
    if (!step.done && step.reopened_via_issue_at) return { text: `reopened — ${step.issue_identifier} reopened`, tone: "warn" };
    return { text: `${step.issue_identifier}: ${step.issue_status ?? "?"}`, tone: "link" };
  }

  // LIF-248: shared by the provenance chip and the anchor-issue chip below —
  // shift-click peeks instead of navigating, mirroring IssueDetail's
  // relation chips and Markdown.svelte's identifier links.
  function openIssueChip(e: MouseEvent, identifier: string) {
    if (e.shiftKey) {
      e.preventDefault();
      openPeek(identifier);
      return;
    }
    navigate(`/${projectIdentifier}/issues/${identifier}`);
  }

  // Every step action in one menu: the "…" button on phones and narrow
  // columns, and a right-click anywhere on a step row. It also carries the
  // actions that otherwise need a mouse (rename is a double-click).
  function stepMenuItems(step: PlanStep): ContextMenuItem[] {
    const hasBody = step.description.trim().length > 0;
    return [
      { label: "Rename", icon: Pencil, action: () => startEditTitle(step) },
      { label: hasBody ? "Edit details" : "Add details", icon: AlignLeft, action: () => startEditDesc(step) },
      { label: "Add sub-step", icon: Plus, action: () => startAddChild(step.id) },
      step.issue_identifier
        ? { label: `Unlink ${step.issue_identifier}`, icon: Unlink, action: () => void detachIssue(step) }
        : { label: "Link an issue…", icon: Link2, action: () => attachIssue(step) },
      { label: "Delete step…", icon: Trash2, action: () => askRemoveStep(step) },
    ];
  }

  function openStepMenu(e: MouseEvent, step: PlanStep) {
    if (!canEdit) return;
    // Text fields keep the browser's own menu (spellcheck, paste).
    if (e.target instanceof HTMLElement && e.target.closest("input, textarea, a")) return;
    e.preventDefault();
    e.stopPropagation();
    const trigger = e.currentTarget instanceof HTMLElement && e.type === "click" ? e.currentTarget : null;
    const r = trigger?.getBoundingClientRect();
    openContextMenu(r ? r.right : e.clientX, r ? r.bottom + 4 : e.clientY, stepMenuItems(step), trigger);
  }

  // Esc cancels the field and must not also reach DocumentDetail's
  // "Esc goes back to the list" shortcut once the field is gone.
  function escape(e: KeyboardEvent, cancel: () => void) {
    e.preventDefault();
    cancel();
  }

  // Svelte's `autofocus` only fires when nothing else has focus, but these
  // fields open from a focused button or the row menu, which hands focus
  // back to its trigger first. Take focus once the field is in the page.
  function focusField(node: HTMLInputElement | HTMLTextAreaElement) {
    queueMicrotask(() => {
      if (!node.isConnected) return;
      node.focus({ preventScroll: true });
      node.scrollIntoView({ block: "nearest" });
      if (node instanceof HTMLTextAreaElement) node.setSelectionRange(node.value.length, node.value.length);
    });
  }

  // Revealed content settles in from just above; nothing animates on the way
  // out, so a collapse never delays the next click.
  function reveal(node: Element) {
    return fly(node, { y: -4, duration: motionReduced() ? 0 : 160, easing: expoOut });
  }

  let progress = $derived(plan && plan.step_count > 0 ? plan.done_count / plan.step_count : 0);

  // 4.0: which Feature or Milestone picker the "…" menu opened.
  let planningPicking = $state<PlanningKind | null>(null);
</script>

<DocumentDetail
  {navigate}
  {loading}
  {error}
  deleteNounLabel="plan"
  onRetry={() => load(planId)}
  identifier={plan?.identifier ?? `PLAN-${planId}`}
  backRoute={`/${projectIdentifier}/plans`}
  backLabel="Plans"
  breadcrumbSegments={[
    { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true, copy: projectIdentifier },
    { label: "Plans", href: `#/${projectIdentifier}/plans` },
    // The trail ends in the identifier, not the title, matching issues and
    // pages: the title already reads as the heading directly below, while the
    // identifier had nowhere else to surface. `copy` stays unset until the
    // plan loads so nobody copies the `PLAN-3` placeholder.
    { label: plan?.identifier ?? `PLAN-${planId}`, mono: true, copy: plan?.identifier },
  ]}
  editable={canEdit}
  title={plan?.title ?? ""}
  titleSize="md"
  onSaveTitle={saveTitle}
  body=""
  {saving}
  {savedAt}
  deleteNoun="plan"
  deleteLabel={plan?.identifier ?? ""}
  onDelete={removePlan}
  menuItems={linkMenuItems((kind) => (planningPicking = kind))}
  {activity}
  {bodyContent}
  {belowTitle}
  {sidebar}
  layout="two-column"
/>

{#if plan}
  <IssuePickerModal
    bind:open={pickerOpen}
    projectId={plan.project_id}
    {projectIdentifier}
    title={pickerTitle}
    currentIdentifier={pickerCurrent}
    allowClear={pickerAllowClear}
    onSelect={onPickerSelect}
    onClear={onPickerClear}
  />
{/if}

{#if deletingStep}
  <DeleteStepDialog
    step={deletingStep}
    busy={deleteBusy}
    error={deleteError}
    onConfirm={removeStep}
    onCancel={cancelRemoveStep}
  />
{/if}

{#snippet bodyContent()}
  {#if plan}
    {#if notice}
      <div class="mb-3 text-body-sm text-[var(--accent)] bg-[var(--accent-subtle)] rounded-md px-3 py-1.5">
        {notice}
      </div>
    {/if}

    <div class="step-tree mt-2">
      <div role="list" aria-label="Steps">
        {#each plan.steps as step (step.id)}
          {@render stepNode(step, 0)}
        {/each}
      </div>

      {#if plan.steps.length === 0 && addingChildOf !== -1}
        <p class="py-2 text-body-sm text-[var(--text-muted)]">
          {canEdit ? "No steps yet. Add the first one, then nest sub-steps under it." : "No steps yet."}
        </p>
      {/if}

      {#if canEdit}
        {#if addingChildOf === -1}
          <div class="step-row step-new" in:reveal>
            <span class="step-gutter" aria-hidden="true"></span>
            <span class="step-gutter" aria-hidden="true"><Plus size={14} /></span>
            <input
              class="step-input text-body"
              placeholder="Step title…"
              aria-label="New step title"
              bind:value={childTitle}
              use:focusField
              onkeydown={(e) => { if (e.key === "Enter") commitAddChild(); if (e.key === "Escape") escape(e, () => (addingChildOf = null)); }}
              onblur={commitAddChild}
            />
          </div>
        {:else}
          <button class="step-add text-body-sm" onclick={() => startAddChild(-1)}>
            <span class="step-gutter" aria-hidden="true"></span>
            <span class="step-gutter" aria-hidden="true"><Plus size={14} /></span>
            Add step
          </button>
        {/if}
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet belowTitle(openDetails: () => void, docked: boolean)}
  {#if plan && !docked}
    <!-- When the details are a drawer, this strip says what it holds. -->
    <button type="button" class="plan-strip" aria-label="Open plan details" onclick={openDetails}>
      <span class="size-2 rounded-full shrink-0 {plan.status === 'active' ? 'bg-[var(--accent)]' : plan.status === 'done' ? 'bg-[var(--success)]' : 'bg-[var(--text-faint)]'}"></span>
      <span class="capitalize">{plan.status}</span>
      <span class="plan-strip-bar" aria-hidden="true"><span style="width: {progress * 100}%"></span></span>
      <span class="tabular-nums">{plan.done_count}/{plan.step_count}</span>
      {#if plan.anchor_identifier}<span class="font-mono text-[var(--text-faint)]">{plan.anchor_identifier}</span>{/if}
    </button>
  {/if}
{/snippet}

{#snippet stepNode(step: PlanStep, depth: number)}
  {@const prov = provenance(step)}
  {@const expanded = isExpanded(step)}
  {@const hasBody = step.description.trim().length > 0}
  {@const hasChildren = step.children.length > 0}
  {@const editingDesc = canEdit && editingDescOf === step.id}
  <div class="plan-step" role="listitem">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="step-row" oncontextmenu={(e) => openStepMenu(e, step)}>
      {#if hasChildren || hasBody}
        <button
          class="step-gutter step-caret"
          onclick={() => toggleExpand(step.id)}
          title={expanded ? "Collapse" : "Expand"}
          aria-expanded={expanded}
          aria-label="{expanded ? 'Collapse' : 'Expand'} {step.title}"
        >
          {#if expanded}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
        </button>
      {:else}
        <span class="step-gutter" aria-hidden="true"></span>
      {/if}

      <!-- checkbox (LIF-234: static for viewers — done state still shows) -->
      <button
        class="step-gutter step-check {canEdit ? '' : 'cursor-default'}"
        onclick={() => { if (canEdit) toggleDone(step); }}
        title={canEdit ? (step.done ? "Mark not done" : "Mark done") : (step.done ? "Done" : "Not done")}
        aria-pressed={step.done}
        aria-label="{step.done ? 'Done' : 'Not done'}: {step.title}"
      >
        <span class="step-box {step.done ? 'step-box-done' : ''}">
          {#if step.done}<Check size={11} />{/if}
        </span>
      </button>

      <div class="step-main">
        <div class="step-line {canEdit ? 'step-line-editable' : ''}">
          <div class="step-heading">
            {#if editingTitleOf === step.id}
              <input
                class="step-input text-body"
                aria-label="Step title"
                bind:value={titleDraft}
                use:focusField
                onkeydown={(e) => { if (e.key === "Enter") commitEditTitle(); if (e.key === "Escape") escape(e, () => (editingTitleOf = null)); }}
                onblur={commitEditTitle}
              />
            {:else}
              <button
                class="step-title text-body {step.done ? 'step-title-done' : ''} {canEdit ? '' : 'cursor-default'}"
                data-step-title={step.id}
                ondblclick={() => { if (canEdit) startEditTitle(step); }}
                onkeydown={(e) => { if (canEdit && e.key === "F2") { e.preventDefault(); startEditTitle(step); } }}
                title={canEdit ? "Double-click to rename" : undefined}
              >
                {step.title}
              </button>
            {/if}

            {#if prov}
              <button
                class="step-chip text-micro {prov.tone === 'warn'
                  ? 'text-[var(--warn-text)] bg-[color-mix(in_srgb,var(--warn)_14%,transparent)]'
                  : prov.tone === 'muted'
                    ? 'text-[var(--text-faint)] bg-[var(--bg-subtle)]'
                    : 'text-[var(--accent)] bg-[var(--accent-subtle)]'}"
                title="Shift-click to preview"
                onclick={(e) => step.issue_identifier && openIssueChip(e, step.issue_identifier)}
              >
                <span class="truncate">{prov.text}</span><ArrowUpRight size={10} class="shrink-0" />
              </button>
            {/if}
          </div>

          <!-- row actions (LIF-234: hidden for viewers) -->
          {#if canEdit && editingTitleOf !== step.id}
            <!-- Wide column with a mouse: revealed over the line end on hover
                 or keyboard focus. Phones and narrow columns: one "…" menu. -->
            <div class="step-actions">
              {#if !hasBody}
                <button class="step-action" title="Add details" onclick={() => startEditDesc(step)}><AlignLeft size={13} /></button>
              {/if}
              {#if step.issue_identifier}
                <button class="step-action" title="Detach issue" onclick={() => detachIssue(step)}><Unlink size={13} /></button>
              {:else}
                <button class="step-action" title="Link an issue" onclick={() => attachIssue(step)}><Link2 size={13} /></button>
              {/if}
              <button class="step-action" title="Add sub-step" onclick={() => startAddChild(step.id)}><Plus size={13} /></button>
              <button class="step-action step-action-danger" title="Delete step…" onclick={() => askRemoveStep(step)}><X size={13} /></button>
              <button class="step-action" title="More step actions" aria-haspopup="menu" onclick={(e) => openStepMenu(e, step)}><Ellipsis size={13} /></button>
            </div>
            <button
              class="step-more"
              title="Step actions"
              aria-label="Actions for {step.title}"
              aria-haspopup="menu"
              onclick={(e) => openStepMenu(e, step)}
            >
              <Ellipsis size={15} />
            </button>
          {/if}
        </div>

        {#if expanded && (hasBody || editingDesc)}
          <!-- description body -->
          <div class="mt-1 mb-1" in:reveal>
            {#if !canEdit}
              <!-- LIF-234: viewer — render markdown read-only, no edit CTA. -->
              <div class="prose-step"><Markdown content={step.description} /></div>
            {:else if editingDesc}
              <textarea
                class="step-textarea text-body-sm"
                aria-label="Step details"
                bind:value={descDraft}
                use:focusField
                placeholder="Describe this step… (markdown supported)"
                onkeydown={(e) => { if (e.key === 'Escape') escape(e, cancelEditDesc); if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); commitEditDesc(); } }}
              ></textarea>
              <div class="flex flex-wrap items-center gap-2 mt-1.5">
                <button class="step-save" onclick={commitEditDesc}>Save</button>
                <button class="step-cancel" onclick={cancelEditDesc}>Cancel</button>
                <span class="max-md:hidden pointer-coarse:hidden text-micro text-[var(--text-faint)] ml-auto">Markdown · Esc to cancel · ⌘S to save</span>
              </div>
            {:else}
              <button class="block w-full text-left prose-step" onclick={() => startEditDesc(step)} title="Click to edit">
                <Markdown content={step.description} />
              </button>
            {/if}
          </div>
        {/if}
      </div>
    </div>

    {#if (expanded && hasChildren) || addingChildOf === step.id}
      <div class="step-children {depth >= 2 ? 'step-children-deep' : ''}" role="list" in:reveal>
        {#if expanded}
          {#each step.children as child (child.id)}
            {@render stepNode(child, depth + 1)}
          {/each}
        {/if}
        {#if addingChildOf === step.id}
          <div class="step-row step-new" role="listitem" in:reveal>
            <span class="step-gutter" aria-hidden="true"></span>
            <span class="step-gutter" aria-hidden="true"><Plus size={14} /></span>
            <input
              class="step-input text-body"
              placeholder="Sub-step title…"
              aria-label="New sub-step title"
              bind:value={childTitle}
              use:focusField
              onkeydown={(e) => { if (e.key === "Enter") commitAddChild(); if (e.key === "Escape") escape(e, () => (addingChildOf = null)); }}
              onblur={commitAddChild}
            />
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/snippet}

{#snippet sidebar()}
  {#if plan}
    <div class="issue-meta-aside">
      <!-- Status (LIF-234: read-only for viewers) -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Status</p>
        <div class="relative">
          <button
            class="flex items-center gap-2 text-body-sm rounded-md px-2 py-1 -mx-2 w-full text-left {canEdit ? 'hover:bg-[var(--bg-subtle)]' : 'cursor-default'}"
            onclick={(e) => { if (!canEdit) return; e.stopPropagation(); statusOpen = !statusOpen; }}
          >
            <span class="size-2 rounded-full {plan.status === 'active' ? 'bg-[var(--accent)]' : plan.status === 'done' ? 'bg-[var(--success)]' : 'bg-[var(--text-faint)]'}"></span>
            <span class="capitalize text-[var(--text)]">{plan.status}</span>
          </button>
          {#if statusOpen && canEdit}
            <div class="absolute left-0 top-full mt-1 z-20 w-[160px] bg-[var(--surface)] border border-[var(--border)] rounded-md shadow-lg py-1"
                 role="presentation" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
              {#each STATUSES as s}
                <button
                  class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm capitalize
                         {s === plan.status ? 'text-[var(--accent)] bg-[var(--accent-subtle)]' : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                  onclick={() => setStatus(s)}
                >
                  {s}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </div>

      <!-- Progress -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Progress</p>
        <div class="flex items-center gap-2">
          <div class="flex-1 h-1.5 rounded-full bg-[var(--bg-subtle)] overflow-hidden">
            <div class="h-full bg-[var(--accent)] rounded-full transition-all" style="width: {progress * 100}%"></div>
          </div>
          <span class="text-caption text-[var(--text-muted)] tabular-nums">{plan.done_count}/{plan.step_count}</span>
        </div>
      </div>

      <!-- Anchor issue -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Anchor issue</p>
        <div class="flex items-center gap-1.5 -mx-2 px-2">
          {#if plan.anchor_identifier}
            <button class="text-body-sm font-mono text-[var(--accent)] hover:underline flex items-center gap-1"
                    title="Shift-click to preview"
                    onclick={(e) => plan?.anchor_identifier && openIssueChip(e, plan.anchor_identifier)}>
              {plan.anchor_identifier}<ArrowUpRight size={12} />
            </button>
            {#if canEdit}
              <button class="ml-auto text-[var(--text-faint)] hover:text-[var(--text)] text-caption" onclick={setAnchor}>change</button>
            {/if}
          {:else if canEdit}
            <button class="text-body-sm text-[var(--text-faint)] hover:text-[var(--text)]" onclick={setAnchor}>Set anchor…</button>
          {:else}
            <span class="text-body-sm text-[var(--text-faint)]">None</span>
          {/if}
        </div>
      </div>

      <!-- 4.0: only when linked; the "…" menu links on demand. -->
      <PlanningLinks
        subject={{ kind: "plan", id: plan.id, identifier: plan.identifier, projectId: plan.project_id, title: plan.title }}
        project={projectIdentifier}
        {navigate}
        editable={canEdit}
        bind:picking={planningPicking}
        onChange={() => void refreshActivity()}
      />

      <div class="border-t border-[var(--border)] -mx-5 px-5 py-0 my-1"></div>

      <div class="issue-meta-dates">
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Created</p>
          <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">{formatDate(plan.created_at)}</p>
        </div>
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Updated</p>
          <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">{formatDate(plan.updated_at)}</p>
        </div>
      </div>
    </div>
  {/if}
{/snippet}

<svelte:window onclick={() => (statusOpen = false)} />

<style>
  /* The tree measures its own column, so a docked sidebar or the details
     aside narrows the indents the same way a phone does. */
  .step-tree {
    container: steps / inline-size;
    --gutter: 1.25rem;
    --indent: 0.75rem;
  }
  @media (pointer: coarse) {
    .step-tree { --gutter: 1.5rem; }
  }
  @container steps (width < 30rem) {
    .step-children { --indent: 0.375rem; }
    .step-children-deep { margin-left: 0; padding-left: 0.1875rem; }
  }

  .step-row {
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: 0.25rem;
    padding: 0.25rem 0.25rem 0.25rem 0;
    border-radius: 6px;
    transition: background-color 120ms var(--ease-out-expo);
  }
  /* Hover tints only where hover exists, so a tapped row does not stay lit. */
  @media (hover: hover) {
    .step-row:hover { background: var(--bg-subtle); }
  }

  /* A guide line under each parent's caret; past the third level the indent
     tightens so a deep step keeps room for its title. */
  .step-children {
    margin-left: calc(var(--gutter) / 2 - 0.5px);
    padding-left: var(--indent);
    border-left: 1px solid var(--border);
  }
  .step-children-deep {
    margin-left: 0.125rem;
    padding-left: 0.25rem;
  }

  .step-gutter {
    flex-shrink: 0;
    width: var(--gutter);
    height: 1.375rem;
    display: grid;
    place-items: center;
    border-radius: 4px;
    color: var(--text-faint);
  }
  .step-caret { transition: color 120ms var(--ease-out-expo); }
  .step-caret:hover { color: var(--text); }
  .step-box {
    width: 1rem;
    height: 1rem;
    display: grid;
    place-items: center;
    border-radius: 4px;
    border: 1px solid color-mix(in srgb, var(--text-faint) 70%, transparent);
    color: var(--accent-text);
    transition:
      background-color 160ms var(--ease-out-expo),
      border-color 160ms var(--ease-out-expo),
      transform 120ms var(--ease-out-expo);
  }
  .step-check:not(.cursor-default):hover .step-box { border-color: var(--accent); }
  .step-check:not(.cursor-default):active .step-box { transform: scale(0.88); }
  .step-box-done { background: var(--accent); border-color: var(--accent); }

  .step-main { flex: 1; min-width: 0; }
  .step-line { display: flex; align-items: flex-start; gap: 0.25rem; }
  .step-heading {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: 0.5rem;
    row-gap: 0.125rem;
    min-height: 1.375rem;
  }
  /* Titles wrap in full, long identifiers included: a step is read, not
     skimmed, and a truncated one at depth 6 was unreadable. */
  .step-title {
    min-width: 0;
    max-width: 100%;
    text-align: left;
    color: var(--text);
    line-height: 1.375rem;
    overflow-wrap: anywhere;
  }
  .step-title-done { color: var(--text-faint); text-decoration: line-through; }
  .step-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    max-width: 100%;
    min-width: 0;
    padding: 0.0625rem 0.375rem;
    border-radius: 4px;
    font-family: var(--font-mono);
  }

  .step-input {
    flex: 1;
    min-width: 0;
    width: 100%;
    background: transparent;
    outline: none;
    color: var(--text);
    line-height: 1.375rem;
    border-bottom: 1px solid var(--accent);
  }
  .step-new .step-gutter { color: var(--accent); }

  .step-textarea {
    display: block;
    width: 100%;
    min-height: 5rem;
    resize: vertical;
    padding: 0.5rem;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    line-height: 1.6;
    outline: none;
  }
  .step-textarea:focus { border-color: var(--accent); }
  .step-save,
  .step-cancel {
    min-height: 1.75rem;
    padding: 0 0.625rem;
    border-radius: 6px;
    font-size: 0.8125rem;
    transition: background-color 120ms var(--ease-out-expo);
  }
  .step-save { font-weight: 500; color: var(--btn-success-text); background: var(--btn-success); }
  .step-save:hover { background: var(--btn-success-hover); }
  .step-cancel { color: var(--text-muted); }
  .step-cancel:hover { background: var(--bg-subtle); }
  @media (pointer: coarse) {
    .step-save, .step-cancel { min-height: 2.25rem; padding: 0 0.875rem; }
  }

  /* Mouse in a wide column: actions appear at the end of the title line on
     hover or keyboard focus, in space the title leaves free. */
  .step-actions {
    position: absolute;
    top: 0.25rem;
    right: 0.25rem;
    display: flex;
    gap: 0.125rem;
    background: var(--bg-subtle);
    border-radius: 6px;
    opacity: 0;
    pointer-events: none;
    transition: opacity 120ms var(--ease-out-expo);
  }
  /* Reserve the actions' width so hovering never hides a title or the
     issue chip under them. */
  .step-line-editable .step-heading { padding-right: 8rem; }
  .step-row:hover .step-actions,
  .step-line:focus-within .step-actions {
    opacity: 1;
    pointer-events: auto;
  }
  .step-action,
  .step-more {
    display: grid;
    place-items: center;
    border-radius: 4px;
    color: var(--text-faint);
    transition: color 120ms var(--ease-out-expo), background-color 120ms var(--ease-out-expo);
  }
  .step-action { width: 1.5rem; height: 1.375rem; }
  .step-action:hover { color: var(--text); background: color-mix(in srgb, var(--text) 8%, transparent); }
  .step-action-danger:hover { color: var(--error); }
  .step-more {
    display: none;
    flex-shrink: 0;
    width: 1.75rem;
    height: 1.375rem;
  }
  @media (hover: hover) {
    .step-more:hover { color: var(--text); background: var(--bg-subtle); }
  }

  /* Touch, or a column too narrow to cover a title line: one menu button,
     always visible, instead of hover-only icons. */
  @media (pointer: coarse) {
    .step-actions { display: none; }
    .step-line-editable .step-heading { padding-right: 0; }
    .step-more { display: grid; width: 2rem; height: 1.75rem; margin-top: -0.1875rem; }
  }
  @container steps (width < 30rem) {
    .step-actions { display: none; }
    .step-line-editable .step-heading { padding-right: 0; }
    .step-more { display: grid; }
  }

  .step-add {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    width: 100%;
    margin-top: 0.5rem;
    padding: 0.25rem 0.25rem 0.25rem 0;
    border-radius: 6px;
    color: var(--text-muted);
    text-align: left;
    transition: color 120ms var(--ease-out-expo), background-color 120ms var(--ease-out-expo);
  }
  @media (hover: hover) {
    .step-add:hover { color: var(--text); background: var(--bg-subtle); }
  }
  .step-add .step-gutter { color: inherit; }

  .step-tree :is(button, input):focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  /* The ring hugs the visible box, not the wider tap column around it. */
  .step-tree .step-check:focus-visible { outline: none; }
  .step-check:focus-visible .step-box { outline: 2px solid var(--accent); outline-offset: 2px; }

  /* Long identifiers in step notes wrap instead of running off the column;
     code blocks keep their own horizontal scroll. */
  .prose-step :global(:not(pre) > code) { overflow-wrap: anywhere; white-space: normal; }
  .prose-step :global(pre) { max-width: 100%; overflow-x: auto; }
  .step-row :is(.step-title, .prose-step):focus-visible { outline-offset: 2px; }

  .plan-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem 0.625rem;
    margin: -0.25rem 0 1rem;
    font-size: 0.8125rem;
    color: var(--text-muted);
    text-align: left;
  }
  .plan-strip-bar {
    width: 4rem;
    height: 0.375rem;
    border-radius: 999px;
    background: var(--bg-subtle);
    overflow: hidden;
  }
  .plan-strip-bar > span { display: block; height: 100%; background: var(--accent); border-radius: inherit; }

  /* Durations are already zeroed app-wide under reduced motion; the press
     scale is a transform, so drop it too. */
  :global(html[data-motion="reduced"]) .step-check:active .step-box { transform: none; }
</style>
