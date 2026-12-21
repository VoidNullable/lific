<script lang="ts">
  import { onMount } from "svelte";
  import { ArrowUpRight, Search, X } from "lucide-svelte";
  import StatusIcon from "../StatusIcon.svelte";
  import { statusLabel } from "../issues/grouping";
  import { navLink } from "../navLink";
  import type { RecordRow, Selection } from "./report";

  let { selection, navigate, onClose }: {
    selection: Selection;
    navigate: (path: string) => void;
    onClose: () => void;
  } = $props();

  let dialog: HTMLDialogElement;
  let query = $state("");
  const step = 30;
  let limit = $state(step);
  const matches = $derived.by(() => {
    const term = query.trim().toLowerCase();
    return term ? selection.rows.filter(r => `${r.id} ${r.title} ${r.note ?? ""}`.toLowerCase().includes(term)) : selection.rows;
  });

  onMount(() => {
    const el = dialog;
    el.showModal();
    return () => el.close();
  });
</script>

{#snippet content(row: RecordRow)}
  <span class="identity">
    {#if row.status}
      <StatusIcon status={row.status} size={14} />
      <span class="sr-only">{statusLabel(row.status)}</span>
    {/if}
    {row.id}
  </span>
  <span class="record">
    <span>{row.title}</span>
    {#if row.note}<small>{row.note}</small>{/if}
  </span>
  {#if row.path}<ArrowUpRight size={15} aria-hidden="true" />{/if}
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<dialog bind:this={dialog} aria-labelledby="insight-selection-title" data-testid="insight-records"
  onclose={onClose} onclick={(e) => { if (e.target === dialog) dialog.close(); }}
  onkeydown={(e) => {
    e.stopPropagation();
    // A search field normally consumes the first Escape to clear text.
    if (e.key === "Escape" && !e.isComposing) {
      e.preventDefault();
      dialog.close();
    }
  }}>
  <div class="records-inner">
    <header>
      <button class="ir-icon" aria-label="Close list" onclick={() => dialog.close()}><X size={18} /></button>
      <h2 id="insight-selection-title">{selection.title}</h2>
      {#if selection.note}<p>{selection.note}</p>{/if}
      {#if selection.rows.length > 8}
        <label>
          <Search size={15} />
          <input type="search" placeholder="Search these results" aria-label="Search these results"
            bind:value={query} oninput={() => (limit = step)} />
          <span aria-live="polite">{matches.length.toLocaleString()}</span>
        </label>
      {/if}
    </header>
    <div class="results">
      {#each matches.slice(0, limit) as row}
        {#if row.path}
          <a href="#{row.path}" use:navLink={navigate}>{@render content(row)}</a>
        {:else}
          <div class="removed">{@render content(row)}</div>
        {/if}
      {:else}
        <p class="py-6">{query ? "No matching records." : "There are no current records to open."}</p>
      {/each}
      {#if matches.length > limit}
        <button class="ir-more" onclick={() => (limit += step)}>Show {Math.min(matches.length - limit, step)} more</button>
      {/if}
    </div>
  </div>
</dialog>

<style>
  dialog {
    width: min(42rem, 94vw);
    margin: auto;
    max-width: none;
    max-height: none;
    padding: 0;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 0.85rem;
    box-shadow: 0 18px 70px #0003;
  }
  dialog::backdrop { background: rgb(0 0 0 / 40%); }
  .records-inner {
    max-height: min(80dvh, var(--visible-height, 100dvh) - 1.25rem);
    display: flex;
    flex-direction: column;
  }
  header { padding: 1.2rem 1.4rem 0.95rem; border-bottom: 1px solid var(--border); }
  header button { float: right; margin: -0.3rem -0.4rem 0 0.55rem; }
  h2 { font: 600 1.16rem/1.35 var(--font-display); overflow-wrap: anywhere; }
  p, label, small { color: var(--text-muted); font-size: var(--text-body-sm); line-height: 1.45; }
  p, small { display: block; margin-top: 0.2rem; overflow-wrap: anywhere; }
  label { display: flex; align-items: center; gap: 0.6rem; margin-top: 0.85rem; padding: 0.45rem 0.7rem; border-radius: 0.5rem; background: var(--bg); }
  label:focus-within { outline: 1px solid var(--accent); }
  input { flex: 1; min-width: 0; color: var(--text); outline: 0; }
  .results { padding: 0 1.35rem 0.4rem; min-height: 0; overflow: auto; overscroll-behavior: contain; }
  a, .removed {
    display: grid;
    grid-template-columns: auto 1fr auto;
    align-items: baseline;
    column-gap: 0.8rem;
    color: var(--text);
    font-size: var(--text-body);
    line-height: 1.4;
    padding-block: 0.85rem;
    outline-offset: -2px;
  }
  .results > * + * { border-top: 1px solid var(--border); }
  .identity { display: flex; align-items: center; gap: 0.35rem; font: 500 var(--text-caption) var(--font-mono); color: var(--text-faint); }
  .record { min-width: 0; overflow-wrap: anywhere; }
  a :global(svg) { align-self: center; color: var(--text-faint); }
  @media (hover:hover) { a:hover { color: var(--accent); text-decoration: none; } }
  @media (max-width: 38rem) {
    dialog { width: 100%; margin: auto 0 0; border-radius: 1rem 1rem 0 0; padding-bottom: env(safe-area-inset-bottom); }
    header { padding: 1rem; }
    input { font-size: 1rem; }
    .results { padding-inline: 1rem; }
    a, .removed { grid-template-columns: 1fr auto; row-gap: 0.25rem; }
    .record { grid-column: 1; }
    a > :global(svg) { grid-area: 1 / 2 / 3 / 3; }
  }
</style>
