<script lang="ts">
  // Shown beside a draft that wasn't saved: what changed or went wrong, the
  // stored text when it moved, and the choices. The draft stays in its field.

  import { TriangleAlert } from "lucide-svelte";

  interface Action {
    label: string;
    run: () => void;
  }

  let {
    message,
    texts = [],
    actions,
    busy = false,
  }: {
    message: string;
    /** Texts to read before choosing, each with what it is. */
    texts?: { label: string; text: string }[];
    /** The first is the one that keeps the person's text. */
    actions: Action[];
    busy?: boolean;
  } = $props();
</script>

<div class="notice" role="alert" data-edit-notice>
  <TriangleAlert size={15} class="shrink-0 mt-[3px] text-[var(--warn)]" />
  <div class="min-w-0 flex-1">
    <p>{message}</p>
    {#each texts as item (item.label)}
      <p class="label">{item.label}</p>
      <p class="text" class:none={!item.text} data-notice-text>{item.text || "Empty"}</p>
    {/each}
    <div class="actions">
      {#each actions as action (action.label)}
        <button type="button" disabled={busy} onclick={action.run}>{action.label}</button>
      {/each}
    </div>
  </div>
</div>

<style>
  .notice {
    display: flex;
    gap: 0.625rem;
    margin-block: 0.5rem;
    padding: 0.625rem 0.75rem;
    max-width: 72ch;
    border: 1px solid color-mix(in srgb, var(--warn) 55%, var(--border));
    border-radius: 0.5rem;
    background: color-mix(in srgb, var(--warn) 10%, var(--surface));
    font-family: var(--font-body);
    font-size: var(--text-body-sm);
    font-weight: 400;
    letter-spacing: normal;
    line-height: 1.5;
    color: var(--text);
  }
  p {
    margin: 0;
  }
  .label {
    margin-top: 0.375rem;
    font-size: var(--text-caption);
    color: var(--text-muted);
  }
  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 12rem;
    overflow-y: auto;
  }
  .none {
    color: var(--text-muted);
    font-style: italic;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
    margin-top: 0.5rem;
  }
  button {
    height: 1.875rem;
    padding: 0 0.625rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: var(--surface);
    font-weight: 500;
  }
  @media (hover: hover) {
    button:hover {
      background: var(--bg-subtle);
    }
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  button:disabled {
    opacity: 0.6;
  }
  @media (pointer: coarse) {
    button {
      height: 2.75rem;
    }
  }
</style>
