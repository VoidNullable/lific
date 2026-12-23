<script lang="ts">
  // Archived projects belong to no live project, so this admin page is the
  // one place they can be brought back.
  import { formatBytes, listArchivedProjects, unarchiveProject, type ArchivedProject } from "../../api";
  import TimeAgo from "../../TimeAgo.svelte";
  import { toast } from "../../toast/toast.svelte";
  import { AlertTriangle, ArchiveRestore } from "lucide-svelte";
  import { cardClass, outlineButton } from "./styles";

  let { projects = $bindable(), error = $bindable("") }: { projects: ArchivedProject[]; error?: string } = $props();

  let restoring = $state<number | null>(null);
  let loading = $state(false);
  let errors = $state<Record<number, string>>({});

  const count = (n: number, word: string) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;

  async function reload() {
    loading = true;
    const res = await listArchivedProjects();
    loading = false;
    if (res.ok) projects = res.data;
    error = res.ok ? "" : res.error;
  }

  async function unarchive(project: ArchivedProject) {
    if (restoring !== null) return;
    restoring = project.id;
    errors[project.id] = "";
    const res = await unarchiveProject(project.id);
    restoring = null;
    if (!res.ok) {
      errors[project.id] = res.error;
      return;
    }
    projects = projects.filter((p) => p.id !== project.id);
    toast(
      res.data.was_public
        ? `Unarchived ${res.data.identifier}. It was public before; publish it again from its settings if you want it public.`
        : `Unarchived ${res.data.identifier}.`,
      { kind: "success" },
    );
  }
</script>

<div class={cardClass}>
  {#if error}
    <div class="flex flex-wrap items-center gap-3 px-4 py-4">
      <p class="flex-1 min-w-[12rem] text-body-sm text-[var(--error)]" role="alert">Couldn't load archived projects: {error}</p>
      <button type="button" class={outlineButton} disabled={loading} onclick={reload}>Try again</button>
    </div>
  {:else if projects.length === 0}
    <p class="px-4 py-5 text-body-sm text-[var(--text-muted)]">No archived projects.</p>
  {:else}
    <ul>
      {#each projects as p (p.id)}
        <li class="px-4 py-3 border-t border-[var(--border)] first:border-t-0">
          <div class="flex flex-wrap items-center gap-x-4 gap-y-2.5">
            <div class="flex-1 min-w-[12rem]">
              <p class="text-body-sm font-medium text-[var(--text)] [overflow-wrap:anywhere]">
                {#if p.emoji}<span class="mr-1">{p.emoji}</span>{/if}{p.name}
                <span class="ml-1 font-mono font-normal text-caption text-[var(--text-muted)]">{p.identifier}</span>
              </p>
              <p class="mt-0.5 text-caption text-[var(--text-muted)] leading-relaxed">
                {count(p.issue_count, "issue")} · {count(p.page_count, "page")} · {formatBytes(p.size_bytes)} · archived
                <TimeAgo date={p.archived_at} />{#if p.archived_by_name}{" "}by {p.archived_by_name}{/if}
              </p>
              {#if !p.file_present}
                <p class="mt-0.5 text-caption text-[var(--error)] [overflow-wrap:anywhere]">
                  Its file is missing from the server: <span class="font-mono">{p.file_name}</span>
                </p>
              {/if}
            </div>
            <button type="button" class="{outlineButton} shrink-0" disabled={restoring !== null || !p.file_present} onclick={() => unarchive(p)}>
              <ArchiveRestore size={14} aria-hidden="true" />
              {restoring === p.id ? "Unarchiving…" : "Unarchive"}
            </button>
          </div>
          {#if errors[p.id]}
            <p class="mt-2 text-caption text-[var(--error)] flex items-start gap-1" role="alert">
              <AlertTriangle size={12} class="shrink-0 mt-0.5" aria-hidden="true" />
              <span class="min-w-0 [overflow-wrap:anywhere]">{errors[p.id]}</span>
            </p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>
<p class="text-caption text-[var(--text-muted)] mt-2 max-w-[62ch] leading-relaxed">
  Each project is one file in <span class="font-mono">archived-projects/</span> next to the database, included in backups.
  Another instance can import it.
</p>
