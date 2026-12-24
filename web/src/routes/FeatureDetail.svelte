<script lang="ts">
  // A Feature at /{PROJECT}/features/{PROJECT}-FEAT-n (LIF-506): what a
  // capability does today, and the work that changed it.
  //
  // Issue Detail's sibling on DocumentDetail. The body *is* the capability
  // statement, edited live. Under it one line of narrative, then the Plans
  // that changed it on a rail (newest first; finished and archived Plans
  // stay, they are the history), then the linked Issues with open work
  // first. Linking is deliberate: "Link a plan" and "Link an issue" on the
  // section heads, a quiet X to unlink with Undo in the toast. Linking never
  // moves an Issue out of its Module, and a Plan link never pulls the Plan's
  // Issues in. There are no comments: Features have no thread of their own.

  import {
    deleteFeature,
    getFeature,
    getPlan,
    linkFeatureIssue,
    linkFeaturePlan,
    listFeatureActivity,
    listFeatures,
    listMilestones,
    resolveFeature,
    unlinkFeatureIssue,
    unlinkFeaturePlan,
    updateFeature,
    type Activity,
    type Feature,
    type FeatureIssue,
    type FeaturePlan,
    type Issue,
    type Milestone,
  } from "../lib/api";
  import { getContext, onDestroy, untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { Archive, ArchiveRestore, Link2, Plus } from "lucide-svelte";
  import DocumentDetail from "../lib/DocumentDetail.svelte";
  import ActivityTimeline from "../lib/ActivityTimeline.svelte";
  import IssuePickerModal from "../lib/IssuePickerModal.svelte";
  import type { MenuItem } from "../lib/DeleteMenu.svelte";
  import type { PaletteAction } from "../lib/palette";
  import type { BodySaveResult } from "../lib/editor/bodySync";
  import { pageTitle, PAGE_TITLE_CONTEXT } from "../lib/pageTitle";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { navLink } from "../lib/navLink";
  import { toast } from "../lib/toast/toast.svelte";
  import { GuardedEdit, offerDraft } from "../lib/planning/shared/guardedEdit.svelte";
  import EditNotice from "../lib/planning/shared/EditNotice.svelte";
  import RecordPicker from "../lib/planning/shared/RecordPicker.svelte";
  import { ensurePresence, inUse, refreshPresence } from "../lib/planning/shared/presence.svelte";
  import { FeatureMark, MilestoneMark, milestoneStatus } from "../lib/planning/shared/marks";
  import { featuresRoute, milestoneRoute } from "../lib/planning/shared/routes";
  import { orderMilestones, type PickerRecord } from "../lib/planning/shared/picker";
  import { shortDay } from "../lib/planning/shared/milestoneModel";
  import PlanRail from "../lib/planning/features/PlanRail.svelte";
  import FeatureWork from "../lib/planning/features/FeatureWork.svelte";
  import FeatureSection from "../lib/planning/features/FeatureSection.svelte";
  import FeatureIcon from "../lib/planning/features/FeatureIcon.svelte";
  import HomeModuleField from "../lib/planning/features/HomeModuleField.svelte";
  import { plural, stepPlaces, summaryLine, type StepPlace } from "../lib/planning/features/model";

  let {
    navigate,
    projectIdentifier,
    featureIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    /** Full identifier, normalized by the router (`PAY-FEAT-3`, also from a
     *  bare `/PAY/features/3`). */
    featureIdentifier: string;
  } = $props();

  /** At most this many linked Plans are read in full for step positions
   *  and shared links; the rail itself always lists every Plan. */
  const PLAN_DETAIL_CAP = 12;

  let feature = $state<Feature | null>(null);
  let loading = $state(true);
  let error = $state("");
  let missing = $state(false);
  let activity = $state<Activity[]>([]);
  let places = $state<Map<number, StepPlace[]>>(new Map());
  let alsoLinkedTo = $state<Record<number, string[]>>({});
  let milestones = $state<Milestone[]>([]);
  let saving = $state(false);
  let savedAt = $state<number | null>(null);
  let mutating = $state(false);
  let planPickerOpen = $state(false);
  let issuePickerOpen = $state(false);
  let generation = 0;
  const titleEdit = new GuardedEdit();

  const canEdit = $derived(projectRole.canEdit && !isSignedOut());
  const projectId = $derived(feature?.project_id ?? null);
  const backRoute = $derived(featuresRoute(projectIdentifier));

  const titleCtx = getContext<{ set: (title?: string) => void } | undefined>(PAGE_TITLE_CONTEXT);
  $effect(() => {
    if (feature) titleCtx?.set(pageTitle(feature.identifier, feature.title, projectIdentifier));
  });

  $effect(() => {
    const ident = featureIdentifier;
    untrack(() => {
      titleEdit.leave();
      void load(ident);
    });
  });

  $effect(() =>
    startAutoRefresh({
      refresh: reload,
      isBusy: () => mutating || planPickerOpen || issuePickerOpen,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (event.type === "project.updated" && feature !== null && event.project_id === feature.project_id) ||
        (event.type === "issue.updated" &&
          feature !== null &&
          feature.issues.some((i) => i.id === event.issue_id)),
      realtimeDebounceMs: 400,
    }),
  );

  async function load(identifier: string) {
    const gen = ++generation;
    loading = true;
    error = "";
    const res = await resolveFeature(identifier);
    if (gen !== generation) return;
    if (!res.ok) {
      error = res.error;
      missing = res.status === 404 || res.status === 403;
      loading = false;
      return;
    }
    feature = res.data;
    openedEmpty = !res.data.description.trim();
    places = new Map();
    alsoLinkedTo = {};
    milestones = [];
    activity = [];
    void loadProjectRole(res.data.project_id);
    void ensurePresence(res.data.project_id);
    loading = false;
    void loadContext(gen);
  }

  /** Re-read the Feature and what hangs off it, keeping the page in place. */
  async function reload() {
    if (!feature) return;
    const gen = ++generation;
    const seen = writes;
    const res = await getFeature(feature.id);
    if (gen !== generation || !res.ok) return;
    // A write answered meanwhile: this copy may be older, and the statement's
    // editor would take it for someone else's newer text.
    if (seen !== writes) return void reload();
    feature = res.data;
    await loadContext(gen);
  }

  async function loadContext(gen: number) {
    const f = feature;
    if (!f) return;
    const plans = f.plans.slice(0, PLAN_DETAIL_CAP);
    // Milestones are only asked about once the project is known to use them.
    await ensurePresence(f.project_id);
    const [act, details, peers, ms] = await Promise.all([
      listFeatureActivity(f.id),
      Promise.all(plans.map((p) => getPlan(p.id))),
      Promise.all(plans.map((p) => listFeatures({ project_id: f.project_id, plan_id: p.id }))),
      inUse(f.project_id, "milestone") ? listMilestones({ project_id: f.project_id, feature_id: f.id }) : null,
    ]);
    if (gen !== generation) return;
    if (act.ok) activity = act.data.items;
    places = stepPlaces(details.flatMap((d) => (d.ok ? [d.data] : [])));
    const shared: Record<number, string[]> = {};
    plans.forEach((p, i) => {
      const res = peers[i];
      if (res.ok) shared[p.id] = res.data.filter((x) => x.id !== f.id).map((x) => x.title);
    });
    alsoLinkedTo = shared;
    milestones = ms?.ok ? orderMilestones(ms.data) : [];
  }

  async function refreshActivity() {
    if (!feature) return;
    const res = await listFeatureActivity(feature.id);
    if (res.ok) activity = res.data.items;
  }

  // The statement's prompt wraps to two lines on a phone. Keep that height
  // for the visit, or the page below jumps up at the first character.
  let openedEmpty = $state(false);
  const phone = new MediaQuery("max-width: 36rem");
  const statementMinHeight = $derived(openedEmpty && canEdit && phone.current ? "3rem" : "1.5rem");

  let writes = 0;

  function markSaved() {
    writes++;
    savedAt = Date.now();
  }

  // ── Title, statement, home module, status ──────────────────────────

  async function saveIcon(value: string) {
    const f = feature;
    if (!f || !canEdit || (f.emoji ?? "") === value) return;
    const res = await updateFeature(f.id, { emoji: value || null });
    if (feature?.id !== f.id) return;
    if (!res.ok) return toast(`Couldn't change the icon: ${res.error}`, { kind: "error" });
    feature.emoji = res.data.emoji;
    markSaved();
    void refreshActivity();
  }

  let left = false;
  onDestroy(() => {
    left = true;
    titleEdit.leave();
  });

  async function saveTitle(next: string, opened?: string) {
    const f = feature;
    const title = next.trim();
    if (!f || !title) return;
    titleEdit.start(opened ?? f.title, {
      noun: `The name of ${f.identifier}`,
      async read() {
        const res = await getFeature(f.id);
        return res.ok ? { ok: true, data: res.data.title } : res;
      },
      async write(text) {
        saving = true;
        const res = await updateFeature(f.id, { title: text });
        saving = false;
        if (res.ok && feature?.id === f.id) {
          feature = res.data;
          markSaved();
          void refreshActivity();
        }
        return res;
      },
    });
    titleEdit.draft = title;
    await titleEdit.save();
  }

  function useCurrentTitle() {
    titleEdit.discard();
    void reload();
  }

  // The statement each Feature's editor last synced with. The API has no
  // version to save against, so a save compares the stored text with this.
  const synced = new Map<number, string>();
  $effect.pre(() => {
    if (feature) synced.set(feature.id, feature.description);
  });

  async function saveBody(next: string, _seq: number | null, docId: number | null): Promise<BodySaveResult> {
    const id = docId ?? feature?.id;
    if (id == null) return { ok: false, error: "No feature loaded" };
    const base = synced.get(id);
    const onScreen = () => !left && feature?.id === id;
    // The editor keeps the draft while it is on screen. After that nobody does.
    const failed = (error: string): BodySaveResult => {
      if (!onScreen()) offerDraft(`Your statement wasn't saved: ${error}`, next);
      return { ok: false, error };
    };
    saving = true;
    const stored = await getFeature(id);
    if (!stored.ok) {
      saving = false;
      return failed(stored.error);
    }
    const current = stored.data.description;
    if (base !== undefined && current !== base && current !== next) {
      saving = false;
      if (!onScreen()) return failed("someone changed it while you were editing.");
      synced.set(id, current);
      feature = stored.data;
      return { ok: false, conflict: { body: current, seq: null } };
    }
    const res = await updateFeature(id, { description: next });
    saving = false;
    if (!res.ok) return failed(res.error);
    synced.set(id, res.data.description);
    if (onScreen()) {
      feature = res.data;
      markSaved();
      void refreshActivity();
    }
    return { ok: true, body: res.data.description, seq: null };
  }

  async function setHomeModule(moduleId: number | null): Promise<string | null> {
    const f = feature;
    if (!f) return "No feature loaded";
    const res = await updateFeature(f.id, { module_id: moduleId });
    if (!res.ok) return res.error;
    feature = res.data;
    markSaved();
    void refreshActivity();
    return null;
  }

  async function setArchived(archived: boolean) {
    const f = feature;
    if (!f) return;
    mutating = true;
    const res = await updateFeature(f.id, { status: archived ? "archived" : "active" });
    mutating = false;
    if (!res.ok) {
      toast(`Couldn't ${archived ? "archive" : "restore"} ${f.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    feature = res.data;
    void refreshActivity();
    toast(archived ? `Archived ${f.title}` : `Restored ${f.title}`, {
      kind: "success",
      duration: 5000,
      action: { label: "Undo", fn: () => void setArchived(!archived) },
    });
  }

  async function remove(): Promise<boolean> {
    const f = feature;
    if (!f) return false;
    const res = await deleteFeature(f.id);
    if (!res.ok) {
      toast(`Couldn't delete ${f.identifier}: ${res.error}`, { kind: "error" });
      return false;
    }
    void refreshPresence(f.project_id);
    toast(`Deleted ${f.identifier} ${f.title}. Its Issues and Plans are unchanged.`, { kind: "info" });
    navigate(backRoute);
    return true;
  }

  // ── Links ──────────────────────────────────────────────────────────

  async function linkPlan(record: PickerRecord): Promise<string | null> {
    const f = feature;
    if (!f) return "No feature loaded";
    mutating = true;
    const res = await linkFeaturePlan(f.id, record.id);
    mutating = false;
    if (!res.ok) return res.error;
    feature = res.data;
    toast(`Linked ${record.identifier} to ${f.title}`, { kind: "success", duration: 3000 });
    void loadContext(generation);
    return null;
  }

  async function unlinkPlan(plan: FeaturePlan) {
    const f = feature;
    if (!f) return;
    mutating = true;
    const res = await unlinkFeaturePlan(f.id, plan.id);
    mutating = false;
    if (!res.ok) {
      toast(`Couldn't unlink ${plan.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    feature = res.data;
    void loadContext(generation);
    toast(`Unlinked ${plan.identifier} from ${f.title}`, {
      kind: "info",
      duration: 6000,
      action: { label: "Undo", fn: () => void relinkPlan(f.id, plan) },
    });
  }

  async function relinkPlan(featureId: number, plan: FeaturePlan) {
    const res = await linkFeaturePlan(featureId, plan.id);
    if (!res.ok) return toast(`Couldn't link ${plan.identifier} again: ${res.error}`, { kind: "error" });
    if (feature?.id === featureId) {
      feature = res.data;
      void loadContext(generation);
    }
  }

  async function linkIssue(issue: Issue) {
    const f = feature;
    if (!f) return;
    if (f.issues.some((i) => i.id === issue.id)) {
      toast(`${issue.identifier} is already linked to ${f.title}`, { kind: "info", duration: 3000 });
      return;
    }
    mutating = true;
    const res = await linkFeatureIssue(f.id, issue.id);
    mutating = false;
    if (!res.ok) {
      toast(`Couldn't link ${issue.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    feature = res.data;
    void refreshActivity();
    toast(`Linked ${issue.identifier} to ${f.title}`, { kind: "success", duration: 3000 });
  }

  async function unlinkIssue(issue: FeatureIssue) {
    const f = feature;
    if (!f) return;
    mutating = true;
    const res = await unlinkFeatureIssue(f.id, issue.id);
    mutating = false;
    if (!res.ok) {
      toast(`Couldn't unlink ${issue.identifier}: ${res.error}`, { kind: "error" });
      return;
    }
    feature = res.data;
    void refreshActivity();
    toast(`Unlinked ${issue.identifier} from ${f.title}`, {
      kind: "info",
      duration: 6000,
      action: { label: "Undo", fn: () => void relinkIssue(f.id, issue) },
    });
  }

  async function relinkIssue(featureId: number, issue: FeatureIssue) {
    const res = await linkFeatureIssue(featureId, issue.id);
    if (!res.ok) return toast(`Couldn't link ${issue.identifier} again: ${res.error}`, { kind: "error" });
    if (feature?.id === featureId) {
      feature = res.data;
      void refreshActivity();
    }
  }

  // ── Menu and palette ───────────────────────────────────────────────

  const menuItems = $derived<MenuItem[]>(
    feature?.status === "archived"
      ? [{ label: "Restore feature", icon: ArchiveRestore, run: () => void setArchived(false) }]
      : [{ label: "Archive feature", icon: Archive, run: () => void setArchived(true) }],
  );

  const paletteActions = $derived<PaletteAction[]>(
    feature
      ? [
          { id: "feature-link-plan", title: "Link a plan to this feature…", run: () => (planPickerOpen = true) },
          { id: "feature-link-issue", title: "Link an issue to this feature…", run: () => (issuePickerOpen = true) },
          feature.status === "archived"
            ? { id: "feature-restore", title: "Restore feature", run: () => void setArchived(false) }
            : { id: "feature-archive", title: "Archive feature", run: () => void setArchived(true) },
        ]
      : [],
  );

  const summary = $derived(feature ? summaryLine(feature) : "");
</script>

<DocumentDetail
  {navigate}
  {loading}
  {error}
  {missing}
  deleteNounLabel="feature"
  onRetry={() => load(featureIdentifier)}
  identifier={loading || error ? featureIdentifier : (feature?.identifier ?? featureIdentifier)}
  {backRoute}
  backLabel="Features"
  breadcrumbSegments={[
    { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true, copy: projectIdentifier },
    { label: "Features", href: `#${backRoute}` },
    { label: loading || error ? featureIdentifier : (feature?.identifier ?? featureIdentifier), mono: true, copy: feature?.identifier },
  ]}
  editable={canEdit}
  readOnlyNote={projectRole.readOnlyReason}
  title={feature?.title ?? ""}
  titleSize="md"
  {titleIcon}
  onSaveTitle={saveTitle}
  body={feature?.description ?? ""}
  bodyDocId={feature?.id ?? null}
  bodyNoun="This statement"
  bodyPlaceholder="What can people do with this today? Describe the behavior, not the work."
  bodyEmptyReadText="No statement yet."
  bodyProseMinHeight={statementMinHeight}
  onSaveBody={saveBody}
  autofocusWhenEmpty
  {saving}
  {savedAt}
  deleteNoun="feature"
  deleteLabel={feature?.identifier ?? ""}
  deleteConfirmBody="Its linked Issues and Plans stay exactly as they are; only the links go. The number is not reused."
  onDelete={remove}
  {menuItems}
  {paletteActions}
  layout="two-column"
  {breadcrumbExtra}
  {belowTitle}
  {metaFooter}
  {sidebar}
/>

{#if feature && canEdit && projectId != null}
  <!-- `projectId` is a derived number: RecordPicker restarts when the value
       it loads with changes, and every link replaces `feature`. -->
  <RecordPicker
    bind:open={planPickerOpen}
    kind="plan"
    {projectId}
    title={`Link a plan to ${feature.title}`}
    linkedIds={feature.plans.map((p) => p.id)}
    onSelect={linkPlan}
  />
  <IssuePickerModal
    bind:open={issuePickerOpen}
    {projectId}
    {projectIdentifier}
    title={`Link an issue to ${feature.title}`}
    onSelect={(issue) => void linkIssue(issue)}
  />
{/if}

{#snippet titleIcon()}
  {#if feature}
    <FeatureIcon tile value={feature.emoji} title={feature.title} onchange={canEdit ? saveIcon : undefined} />
  {/if}
{/snippet}

{#snippet breadcrumbExtra()}
  {#if feature?.status === "archived"}
    <span class="shrink-0 text-micro font-medium px-1.5 py-0.5 rounded-full text-[var(--text-muted)] bg-[var(--bg-subtle)]">
      Archived
    </span>
  {/if}
{/snippet}

{#snippet belowTitle(openDetails: () => void, docked: boolean)}
  {#if titleEdit.theirs !== null}
    <EditNotice
      message="Someone changed the name while you were editing. Yours isn’t saved."
      texts={[{ label: "Current name", text: titleEdit.theirs }, { label: "Yours", text: titleEdit.draft }]}
      actions={[
        { label: "Save mine", run: () => void titleEdit.keepMine() },
        { label: "Use the current one", run: useCurrentTitle },
      ]}
    />
  {:else if titleEdit.error}
    <EditNotice
      message="Your name isn’t saved: {titleEdit.error}"
      texts={[{ label: "Yours", text: titleEdit.draft }]}
      actions={[{ label: "Try again", run: () => void titleEdit.save() }, { label: "Discard", run: useCurrentTitle }]}
      busy={titleEdit.saving}
    />
  {/if}
  {#if !docked && feature && (feature.module_name || milestones.length > 0)}
    <!-- The aside also folds into a drawer beside a wide desktop dock. -->
    <button
      type="button"
      class="-mt-1 mb-4 max-w-full flex flex-wrap items-center gap-1.5 text-left"
      aria-label="Open feature details"
      onclick={openDetails}
    >
      {#if feature.module_name}
        <!-- Cut short here; the drawer it opens shows the whole name. -->
        <span class="strip-chip"><span class="strip-text">{feature.module_name}</span></span>
      {/if}
      {#if milestones.length > 0}
        <span class="strip-chip"><MilestoneMark size={12} />{plural(milestones.length, "milestone")}</span>
      {/if}
    </button>
  {/if}
{/snippet}

{#snippet metaFooter()}
  {#if feature}
    {#if summary || feature.status === "archived"}
      <p class="mt-2 text-caption text-[var(--text-faint)] [overflow-wrap:anywhere]" data-testid="feature-summary">
        {#if feature.status === "archived"}<span class="text-[var(--text-muted)]">Archived</span>{summary ? " · " : ""}{/if}{summary}
      </p>
    {/if}

    <FeatureSection title="Plans" count={feature.plans.length} id="feature-plans-heading">
      {#snippet action()}
        {#if canEdit}
          <button type="button" class="section-action" onclick={() => (planPickerOpen = true)}>
            <Link2 size={13} /> Link a plan
          </button>
        {/if}
      {/snippet}
      {#if feature.plans.length > 0}
        <PlanRail
          plans={feature.plans}
          project={projectIdentifier}
          {navigate}
          editable={canEdit}
          {alsoLinkedTo}
          onUnlink={(p) => void unlinkPlan(p)}
        />
      {:else}
        <p class="text-body-sm text-[var(--text-muted)]">
          No plan has changed this yet.{canEdit ? " Link the plan that does, even before it has issues." : ""}
        </p>
      {/if}
    </FeatureSection>

    <FeatureSection title="Work" count={feature.issues.length} id="feature-work-heading">
      {#snippet action()}
        {#if canEdit}
          <button type="button" class="section-action" onclick={() => (issuePickerOpen = true)}>
            <Plus size={13} /> Link an issue
          </button>
        {/if}
      {/snippet}
      {#if feature.issues.length > 0}
        <FeatureWork
          {feature}
          project={projectIdentifier}
          {navigate}
          editable={canEdit}
          {places}
          onUnlink={(i) => void unlinkIssue(i)}
        />
      {:else}
        <p class="text-body-sm text-[var(--text-muted)]">
          No issues linked.{canEdit ? " Link the ones that change this capability; each keeps its own module." : ""}
        </p>
      {/if}
    </FeatureSection>

    {#if activity.length > 0}
      <div class="mt-10">
        <ActivityTimeline items={activity} self={feature?.identifier} />
      </div>
    {/if}
  {/if}
{/snippet}

{#snippet sidebar()}
  {#if feature}
    <div class="issue-meta-aside">
      <HomeModuleField
        projectId={feature.project_id}
        project={projectIdentifier}
        moduleId={feature.module_id}
        moduleName={feature.module_name}
        editable={canEdit}
        {navigate}
        onChange={setHomeModule}
      />

      {#if milestones.length > 0}
        <div class="issue-meta-field" data-testid="feature-milestones">
          <p class="issue-meta-field-label">{milestones.length === 1 ? "Milestone" : "Milestones"}</p>
          <ul class="m-0 p-0 list-none flex flex-col gap-0.5 -mx-2">
            {#each milestones as m (m.id)}
              {@const meta = milestoneStatus(m.status)}
              <li>
                <a
                  href={`#${milestoneRoute(projectIdentifier, m.identifier)}`}
                  use:navLink={navigate}
                  class="aside-link"
                  title={`${m.identifier}: ${m.title}`}
                >
                  <MilestoneMark size={13} class="shrink-0" style="color: {meta.color}" />
                  <span class="min-w-0 [overflow-wrap:anywhere] text-[var(--text)]">{m.title}</span>
                  <span class="shrink-0 text-micro text-[var(--text-faint)]">{meta.label.toLowerCase()}</span>
                </a>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="border-t border-[var(--border)] -mx-5"></div>

      <div class="issue-meta-dates">
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Identifier</p>
          <p class="m-0 flex items-center gap-1.5 font-mono text-caption text-[var(--text-muted)]">
            <FeatureMark size={12} class="shrink-0 text-[var(--text-faint)]" />{feature.identifier}
          </p>
        </div>
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Created</p>
          <p class="m-0 text-body-sm text-[var(--text-muted)]">{shortDay(feature.created_at)}</p>
        </div>
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Updated</p>
          <p class="m-0 text-body-sm text-[var(--text-muted)]">{shortDay(feature.updated_at)}</p>
        </div>
      </div>
    </div>
  {/if}
{/snippet}

<style>
  .strip-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    height: 1.6rem;
    padding: 0 0.55rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    font-size: var(--text-caption);
    color: var(--text-muted);
    max-width: min(16rem, 100%);
    white-space: nowrap;
  }
  /* Ellipsis needs a block box: text directly in the inline-flex chip was
     cut mid-letter. Padding gives emoji ink room inside the clip. */
  .strip-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    padding-block: 0.15em;
  }
  .section-action {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    padding: 0.25rem 0.5rem;
    margin-right: -0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-caption);
    font-weight: 500;
    color: var(--text-muted);
    transition: color 120ms, background-color 120ms;
  }
  .section-action:hover {
    color: var(--text);
    background: var(--bg-subtle);
  }
  .section-action:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (pointer: coarse) {
    .section-action {
      min-height: 2.5rem;
    }
  }
  .aside-link {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    text-decoration: none;
    transition: background-color 120ms;
  }
  .aside-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  @media (hover: hover) {
    .aside-link:hover {
      background: var(--bg-subtle);
    }
  }
</style>
