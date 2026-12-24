<script lang="ts">
  // Deleting a step takes its whole branch with it and can't be undone, so
  // every delete action opens this first. Nothing is sent until Delete.

  import { onMount } from "svelte";
  import { portal } from "../actions/portal";
  import type { PlanStep } from "../api";
  import { countSubSteps } from "./steps";

  let {
    step,
    busy = false,
    error = "",
    onConfirm,
    onCancel,
  }: {
    step: PlanStep;
    busy?: boolean;
    error?: string;
    onConfirm: () => void;
    onCancel: () => void;
  } = $props();

  // The second half of a double-click on the row's X lands on whatever this
  // dialog puts under the pointer. Keyboard activation has no such overlap.
  const DOUBLE_CLICK_MS = 400;
  const openedAt = performance.now();
  const strayClick = (e: MouseEvent) => e.detail > 0 && performance.now() - openedAt < DOUBLE_CLICK_MS;

  let dialogEl: HTMLDivElement;
  let cancelEl: HTMLButtonElement;
  const count = $derived(countSubSteps(step));

  onMount(() => cancelEl.focus({ preventScroll: true }));

  function cancel() {
    if (!busy) onCancel();
  }

  // On the window in the capture phase, so the page's own Escape (back to
  // the list) never sees the key, wherever focus is.
  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopImmediatePropagation();
      cancel();
    } else if (e.key === "Tab") {
      e.preventDefault();
      const buttons = [...dialogEl.querySelectorAll<HTMLElement>("button")];
      const at = buttons.indexOf(document.activeElement as HTMLElement);
      buttons[(at + (e.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus();
    }
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div
  use:portal
  class="fixed inset-0 z-[100] bg-black/25 flex items-center justify-center p-4"
  onmousedown={(e) => { if (e.target === e.currentTarget) e.preventDefault(); }}
  onclick={(e) => { if (e.target === e.currentTarget && !strayClick(e)) cancel(); }}
>
  <div
    bind:this={dialogEl}
    class="w-full max-w-[400px] max-h-full overflow-y-auto rounded-xl border border-[var(--border)]
           bg-[var(--surface)] shadow-[0_16px_48px_rgba(0,0,0,0.28)] p-5"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="delete-step-title"
    aria-describedby="delete-step-body"
  >
    <h2 id="delete-step-title" class="m-0 text-body-lg font-semibold leading-snug text-[var(--text)] [overflow-wrap:anywhere]">
      Delete “{step.title}”?
    </h2>
    <p id="delete-step-body" class="m-0 mt-1.5 text-body-sm leading-relaxed text-[var(--text-muted)]">
      {#if count > 0}
        This also deletes the {count === 1 ? "step" : `${count} steps`} under it.
      {/if}
      This can't be undone.
    </p>
    {#if error}
      <p class="m-0 mt-3 text-body-sm text-[var(--error)] [overflow-wrap:anywhere]" role="alert">Couldn't delete it. {error}</p>
    {/if}
    <div class="mt-5 flex flex-wrap items-center justify-end gap-2">
      <button
        bind:this={cancelEl}
        type="button"
        class="min-h-8 pointer-coarse:min-h-11 px-3 rounded-md text-body-sm font-medium text-[var(--text-muted)]
               hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors
               focus-visible:outline-2 focus-visible:outline-[var(--accent)]"
        aria-disabled={busy}
        onclick={cancel}
      >
        Cancel
      </button>
      <button
        type="button"
        class="min-h-8 pointer-coarse:min-h-11 px-3 rounded-md text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)]
               hover:opacity-90 transition-opacity aria-disabled:opacity-60
               focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
        aria-disabled={busy}
        onclick={(e) => { if (!busy && !strayClick(e)) onConfirm(); }}
      >
        {busy ? "Deleting…" : count > 0 ? `Delete ${count + 1} steps` : "Delete step"}
      </button>
    </div>
  </div>
</div>
