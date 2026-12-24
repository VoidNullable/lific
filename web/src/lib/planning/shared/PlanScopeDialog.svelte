<script lang="ts">
  // Choosing which of a Plan's Issues a Milestone takes (LIF-507: "show the
  // chosen work when adding a Plan"). Opens on the Plan's step Issues, each
  // once, in plan order; ineligible ones (in the trash) are
  // shown with the reason and cannot be chosen. Nothing is added until the
  // person confirms, and later steps never join on their own.
  //
  // Used by the Milestone page ("Add work" → a Plan) and by Plan detail
  // ("Add to a milestone…"). Same chrome as the pickers. Focus returns to
  // whatever opened it.

  import {
    addMilestonePlan,
    previewMilestonePlan,
    type Milestone,
    type MilestonePlanCandidate,
    type MilestonePlanPreview,
  } from "../../api";
  import StatusIcon from "../../StatusIcon.svelte";
  import { tick, untrack } from "svelte";
  import { portal } from "../../actions/portal";
  import { takeOpener } from "./focusReturn";
  import { X } from "lucide-svelte";

  let {
    open = $bindable(false),
    milestone,
    plan,
    onAdded,
    fresh = false,
    onCancel,
  }: {
    open?: boolean;
    milestone: { id: number; identifier: string; title: string; status: string };
    plan: { id: number; identifier: string; title: string };
    /** The whole Milestone after the write. */
    onAdded: (milestone: Milestone) => void;
    /** The picker has already created this Milestone. Only its scope is undecided. */
    fresh?: boolean;
    /** Closed without adding anything (Cancel, Close, Escape, backdrop). */
    onCancel?: () => void;
  } = $props();

  let preview = $state<MilestonePlanPreview | null>(null);
  let chosen = $state<Set<number>>(new Set());
  let loading = $state(false);
  let error = $state("");
  let saving = $state(false);
  let dialogEl = $state<HTMLDivElement | null>(null);
  let returnFocus: HTMLElement | null = null;
  let session = 0;

  $effect(() => {
    if (!open) return;
    // Only `open` drives this: a realtime refresh that hands the parent a
    // new milestone or plan object must not reset the choices being made.
    const started = untrack(() => ++session);
    untrack(() => {
      returnFocus = takeOpener();
      void load(started);
    });
    return () => {
      session += 1;
      const target = returnFocus;
      returnFocus = null;
      queueMicrotask(() => target?.isConnected && target.focus());
    };
  });

  async function load(started: number) {
    loading = true;
    error = "";
    preview = null;
    const res = await previewMilestonePlan(milestone.id, plan.id);
    if (started !== session) return;
    loading = false;
    if (!res.ok) {
      error = res.error;
      return;
    }
    preview = res.data;
    chosen = new Set(res.data.issues.filter((c) => c.eligible).map((c) => c.id));
    await tick();
    dialogEl?.querySelector<HTMLElement>("input:not(:disabled), button[data-confirm]")?.focus();
  }

  function toggle(candidate: MilestonePlanCandidate) {
    if (!candidate.eligible || candidate.chosen) return;
    const next = new Set(chosen);
    if (!next.delete(candidate.id)) next.add(candidate.id);
    chosen = next;
  }

  let newlyChosen = $derived(
    preview ? preview.issues.filter((c) => c.eligible && !c.chosen && chosen.has(c.id)) : [],
  );
  let eligibleCount = $derived(preview ? preview.issues.filter((c) => c.eligible).length : 0);

  async function confirm() {
    if (!preview || saving) return;
    const started = session;
    saving = true;
    error = "";
    const ids = preview.issues.filter((c) => c.eligible && chosen.has(c.id)).map((c) => c.id);
    const res = await addMilestonePlan(milestone.id, plan.id, ids);
    saving = false;
    if (started !== session) return;
    if (!res.ok) {
      error = res.error;
      return;
    }
    onAdded(res.data);
    open = false;
  }

  function close() {
    if (saving) return;
    open = false;
    onCancel?.();
  }

  let confirmLabel = $derived.by(() => {
    if (!preview) return "Add";
    if (eligibleCount === 0 || newlyChosen.length === 0) return preview.linked ? "Done" : "Link the plan only";
    return `Add ${newlyChosen.length} ${newlyChosen.length === 1 ? "Issue" : "Issues"}`;
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div
    use:portal
    class="fixed inset-0 z-[100] bg-black/25 flex items-start justify-center sm:pt-[12dvh] sm:px-4"
    onclick={close}
    onkeydown={(e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    }}
    data-plan-scope-dialog
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      bind:this={dialogEl}
      class="w-full h-full flex flex-col bg-[var(--surface)] border-[var(--border)]
             shadow-[0_16px_48px_rgba(0,0,0,0.28)] overflow-hidden
             sm:h-auto sm:max-h-[76dvh] sm:max-w-[560px] sm:border sm:rounded-xl"
      role="dialog"
      aria-modal="true"
      aria-labelledby="plan-scope-title"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="shrink-0 flex items-start gap-3 px-5 pt-[max(1rem,env(safe-area-inset-top))] sm:pt-4 pb-3 border-b border-[var(--border)]">
        <div class="flex-1 min-w-0">
          <h2 id="plan-scope-title" class="m-0 font-display text-heading font-semibold tracking-tight text-[var(--text)] leading-snug">
            Choose work from {plan.title}
          </h2>
          <p class="m-0 mt-1 text-body-sm text-[var(--text-muted)]">
            For <span class="text-[var(--text)]">{milestone.title}</span>
            <span class="font-mono text-caption text-[var(--text-faint)]">{milestone.identifier}</span>.
            {#if fresh}
              Milestone saved. Choose work to include now or link the plan later.
            {:else if milestone.status === "active"}
              These join the commitment as added work; the starting scope stays as it was.
            {:else}
              Steps added to the plan later never join on their own.
            {/if}
          </p>
        </div>
        <button
          class="size-8 -mr-2 shrink-0 grid place-items-center rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Close"
          onclick={close}
        >
          <X size={16} />
        </button>
      </div>

      {#if error}
        <p class="mx-5 mt-3 mb-0 text-body-sm text-[var(--error)] bg-[var(--error-bg)] rounded-md px-3 py-1.5" role="alert">{error}</p>
      {/if}

      <div class="flex-1 min-h-0 overflow-y-auto overscroll-contain px-5 py-2" aria-busy={loading}>
        {#if loading}
          <p class="py-6 text-center text-body-sm text-[var(--text-faint)]">Loading the plan’s steps…</p>
        {:else if preview && preview.issues.length === 0}
          <p class="py-6 text-center text-body-sm text-[var(--text-muted)]">
            No step in this plan points at an Issue yet. You can link the plan now and choose work later.
          </p>
        {:else if preview}
          <ul class="m-0 p-0 list-none">
            {#each preview.issues as candidate (candidate.id)}
              {@const disabled = !candidate.eligible || candidate.chosen}
              <li class="border-b border-[var(--border)] last:border-b-0">
                <label class="flex items-start gap-3 py-2.5 {disabled ? 'cursor-default' : 'cursor-pointer'}">
                  <input
                    type="checkbox"
                    class="mt-1 size-4 shrink-0 accent-[var(--accent)]"
                    checked={candidate.chosen || chosen.has(candidate.id)}
                    {disabled}
                    onchange={() => toggle(candidate)}
                  />
                  <span class="mt-[0.2rem] shrink-0"><StatusIcon status={candidate.status} size={14} /></span>
                  <span class="flex-1 min-w-0">
                    <span class="flex items-baseline gap-2 min-w-0">
                      <span class="font-mono text-caption text-[var(--text-faint)] shrink-0">{candidate.identifier}</span>
                      <span class="text-body-sm truncate {candidate.eligible ? 'text-[var(--text)]' : 'text-[var(--text-faint)]'}" title={candidate.title}>{candidate.title}</span>
                    </span>
                    <span class="block text-caption text-[var(--text-faint)] truncate" title={candidate.step_title}>
                      {#if !candidate.eligible}
                        {candidate.reason ?? "Cannot be added"}
                      {:else if candidate.chosen}
                        Already chosen from this plan
                      {:else if candidate.in_scope}
                        Already in scope, counted once
                      {:else}
                        Step: {candidate.step_title}
                      {/if}
                    </span>
                  </span>
                </label>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      <div class="shrink-0 flex items-center justify-end gap-2 px-5 py-3 border-t border-[var(--border)] pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:pb-3">
        <button
          class="h-8 px-3 rounded-md text-body-sm font-medium text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
          onclick={close}
        >
          {fresh ? "Skip for now" : "Cancel"}
        </button>
        <button
          data-confirm
          class="h-8 px-3 rounded-md text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)] transition-colors disabled:opacity-60"
          disabled={!preview || saving}
          onclick={confirm}
        >
          {saving ? "Adding…" : confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}
