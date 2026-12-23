<script lang="ts">
  // Project settings: everything that changes a project rather than
  // describing it, moved off the overview so neither page buries the
  // other. A section index follows the scroll; each section
  // keeps the panel it always had (labels, members, publishing, archive,
  // import), and the irreversible actions sit together at the end.
  import {
    listProjects,
    getIssueCounts,
    listUsers,
    me,
    getInstance,
    updateProject,
    deleteProject,
    archiveProject,
    downloadProjectExport,
    listProjectGroups,
    assignProjectGroup,
    type Project,
    type ProjectGroup,
    type UserSummary,
  } from "../lib/api";
  import {
    RECENT_AUTH_ERROR,
    needsReauth,
    reauthenticateWithoutPassword,
    reauthenticateWithPassword,
    retryOnceAfterReauth,
  } from "../lib/reauth";
  import IconPicker from "../lib/IconPicker.svelte";
  import LabelManager from "../lib/LabelManager.svelte";
  import ProjectMembers from "../lib/ProjectMembers.svelte";
  import ImportPanel from "../lib/ImportPanel.svelte";
  import PublishPanel from "../lib/PublishPanel.svelte"; // LIF-465
  import ArchiveTransferPanel from "../lib/ArchiveTransferPanel.svelte";
  import SectionNav from "../lib/settings/SectionNav.svelte";
  import WebhookSettings from "../lib/WebhookSettings.svelte";
  import ProjectTopbar from "../lib/overview/ProjectTopbar.svelte";
  import { loadListState, saveListState } from "../lib/issues/persistence";
  import ProjectIcon from "../lib/ProjectIcon.svelte";
  import CopyIdButton from "../lib/CopyIdButton.svelte";
  import { Check, Download, AlertTriangle, Lock } from "lucide-svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import { getContext, tick } from "svelte";
  // LIF-234: role-aware affordance gating. `canManage` = lead/admin:
  // identity edits, members, import and the danger zone.
  // `canEdit` = maintainer/admin: label management.
  import { projectRole, loadProjectRole, deriveCanPublish } from "../lib/projectRole.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { folderPaths } from "../lib/sidebarTree";
  import { cleanIdentifier, identifierProblem, IDENTIFIER_MAX } from "../lib/projectIdentifier";

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let {
    navigate,
    projectIdentifier,
    section = null,
    onProjectChange,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    /** Section to scroll to once loaded (`?section=labels`). */
    section?: string | null;
    onProjectChange?: () => void;
  } = $props();

  let project = $state<Project | null>(null);
  let loading = $state(true);
  let error = $state("");
  let users = $state<UserSummary[]>([]);

  let draftName = $state("");
  let draftDesc = $state("");
  let savedAt = $state(0);

  // Danger zone
  let newIdent = $state("");
  let identError = $state("");
  let renaming = $state(false);
  let identAsk = $state<{ from: string; to: string } | null>(null);
  let identInput = $state<HTMLInputElement | null>(null);
  let identCancel = $state<HTMLButtonElement | null>(null);
  let leadValue = $state("");
  let lastLead = $state<number | null>(null);
  let deleteTotal = $state<number | null>(null);
  let deleteConfirmText = $state("");
  let deleting = $state(false);
  let deleteError = $state("");
  let archiveTotal = $state<number | null>(null);
  let counting = $state<"archive" | "delete" | null>(null);
  let archiving = $state(false);
  let archiveError = $state("");
  let exportError = $state("");
  let exporting = $state(false);

  $effect(() => {
    const id = projectIdentifier;
    loadAll(id);
  });

  async function loadAll(ident: string) {
    loading = true;
    error = "";
    // Neither a rename draft nor an open confirmation can follow a switch.
    newIdent = identError = "";
    identAsk = null;
    archiveTotal = deleteTotal = counting = null;
    archiveError = deleteError = deleteConfirmText = "";
    const projRes = await listProjects();
    if (ident !== projectIdentifier) return;
    if (!projRes.ok) { error = projRes.error; loading = false; return; }
    const found = projRes.data.find((p: Project) => p.identifier === ident);
    if (!found) { error = `Project ${ident} not found`; loading = false; return; }
    project = found;
    draftName = found.name;
    draftDesc = found.description;
    // LIF-234: prime the shared role store so `canManage`/`canEdit` are
    // right for this project (Layout primes it too; the store dedupes).
    loadProjectRole(found.id);
    leadValue = found.lead_user_id == null ? "" : String(found.lead_user_id);
    lastLead = found.lead_user_id;

    const [usersRes, meRes, instanceRes] = await Promise.all([
      listUsers(),
      // Who is signed in, and whether this instance signs in without a
      // password: both decide how a refused lead assignment recovers.
      me(),
      getInstance(),
    ]);
    if (meRes.ok) currentUserId = meRes.data.id;
    if (instanceRes.ok) webAutoLogin = instanceRes.data.web_auto_login;
    if (usersRes.ok) users = usersRes.data;
    await loadGroups();
    loading = false;
    if (section) {
      await tick();
      void sectionNav?.jump(section, true);
    }
  }

  function markSaved() {
    savedAt = Date.now();
    window.setTimeout(() => { if (Date.now() - savedAt >= 1900) savedAt = 0; }, 2000);
  }

  // ── Field-level autosave (no Save button) ────────────
  async function saveField(field: string, value: unknown) {
    if (!project) return false;
    const res = await updateProject(project.id, { [field]: value });
    if (res.ok) {
      project = res.data;
      onProjectChange?.();
      markSaved();
      return true;
    }
    toast(`Couldn't save changes: ${res.error}`, { kind: "error" });
    return false;
  }

  function commitName() {
    const v = draftName.trim();
    if (!project) return;
    if (!v) { draftName = project.name; return; }
    if (v !== project.name) saveField("name", v);
  }
  function commitDesc() {
    const v = draftDesc.trim();
    if (project && v !== project.description) saveField("description", v);
  }

  // ── Lead change ─────────────────────────────────────────
  //
  // Naming a lead grants that person a `lead` membership on the project, so
  // the server requires a sign-in from the last 15 minutes, exactly as adding
  // a member does. Clearing the lead grants nothing and is never gated.
  //
  // The pending operation is a snapshot: `leadValue` is a live selector and
  // `project` can be replaced by a reload, so a retry must not read either.
  type PendingLead = {
    projectId: number;
    leadUserId: number;
    previousLead: number | null;
    userId: number;
  };
  let pendingLead = $state<PendingLead | null>(null);
  let leadPassword = $state("");
  let leadBusy = $state(false);
  let leadError = $state("");
  let autoLeadNote = $state("");
  let webAutoLogin = $state(false);
  let currentUserId = $state<number | null>(null);

  /** Put the selector, and the effect's own guard, back to the stored lead.
   *  Restoring only `leadValue` would leave `lastLead` holding the value that
   *  was refused, so the effect would see them differ and immediately re-fire
   *  the write it just abandoned. */
  function restoreLead(previous: number | null) {
    lastLead = previous;
    leadValue = previous == null ? "" : String(previous);
  }

  async function autoLeadReauth() {
    if (!webAutoLogin || currentUserId == null) {
      return { ok: false as const, error: RECENT_AUTH_ERROR, recoverable: true };
    }
    const auto = await reauthenticateWithoutPassword(currentUserId);
    if (!auto.ok) autoLeadNote = auto.error;
    return auto;
  }

  async function assignLead(pending: PendingLead, recover = true): Promise<boolean> {
    const res = await retryOnceAfterReauth(
      () => updateProject(pending.projectId, { lead_user_id: pending.leadUserId }),
      () =>
        recover
          ? autoLeadReauth()
          : Promise.resolve({ ok: false as const, error: RECENT_AUTH_ERROR, recoverable: false }),
    );
    if (res.ok) {
      if (project?.id === pending.projectId) {
        project = res.data;
        onProjectChange?.();
        markSaved();
      }
      return true;
    }
    if (needsReauth(res)) {
      pendingLead = pending;
      return false;
    }
    toast(`Couldn't save changes: ${res.error}`, { kind: "error" });
    restoreLead(pending.previousLead);
    return false;
  }

  /** Verify, then retry the interrupted assignment exactly once. */
  async function submitLeadReauth() {
    const pending = pendingLead;
    if (!pending || leadBusy || !leadPassword || currentUserId == null) return;
    if (pending.projectId !== project?.id || pending.userId !== currentUserId) {
      leadError = "That change was interrupted and was not applied.";
      pendingLead = null;
      leadPassword = "";
      return;
    }
    leadBusy = true;
    leadError = "";
    const refreshed = await reauthenticateWithPassword(leadPassword, pending.userId);
    leadPassword = "";
    if (!refreshed.ok) {
      leadError = refreshed.error;
      leadBusy = false;
      return;
    }
    autoLeadNote = "";
    if (await assignLead(pending, false)) {
      pendingLead = null;
    } else if (!leadError) {
      leadError = "That still was not accepted. Sign out and sign back in, then try again.";
      restoreLead(pending.previousLead);
      pendingLead = null;
    }
    leadBusy = false;
  }

  function cancelLeadReauth() {
    if (pendingLead) restoreLead(pendingLead.previousLead);
    pendingLead = null;
    leadPassword = "";
    leadError = "";
    autoLeadNote = "";
  }

  // Autosaves on select; guarded so the initial hydrate doesn't fire a write.
  $effect(() => {
    const v = leadValue;
    if (!project) return;
    if (pendingLead || leadBusy) return;
    const next = v === "" ? null : Number(v);
    if (next === lastLead) return;
    const previous = lastLead;
    lastLead = next;
    if (next == null) {
      // Clearing the lead is a reduction: no grant, no prompt.
      const projectId = project.id;
      leadBusy = true;
      void saveField("lead_user_id", null)
        .then((saved) => {
          if (!saved && project?.id === projectId) restoreLead(previous);
        })
        .finally(() => { leadBusy = false; });
      return;
    }
    leadBusy = true;
    void assignLead({
      projectId: project.id,
      leadUserId: next,
      previousLead: previous,
      userId: currentUserId ?? -1,
    }).finally(() => { leadBusy = false; });
  });

  // ── Sidebar group ────────────────────────────────────────
  // Not a saveField: the group is per-user and rides its own endpoint, not
  // updateProject. Unlike Lead this autosaves on change rather than through
  // an effect, so a rejected write can put the select back where it was.
  let groups = $state<ProjectGroup[]>([]);
  let selectedGroupId = $state<number | null>(null);

  function currentGroupId(): number | null {
    if (!project) return null;
    const id = project.id;
    return groups.find((g) => g.project_ids.includes(id))?.id ?? null;
  }

  async function loadGroups() {
    const res = await listProjectGroups();
    if (!res.ok) return;
    groups = res.data;
    selectedGroupId = currentGroupId();
  }

  async function saveGroup(groupId: number | null) {
    if (!project) return;
    const res = await assignProjectGroup(project.id, groupId);
    if (!res.ok) {
      toast(`Couldn't save changes: ${res.error}`, { kind: "error" });
      // Put the select back so it never shows a value the server rejected.
      selectedGroupId = currentGroupId();
      return;
    }
    const latest = await listProjectGroups();
    if (latest.ok) groups = latest.data;
    onProjectChange?.();
    markSaved();
  }

  const canManage = $derived(projectRole.canManage);

  // LIF-465: publication is NOT a `canManage` affordance. `canManage` fails
  // open while the role is unknown, but the server's publication gate is the
  // Lead gate. Derived from the real answer instead: instance admin, a `lead`
  // membership, or the project's own lead pointer (which a pre-LIF-195
  // project can have without a membership row).
  const canPublish = $derived(
    deriveCanPublish({
      role: projectRole.role,
      isAdmin: projectRole.isAdmin,
      isLead: project != null && currentUserId != null && project.lead_user_id === currentUserId,
    }),
  );

  // #1: open the issue list pre-filtered to a label. The list hydrates its
  // filters from persisted per-project state on mount, so stamp the label
  // filter there (merging with whatever else is stored) before navigating.
  function openLabelInIssues(name: string) {
    const s = loadListState(projectIdentifier);
    saveListState(projectIdentifier, { ...s, filterLabel: [name] });
    navigate(`/${projectIdentifier}/issues`);
  }

  let leadOptions = $derived([
    { value: "", label: "No lead" },
    ...users.map((u) => ({ value: String(u.id), label: u.display_name || u.username })),
  ]);

  // Changing the identifier asks first, naming both. The question keeps the
  // answer it was asked about, so nothing typed meanwhile can change it.
  async function askIdentifier() {
    if (!project || renaming) return;
    const to = newIdent.trim();
    if (!to || to === project.identifier) return;
    identError = identifierProblem(to) ?? "";
    if (identError) return;
    identAsk = { from: project.identifier, to };
    await tick();
    identCancel?.focus();
  }

  async function cancelIdentifier() {
    if (renaming) return;
    identAsk = null;
    identError = "";
    await tick();
    identInput?.focus();
  }

  async function renameIdentifier() {
    if (!project || !identAsk || renaming) return;
    const { from, to } = identAsk;
    renaming = true; identError = "";
    const res = await updateProject(project.id, { identifier: to });
    renaming = false;
    if (!res.ok) {
      identError = res.error;
      return;
    }
    project = res.data;
    onProjectChange?.();
    newIdent = "";
    identAsk = null;
    toast(`${from} is now ${res.data.identifier}`, { kind: "success" });
    navigate(`/${res.data.identifier}/settings`);
  }

  // Count when the warning opens. A failed read must leave the action
  // closed, with its original button available to retry.
  async function openWarning(action: "archive" | "delete") {
    if (!project || counting) return;
    const id = project.id;
    counting = action;
    if (action === "archive") archiveError = "";
    else deleteError = "";
    const res = await getIssueCounts(id);
    if (project?.id !== id || counting !== action) return;
    counting = null;
    if (!res.ok || !Number.isSafeInteger(res.data.total) || res.data.total < 0) {
      const message = `Couldn't count this project's issues. ${res.ok ? "Try again." : res.error}`;
      if (action === "archive") archiveError = message;
      else deleteError = message;
      return;
    }
    if (action === "archive") archiveTotal = res.data.total;
    else deleteTotal = res.data.total;
  }

  let deleteReady = $derived(project != null && deleteConfirmText === project.identifier);
  async function handleDelete() {
    if (!project || deleteTotal === null || !deleteReady) return;
    deleting = true; deleteError = "";
    const res = await deleteProject(project.id);
    if (res.ok) navigate("/");
    else { deleteError = res.error; deleting = false; }
  }

  async function handleArchive() {
    if (!project || archiveTotal === null || archiving) return;
    archiving = true; archiveError = "";
    const res = await archiveProject(project.id);
    if (res.ok) {
      toast(`Archived ${res.data.identifier}. An admin can unarchive it from Settings, Instance.`, { kind: "success" });
      navigate("/");
    } else {
      archiveError = res.error;
      archiving = false;
    }
  }

  async function exportProject() {
    if (!project || exporting) return;
    exporting = true; exportError = "";
    const res = await downloadProjectExport(project.identifier);
    if (!res.ok) exportError = res.error;
    exporting = false;
  }

  // ── Section index ────────────────────────
  const sections = $derived(
    [
      { id: "general", label: "General", show: true },
      { id: "labels", label: "Labels", show: true },
      { id: "members", label: "Members", show: canManage },
      { id: "sharing", label: "Public access", show: canPublish },
      // Lead/admin, the same real answer as publishing: `canManage` fails open
      // while the role is still unknown.
      { id: "webhooks", label: "Webhooks", show: canPublish },
      { id: "data", label: "Import and export", show: true },
      { id: "danger", label: "Danger zone", danger: true, show: canManage },
    ].filter((s) => s.show),
  );
  let scroller = $state<HTMLElement | null>(null);
  let sectionNav = $state<SectionNav | null>(null);

  const inputClass =
    "w-full text-body-sm rounded-md border border-[var(--border)] bg-[var(--bg)] text-[var(--text)] " +
    "px-2.5 py-1.5 outline-none transition-colors focus:border-[var(--accent)] " +
    "focus-visible:ring-2 focus-visible:ring-[var(--accent-subtle)] disabled:opacity-60";
</script>

{#snippet topbarContent()}
  <ProjectTopbar identifier={projectIdentifier} current="settings" {navigate}>
    {#snippet actions()}
      {#if savedAt}
        <span class="inline-flex items-center gap-1 text-caption text-[var(--success)]" aria-live="polite">
          <Check size={12} /> Saved
        </span>
      {/if}
    {/snippet}
  </ProjectTopbar>
{/snippet}

{#snippet row(label: string, help: string, control: import("svelte").Snippet, forId?: string)}
  <div class="flex flex-col @xl:flex-row @xl:items-start gap-2 @xl:gap-8 px-4 py-4 border-t border-[var(--border)] first:border-t-0">
    <div class="@xl:w-52 shrink-0">
      {#if forId}
        <label for={forId} class="block text-body-sm font-medium text-[var(--text)]">{label}</label>
      {:else}
        <p class="text-body-sm font-medium text-[var(--text)]">{label}</p>
      {/if}
      <p class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">{help}</p>
    </div>
    <div class="flex-1 min-w-0">{@render control()}</div>
  </div>
{/snippet}

{#snippet sectionHead(id: string, title: string, note?: string)}
  <div class="mb-3">
    <h2 id="settings-{id}-heading" class="text-[1.15rem] font-semibold tracking-tight text-[var(--text)]">{title}</h2>
    {#if note}<p class="text-body-sm text-[var(--text-muted)] mt-0.5">{note}</p>{/if}
  </div>
{/snippet}

{#if loading}
  <div class="@container h-full overflow-y-auto">
    <div class="max-w-[1100px] mx-auto px-4 @3xl:px-10 py-8 flex gap-10">
      <div class="hidden @4xl:flex w-44 shrink-0 flex-col gap-3 pt-1">
        {#each [0, 1, 2, 3, 4] as i (i)}<Skeleton variant="bar" class="h-3.5 w-24" />{/each}
      </div>
      <div class="flex-1 min-w-0 flex flex-col gap-3">
        <Skeleton variant="bar" class="h-5 w-28" />
        <Skeleton variant="block" class="h-[320px] w-full rounded-xl" />
      </div>
    </div>
  </div>
{:else if !project}
  <ErrorState title="Couldn't load this project" message={error}>
    <button
      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
      onclick={() => loadAll(projectIdentifier)}
    >
      Try again
    </button>
    <button
      class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
      onclick={() => navigate("/")}
    >
      Back to home
    </button>
  </ErrorState>
{:else}
  <!-- The page is its own size container, so the rail and the rows follow
       the width left beside the dock rather than the viewport's. -->
  <div class="@container relative h-full overflow-y-auto" bind:this={scroller}>
    <div class="max-w-[1100px] mx-auto px-4 @3xl:px-10 pt-6 @3xl:pt-8 pb-24 @4xl:flex @4xl:gap-12">
      <SectionNav bind:this={sectionNav} {sections} {scroller} />

      <div class="flex-1 min-w-0 max-w-[780px] flex flex-col gap-12">
        {#if !canManage}
          <p class="flex items-center gap-2 text-body-sm text-[var(--text-muted)] rounded-lg bg-[var(--bg-subtle)] px-3.5 py-2.5">
            <Lock size={14} class="shrink-0" />
            Only a project lead or an admin can change these settings. Your sidebar folder is yours to set.
          </p>
        {/if}

        <!-- ── GENERAL ─────────────────────────────────────── -->
        <section id="settings-general" class="outline-none" aria-labelledby="settings-general-heading">
          {@render sectionHead("general", "General", "How the project shows up everywhere in Lific.")}
          <div class="@container rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]">
            {#snippet iconControl()}
              {#if canManage}
                <IconPicker value={project!.emoji ?? ""} onchange={(v) => saveField("emoji", v || null)} />
              {:else}
                <div class="size-12 grid place-items-center rounded-xl bg-[var(--bg-subtle)]">
                  {#if project!.emoji}
                    <ProjectIcon value={project!.emoji} size={22} />
                  {:else}
                    <span class="text-body-sm font-mono font-semibold text-[var(--text-muted)]">{project!.identifier.slice(0, 2)}</span>
                  {/if}
                </div>
              {/if}
            {/snippet}
            {@render row("Icon", "Shown in the sidebar and the overview.", iconControl)}

            {#snippet nameControl()}
              <input
                id="project-name"
                bind:value={draftName}
                disabled={!canManage}
                class="{inputClass} max-w-[36ch]"
                onblur={commitName}
                onkeydown={(e) => {
                  if (e.key === "Enter") (e.currentTarget as HTMLInputElement).blur();
                  if (e.key === "Escape") { draftName = project!.name; (e.currentTarget as HTMLInputElement).blur(); }
                }}
              />
            {/snippet}
            {@render row("Name", "Saved when you leave the field.", nameControl, "project-name")}

            {#snippet descControl()}
              <textarea
                id="project-description"
                bind:value={draftDesc}
                disabled={!canManage}
                rows="3"
                placeholder="What is this project for?"
                class="{inputClass} resize-y leading-relaxed"
                onblur={commitDesc}
                onkeydown={(e) => {
                  if (e.key === "Escape") { draftDesc = project!.description; (e.currentTarget as HTMLTextAreaElement).blur(); }
                  if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) (e.currentTarget as HTMLTextAreaElement).blur();
                }}
              ></textarea>
            {/snippet}
            {@render row("Description", "One or two sentences on the overview, under the name.", descControl, "project-description")}

            {#snippet identControl()}
              <div class="flex items-center gap-3 flex-wrap">
                <CopyIdButton
                  value={project!.identifier}
                  label={project!.identifier}
                  iconSize={12}
                  class="inline-flex items-center gap-1.5 text-body-sm font-mono font-semibold px-2 py-1 rounded-md
                         bg-[var(--bg-subtle)] text-[var(--text)] hover:text-[var(--accent)] transition-colors"
                >
                  {project!.identifier}
                </CopyIdButton>
                {#if canManage}
                  <button class="text-caption text-[var(--text-muted)] hover:text-[var(--text)] underline underline-offset-2"
                          onclick={() => sectionNav?.go("danger")}>
                    Change it in the danger zone
                  </button>
                {/if}
              </div>
            {/snippet}
            {@render row("Identifier", `Prefix for every issue, page and plan, like ${project.identifier}-42.`, identControl)}

            {#snippet leadControl()}
              <select
                id="project-lead"
                bind:value={leadValue}
                disabled={!canManage || pendingLead !== null || leadBusy}
                class="{inputClass} max-w-[36ch]"
              >
                {#each leadOptions as o (o.value)}
                  <option value={o.value}>{o.label}</option>
                {/each}
              </select>
              <!-- Naming a lead grants that person a lead membership, so the
                   server wants a recent sign-in. Confirm inline, right under
                   the control that was refused. -->
              {#if pendingLead}
                <div class="mt-3 flex flex-col gap-2 rounded-md bg-[var(--bg-subtle)] px-3 py-2.5">
                  <p class="text-caption text-[var(--text)] leading-relaxed">
                    Verify it's you to make that person the project lead. It grants them lead
                    access to this project, and you have been signed in for a while.
                  </p>
                  {#if autoLeadNote}
                    <p class="text-caption text-[var(--text-muted)]" role="status">
                      Signing you in automatically did not work ({autoLeadNote}).
                    </p>
                  {/if}
                  {#if leadError}
                    <p class="text-caption text-[var(--error)]" role="alert">{leadError}</p>
                  {/if}
                  <div class="flex items-center gap-2 flex-wrap">
                    <label class="flex-1 min-w-[170px]">
                      <span class="sr-only">Your current password</span>
                      <input
                        bind:value={leadPassword}
                        type="password"
                        placeholder="your current password"
                        autocomplete="current-password"
                        disabled={leadBusy}
                        class={inputClass}
                        onkeydown={(e) => { if (e.key === "Enter") submitLeadReauth(); }}
                      />
                    </label>
                    <button
                      class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                             px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors
                             disabled:opacity-40 disabled:cursor-not-allowed shrink-0"
                      disabled={leadBusy || !leadPassword}
                      onclick={submitLeadReauth}
                    >
                      {leadBusy ? "Verifying…" : "Confirm and continue"}
                    </button>
                    <button
                      class="text-body-sm text-[var(--text-muted)] px-3 py-1.5 rounded-md hover:bg-[var(--surface)] transition-colors disabled:opacity-50 shrink-0"
                      disabled={leadBusy}
                      onclick={cancelLeadReauth}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              {/if}
            {/snippet}
            {@render row("Lead", "Who owns this project. Naming someone makes them a lead member.", leadControl, "project-lead")}

            <!-- Personal to the signed-in user, so it needs no role gate:
                 nobody else's sidebar changes. -->
            {#snippet groupControl()}
              <select
                id="project-group"
                value={selectedGroupId === null ? "" : String(selectedGroupId)}
                onchange={(e) => {
                  const v = e.currentTarget.value;
                  selectedGroupId = v === "" ? null : Number(v);
                  saveGroup(selectedGroupId);
                }}
                class="{inputClass} max-w-[36ch]"
              >
                <option value="">No folder</option>
                {#each folderPaths(groups) as group (group.id)}
                  <option value={String(group.id)}>{group.label}</option>
                {/each}
              </select>
            {/snippet}
            {@render row("Sidebar folder", "Where this project sits in your sidebar. Only you see it.", groupControl, "project-group")}
          </div>
        </section>

        <!-- ── LABELS ──────────────────────────────────────── -->
        <!-- LIF-234: label management is a maintainer-level structure edit;
             a viewer sees labels read-only. -->
        <section id="settings-labels" class="outline-none" aria-labelledby="settings-labels-heading">
          {@render sectionHead("labels", "Labels", "Shared by issues and pages. Click a count to see what carries it.")}
          <LabelManager
            showHeading={false}
            projectId={project.id}
            canEdit={projectRole.canEdit}
            onOpenLabel={openLabelInIssues}
          />
        </section>

        <!-- ── MEMBERS (LIF-200) ───────────────────────────── -->
        {#if canManage}
          <section id="settings-members" class="outline-none" aria-labelledby="settings-members-heading">
            {@render sectionHead("members", "Members", "Who can see this project, and what each person may change.")}
            <ProjectMembers projectId={project.id} showHeading={false} />
          </section>
        {/if}

        <!-- ── PUBLIC VIEW (LIF-465) ───────────────────────── -->
        <!-- Gated on `canPublish`, deliberately NOT on `canManage`: see the
             derivation above. Publishing is a deliberate, normal act, not a
             destructive one, so it stays out of the danger zone. -->
        {#if canPublish}
          <section id="settings-sharing" class="outline-none" aria-labelledby="settings-sharing-heading">
            {@render sectionHead("sharing", "Public access", "Let people read this project without an account.")}
            <PublishPanel
              {project}
              onChange={(updated) => { project = updated; }}
            />
          </section>
        {/if}

        <!-- ── WEBHOOKS ────────────────────────────────────── -->
        <!-- Keyed by project: the component keeps an unsaved draft per
             project, so switching projects neither loses it nor sends it to
             the wrong one. -->
        {#if canPublish}
          <section id="settings-webhooks" class="outline-none" aria-labelledby="settings-webhooks-heading">
            {@render sectionHead("webhooks", "Webhooks", "Send this project's events to another service.")}
            {#key project.id}
              <WebhookSettings scope={{ kind: "project", projectId: project.id }} userId={currentUserId} {webAutoLogin} isAdmin={projectRole.isAdmin} />
            {/key}
          </section>
        {/if}

        <!-- ── IMPORT AND EXPORT ───────────────────────────── -->
        <section id="settings-data" class="outline-none flex flex-col gap-8" aria-labelledby="settings-data-heading">
          <div>
            {@render sectionHead("data", "Import and export")}
            <div class="@container rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]">
              {#snippet exportControl()}
                <div class="flex items-center gap-3 flex-wrap">
                  <button class="toolbar-pill" onclick={exportProject} disabled={exporting}>
                    <Download size={14} />
                    {exporting ? "Exporting…" : "Export as Markdown"}
                  </button>
                  {#if exportError}<span class="text-caption text-[var(--error)]" role="alert">{exportError}</span>{/if}
                </div>
              {/snippet}
              {@render row("Markdown export", "Every issue and page as Markdown files in one download. Leaves the project untouched.", exportControl)}
            </div>
          </div>
          {#if canPublish && project.identifier === projectIdentifier}
            <ArchiveTransferPanel projectId={project.id} identifier={project.identifier} />
          {/if}
          {#if canManage}
            <ImportPanel projectId={project.id} onImported={() => loadAll(projectIdentifier)} />
          {/if}
        </section>

        <!-- ── DANGER ZONE ─────────────────────────────────── -->
        <!-- LIF-234: lead/admin-only. Hidden entirely for everyone else. -->
        {#if canManage}
          <section id="settings-danger" class="outline-none" aria-labelledby="settings-danger-heading">
            <div class="mb-3 flex items-center gap-2">
              <AlertTriangle size={16} class="text-[var(--error)]" />
              <h2 id="settings-danger-heading" class="text-[1.15rem] font-semibold tracking-tight text-[var(--error)]">Danger zone</h2>
            </div>
            <div class="@container danger rounded-xl border overflow-hidden">
              <!-- Change identifier -->
              <div class="px-4 py-4 flex flex-col @xl:flex-row @xl:items-start gap-3 @xl:gap-8">
                <div class="@xl:w-52 shrink-0">
                  <p class="text-body-sm font-medium text-[var(--text)]">Change identifier</p>
                  <p class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">
                    New prefix for every issue, page and plan. References already written with
                    <span class="font-mono">{project.identifier}</span> stop resolving.
                  </p>
                </div>
                <div class="flex-1 min-w-0">
                  {#if identAsk}
                    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
                    <div
                      role="alertdialog"
                      aria-labelledby="identifier-ask"
                      aria-describedby="identifier-ask-body"
                      tabindex="-1"
                      onkeydown={(e) => {
                        if (e.key !== "Escape") return;
                        e.preventDefault();
                        e.stopPropagation();
                        void cancelIdentifier();
                      }}
                    >
                      <p id="identifier-ask" class="text-body-sm font-medium text-[var(--text)]">
                        Change <span class="font-mono">{identAsk.from}</span> to <span class="font-mono">{identAsk.to}</span>?
                      </p>
                      <p id="identifier-ask-body" class="text-caption text-[var(--text-muted)] mt-1 mb-3 leading-relaxed">
                        <span class="font-mono">{identAsk.from}-1</span> becomes <span class="font-mono">{identAsk.to}-1</span>, and
                        so on for everything in the project. Links to this project and references like
                        <span class="font-mono">{identAsk.from}-1</span> stop resolving wherever they are written: issues,
                        pages, comments, commits and chat. Lific doesn't rewrite them.
                      </p>
                      <div class="flex flex-wrap items-center gap-2">
                        <button
                          class="text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)] px-3 py-1.5 rounded-md
                                 hover:opacity-90 transition-opacity disabled:opacity-40 disabled:cursor-not-allowed"
                          disabled={renaming}
                          onclick={renameIdentifier}
                        >
                          {renaming ? "Changing…" : `Change to ${identAsk.to}`}
                        </button>
                        <button
                          bind:this={identCancel}
                          class="text-body-sm text-[var(--text-muted)] px-2 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
                          disabled={renaming}
                          onclick={cancelIdentifier}
                        >
                          Cancel
                        </button>
                      </div>
                    </div>
                  {:else}
                    <div class="flex flex-wrap items-center gap-2">
                      <input
                        bind:this={identInput}
                        value={newIdent}
                        oninput={(e) => {
                          newIdent = e.currentTarget.value = cleanIdentifier(e.currentTarget.value);
                          identError = "";
                        }}
                        maxlength={IDENTIFIER_MAX}
                        aria-label="New identifier"
                        aria-invalid={identError ? "true" : undefined}
                        aria-describedby={identError ? "identifier-error" : undefined}
                        placeholder={project.identifier}
                        autocomplete="off"
                        spellcheck="false"
                        class="w-[130px] px-2.5 py-1.5 text-body-sm font-mono uppercase rounded-md
                               border border-[var(--border)] bg-[var(--bg)] text-[var(--text)]
                               outline-none focus-visible:ring-2 focus-visible:ring-[var(--error)]"
                        onkeydown={(e) => {
                          if (e.key !== "Enter") return;
                          // Or the same press would answer the question.
                          e.preventDefault();
                          void askIdentifier();
                        }}
                      />
                      <button
                        class="text-body-sm text-[var(--error)] border border-[var(--error)] px-3 py-1.5 rounded-md
                               hover:bg-[var(--error-bg)] transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
                        disabled={!newIdent.trim() || newIdent.trim() === project.identifier}
                        onclick={askIdentifier}
                      >
                        Change identifier
                      </button>
                    </div>
                  {/if}
                  {#if identError}<p id="identifier-error" class="text-caption text-[var(--error)] mt-1.5" role="alert">{identError}</p>{/if}
                </div>
              </div>

              <!-- Archive -->
              <div class="danger-rule px-4 py-4 flex flex-col @xl:flex-row @xl:items-start gap-3 @xl:gap-8">
                <div class="@xl:w-52 shrink-0">
                  <p class="text-body-sm font-medium text-[var(--text)]">Archive project</p>
                  <p class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">
                    Packs the project into one file on the server and removes it from Lific. An instance admin can
                    bring it back from Settings, Instance.
                  </p>
                </div>
                <div class="flex-1 min-w-0">
                  {#if archiveTotal === null}
                    <button
                      class="text-body-sm text-[var(--error)] border border-[var(--error)] px-3 py-1.5 rounded-md hover:bg-[var(--error-bg)] transition-colors"
                      disabled={counting !== null}
                      onclick={() => openWarning("archive")}
                    >
                      {counting === "archive" ? "Counting issues…" : "Archive this project"}
                    </button>
                  {:else}
                    <p class="text-caption text-[var(--text-muted)] mb-2 leading-relaxed">
                      <strong class="font-mono">{project.identifier}</strong> and its <strong>{archiveTotal}</strong> issue{archiveTotal !== 1 ? "s" : ""} outside the trash,
                      pages, plans and attachments disappear for everyone until it is unarchived. The archive also includes the trash.
                      It comes back private, with its
                      members and history. Page revision history, saved views and repository bindings are not kept.
                    </p>
                    <div class="flex flex-wrap items-center gap-2">
                      <button
                        class="text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)] px-3 py-1.5 rounded-md
                               hover:opacity-90 transition-opacity disabled:opacity-40 disabled:cursor-not-allowed"
                        disabled={archiving}
                        onclick={handleArchive}
                      >
                        {archiving ? "Archiving…" : "Archive"}
                      </button>
                      <button class="text-body-sm text-[var(--text-muted)] px-2 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
                              disabled={archiving}
                              onclick={() => { archiveTotal = null; archiveError = ""; }}>
                        Cancel
                      </button>
                    </div>
                  {/if}
                  {#if archiveError}<p class="text-caption text-[var(--error)] mt-1.5" role="alert">{archiveError}</p>{/if}
                </div>
              </div>

              <!-- Delete -->
              <div class="danger-rule px-4 py-4 flex flex-col @xl:flex-row @xl:items-start gap-3 @xl:gap-8">
                <div class="@xl:w-52 shrink-0">
                  <p class="text-body-sm font-medium text-[var(--text)]">Delete project</p>
                  <p class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">
                    Permanently deletes the project and everything in it. There is no undo.
                  </p>
                </div>
                <div class="flex-1 min-w-0">
                  {#if deleteTotal === null}
                    <button
                      class="text-body-sm text-[var(--error)] border border-[var(--error)] px-3 py-1.5 rounded-md hover:bg-[var(--error-bg)] transition-colors"
                      disabled={counting !== null}
                      onclick={() => openWarning("delete")}
                    >
                      {counting === "delete" ? "Counting issues…" : "Delete this project"}
                    </button>
                  {:else}
                    <p class="text-caption text-[var(--text-muted)] mb-2 leading-relaxed">
                      Deletes the entire project, including <strong>{deleteTotal}</strong> issue{deleteTotal !== 1 ? "s" : ""} outside the trash,
                      everything in the trash, modules, labels, folders, pages and plans.
                      Type <strong class="font-mono">{project.identifier}</strong> to confirm.
                    </p>
                    <div class="flex items-center gap-2 flex-wrap">
                      <input
                        bind:value={deleteConfirmText}
                        aria-label="Type the project identifier to confirm"
                        placeholder={project.identifier}
                        class="w-[140px] px-2.5 py-1.5 text-body-sm font-mono rounded-md border border-[var(--error)]
                               bg-[var(--bg)] text-[var(--text)] outline-none focus-visible:ring-2 focus-visible:ring-[var(--error)]"
                      />
                      <button
                        class="text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)] px-3 py-1.5 rounded-md
                               hover:opacity-90 transition-opacity disabled:opacity-40 disabled:cursor-not-allowed"
                        disabled={!deleteReady || deleting}
                        onclick={handleDelete}
                      >
                        {deleting ? "Deleting…" : "Delete permanently"}
                      </button>
                      <button class="text-body-sm text-[var(--text-muted)] px-2 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
                              onclick={() => { deleteTotal = null; deleteConfirmText = ""; deleteError = ""; }}>
                        Cancel
                      </button>
                    </div>
                  {/if}
                  {#if deleteError}<p class="text-caption text-[var(--error)] mt-1.5" role="alert">{deleteError}</p>{/if}
                </div>
              </div>
            </div>
          </section>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .danger {
    border-color: color-mix(in oklab, var(--error) 35%, transparent);
  }
  .danger-rule {
    border-top: 1px solid color-mix(in oklab, var(--error) 18%, transparent);
  }
</style>
