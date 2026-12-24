<script lang="ts">
  // An inline confirmation for the Milestone's one-way moves (activate,
  // complete, cancel). It opens in place under the action that asked for it,
  // never as a modal, says exactly what will be recorded, and hands focus
  // back to that action when dismissed.

  import { tick } from "svelte";

  let {
    title,
    body,
    confirmLabel,
    tone = "primary",
    busy = false,
    error = "",
    onConfirm,
    onCancel,
  }: {
    title: string;
    body: string;
    confirmLabel: string;
    tone?: "primary" | "destructive";
    busy?: boolean;
    error?: string;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  let confirmEl = $state<HTMLButtonElement | null>(null);

  // Completing can't be undone. The Enter that opened this panel, repeated or
  // held, must not also confirm it, and neither may a double click confirm
  // figures that changed under its first click.
  let shownAt = 0;
  $effect(() => {
    void error;
    shownAt = performance.now();
  });
  function confirm(e: MouseEvent) {
    const early = performance.now() - shownAt < 400;
    if (e.detail > 1 || (early && (e.detail === 0 || error))) return;
    onConfirm();
  }

  $effect(() => {
    void tick().then(() => confirmEl?.focus());
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="confirm w-full sm:w-[24rem] rounded-lg border border-[var(--border)] bg-[var(--surface)] shadow-lg px-4 py-3.5"
  role="alertdialog"
  aria-labelledby="ms-confirm-title"
  aria-describedby="ms-confirm-body"
  tabindex="-1"
  onkeydown={(e) => {
    if (e.repeat && e.key === "Enter") e.preventDefault();
    if (e.key === "Escape") {
      e.stopPropagation();
      onCancel();
    }
  }}
  data-milestone-confirm
>
  <p id="ms-confirm-title" class="m-0 text-body-sm font-semibold text-[var(--text)]">{title}</p>
  <p id="ms-confirm-body" class="m-0 mt-1 text-body-sm text-[var(--text-muted)] leading-relaxed">{body}</p>
  {#if error}
    <p class="m-0 mt-2 text-body-sm text-[var(--error)]" role="alert">{error}</p>
  {/if}
  <div class="mt-3 flex items-center justify-end gap-2">
    <button
      class="h-8 px-3 rounded-md text-body-sm font-medium text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={onCancel}
      disabled={busy}
    >
      Not now
    </button>
    <button
      bind:this={confirmEl}
      class="h-8 px-3 rounded-md text-body-sm font-medium transition-colors disabled:opacity-60
             {tone === 'destructive'
        ? 'text-[var(--error-text)] bg-[var(--error)] hover:opacity-90'
        : 'text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]'}"
      onclick={confirm}
      disabled={busy}
    >
      {busy ? "Working…" : confirmLabel}
    </button>
  </div>
</div>

<style>
  @media (prefers-reduced-motion: no-preference) {
    .confirm {
      animation: confirm-in 180ms var(--ease-out-expo);
    }
  }
  @keyframes confirm-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
</style>
