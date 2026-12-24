<script lang="ts">
  // The Feature's signature: the Plans that changed it, newest first, on one
  // rail. A node per Plan (in progress, finished or archived), its title and
  // full identifier, and one faint line of what it did. Finished and
  // archived Plans stay on the rail: they are the capability's history.

  import { Archive, CircleCheckBig, CircleDot, X } from "lucide-svelte";
  import type { FeaturePlan } from "../../api";
  import { navLink } from "../../navLink";
  import { planLine } from "./model";

  let {
    plans,
    project,
    navigate,
    editable,
    alsoLinkedTo = {},
    onUnlink,
  }: {
    plans: FeaturePlan[];
    /** Project identifier, for links. */
    project: string;
    navigate: (path: string) => void;
    editable: boolean;
    /** Other Features sharing each Plan, by Plan id. */
    alsoLinkedTo?: Record<number, string[]>;
    onUnlink: (plan: FeaturePlan) => void;
  } = $props();
</script>

<ol class="rail m-0 p-0 list-none" data-testid="feature-plans">
  {#each plans as plan (plan.id)}
    <li class="rail-item group" data-plan={plan.identifier}>
      <span class="rail-node" aria-hidden="true">
        {#if plan.status === "done"}
          <CircleCheckBig size={16} class="text-[var(--success)]" />
        {:else if plan.status === "archived"}
          <Archive size={15} class="text-[var(--text-faint)]" />
        {:else}
          <CircleDot size={16} class="text-[var(--accent)]" />
        {/if}
      </span>
      <a href={`#/${project}/plans/${plan.id}`} use:navLink={navigate} class="rail-link">
        <span class="flex items-baseline flex-wrap gap-x-2 min-w-0">
          <span class="text-body-sm font-medium text-[var(--text)] min-w-0 break-words">{plan.title}</span>
          <span class="font-mono text-caption text-[var(--text-faint)] whitespace-nowrap">{plan.identifier}</span>
        </span>
        <span class="block text-caption text-[var(--text-muted)] mt-0.5">
          {planLine(plan, alsoLinkedTo[plan.id] ?? [])}
        </span>
      </a>
      {#if editable}
        <button
          type="button"
          class="unlink"
          aria-label={`Unlink ${plan.identifier} ${plan.title}`}
          title="Unlink this plan"
          onclick={() => onUnlink(plan)}
        >
          <X size={13} />
        </button>
      {/if}
    </li>
  {/each}
</ol>

<style>
  .rail-item {
    position: relative;
    display: grid;
    grid-template-columns: 1.5rem minmax(0, 1fr) auto;
    column-gap: 0.5rem;
    align-items: start;
    padding-bottom: 1.125rem;
  }
  .rail-item:last-child {
    padding-bottom: 0;
  }
  /* The rail: a hairline from each node down to the next. */
  .rail-item:not(:last-child)::before {
    content: "";
    position: absolute;
    left: calc(0.75rem - 0.5px);
    top: 1.625rem;
    bottom: 0.25rem;
    width: 1px;
    background: var(--border);
  }
  .rail-node {
    display: grid;
    place-items: center;
    height: 1.5rem;
  }
  .rail-link {
    display: block;
    min-width: 0;
    padding: 0.1875rem 0.5rem;
    margin: 0 -0.5rem;
    border-radius: 0.375rem;
    text-decoration: none;
    transition: background-color 120ms;
  }
  .rail-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .unlink {
    width: 1.75rem;
    height: 1.75rem;
    display: grid;
    place-items: center;
    border-radius: 0.375rem;
    color: var(--text-faint);
  }
  .unlink:hover {
    color: var(--error);
    background: var(--bg-subtle);
  }
  .unlink:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (hover: hover) {
    .rail-link:hover {
      background: var(--bg-subtle);
    }
    .unlink {
      opacity: 0;
    }
    .rail-item:hover .unlink,
    .unlink:focus-visible {
      opacity: 1;
    }
  }
  @media (pointer: coarse) {
    .unlink {
      width: 2.5rem;
      height: 2.5rem;
    }
  }
</style>
