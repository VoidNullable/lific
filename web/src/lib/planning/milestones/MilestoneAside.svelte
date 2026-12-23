<script lang="ts">
  // The Milestone's facts beside its work: when it started and with what,
  // the target, how it closed, the Features it serves and the Issue blockers
  // holding scope. A field appears only when it has something to say; an
  // editor also gets the quiet controls to set the dates.

  import type { Milestone } from "../../api";
  import StatusIcon from "../../StatusIcon.svelte";
  import { navLink } from "../../navLink";
  import { milestoneIsClosed } from "../shared/marks";
  import { parseServerTime, shortDay, targetIsDraft } from "../shared/milestoneModel";
  import { GuardedEdit, milestoneField } from "../shared/guardedEdit.svelte";
  import EditNotice from "../shared/EditNotice.svelte";
  import { baselineRows, scopeIds } from "./model";
  import { ChevronDown, X } from "lucide-svelte";
  import { onDestroy, tick } from "svelte";

  let {
    milestone,
    project,
    editable,
    navigate,
    onChange,
    onStale,
  }: {
    milestone: Milestone;
    project: string;
    /** Maintainer: may set the dates while the Milestone is open. */
    editable: boolean;
    navigate: (path: string) => void;
    onChange: (m: Milestone) => void;
    /** The stored record is newer than this copy: read it again. */
    onStale: () => void;
  } = $props();

  let closed = $derived(milestoneIsClosed(milestone.status));
  let canDate = $derived(editable && !closed);
  let baseline = $derived(baselineRows(milestone));
  let baselineOpen = $state(false);
  let baselineTrigger = $state<HTMLButtonElement | null>(null);

  let scope = $derived(scopeIds(milestone));
  let blockers = $derived(
    milestone.issues
      .filter((i) => i.status !== "done" && i.status !== "cancelled" && i.blocked_by.length > 0)
      .flatMap((issue) => issue.blocked_by.map((blocker) => ({ issue, blocker }))),
  );

  function stamp(ts: string): string {
    const d = parseServerTime(ts);
    return `${shortDay(ts)}, ${d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" })}`;
  }

  // ── Dates ──
  type DateField = "target_date" | "start_date";
  let editingDate = $state<DateField | null>(null);
  const edit = new GuardedEdit();
  onDestroy(() => {
    if (edit.theirs !== null || edit.error || edit.saving) edit.leave();
  });
  let dateTrigger: HTMLElement | null = null;

  async function startEdit(field: DateField, e: MouseEvent) {
    dateTrigger = e.currentTarget as HTMLElement;
    edit.start(milestone[field] ?? "", milestoneField(milestone, field, onChange));
    editingDate = field;
    await tick();
    document.querySelector<HTMLInputElement>(`[data-date-input="${field}"]`)?.focus();
  }

  async function finishEdit(focusBack = true) {
    if (edit.saving) return;
    editingDate = null;
    edit.discard();
    if (focusBack) {
      await tick();
      const field = dateTrigger?.dataset.dateTrigger;
      (document.querySelector<HTMLElement>(`[data-date-trigger="${field}"]`) ?? dateTrigger)?.focus();
    }
  }

  async function saveDate(value: string) {
    edit.draft = value;
    if (await edit.save()) await finishEdit();
  }

  function useCurrent() {
    void finishEdit();
    onStale();
  }

  async function keepMine() {
    if (await edit.keepMine()) await finishEdit();
  }

  async function toggleBaseline() {
    baselineOpen = !baselineOpen;
    if (!baselineOpen) {
      await tick();
      baselineTrigger?.focus();
    }
  }
</script>

{#snippet dateEditor(field: DateField, label: string)}
  <div class="flex flex-wrap items-center gap-2">
    <input
      type="date"
      data-date-input={field}
      aria-label={label}
      bind:value={edit.draft}
      disabled={edit.saving}
      class="input-field h-8 px-2 rounded-md border border-[var(--border)] bg-[var(--surface)] text-body-sm text-[var(--text)]"
      onchange={(e) => {
        const v = (e.currentTarget as HTMLInputElement).value;
        if (v) void saveDate(v);
      }}
      onkeydown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          void finishEdit();
        }
      }}
    />
    {#if milestone[field]}
      <button
        class="h-8 px-2 inline-flex items-center gap-1 rounded-md text-caption text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
        disabled={edit.saving}
        onclick={() => saveDate("")}
      >
        <X size={12} /> Clear
      </button>
    {/if}
    <button
      class="h-8 px-2 rounded-md text-caption text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => finishEdit()}
    >
      Done
    </button>
  </div>
  {#if edit.theirs !== null}
    <EditNotice
      message="Someone changed this date while you were editing. Yours isn’t saved."
      texts={[{ label: "Current date", text: edit.theirs && shortDay(edit.theirs) }]}
      actions={[
        { label: "Save mine", run: () => void keepMine() },
        { label: "Use the current one", run: useCurrent },
      ]}
    />
  {:else if edit.error}
    <EditNotice
      message="Your date isn’t saved: {edit.error}"
      actions={[{ label: "Try again", run: () => void saveDate(edit.draft) }, { label: "Discard", run: () => void finishEdit() }]}
      busy={edit.saving}
    />
  {/if}
{/snippet}

<aside class="issue-meta-aside flex flex-col gap-6" aria-label="Milestone details" data-milestone-aside>
  {#if milestone.activated_at}
    <div class="issue-meta-field" data-field="started">
      <p class="issue-meta-field-label">Started</p>
      <p class="m-0 text-body-sm text-[var(--text)]">
        {stamp(milestone.activated_at)}{#if milestone.activated_by}{" "}<span class="text-[var(--text-muted)]">by {milestone.activated_by}</span>{/if}
      </p>
      {#if milestone.figures.baseline !== null}
        <button
          bind:this={baselineTrigger}
          class="mt-1 inline-flex items-center gap-1 text-body-sm text-[var(--text-muted)] hover:text-[var(--text)] transition-colors rounded"
          aria-expanded={baselineOpen}
          aria-controls="ms-baseline"
          onclick={toggleBaseline}
          data-baseline-toggle
        >
          Starting scope: {milestone.figures.baseline} {milestone.figures.baseline === 1 ? "Issue" : "Issues"}
          <ChevronDown size={13} class="shrink-0 transition-transform {baselineOpen ? 'rotate-180' : ''}" />
        </button>
        {#if baselineOpen}
          <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
          <div
            id="ms-baseline"
            class="mt-2"
            role="region"
            aria-label="Starting scope"
            onkeydown={(e) => {
              if (e.key === "Escape") {
                e.stopPropagation();
                void toggleBaseline();
              }
            }}
          >
            <p class="m-0 mb-1.5 text-caption text-[var(--text-faint)]">
              Recorded when the milestone was activated. It never changes.
            </p>
            <ul class="m-0 p-0 list-none border-t border-[var(--border)]">
              {#each baseline as row (row.id)}
                <li class="flex items-baseline gap-2 py-1.5 border-b border-[var(--border)] text-body-sm">
                  <span class="self-center shrink-0"><StatusIcon status={row.status} size={13} /></span>
                  <a
                    href="#/{project}/issues/{row.identifier}"
                    use:navLink={navigate}
                    class="font-mono text-caption text-[var(--text-faint)] hover:text-[var(--text)] shrink-0"
                  >{row.identifier}</a>
                  <span class="min-w-0 truncate {row.inScope ? 'text-[var(--text)]' : 'text-[var(--text-faint)] line-through'}" title={row.title}>{row.title}</span>
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      {/if}
    </div>
  {:else if milestone.status === "planned" && (milestone.start_date || canDate)}
    <div class="issue-meta-field" data-field="start">
      <p class="issue-meta-field-label">Planned start</p>
      {#if editingDate === "start_date"}
        {@render dateEditor("start_date", "Planned start")}
      {:else if canDate}
        <button
          data-date-trigger="start_date"
          class="text-left text-body-sm rounded {milestone.start_date ? 'text-[var(--text)]' : 'text-[var(--text-muted)]'} hover:text-[var(--accent)] transition-colors"
          onclick={(e) => startEdit("start_date", e)}
        >
          {milestone.start_date ? shortDay(milestone.start_date) : "Set a planned start"}
        </button>
      {:else}
        <p class="m-0 text-body-sm text-[var(--text)]">{shortDay(milestone.start_date!)}</p>
      {/if}
      <p class="m-0 mt-0.5 text-caption text-[var(--text-faint)]">Informational. Work starts when you activate it.</p>
    </div>
  {/if}

  {#if milestone.target_date || canDate}
    <div class="issue-meta-field" data-field="target">
      <p class="issue-meta-field-label">Target</p>
      {#if editingDate === "target_date"}
        {@render dateEditor("target_date", "Target date")}
      {:else if canDate}
        <button
          data-date-trigger="target_date"
          class="text-left text-body-sm rounded hover:text-[var(--accent)] transition-colors
                 {milestone.target_date ? 'text-[var(--text)]' : 'text-[var(--text-muted)]'}"
          onclick={(e) => startEdit("target_date", e)}
        >
          {#if milestone.target_date}
            <span class={targetIsDraft(milestone) ? "draft" : ""}>{shortDay(milestone.target_date)}</span>
            <span class="text-[var(--text-muted)]">{targetIsDraft(milestone) ? "draft" : "committed"}</span>
          {:else}
            Set a target date
          {/if}
        </button>
      {:else}
        <p class="m-0 text-body-sm text-[var(--text)]">
          <span class={targetIsDraft(milestone) ? "draft" : ""}>{shortDay(milestone.target_date!)}</span>
          <span class="text-[var(--text-muted)]">{targetIsDraft(milestone) ? "draft" : closed ? "" : "committed"}</span>
        </p>
      {/if}
    </div>
  {/if}

  {#if milestone.status === "active"}
    <div class="issue-meta-field" data-field="completed">
      <p class="issue-meta-field-label">Completed</p>
      <p class="m-0 text-body-sm text-[var(--text-muted)]">Not yet. Completing is always an explicit step.</p>
    </div>
  {:else if closed}
    {@const counted = milestone.figures.scope - milestone.figures.cancelled}
    <div class="issue-meta-field" data-field="closed">
      <p class="issue-meta-field-label">{milestone.status === "completed" ? "Completed" : "Cancelled"}</p>
      {#if milestone.closed_at}
        <p class="m-0 text-body-sm text-[var(--text)]">
          {stamp(milestone.closed_at)}{#if milestone.closed_by}{" "}<span class="text-[var(--text-muted)]">by {milestone.closed_by}</span>{/if}
        </p>
      {/if}
      <p class="m-0 mt-1 text-body-sm text-[var(--text-muted)] tabular-nums">
        Final: {milestone.figures.delivered} of {counted} delivered{#if milestone.figures.open > 0}, {milestone.figures.open} still open{/if}{#if milestone.figures.removed > 0}, {milestone.figures.removed} removed{/if}
      </p>
      {#if milestone.figures_final}
        <p class="m-0 mt-0.5 text-caption text-[var(--text-faint)]">Frozen when it closed. Later changes to the Issues don’t move them.</p>
      {/if}
    </div>
  {/if}

  {#if milestone.features.length > 0}
    <div class="issue-meta-field" data-field="features">
      <p class="issue-meta-field-label">{milestone.features.length === 1 ? "Feature" : "Features"}</p>
      <ul class="m-0 p-0 list-none flex flex-col gap-1">
        {#each milestone.features as feature (feature.id)}
          <li>
            <a
              href="#/{project}/features/{feature.identifier}"
              use:navLink={navigate}
              class="text-body-sm text-[var(--text)] [overflow-wrap:anywhere] hover:text-[var(--accent)] transition-colors"
            >{feature.title}</a>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if blockers.length > 0}
    <div class="issue-meta-field" data-field="blocking">
      <p class="issue-meta-field-label">Blocking</p>
      <ul class="m-0 p-0 list-none flex flex-col gap-2">
        {#each blockers as { issue, blocker } (`${issue.id}-${blocker.id}`)}
          <li class="text-body-sm text-[var(--text-muted)] leading-snug">
            <a href="#/{project}/issues/{issue.identifier}" use:navLink={navigate} class="font-mono text-caption text-[var(--text)] hover:text-[var(--accent)]">{issue.identifier}</a>
            is blocked by
            <a href="#/{project}/issues/{blocker.identifier}" use:navLink={navigate} class="font-mono text-caption text-[var(--text)] hover:text-[var(--accent)]">{blocker.identifier}</a>
            <span class="block text-[var(--text-muted)] truncate" title={blocker.title}>{blocker.title}</span>
            {#if !scope.has(blocker.id)}
              <span class="block text-caption text-[var(--text-faint)]" data-blocker-outside>Not in this milestone</span>
            {/if}
          </li>
        {/each}
      </ul>
    </div>
  {/if}

</aside>

<style>
  .draft {
    color: var(--text-muted);
    text-decoration: underline dashed var(--text-faint);
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }
</style>
