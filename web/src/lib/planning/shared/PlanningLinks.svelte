<script lang="ts">
  // The Feature and Milestone fields of an Issue's or a Plan's aside, and
  // the pickers behind their "…" menu entries (design brief §5).
  //
  // A field appears only when a link exists. An ordinary Issue in a project
  // that has never made a Feature or Milestone renders nothing here and
  // sends no request beyond the project's one-time presence probe. Linking
  // is on demand: `linkMenuItems` puts "Link to a feature…" and "Add to a
  // milestone…" in the page's "…" menu, which sets `picking`.
  //
  // Unlinking a Feature is a quiet X on the row. Taking work out of a
  // Milestone changes a commitment, so it happens on the Milestone's page,
  // where its starting scope and figures are in view.

  import {
    addMilestoneIssue,
    linkFeatureIssue,
    linkFeaturePlan,
    listFeatures,
    listMilestones,
    unlinkFeatureIssue,
    unlinkFeaturePlan,
    type Milestone,
  } from "../../api";
  import { navLink } from "../../navLink";
  import { startAutoRefresh } from "../../autoRefresh.svelte";
  import { toast } from "../../toast/toast.svelte";
  import RecordPicker from "./RecordPicker.svelte";
  import PlanScopeDialog from "./PlanScopeDialog.svelte";
  import { createFeatureNamed, createMilestoneNamed } from "./create";
  import { ensurePresence, inUse, markPresent } from "./presence.svelte";
  import { MilestoneMark, milestoneStatus } from "./marks";
  import FeatureIcon from "../features/FeatureIcon.svelte";
  import { orderMilestones, type PickerRecord } from "./picker";
  import { NO_LINKS, type LinkedRecord, type PlanningLinkState } from "./links";
  import { featureRoute, milestoneRoute, type PlanningKind } from "./routes";
  import { X } from "lucide-svelte";

  let {
    subject,
    project,
    navigate,
    editable,
    picking = $bindable(null),
    links = $bindable(NO_LINKS),
    onChange,
  }: {
    /** The Issue or Plan this aside belongs to. */
    subject: { kind: "issue" | "plan"; id: number; identifier: string; projectId: number; title: string };
    /** Project identifier, for links. */
    project: string;
    navigate: (path: string) => void;
    /** Maintainer or better: may link and unlink. */
    editable: boolean;
    /** Which picker is open; the page's "…" menu sets it. */
    picking?: PlanningKind | null;
    /** The loaded links, for a page that also shows them elsewhere (the
     *  phone strip under an Issue's title). Read-only for the parent. */
    links?: PlanningLinkState;
    /** After any link change, e.g. to refresh the page's activity. */
    onChange?: () => void;
  } = $props();

  let generation = 0;

  // Only once the project is known to use a kind is it worth asking which
  // records link this one.
  $effect(() => {
    void ensurePresence(subject.projectId);
  });
  let wantFeatures = $derived(inUse(subject.projectId, "feature"));
  let wantMilestones = $derived(inUse(subject.projectId, "milestone"));

  $effect(() => {
    void subject.id;
    void wantFeatures;
    void wantMilestones;
    void load();
  });

  $effect(() =>
    startAutoRefresh({
      refresh: load,
      isBusy: () => picking !== null || scopeOpen,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (event.type === "project.updated" && event.project_id === subject.projectId) ||
        (subject.kind === "issue" && event.type === "issue.updated" && event.issue_id === subject.id),
      realtimeDebounceMs: 400,
    }),
  );

  async function load() {
    const gen = ++generation;
    const key = subject.kind === "issue" ? { issue_id: subject.id } : { plan_id: subject.id };
    const [features, milestones] = await Promise.all([
      wantFeatures ? listFeatures({ project_id: subject.projectId, ...key }) : null,
      wantMilestones ? listMilestones({ project_id: subject.projectId, ...key }) : null,
    ]);
    if (gen !== generation) return;
    links = {
      features: features?.ok ? features.data.map(pick) : features ? links.features : [],
      milestones: milestones?.ok ? orderMilestones(milestones.data.map(pick)) : milestones ? links.milestones : [],
    };
  }

  function pick(r: LinkedRecord): LinkedRecord {
    return { id: r.id, identifier: r.identifier, title: r.title, status: r.status, emoji: r.emoji };
  }

  const projectRef = $derived({ id: subject.projectId, identifier: project });

  async function linkFeature(record: PickerRecord): Promise<string | null> {
    const res =
      subject.kind === "issue"
        ? await linkFeatureIssue(record.id, subject.id)
        : await linkFeaturePlan(record.id, subject.id);
    if (!res.ok) return res.error;
    changed(`${subject.identifier} linked to ${res.data.title}`);
    return null;
  }

  async function createFeature(name: string): Promise<string | null> {
    const links = subject.kind === "issue" ? { issue_ids: [subject.id] } : { plan_ids: [subject.id] };
    const res = await createFeatureNamed(projectRef, name, links);
    if (!res.ok) return res.error;
    changed(`Created ${res.data.identifier} with ${subject.identifier} linked`, res.route);
    return null;
  }

  // An Issue joins a Milestone directly. A Plan first shows which of its
  // Issues to take (PlanScopeDialog), for an existing Milestone and for one
  // made from the picker alike: a Plan never brings every step's Issue
  // along unseen.
  let scopeOpen = $state(false);
  let scopeTarget = $state<{ id: number; identifier: string; title: string; status: string } | null>(null);
  /** The Milestone behind the dialog was created for it just now. */
  let scopeFresh = $state<{ id: number; route?: string } | null>(null);

  async function addToMilestone(record: PickerRecord): Promise<string | null> {
    if (subject.kind === "plan") {
      scopeFresh = null;
      scopeTarget = record;
      // Let the picker close and hand focus back first, so the dialog
      // returns it to the same "…" button.
      setTimeout(() => (scopeOpen = true), 0);
      return null;
    }
    const res = await addMilestoneIssue(record.id, subject.id);
    if (!res.ok) return res.error;
    changed(`${subject.identifier} added to ${res.data.title}`);
    return null;
  }

  async function createMilestone(name: string): Promise<string | null> {
    if (subject.kind === "plan") {
      // Creation and choosing scope are separate. Closing the preview must
      // never delete a saved milestone that another editor can now change.
      const res = await createMilestoneNamed(projectRef, name);
      if (!res.ok) return res.error;
      const m = res.data;
      scopeTarget = { id: m.id, identifier: m.identifier, title: m.title, status: m.status };
      scopeFresh = { id: m.id, route: res.route };
      setTimeout(() => (scopeOpen = true), 0);
      return null;
    }
    const res = await createMilestoneNamed(projectRef, name, { issue_ids: [subject.id] });
    if (!res.ok) return res.error;
    changed(`Created ${res.data.identifier} with ${subject.identifier} in scope`, res.route);
    return null;
  }

  function scopeAdded(m: Milestone) {
    markPresent(subject.projectId, "milestone");
    const fresh = scopeFresh?.id === m.id ? scopeFresh : null;
    scopeFresh = null;
    if (fresh) {
      const n = m.figures.scope;
      changed(
        n === 0
          ? `Created ${m.identifier} with this plan linked and no Issues chosen`
          : `Created ${m.identifier} with ${n} ${n === 1 ? "Issue" : "Issues"} from this plan`,
        fresh.route,
      );
      return;
    }
    changed(`${subject.identifier} linked to ${m.title}`);
  }

  function scopeCancelled() {
    const fresh = scopeFresh;
    scopeFresh = null;
    if (!fresh || !scopeTarget || scopeTarget.id !== fresh.id) return;
    changed(`Created ${scopeTarget.identifier} without linking this plan`, fresh.route);
  }

  async function unlinkFeature(record: LinkedRecord) {
    const res =
      subject.kind === "issue"
        ? await unlinkFeatureIssue(record.id, subject.id)
        : await unlinkFeaturePlan(record.id, subject.id);
    if (!res.ok) {
      toast(`Couldn't unlink ${record.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    links = { ...links, features: links.features.filter((f) => f.id !== record.id) };
    toast(`Unlinked from ${record.title}`, { kind: "info", duration: 2500 });
    onChange?.();
  }

  function changed(message: string, route?: string) {
    void load();
    onChange?.();
    toast(message, {
      kind: "success",
      duration: 4000,
      ...(route ? { action: { label: "Open", fn: () => navigate(route) } } : {}),
    });
  }

  let featurePickerOpen = $derived(picking === "feature");
  let milestonePickerOpen = $derived(picking === "milestone");
  const subjectNoun = $derived(subject.kind === "issue" ? subject.identifier : "this plan");
</script>

{#if links.features.length > 0}
  <div class="issue-meta-field" data-planning-field="feature">
    <p class="issue-meta-field-label">{links.features.length === 1 ? "Feature" : "Features"}</p>
    <ul class="planning-links">
      {#each links.features as feature (feature.id)}
        {@const href = featureRoute(project, feature.identifier)}
        <li>
          <a href={`#${href}`} use:navLink={navigate} class="planning-link" title={`${feature.identifier}: ${feature.title}`}>
            <FeatureIcon value={feature.emoji} size={14} />
            <span class="truncate text-[var(--text)] {feature.status === 'archived' ? 'opacity-70' : ''}">{feature.title}</span>
          </a>
          {#if editable}
            <button
              class="planning-unlink"
              aria-label={`Unlink ${subjectNoun} from ${feature.title}`}
              title="Unlink"
              onclick={() => unlinkFeature(feature)}
            >
              <X size={12} />
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  </div>
{/if}

{#if links.milestones.length > 0}
  <div class="issue-meta-field" data-planning-field="milestone">
    <p class="issue-meta-field-label">{links.milestones.length === 1 ? "Milestone" : "Milestones"}</p>
    <ul class="planning-links">
      {#each links.milestones as milestone (milestone.id)}
        {@const meta = milestoneStatus(milestone.status)}
        <li>
          <a
            href={`#${milestoneRoute(project, milestone.identifier)}`}
            use:navLink={navigate}
            class="planning-link"
            title={`${milestone.identifier}: ${milestone.title} (${meta.label.toLowerCase()})`}
          >
            <MilestoneMark size={13} class="shrink-0" style="color: {meta.color}" />
            <span class="truncate text-[var(--text)]">{milestone.title}</span>
            {#if milestone.status !== "active"}
              <span class="shrink-0 text-micro text-[var(--text-faint)]">{meta.label}</span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
  </div>
{/if}

{#if editable}
  <RecordPicker
    bind:open={() => featurePickerOpen, (v) => (picking = v ? "feature" : picking === "feature" ? null : picking)}
    kind="feature"
    projectId={subject.projectId}
    title={subject.kind === "issue" ? `Link ${subject.identifier} to a feature` : "Link this plan to a feature"}
    linkedIds={links.features.map((f) => f.id)}
    onSelect={linkFeature}
    onCreate={createFeature}
  />
  <RecordPicker
    bind:open={() => milestonePickerOpen, (v) => (picking = v ? "milestone" : picking === "milestone" ? null : picking)}
    kind="milestone"
    projectId={subject.projectId}
    title={subject.kind === "issue" ? `Add ${subject.identifier} to a milestone` : "Add work from this plan to a milestone"}
    linkedIds={links.milestones.map((m) => m.id)}
    onSelect={addToMilestone}
    onCreate={createMilestone}
  />
  {#if subject.kind === "plan" && scopeTarget}
    <PlanScopeDialog
      bind:open={scopeOpen}
      milestone={scopeTarget}
      plan={{ id: subject.id, identifier: subject.identifier, title: subject.title }}
      onAdded={scopeAdded}
      fresh={scopeFresh?.id === scopeTarget.id}
      onCancel={scopeCancelled}
    />
  {/if}
{/if}

<style>
  .planning-links {
    margin: 0 -0.5rem;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
  }
  .planning-links li {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    min-width: 0;
    border-radius: 0.375rem;
  }
  .planning-link {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    text-decoration: none;
    transition: background-color 120ms;
  }
  .planning-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .planning-unlink {
    flex-shrink: 0;
    width: 1.5rem;
    height: 1.5rem;
    display: grid;
    place-items: center;
    border-radius: 0.25rem;
    color: var(--text-faint);
  }
  .planning-unlink:hover {
    color: var(--error);
  }
  @media (hover: hover) {
    .planning-link:hover {
      background: var(--bg-subtle);
    }
    .planning-unlink {
      opacity: 0;
    }
    .planning-links li:hover .planning-unlink,
    .planning-unlink:focus-visible {
      opacity: 1;
    }
  }
</style>
