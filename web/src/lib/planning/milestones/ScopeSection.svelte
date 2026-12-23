<script lang="ts">
  // The Milestone's scope: the counted Issues (each once, however many
  // paths reach it), the Plans and Features they were chosen through, and
  // what left the commitment since it started. Membership is explicit: the
  // only way in is "Add work", which always shows what will be added, and
  // the only way out is a row's own remove action.

  import {
    addMilestoneIssue,
    removeMilestoneFeature,
    removeMilestoneIssue,
    removeMilestonePlan,
    type Issue,
    type Milestone,
  } from "../../api";
  import StatusIcon from "../../StatusIcon.svelte";
  import IssuePickerModal from "../../IssuePickerModal.svelte";
  import RecordPicker from "../shared/RecordPicker.svelte";
  import PlanScopeDialog from "../shared/PlanScopeDialog.svelte";
  import SectionHeading from "../shared/SectionHeading.svelte";
  import FeatureScopeDialog from "./FeatureScopeDialog.svelte";
  import { FeatureMark } from "../shared/marks";
  import FeatureIcon from "../features/FeatureIcon.svelte";
  import { rememberOpener } from "../shared/focusReturn";
  import { idColumnWidth } from "../../issues/idColumn";
  import { navLink } from "../../navLink";
  import { toast } from "../../toast/toast.svelte";
  import type { PickerRecord } from "../shared/picker";
  import { featureNote, isStarted, planNote, removedNote, scopeRows } from "./model";
  import { CircleDot, FileText, ListChecks, Plus, X } from "lucide-svelte";
  import { tick } from "svelte";

  let {
    milestone,
    project,
    projectId,
    editable,
    navigate,
    onChange,
  }: {
    milestone: Milestone;
    /** Project identifier, for links. */
    project: string;
    projectId: number;
    /** Maintainer on an open Milestone: may add and remove work. */
    editable: boolean;
    navigate: (path: string) => void;
    onChange: (m: Milestone) => void;
  } = $props();

  let rows = $derived(scopeRows(milestone));
  let started = $derived(isStarted(milestone));
  let idWidth = $derived(
    idColumnWidth([
      ...milestone.issues.map((i) => i.identifier),
      ...milestone.plans.map((p) => p.identifier),
      ...milestone.features.map((f) => f.identifier),
      ...milestone.removed.map((r) => r.identifier),
    ]),
  );

  // ── Add work ──
  let menuOpen = $state(false);
  let menuEl = $state<HTMLDivElement | null>(null);
  let triggerEl = $state<HTMLButtonElement | null>(null);
  let issuePicker = $state(false);
  let planPicker = $state(false);
  let featurePicker = $state(false);
  let planDialog = $state(false);
  let featureDialog = $state(false);
  let pickedPlan = $state<{ id: number; identifier: string; title: string } | null>(null);
  let pickedFeature = $state<{ id: number; identifier: string; title: string } | null>(null);
  let busy = $state(false);
  let confirmRemove = $state<string | null>(null);
  let rowError = $state("");

  let openUp = $state(false);

  /** Above the button when the scroller, which ends at the dock, has no room
   *  below for the menu and has it above. */
  function fitMenu() {
    if (!menuEl || !triggerEl) return;
    const button = triggerEl.getBoundingClientRect();
    const view = triggerEl.closest("main")?.getBoundingClientRect();
    const need = menuEl.offsetHeight + 12;
    openUp = button.bottom + need > (view?.bottom ?? innerHeight) && button.top - need >= (view?.top ?? 0);
  }

  async function openMenu() {
    openUp = false;
    menuOpen = true;
    await tick();
    fitMenu();
    menuEl?.querySelector<HTMLElement>('[role="menuitem"]')?.focus({ preventScroll: openUp });
  }

  function closeMenu(focusTrigger = true) {
    menuOpen = false;
    if (focusTrigger) triggerEl?.focus();
  }

  function choose(kind: "issue" | "plan" | "feature") {
    rememberOpener();
    menuOpen = false;
    if (kind === "issue") issuePicker = true;
    else if (kind === "plan") planPicker = true;
    else featurePicker = true;
  }

  function menuKey(e: KeyboardEvent) {
    const items = [...(menuEl?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      items[(at + 1) % items.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      items[(at - 1 + items.length) % items.length]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeMenu();
    } else if (e.key === "Tab") {
      closeMenu(false);
    }
  }

  async function pickIssue(issue: Issue) {
    if (milestone.issues.some((i) => i.id === issue.id)) {
      toast(`${issue.identifier} is already in scope`, { kind: "info" });
      return;
    }
    busy = true;
    const res = await addMilestoneIssue(milestone.id, issue.id);
    busy = false;
    if (!res.ok) {
      toast(res.error, { kind: "error" });
      return;
    }
    onChange(res.data);
    toast(started ? `Added ${issue.identifier}, counted as added since the start` : `Added ${issue.identifier}`);
  }

  // The dialog loads its preview when it opens; a copy keeps a background
  // refresh of the page from reloading it under the person's choices.
  let dialogTarget = $state({ id: 0, identifier: "", title: "", status: "planned" });

  function pickPlan(record: PickerRecord) {
    dialogTarget = { id: milestone.id, identifier: milestone.identifier, title: milestone.title, status: milestone.status };
    pickedPlan = { id: record.id, identifier: record.identifier, title: record.title };
    planPicker = false;
    rememberOpener();
    planDialog = true;
  }

  function pickFeature(record: PickerRecord) {
    pickedFeature = { id: record.id, identifier: record.identifier, title: record.title };
    featurePicker = false;
    rememberOpener();
    featureDialog = true;
  }

  // ── Remove ──
  async function removeIssue(id: number, identifier: string) {
    busy = true;
    rowError = "";
    const res = await removeMilestoneIssue(milestone.id, id);
    busy = false;
    if (!res.ok) {
      rowError = res.error;
      return;
    }
    const wasBaseline = milestone.issues.find((i) => i.id === id)?.in_baseline ?? false;
    onChange(res.data);
    toast(
      started && wasBaseline ? `Removed ${identifier}. It stays listed as removed since the start` : `Removed ${identifier}`,
      {
        action: {
          label: "Undo",
          fn: async () => {
            const back = await addMilestoneIssue(milestone.id, id);
            if (back.ok) onChange(back.data);
            else toast(back.error, { kind: "error" });
          },
        },
      },
    );
  }

  async function removeContainer(kind: "plan" | "feature", id: number) {
    busy = true;
    rowError = "";
    const res = kind === "plan" ? await removeMilestonePlan(milestone.id, id) : await removeMilestoneFeature(milestone.id, id);
    busy = false;
    confirmRemove = null;
    if (!res.ok) {
      rowError = res.error;
      return;
    }
    onChange(res.data);
  }

  function askRemoveContainer(kind: "plan" | "feature", id: number, chosen: number) {
    if (chosen === 0) void removeContainer(kind, id);
    else confirmRemove = `${kind}:${id}`;
  }
</script>

{#snippet removeButton(label: string, run: () => void)}
  <button
    class="remove touch-target size-7 shrink-0 grid place-items-center rounded-md text-[var(--text-faint)]
           hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
    aria-label={label}
    title={label}
    disabled={busy}
    onclick={run}
  >
    <X size={14} />
  </button>
{/snippet}

<section class="scope" aria-labelledby="ms-scope" data-milestone-scope>
  <SectionHeading
    id="ms-scope"
    title="Scope"
    count={rows.length}
    note={milestone.issues.length === 0 && milestone.plans.length === 0 && milestone.features.length === 0
      ? undefined
      : started
        ? undefined
        : "Nothing is committed until the milestone is activated."}
  >
    {#snippet action()}
      {#if editable}
        <div class="relative">
          <button
            bind:this={triggerEl}
            class="inline-flex items-center gap-1 h-7 px-2 -mr-2 rounded-md text-body-sm text-[var(--text-muted)]
                   hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onclick={() => (menuOpen ? closeMenu() : openMenu())}
            data-add-work
          >
            <Plus size={14} class="shrink-0" /> Add work
          </button>
          {#if menuOpen}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div class="fixed inset-0 z-20" onclick={() => closeMenu(false)}></div>
            <div
              bind:this={menuEl}
              role="menu"
              tabindex="-1"
              aria-label="Add work"
              class="absolute right-0 {openUp ? 'bottom-full mb-1.5' : 'top-full mt-1.5'} z-30 w-[15rem] bg-[var(--surface)] border border-[var(--border)]
                     rounded-lg shadow-lg py-1.5 text-body-sm"
              onkeydown={menuKey}
            >
              {#each [
                { kind: "issue", label: "An Issue…", hint: "Counted on its own", Icon: CircleDot },
                { kind: "plan", label: "Issues from a Plan…", hint: "You choose which steps’ Issues", Icon: ListChecks },
                { kind: "feature", label: "A Feature…", hint: "None of its backlog unless chosen", Icon: FeatureMark },
              ] as item (item.kind)}
                <button
                  role="menuitem"
                  class="w-full flex items-start gap-2.5 px-3 py-1.5 text-left text-[var(--text-muted)]
                         hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] focus-visible:bg-[var(--bg-subtle)]
                         focus-visible:text-[var(--text)] outline-none transition-colors"
                  onclick={() => choose(item.kind as "issue" | "plan" | "feature")}
                >
                  <item.Icon size={14} class="shrink-0 mt-[3px]" />
                  <span class="min-w-0">
                    <span class="block">{item.label}</span>
                    <span class="block text-caption text-[var(--text-faint)]">{item.hint}</span>
                  </span>
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {/snippet}
  </SectionHeading>

  {#if rowError}
    <p class="mb-3 text-body-sm text-[var(--error)]" role="alert">{rowError}</p>
  {/if}

  {#if rows.length === 0 && milestone.plans.length === 0 && milestone.features.length === 0}
    <p class="py-5 text-[0.95rem] text-[var(--text-muted)] border-t border-[var(--border)]">
      {#if editable}
        No work yet. Add the Issues this milestone commits to, or choose them from a Plan.
      {:else}
        No work in scope.
      {/if}
    </p>
  {:else}
    <ul class="rows" style:--id-width={idWidth}>
      {#each rows as row (row.issue.id)}
        <li class="row" class:uncounted={!row.counted} data-scope-issue={row.issue.identifier}>
          <a
            href="#/{project}/issues/{row.issue.identifier}"
            use:navLink={navigate}
            class="hit"
            title={row.issue.title}
          >
            <span class="glyph"><StatusIcon status={row.issue.status} size={14} /></span>
            <span class="ident">{row.issue.identifier}</span>
            <span class="body">
              <span class="title">{row.issue.title}</span>
              {#if row.note}<span class="note">{row.note}</span>{/if}
            </span>
            {#if row.side}
              <span class="side" class:added={row.side.tone === "added"}>{row.side.text}</span>
            {/if}
          </a>
          {#if editable}
            {@render removeButton(`Remove ${row.issue.identifier} from this milestone`, () =>
              removeIssue(row.issue.id, row.issue.identifier))}
          {/if}
        </li>
      {/each}

      {#each milestone.plans as plan (`plan-${plan.id}`)}
        {@const key = `plan:${plan.id}`}
        <li class="row container-row" data-scope-plan={plan.identifier}>
          <a href="#/{project}/plans/{plan.id}" use:navLink={navigate} class="hit" title={plan.title}>
            <span class="glyph text-[var(--text-muted)]"><ListChecks size={14} /></span>
            <span class="ident">{plan.identifier}</span>
            <span class="body">
              <span class="title">{plan.title}</span>
              <span class="note">{planNote(plan)}</span>
            </span>
            <span class="side">Plan</span>
          </a>
          {#if editable}
            {@render removeButton(`Unlink ${plan.identifier}`, () => askRemoveContainer("plan", plan.id, plan.chosen_count))}
          {/if}
          {#if confirmRemove === key}
            <div class="confirm-row" role="group" aria-label="Unlink {plan.identifier}">
              <span>Unlink {plan.identifier}? Issues chosen only through it leave the scope.</span>
              <span class="flex gap-1.5 shrink-0">
                <button class="h-7 px-2 rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]" onclick={() => (confirmRemove = null)}>Keep</button>
                <button class="h-7 px-2 rounded-md font-medium text-[var(--error)] hover:bg-[var(--error-bg)]" onclick={() => removeContainer("plan", plan.id)}>Unlink</button>
              </span>
            </div>
          {/if}
        </li>
      {/each}

      {#each milestone.features as feature (`feature-${feature.id}`)}
        {@const key = `feature:${feature.id}`}
        <li class="row container-row" data-scope-feature={feature.identifier}>
          <a href="#/{project}/features/{feature.identifier}" use:navLink={navigate} class="hit" title={feature.title}>
            <span class="glyph text-[var(--text-muted)]"><FeatureIcon value={feature.emoji} size={15} /></span>
            <span class="ident">{feature.identifier}</span>
            <span class="body">
              <span class="title">{feature.title}</span>
              <span class="note">{featureNote(feature)}</span>
            </span>
            <span class="side">Feature</span>
          </a>
          {#if editable}
            {@render removeButton(`Unlink ${feature.identifier}`, () => askRemoveContainer("feature", feature.id, feature.chosen_count))}
          {/if}
          {#if confirmRemove === key}
            <div class="confirm-row" role="group" aria-label="Unlink {feature.identifier}">
              <span>Unlink {feature.identifier}? Issues chosen only through it leave the scope.</span>
              <span class="flex gap-1.5 shrink-0">
                <button class="h-7 px-2 rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]" onclick={() => (confirmRemove = null)}>Keep</button>
                <button class="h-7 px-2 rounded-md font-medium text-[var(--error)] hover:bg-[var(--error-bg)]" onclick={() => removeContainer("feature", feature.id)}>Unlink</button>
              </span>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if milestone.removed.length > 0}
    <div class="mt-6" data-scope-removed>
      <p class="flex items-center gap-2 px-1 mb-2 text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)]">
        Removed since the start
        <span class="tabular-nums">{milestone.removed.length}</span>
      </p>
      <ul class="rows" style:--id-width={idWidth}>
        {#each milestone.removed as removed (removed.id)}
          <li class="row removed">
            {#if removed.status !== null}
              <a href="#/{project}/issues/{removed.identifier}" use:navLink={navigate} class="hit" title={removed.title}>
                <span class="glyph"><StatusIcon status={removed.status} size={14} /></span>
                <span class="ident">{removed.identifier}</span>
                <span class="body"><span class="title struck">{removed.title}</span></span>
                <span class="side">{removedNote(removed)}</span>
              </a>
            {:else}
              <div class="hit">
                <span class="glyph text-[var(--text-faint)]"><FileText size={14} /></span>
                <span class="ident">{removed.identifier}</span>
                <span class="body"><span class="title struck">{removed.title}</span></span>
                <span class="side">{removedNote(removed)}</span>
              </div>
            {/if}
            {#if editable}
              <!-- Keeps the right column in line with the scope rows above,
                   which reserve this space for their remove button. -->
              <span class="remove size-7 shrink-0" aria-hidden="true"></span>
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</section>

<IssuePickerModal
  bind:open={issuePicker}
  {projectId}
  projectIdentifier={project}
  title="Add an Issue to {milestone.title}"
  onSelect={pickIssue}
/>
<RecordPicker
  bind:open={planPicker}
  kind="plan"
  {projectId}
  title="Choose work from a plan for {milestone.title}"
  onSelect={pickPlan}
/>
<RecordPicker
  bind:open={featurePicker}
  kind="feature"
  {projectId}
  title="Link a feature to {milestone.title}"
  linkedIds={milestone.features.map((f) => f.id)}
  onSelect={pickFeature}
/>
{#if pickedPlan}
  <PlanScopeDialog bind:open={planDialog} milestone={dialogTarget} plan={pickedPlan} onAdded={onChange} />
{/if}
{#if pickedFeature}
  <FeatureScopeDialog bind:open={featureDialog} {milestone} feature={pickedFeature} onAdded={onChange} />
{/if}

<style>
  .scope {
    container-type: inline-size;
  }
  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
    border-top: 1px solid var(--border);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    border-bottom: 1px solid var(--border);
    transition: background-color 120ms ease;
  }
  .hit {
    flex: 1;
    min-width: 0;
    display: grid;
    grid-template-columns: 16px var(--id-width, 9ch) minmax(0, 1fr) auto;
    column-gap: 0.75rem;
    align-items: baseline;
    padding: 0.625rem 0.25rem;
    border-radius: 0.375rem;
    outline: none;
    color: inherit;
    text-decoration: none;
  }
  a.hit:focus-visible {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .glyph {
    display: flex;
    align-self: start;
    padding-top: 0.2rem;
  }
  .ident {
    font-family: var(--font-mono);
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
  }
  .body {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title {
    font-size: var(--text-body-sm);
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    font-size: var(--text-caption);
    color: var(--text-faint);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .side {
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .side.added {
    color: var(--accent);
  }
  .uncounted .title,
  .struck {
    color: var(--text-faint);
  }
  .struck {
    text-decoration: line-through;
    text-decoration-color: color-mix(in oklab, var(--text-faint) 70%, transparent);
  }
  .confirm-row {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    padding: 0 0.25rem 0.625rem calc(16px + 0.75rem + 0.25rem);
    font-size: var(--text-body-sm);
    color: var(--text-muted);
  }
  .remove {
    margin-left: 0.25rem;
  }
  @media (hover: hover) {
    .row:hover {
      background: var(--chart-hover, color-mix(in oklab, var(--text) 4.5%, transparent));
    }
    .remove {
      opacity: 0;
    }
    .row:hover .remove,
    .row:focus-within .remove {
      opacity: 1;
    }
  }
  /* Phone: the full ID above a title that may wrap to two lines, and the
     reason under it. The whole row stays the hit target. */
  @container (max-width: 540px) {
    .hit {
      grid-template-columns: 16px minmax(0, 1fr);
      grid-template-areas:
        "glyph ident"
        "glyph body"
        "glyph side";
      row-gap: 0.125rem;
      min-height: 2.5rem;
    }
    .glyph {
      grid-area: glyph;
      padding-top: 0.15rem;
    }
    .ident {
      grid-area: ident;
    }
    .body {
      grid-area: body;
    }
    .side {
      grid-area: side;
      text-align: left;
    }
    .title {
      white-space: normal;
      display: -webkit-box;
      -webkit-line-clamp: 2;
      line-clamp: 2;
      -webkit-box-orient: vertical;
      overflow-wrap: anywhere;
    }
    .note {
      white-space: normal;
      overflow-wrap: anywhere;
    }
    .confirm-row {
      padding-left: calc(16px + 0.75rem + 0.25rem);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .row {
      transition: none;
    }
  }
</style>
