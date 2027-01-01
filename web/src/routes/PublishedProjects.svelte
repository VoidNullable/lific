<script lang="ts">
  // LIF-583: what `/` shows a signed-out reader when this instance has more
  // than one published project. With exactly one, App opens it instead; with
  // none, `/` is the login screen as it always was.
  import type { Project } from "../lib/api";
  import OpenCountChip from "../lib/OpenCountChip.svelte";
  import { refreshOpenCounts } from "../lib/openCounts.svelte";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import { navLink } from "../lib/navLink";
  import { ChevronRight } from "lucide-svelte";
  import { getContext } from "svelte";

  let {
    navigate,
    projects,
  }: {
    navigate: (path: string) => void;
    projects: Project[];
  } = $props();

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");

  $effect(() => {
    void refreshOpenCounts();
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });
</script>

{#snippet topbarContent()}
  <div class="flex items-center gap-3 px-3 md:px-6 h-12 md:h-[3.25rem] w-full">
    <h1 class="flex-1 min-w-0 font-display text-heading font-medium tracking-tight text-[var(--text)] leading-none">
      Published projects
    </h1>
    <SignInButton />
  </div>
{/snippet}

<!-- Hairline rows, not cards: the list is the page. Long names wrap to two
     lines and descriptions clamp at two; the full text rides on `title`. -->
<div class="max-w-3xl mx-auto px-4 md:px-8 py-6 md:py-8">
  <p class="text-body text-[var(--text-muted)] mb-5 max-w-[60ch]">
    These projects are open to read without an account. Sign in to edit or comment.
  </p>
  <ul class="border-t border-[var(--border)]" data-published-projects>
    {#each projects as project (project.id)}
      <li class="border-b border-[var(--border)]">
        <a
          href="#/{project.identifier}/overview"
          use:navLink={navigate}
          title={project.description ? `${project.name}\n${project.description}` : project.name}
          class="group flex items-start gap-3 -mx-2 px-2 py-3 min-h-12 rounded-lg
                 hover:bg-[var(--bg-subtle)] active:bg-[var(--bg-subtle)] transition-colors
                 focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:-outline-offset-2"
        >
          <span class="size-8 grid place-items-center shrink-0 rounded-md bg-[var(--bg-subtle)]">
            {#if project.emoji}
              <ProjectIcon value={project.emoji} size={18} />
            {:else}
              <span class="text-caption font-mono font-semibold text-[var(--text-muted)]">
                {project.identifier.slice(0, 2)}
              </span>
            {/if}
          </span>
          <span class="min-w-0 flex-1 pt-1">
            <span class="flex items-baseline gap-2">
              <span class="min-w-0 line-clamp-2 [overflow-wrap:anywhere] text-body-lg font-medium leading-snug text-[var(--text)]">{project.name}</span>
              <span class="shrink-0 font-mono text-micro text-[var(--text-faint)]">{project.identifier}</span>
              <OpenCountChip projectId={project.id} />
            </span>
            {#if project.description}
              <span class="mt-0.5 text-body-sm text-[var(--text-muted)] line-clamp-2 [overflow-wrap:anywhere]">
                {project.description}
              </span>
            {/if}
          </span>
          <ChevronRight
            size={16}
            aria-hidden="true"
            class="shrink-0 mt-2 text-[var(--text-faint)] group-hover:text-[var(--text-muted)] transition-colors"
          />
        </a>
      </li>
    {/each}
  </ul>
</div>
