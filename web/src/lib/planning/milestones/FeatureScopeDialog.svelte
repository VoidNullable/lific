<script lang="ts">
  // Linking a Feature to a Milestone, and choosing which of its Issues the
  // Milestone commits to. A Feature describes a lasting capability, so its
  // backlog is never pulled in: nothing starts checked, and linking with no
  // Issue chosen records the Feature for context only. Same chrome as
  // PlanScopeDialog so the two "Add work" paths read as one.

  import { addMilestoneFeature, getFeature, type Feature, type Milestone } from "../../api";
  import StatusIcon from "../../StatusIcon.svelte";
  import { tick } from "svelte";
  import { portal } from "../../actions/portal";
  import { takeOpener } from "../shared/focusReturn";
  import { X } from "lucide-svelte";

  let {
    open = $bindable(false),
    milestone,
    feature,
    onAdded,
  }: {
    open?: boolean;
    milestone: Milestone;
    feature: { id: number; identifier: string; title: string };
    onAdded: (milestone: Milestone) => void;
  } = $props();

  let detail = $state<Feature | null>(null);
  let chosen = $state<Set<number>>(new Set());
  let loading = $state(false);
  let error = $state("");
  let saving = $state(false);
  let dialogEl = $state<HTMLDivElement | null>(null);
  let returnFocus: HTMLElement | null = null;
  let session = 0;

  let inScope = $derived(new Set(milestone.issues.map((i) => i.id)));
  let linked = $derived(milestone.features.some((f) => f.id === feature.id));

  $effect(() => {
    if (!open) return;
    const started = ++session;
    returnFocus = takeOpener();
    void load(started);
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
    detail = null;
    chosen = new Set();
    const res = await getFeature(feature.id);
    if (started !== session) return;
    loading = false;
    if (!res.ok) {
      error = res.error;
      return;
    }
    detail = res.data;
    await tick();
    dialogEl?.querySelector<HTMLElement>("input:not(:disabled), button[data-confirm]")?.focus();
  }

  function toggle(id: number) {
    const next = new Set(chosen);
    if (!next.delete(id)) next.add(id);
    chosen = next;
  }

  let openIssues = $derived(detail ? detail.issues.filter((i) => i.status !== "cancelled") : []);

  async function confirm() {
    if (!detail || saving) return;
    const started = session;
    saving = true;
    error = "";
    const res = await addMilestoneFeature(milestone.id, feature.id, [...chosen]);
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
    if (!saving) open = false;
  }

  let confirmLabel = $derived.by(() => {
    if (chosen.size === 0) return linked ? "Done" : "Link the feature only";
    return `Add ${chosen.size} ${chosen.size === 1 ? "Issue" : "Issues"}`;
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
    data-feature-scope-dialog
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      bind:this={dialogEl}
      class="w-full h-full flex flex-col bg-[var(--surface)] border-[var(--border)]
             shadow-[0_16px_48px_rgba(0,0,0,0.28)] overflow-hidden
             sm:h-auto sm:max-h-[76dvh] sm:max-w-[560px] sm:border sm:rounded-xl"
      role="dialog"
      aria-modal="true"
      aria-labelledby="feature-scope-title"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="shrink-0 flex items-start gap-3 px-5 pt-[max(1rem,env(safe-area-inset-top))] sm:pt-4 pb-3 border-b border-[var(--border)]">
        <div class="flex-1 min-w-0">
          <h2 id="feature-scope-title" class="m-0 font-display text-heading font-semibold tracking-tight text-[var(--text)] leading-snug">
            Choose work from {feature.title}
          </h2>
          <p class="m-0 mt-1 text-body-sm text-[var(--text-muted)]">
            For <span class="text-[var(--text)]">{milestone.title}</span>
            <span class="font-mono text-caption text-[var(--text-faint)]">{milestone.identifier}</span>.
            Only the Issues you check join the commitment; the rest of the feature stays out.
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
          <p class="py-6 text-center text-body-sm text-[var(--text-faint)]">Loading the feature’s Issues…</p>
        {:else if detail && openIssues.length === 0}
          <p class="py-6 text-center text-body-sm text-[var(--text-muted)]">
            No Issue is linked to this feature. You can link it for context and add work separately.
          </p>
        {:else if detail}
          <ul class="m-0 p-0 list-none">
            {#each openIssues as issue (issue.id)}
              {@const already = inScope.has(issue.id)}
              <li class="border-b border-[var(--border)] last:border-b-0">
                <label class="flex items-start gap-3 py-2.5 cursor-pointer">
                  <input
                    type="checkbox"
                    class="mt-1 size-4 shrink-0 accent-[var(--accent)]"
                    checked={chosen.has(issue.id)}
                    onchange={() => toggle(issue.id)}
                  />
                  <span class="mt-[0.2rem] shrink-0"><StatusIcon status={issue.status} size={14} /></span>
                  <span class="flex-1 min-w-0">
                    <span class="flex items-baseline gap-2 min-w-0">
                      <span class="font-mono text-caption text-[var(--text-faint)] shrink-0">{issue.identifier}</span>
                      <span class="text-body-sm truncate text-[var(--text)]" title={issue.title}>{issue.title}</span>
                    </span>
                    {#if already || issue.module_name}
                      <span class="block text-caption text-[var(--text-faint)] truncate">
                        {already ? "Already in scope, counted once" : issue.module_name}
                      </span>
                    {/if}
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
          Cancel
        </button>
        <button
          data-confirm
          class="h-8 px-3 rounded-md text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)] transition-colors disabled:opacity-60"
          disabled={!detail || saving}
          onclick={confirm}
        >
          {saving ? "Adding…" : confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}
