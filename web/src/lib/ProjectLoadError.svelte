<script lang="ts">
  // The error state of a project page whose records could not be read.
  import ErrorState from "./ErrorState.svelte";
  import type { LoadFailure } from "./sync/failure";

  let {
    failure,
    title,
    project,
    navigate,
    onretry,
    back = { label: "Project overview", path: `/${project}/overview` },
  }: {
    failure: LoadFailure;
    /** Such as "Couldn't load issues". */
    title: string;
    /** Project identifier. */
    project: string;
    navigate: (path: string) => void;
    onretry: () => void;
    back?: { label: string; path: string };
  } = $props();

  const primary =
    "touch-target text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors";
</script>

{#if failure.missing}
  <ErrorState title={`Couldn't find ${project}`} message="It may have been deleted, or you may not have access to it.">
    <button class={primary} onclick={() => navigate("/")}>Back to home</button>
  </ErrorState>
{:else}
  <ErrorState {title} message={failure.message}>
    <button class="{primary} aria-busy:opacity-60" aria-busy={!!failure.retrying} onclick={onretry}>Try again</button>
    <button
      class="touch-target text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => navigate(back.path)}
    >
      {back.label}
    </button>
  </ErrorState>
{/if}
