<script lang="ts">
  // The Features whose home is a Module, for the Module page's aside. Shown
  // only when there are some: a Module in a project without Features looks
  // exactly as before. A Feature's linked Issues keep their own Modules, so
  // this lists capabilities that live here, not the Module's work.

  import { listFeatures, type Feature } from "../../api";
  import { navLink } from "../../navLink";
  import { startAutoRefresh } from "../../autoRefresh.svelte";
  import { ensurePresence, inUse } from "./presence.svelte";
  import { FeatureMark } from "./marks";
  import { featureRoute } from "./routes";

  let {
    projectId,
    moduleId,
    project,
    navigate,
  }: {
    projectId: number;
    moduleId: number;
    /** Project identifier, for links. */
    project: string;
    navigate: (path: string) => void;
  } = $props();

  let features = $state<Feature[]>([]);
  let generation = 0;

  $effect(() => {
    void ensurePresence(projectId);
  });
  let wanted = $derived(inUse(projectId, "feature"));

  $effect(() => {
    void moduleId;
    void wanted;
    void load();
  });

  $effect(() =>
    startAutoRefresh({
      refresh: load,
      shouldRefresh: (event) =>
        event.type === "resync.required" || (event.type === "project.updated" && event.project_id === projectId),
      realtimeDebounceMs: 400,
    }),
  );

  async function load() {
    const gen = ++generation;
    if (!wanted) {
      features = [];
      return;
    }
    const res = await listFeatures({ project_id: projectId, module_id: moduleId });
    if (gen === generation && res.ok) features = res.data;
  }
</script>

{#if features.length > 0}
  <div class="mb-5" data-planning-field="module-features">
    <p class="text-micro font-semibold uppercase tracking-widest text-[var(--text-faint)] mb-2">
      {features.length === 1 ? "Feature" : "Features"}
    </p>
    <ul class="m-0 p-0 list-none flex flex-col gap-0.5 -mx-2">
      {#each features as feature (feature.id)}
        <li>
          <a
            href={`#${featureRoute(project, feature.identifier)}`}
            use:navLink={navigate}
            class="flex items-center gap-2 px-2 py-1 rounded-md text-body-sm text-[var(--text)] transition-colors
                   hover:bg-[var(--surface)] focus-visible:outline-2 focus-visible:outline-[var(--accent)]"
            title={`${feature.identifier}: ${feature.title}`}
          >
            <FeatureMark size={13} class="shrink-0 text-[var(--text-muted)]" />
            <span class="truncate flex-1 {feature.status === 'archived' ? 'text-[var(--text-muted)]' : ''}">{feature.title}</span>
            {#if feature.open_issue_count > 0}
              <span class="shrink-0 text-micro tabular-nums text-[var(--text-faint)]">{feature.open_issue_count} open</span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
  </div>
{/if}
