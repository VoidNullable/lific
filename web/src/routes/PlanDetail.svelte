<script lang="ts">
  // LIF-177 — Plan detail, brought up to Issue/Page parity. Uses the shared
  // DocumentDetail shell (editable title, metadata sidebar, Activity timeline,
  // delete kebab, chrome) with the step tree injected as the custom body.
  // Each step now has an expandable markdown description editor.

  import {
    getPlan,
    updatePlan,
    deletePlan,
    addPlanStep,
    updatePlanStep,
    deletePlanStep,
    listPlanActivity,
    type Plan,
    type PlanStep,
    type Activity,
    type Issue,
    type StepDoneEffect,
    type UpdatePlanInput,
    type UpdateStepInput,
  } from "../lib/api";
  import { getContext, onDestroy, tick } from "svelte";
  import { pageTitle, PAGE_TITLE_CONTEXT } from "../lib/pageTitle";
  import DocumentDetail from "../lib/DocumentDetail.svelte";
  import PlanningLinks from "../lib/planning/shared/PlanningLinks.svelte";
  import { linkMenuItems } from "../lib/planning/shared/links";
  import type { PlanningKind } from "../lib/planning/shared/routes";
  import IssuePickerModal from "../lib/IssuePickerModal.svelte";
  import Markdown from "../lib/Markdown.svelte";
  import { ownedName } from "../lib/agentName";
  import { readPlanDrafts, writePlanDrafts, type PlanDrafts } from "../lib/plans/drafts";
  import DeleteStepDialog from "../lib/plans/DeleteStepDialog.svelte";
  import { focusAfterDelete, locateStep, moveWrites, type MoveDirection } from "../lib/plans/steps";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { formatDate } from "../lib/format";
  import { recordRecent } from "../lib/home/recents"; // LIF-237
  import { openPeek } from "../lib/issues/peek.svelte"; // LIF-248
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte"; // LIF-234
  import { openContextMenu, type ContextMenuItem } from "../lib/contextMenuState.svelte";
  import { toast } from "../lib/toast/toast.svelte";
  import { motionReduced } from "../lib/theme";
  import { fly } from "svelte/transition";
  import { expoOut } from "svelte/easing";
  import {
    ArrowDown,
    ArrowUp,
    Check,
    Plus,
    X,
    Trash2,
    ChevronRight,
    ChevronDown,
    ArrowUpRight,
    AlignLeft,
    Ellipsis,
    Link2,
    Pencil,
    Unlink,
  } from "lucide-svelte";

  let {
    navigate,
    projectIdentifier,
    planId,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    planId: number;
  } = $props();

  let plan = $state<Plan | null>(null);

  // Tab title: real plan title once loaded; nothing to clear — App resets the slot on route change.
  const titleCtx = getContext<{ set: (title?: string) => void } | undefined>(PAGE_TITLE_CONTEXT);
  $effect(() => {
    if (!plan) return;
    titleCtx?.set(pageTitle(plan.identifier, plan.title, projectIdentifier));
  });

  // LIF-234: plans are content — step edits, title, and delete are
  // maintainer-gated. A viewer sees the plan read-only.
  const canEdit = $derived(projectRole.canEdit);

  let activity = $state<Activity[]>([]);
  let loading = $state(true);
  let error = $state("");
  let missing = $state(false);
  let notice = $state("");
  let saving = $state(false);
  let savedAt = $state<number | null>(null);

  // Open fields, by what they edit: `title:<step>`, `note:<step>` and
  // `add:<parent>` (ROOT for the plan itself). A field stays open, text and
  // all, until its save lands.
  interface Draft {
    value: string;
    /** The stored text when editing began. */
    base: string;
    saving: boolean;
    error: string;
    focus: boolean;
    /** Someone else's text, found where `base` was expected. */
    conflict: { text: string; who: string } | null;
  }
  const ROOT = -1;
  let drafts = $state<Record<string, Draft>>({});

  // Failed edits that have no field to stay in, shown where they were made:
  // `step:<step>`, `add:<parent>:<n>`, or one of the plan's own fields.
  interface Failure {
    message: string;
    retry: () => void;
    /** Button labels, where Try again and Dismiss don't fit. */
    retryLabel?: string;
    dropLabel?: string;
    /** A new step that hasn't been added. */
    title?: string;
  }
  let failures = $state<Record<string, Failure>>({});

  // Unsaved text outlives the page for this tab. The plan whose text the
  // fields hold; null until restored, so empty fields never overwrite it.
  let draftsFor = $state<number | null>(null);
  let gone = false;
  onDestroy(() => (gone = true));

  $effect(() => {
    if (draftsFor === null) return;
    const fields: PlanDrafts["fields"] = {};
    for (const [key, { value, base }] of Object.entries(drafts)) {
      if (key.startsWith("add:") ? value.trim() : value !== base) fields[key] = { value, base };
    }
    const unsent = Object.entries(failures).flatMap(([spot, { title }]) =>
      title ? [{ parent: Number(spot.split(":")[1]), title }] : []);
    writePlanDrafts(draftsFor, { fields, unsent });
  });

  function restoreDrafts(id: number) {
    const stored = readPlanDrafts(id);
    for (const [key, draft] of Object.entries(stored.fields)) {
      openDraft(key, draft.value, false, draft.base);
      if (key.startsWith("note:")) expand(Number(key.slice(5)));
    }
    for (const { parent, title } of stored.unsent) {
      if (!drafts[`add:${parent}`]) openDraft(`add:${parent}`, "", false);
      failAdd(parent, title, `“${title}” wasn't added.`);
    }
    draftsFor = id;
  }

  // Text whose step someone else deleted: shown until it is discarded.
  const strayDrafts = $derived(
    Object.entries(drafts).filter(([key, { value, base }]) => {
      const id = Number(key.split(":")[1]);
      return id !== ROOT && value.trim() && value !== base && plan && !locateStep(plan.steps, id);
    }),
  );

  // Inline UI state.
  let collapsed = $state<Set<number>>(new Set());
  let statusOpen = $state(false);
  let statusEl = $state<HTMLButtonElement | null>(null);
  let anchorEl = $state<HTMLElement | null>(null);

  // Issue-picker modal (LIF-202): replaces the old window.prompt flow for
  // both anchoring a plan and linking a step to an issue.
  let pickerOpen = $state(false);
  // What the next selection should do — "anchor" mutates the plan, while a
  // step id links that step.
  let pickerTarget = $state<{ kind: "anchor" } | { kind: "step"; stepId: number } | null>(null);
  let pickerTitle = $state("Link an issue");
  let pickerCurrent = $state<string | null>(null);
  let pickerAllowClear = $state(false);

  const STATUSES = ["active", "done", "archived"];

  $effect(() => {
    const id = planId;
    load(id);
  });

  $effect(() =>
    startAutoRefresh({
      refresh: reload,
      isBusy: () =>
        writing > 0 ||
        statusOpen ||
        pickerOpen ||
        // A row moved by a refresh would blur the field being typed in.
        !!document.activeElement?.closest("[data-draft]"),
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (event.type.startsWith("project.") &&
          typeof event.project_id === "number" &&
          event.project_id === plan?.project_id),
    }),
  );

  let loadRequest = 0;
  async function load(id: number) {
    const request = ++loadRequest;
    loading = true;
    error = "";
    draftsFor = null;
    drafts = {};
    failures = {};
    deletingId = null;
    const res = await getPlan(id);
    if (request !== loadRequest) return;
    if (!res.ok) {
      error = res.error;
      missing = res.status === 404 || res.status === 403;
      loading = false;
      return;
    }
    plan = res.data;
    restoreDrafts(id);
    loadProjectRole(plan.project_id); // LIF-234
    recordRecent({ type: "plan", routeId: String(plan.id), identifier: plan.identifier, title: plan.title, project: projectIdentifier }); // LIF-237
    const act = await listPlanActivity(id);
    if (request !== loadRequest) return;
    if (act.ok) activity = act.data.items;
    loading = false;
  }

  async function reload() {
    if (!plan) return;
    const id = plan.id;
    const read = revision;
    void refreshActivity();
    const p = await getPlan(id);
    // A read that overlapped a write may predate it.
    if (p.ok && plan?.id === id && read === revision && writing === 0) plan = p.data;
  }

  let activityRequest = 0;
  async function refreshActivity() {
    if (!plan) return;
    const id = plan.id;
    const request = ++activityRequest;
    const a = await listPlanActivity(id);
    if (a.ok && request === activityRequest && plan?.id === id) activity = a.data.items;
  }

  // ── Writes ──
  // Every write answers with the whole plan, so two in flight could land in
  // the wrong order and put an old tree back. They go one at a time, and each
  // is built from the plan the one before it left.

  type Sent = { ok: true; plan: Plan; effect?: StepDoneEffect } | { ok: false; error: string; plan?: Plan };
  let queue: Promise<unknown> = Promise.resolve();
  let writing = $state(0);
  let revision = 0;

  function write(send: (current: Plan) => Promise<Sent>): Promise<Sent> {
    const from = plan!;
    writing += 1;
    const sent = queue.then(async () => {
      const res = await send(plan?.id === from.id ? plan : from);
      revision += 1;
      if (res.plan && plan?.id === from.id) plan = res.plan;
      if (res.ok) void refreshActivity();
      return res;
    }).finally(() => (writing -= 1));
    queue = sent.catch(() => {});
    return sent;
  }

  /** A write with no field of its own. On failure the plan stays as it was
   *  and the message appears at `spot` with a way to try again. */
  async function attempt(spot: string, what: string, send: (current: Plan) => Promise<Sent>): Promise<Sent> {
    const from = plan?.id;
    delete failures[spot];
    const res = await write(send);
    if (!res.ok && plan?.id === from) {
      failures[spot] = { message: `Couldn't ${what}. ${res.error}`, retry: () => void attempt(spot, what, send) };
    }
    return res;
  }

  async function sendPlan(id: number, input: UpdatePlanInput): Promise<Sent> {
    const res = await updatePlan(id, input);
    return res.ok ? { ok: true, plan: res.data } : res;
  }

  async function sendStep(planId: number, stepId: number, input: UpdateStepInput): Promise<Sent> {
    const res = await updatePlanStep(planId, stepId, input);
    return res.ok ? { ok: true, plan: res.data.plan, effect: res.data.effect } : res;
  }

  function flash(msg: string) {
    notice = msg;
    if (msg) setTimeout(() => (notice = ""), 4000);
  }

  function markSaved() {
    savedAt = Date.now();
  }

  // ── Plan-level ──

  async function saveTitle(next: string, opened: string) {
    if (!plan || next === plan.title) return;
    const id = plan.id;
    let theirs: string | undefined;
    saving = true;
    const res = await attempt("title", "rename the plan", async (p) => {
      const now = await getPlan(p.id);
      if (!now.ok) return now;
      theirs = changedText(now.data.title, opened, next);
      return theirs === undefined ? sendPlan(p.id, { title: next }) : { ok: false, error: "", plan: now.data };
    });
    saving = false;
    if (res.ok) { markSaved(); return; }
    if (theirs === undefined) return;
    const current = theirs;
    delete failures.title;
    const who = await changedBy(id, "plan", id, "title");
    if (plan?.id !== id) return;
    failures.title = {
      message: `${who} changed the title to “${current}”. Yours is “${next}”.`,
      retry: () => void saveTitle(next, current),
      retryLabel: "Save mine",
      dropLabel: "Keep theirs",
    };
  }

  /** The stored text, when it is neither what the editor started from nor
   *  what they are saving. The API saves whatever it is sent, so each text
   *  save reads the plan first. */
  function changedText(stored: string, base: string, mine: string): string | undefined {
    return stored !== base && stored !== mine ? stored : undefined;
  }

  async function changedBy(planId: number, type: "plan" | "plan_step", id: number, field: string): Promise<string> {
    const res = await listPlanActivity(planId);
    const change = res.ok && res.data.items.find((a) => a.entity_type === type && a.entity_id === id && a.field === field);
    const name = change && (change.actor_display_name || change.actor_username);
    return name ? ownedName(name, change.actor_owner_username) : "Someone";
  }

  async function setStatus(status: string) {
    statusOpen = false;
    if (!plan || status === plan.status) return;
    statusEl?.focus();
    await attempt("status", "change the status", (p) => sendPlan(p.id, { status }));
  }

  function setAnchor() {
    if (!plan) return;
    pickerTarget = { kind: "anchor" };
    pickerTitle = "Set anchor issue";
    pickerCurrent = plan.anchor_identifier ?? null;
    pickerAllowClear = true;
    pickerOpen = true;
  }

  async function applyAnchor(issueId: number | null) {
    if (!plan) return;
    await attempt("anchor", "change the anchor issue", (p) => sendPlan(p.id, { issue_id: issueId }));
    await tick();
    if (document.activeElement === document.body) anchorEl?.querySelector<HTMLElement>("button:last-of-type")?.focus();
  }

  async function removePlan(): Promise<boolean> {
    if (!plan) return false;
    const res = await deletePlan(plan.id);
    if (res.ok) { navigate(`/${projectIdentifier}/plans`); return true; }
    toast(`Couldn't delete ${plan.identifier}. ${res.error}`, { kind: "error" });
    return false;
  }

  // ── Step-level ──

  function stepTitleEl(id: number): HTMLElement | null {
    return document.querySelector<HTMLElement>(id === ROOT ? ".step-add" : `[data-step-title="${id}"]`);
  }

  /** Put focus back on a step after the control that had it went away. A
   *  reader who has already moved on keeps their place. */
  async function restoreFocus(id: number, el: HTMLElement | null = null) {
    await tick();
    const active = document.activeElement;
    if (active && active !== document.body && active !== el) return;
    const target = el?.isConnected ? el : stepTitleEl(id);
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "nearest" });
  }

  function toggleDone(step: PlanStep) {
    return attempt(`step:${step.id}`, step.done ? "uncheck the step" : "check off the step", async (p) => {
      // Read when its turn comes: a second click undoes the first.
      const done = locateStep(p.steps, step.id)?.step.done ?? step.done;
      const res = await sendStep(p.id, step.id, { done: !done });
      if (res.ok && res.effect?.issue_status_changed && res.effect.issue_identifier) {
        flash(`${res.effect.issue_identifier} marked done`);
      }
      return res;
    });
  }

  async function moveStep(step: PlanStep, direction: MoveDirection) {
    const active = document.activeElement;
    const from = active instanceof HTMLElement && active.closest(".step-row") ? active : stepTitleEl(step.id);
    const res = await attempt(`step:${step.id}`, `move the step ${direction}`, async (p) => {
      let latest: Sent = { ok: true, plan: p };
      for (const { id, position } of moveWrites(p.steps, step.id, direction)) {
        const next = await sendStep(p.id, id, { move_position: position });
        if (!next.ok) return { ...next, plan: latest.plan };
        latest = next;
      }
      return latest;
    });
    // Reordering takes the row out of the page for a moment, which drops focus.
    if (res.ok) await restoreFocus(step.id, from);
  }

  const draftField = (key: string) => document.querySelector<HTMLElement>(`[data-draft="${key}"]`);

  function openDraft(key: string, value: string, focus = true, base = value) {
    // Already open, from the menu a second time: keep what is typed.
    if (drafts[key]) { draftField(key)?.focus(); return; }
    drafts[key] = { value, base, saving: false, error: "", focus, conflict: null };
  }

  /** Esc, Discard, or a save that landed. */
  function closeDraft(key: string, stepId: number, refocus = true) {
    delete drafts[key];
    if (refocus) void restoreFocus(stepId);
  }

  // ── Adding ──

  function startAdd(parent: number) {
    if (parent !== ROOT) expand(parent);
    openDraft(`add:${parent}`, "");
  }

  /** Titles that failed while the next one was already being typed. */
  const unsentUnder = (parent: number) =>
    Object.entries(failures).filter(([spot]) => spot.startsWith(`add:${parent}:`));

  function discardAdd(parent: number) {
    for (const [spot] of unsentUnder(parent)) delete failures[spot];
    closeDraft(`add:${parent}`, parent);
  }

  /** Enter saves and leaves the field empty for the next step. */
  function submitAdd(parent: number) {
    const draft = drafts[`add:${parent}`];
    if (!draft) return;
    const title = draft.value.trim();
    if (!title) { if (!unsentUnder(parent).length) closeDraft(`add:${parent}`, parent); return; }
    draft.value = "";
    draft.error = "";
    void addStep(parent, title);
  }

  function blurAdd(e: FocusEvent, parent: number) {
    // Switching windows blurs the field without moving focus off it.
    const field = e.currentTarget;
    if (document.activeElement === field) return;
    const here = location.hash;
    afterPress(() => {
      // Following a link keeps a half-typed step instead of adding it.
      if (gone || location.hash !== here) return;
      // The press was on this field's own Try again, which hands focus back.
      if (document.activeElement === field) return;
      const draft = drafts[`add:${parent}`];
      if (!draft || (draft.error && draft.value.trim())) return;
      const title = draft.value.trim();
      if (unsentUnder(parent).length) draft.value = "";
      else closeDraft(`add:${parent}`, parent, false);
      if (title) void addStep(parent, title);
    });
  }

  let unsent = 0;
  async function addStep(parent: number, title: string) {
    const from = plan?.id;
    const res = await write(async (p): Promise<Sent> => {
      const sent = await addPlanStep(p.id, { parent_step_id: parent === ROOT ? undefined : parent, title });
      return sent.ok ? { ok: true, plan: sent.data } : sent;
    });
    const key = `add:${parent}`;
    if (gone || plan?.id !== from) {
      if (res.ok || from === undefined) return;
      const stored = readPlanDrafts(from);
      stored.unsent.push({ parent, title });
      writePlanDrafts(from, stored);
      return;
    }
    if (res.ok) {
      await tick();
      const field = draftField(key);
      if (field === document.activeElement) field?.scrollIntoView({ block: "nearest" });
      return;
    }
    // The title goes back in the field, unless the next one is already there.
    if (!drafts[key]) openDraft(key, "", false);
    if (!drafts[key].value.trim()) {
      drafts[key].value = title;
      drafts[key].error = `Couldn't add the step. ${res.error}`;
      return;
    }
    failAdd(parent, title, `Couldn't add “${title}”. ${res.error}`);
  }

  function failAdd(parent: number, title: string, message: string) {
    const spot = `add:${parent}:${++unsent}`;
    failures[spot] = { message, title, retry: () => { delete failures[spot]; void addStep(parent, title); } };
  }

  // Closing a field on blur moves the rows below it. Wait for the press that
  // caused the blur to finish, or its click misses what it was aimed at.
  // Mouse events, because a tap sends them after its pointer events are over.
  let pressing = false;
  function afterPress(run: () => void) {
    if (!pressing) { run(); return; }
    window.addEventListener("mouseup", () => setTimeout(run), { once: true });
  }

  // ── Renaming and notes ──

  function startEditTitle(step: PlanStep) {
    openDraft(`title:${step.id}`, step.title);
  }

  async function commitEditTitle(id: number, blurred = false) {
    const key = `title:${id}`;
    const draft = drafts[key];
    if (!plan || !draft || draft.saving || (blurred && (draft.error || draft.conflict))) return;
    const title = draft.value.trim();
    if (!title || title === draft.base || title === locateStep(plan.steps, id)?.step.title) { closeDraft(key, id, !blurred); return; }
    await saveDraft(key, id, "title", title, !blurred);
  }

  function startEditDesc(step: PlanStep) {
    expand(step.id);
    openDraft(`note:${step.id}`, step.description);
  }

  async function commitEditDesc(id: number) {
    const key = `note:${id}`;
    const draft = drafts[key];
    if (!plan || !draft || draft.saving) return;
    if (draft.value === draft.base || draft.value === locateStep(plan.steps, id)?.step.description) { closeDraft(key, id); return; }
    await saveDraft(key, id, "description", draft.value, true);
  }

  async function saveDraft(key: string, id: number, field: "title" | "description", value: string, refocus: boolean) {
    const draft = drafts[key];
    const planId = plan!.id;
    let theirs: string | undefined;
    draft.saving = true;
    draft.error = "";
    const res = await write(async (p) => {
      const now = await getPlan(p.id);
      if (!now.ok) return now;
      const stored = locateStep(now.data.steps, id)?.step[field];
      if (stored === undefined) return { ok: false, error: "Someone deleted this step.", plan: now.data };
      theirs = changedText(stored, draft.base, value);
      return theirs === undefined ? sendStep(p.id, id, { [field]: value }) : { ok: false, error: "", plan: now.data };
    });
    if (gone || drafts[key] !== draft) {
      // Left while it was saving: what landed is no longer a draft.
      const stored = readPlanDrafts(planId);
      if (res.ok && stored.fields[key]?.value === draft.value) {
        delete stored.fields[key];
        writePlanDrafts(planId, stored);
      }
      return;
    }
    if (res.ok) { draft.saving = false; closeDraft(key, id, refocus); return; }
    if (theirs !== undefined) draft.conflict = { text: theirs, who: await changedBy(planId, "plan_step", id, field) };
    else draft.error = `Couldn't ${field === "title" ? "rename the step" : "save the details"}. ${res.error}`;
    draft.saving = false;
    await tick();
    if (refocus && document.activeElement === document.body) draftField(key)?.focus();
  }

  /** Save over the other person's text, now that it has been seen. */
  function keepMine(key: string, save: () => Promise<void>) {
    const draft = drafts[key];
    if (!draft?.conflict) return;
    draft.base = draft.conflict.text;
    draft.conflict = null;
    draftField(key)?.focus();
    void save();
  }

  // ── Deleting ──
  // Every delete action opens the confirmation; only confirming sends one.
  // The step is looked up live, so the count it shows follows a refresh and
  // the dialog closes if someone else deletes the step first.
  let deletingId = $state<number | null>(null);
  let deleteBusy = $state(false);
  let deleteError = $state("");
  let deleteOpener: HTMLElement | null = null;
  const deletingStep = $derived(
    plan && deletingId !== null ? (locateStep(plan.steps, deletingId)?.step ?? null) : null,
  );

  function askRemoveStep(step: PlanStep) {
    const active = document.activeElement;
    deleteOpener = active instanceof HTMLElement && active.closest(".step-row") ? active : stepTitleEl(step.id);
    deleteError = "";
    deletingId = step.id;
  }

  // Someone else deleted it while the question was open.
  let deleteNext: number | null = null;
  let deleteTitle = "";
  $effect(() => {
    if (!plan || deletingId === null || deleteBusy) return;
    if (deletingStep) {
      deleteNext = focusAfterDelete(plan.steps, deletingId);
      deleteTitle = deletingStep.title;
      return;
    }
    const next = deleteNext !== null && locateStep(plan.steps, deleteNext) ? deleteNext : ROOT;
    deletingId = null;
    toast(`Someone already deleted “${deleteTitle}”.`);
    void restoreFocus(next);
  });

  async function cancelRemoveStep() {
    deletingId = null;
    await tick();
    deleteOpener?.focus({ preventScroll: true });
  }

  async function removeStep() {
    if (!plan || deletingId === null || deleteBusy) return;
    const id = deletingId;
    let next: number | null = null;
    deleteBusy = true;
    deleteError = "";
    const res = await write(async (p): Promise<Sent> => {
      next = focusAfterDelete(p.steps, id);
      const sent = await deletePlanStep(p.id, id);
      return sent.ok ? { ok: true, plan: sent.data } : sent;
    });
    deleteBusy = false;
    if (deletingId !== id) return;
    if (!res.ok) { deleteError = res.error; return; }
    deletingId = null;
    await tick();
    stepTitleEl(next ?? ROOT)?.focus({ preventScroll: true });
  }

  // ── Linking ──

  async function detachIssue(step: PlanStep) {
    await attempt(`step:${step.id}`, `unlink ${step.issue_identifier ?? "the issue"}`, (p) =>
      sendStep(p.id, step.id, { issue_id: null }));
    // Link and Unlink are different buttons, so the pressed one is gone.
    void restoreFocus(step.id);
  }
  function attachIssue(step: PlanStep) {
    if (!plan) return;
    // The picker gives focus back to whatever has it now.
    if (!document.activeElement?.closest(".step-row")) stepTitleEl(step.id)?.focus({ preventScroll: true });
    pickerTarget = { kind: "step", stepId: step.id };
    pickerTitle = "Link an issue to this step";
    pickerCurrent = step.issue_identifier ?? null;
    pickerAllowClear = false;
    pickerOpen = true;
  }

  async function linkStepIssue(stepId: number, issue: Issue) {
    await attempt(`step:${stepId}`, `link ${issue.identifier}`, (p) =>
      sendStep(p.id, stepId, { issue_id: issue.id }));
    void restoreFocus(stepId);
  }

  // Dispatch a picker selection to whichever target opened it.
  function onPickerSelect(issue: Issue) {
    const t = pickerTarget;
    pickerTarget = null;
    if (!t) return;
    if (t.kind === "anchor") void applyAnchor(issue.id);
    else void linkStepIssue(t.stepId, issue);
  }

  function onPickerClear() {
    const t = pickerTarget;
    pickerTarget = null;
    if (t?.kind === "anchor") void applyAnchor(null);
  }

  // ── Expand/collapse ──

  function isExpanded(step: PlanStep): boolean {
    // Steps with content/children default open; user can collapse.
    if (collapsed.has(step.id)) return false;
    return true;
  }
  function toggleExpand(id: number) {
    const next = new Set(collapsed);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    collapsed = next;
  }
  function expand(id: number) {
    if (collapsed.has(id)) {
      const next = new Set(collapsed);
      next.delete(id);
      collapsed = next;
    }
  }

  function provenance(step: PlanStep): { text: string; tone: string } | null {
    if (!step.issue_identifier) return null;
    if (step.done && step.issue_status === "done") return { text: `via ${step.issue_identifier}`, tone: "muted" };
    if (!step.done && step.reopened_via_issue_at) return { text: `reopened — ${step.issue_identifier} reopened`, tone: "warn" };
    return { text: `${step.issue_identifier}: ${step.issue_status ?? "?"}`, tone: "link" };
  }

  // LIF-248: shared by the provenance chip and the anchor-issue chip below —
  // shift-click peeks instead of navigating, mirroring IssueDetail's
  // relation chips and Markdown.svelte's identifier links.
  function openIssueChip(e: MouseEvent, identifier: string) {
    if (e.shiftKey) {
      e.preventDefault();
      openPeek(identifier);
      return;
    }
    navigate(`/${projectIdentifier}/issues/${identifier}`);
  }

  // Every step action in one menu: the "…" button on phones and narrow
  // columns, and a right-click anywhere on a step row. It also carries the
  // actions that otherwise need a mouse (rename is a double-click).
  function stepMenuItems(step: PlanStep): ContextMenuItem[] {
    const hasBody = step.description.trim().length > 0;
    const spot = plan ? locateStep(plan.steps, step.id) : null;
    return [
      { label: "Rename", icon: Pencil, action: () => startEditTitle(step) },
      { label: hasBody ? "Edit details" : "Add details", icon: AlignLeft, action: () => startEditDesc(step) },
      { label: "Add sub-step", icon: Plus, action: () => startAdd(step.id) },
      { label: "Move up", icon: ArrowUp, disabled: !spot || spot.index === 0, action: () => void moveStep(step, "up") },
      { label: "Move down", icon: ArrowDown, disabled: !spot || spot.index === spot.siblings.length - 1, action: () => void moveStep(step, "down") },
      step.issue_identifier
        ? { label: `Unlink ${step.issue_identifier}`, icon: Unlink, action: () => void detachIssue(step) }
        : { label: "Link an issue…", icon: Link2, action: () => attachIssue(step) },
      { label: "Delete step…", icon: Trash2, action: () => askRemoveStep(step) },
    ];
  }

  function openStepMenu(e: MouseEvent, step: PlanStep) {
    if (!canEdit) return;
    // Text fields keep the browser's own menu (spellcheck, paste).
    if (e.target instanceof HTMLElement && e.target.closest("input, textarea, a")) return;
    e.preventDefault();
    e.stopPropagation();
    const trigger = e.currentTarget instanceof HTMLElement && e.type === "click" ? e.currentTarget : null;
    const r = trigger?.getBoundingClientRect();
    openContextMenu(r ? r.right : e.clientX, r ? r.bottom + 4 : e.clientY, stepMenuItems(step), trigger);
  }

  // Esc cancels the field and must not also reach DocumentDetail's
  // "Esc goes back to the list" shortcut once the field is gone.
  function escape(e: KeyboardEvent, cancel: () => void) {
    e.preventDefault();
    cancel();
  }

  // Svelte's `autofocus` only fires when nothing else has focus, but these
  // fields open from a focused button or the row menu, which hands focus
  // back to its trigger first. Take focus once the field is in the page.
  function focusField(node: HTMLInputElement | HTMLTextAreaElement, wanted: boolean) {
    if (!wanted) return;
    queueMicrotask(() => {
      if (!node.isConnected) return;
      node.focus({ preventScroll: true });
      node.scrollIntoView({ block: "nearest" });
      if (node instanceof HTMLTextAreaElement) node.setSelectionRange(node.value.length, node.value.length);
    });
  }

  // Revealed content settles in from just above; nothing animates on the way
  // out, so a collapse never delays the next click.
  function reveal(node: Element, still = false) {
    return fly(node, { y: -4, duration: still || motionReduced() ? 0 : 160, easing: expoOut });
  }

  let progress = $derived(plan && plan.step_count > 0 ? plan.done_count / plan.step_count : 0);

  // 4.0: which Feature or Milestone picker the "…" menu opened.
  let planningPicking = $state<PlanningKind | null>(null);
</script>

<DocumentDetail
  {navigate}
  {loading}
  {error}
  {missing}
  deleteNounLabel="plan"
  onRetry={() => load(planId)}
  identifier={plan && plan.id === planId ? plan.identifier : ""}
  backRoute={`/${projectIdentifier}/plans`}
  backLabel="Plans"
  breadcrumbSegments={[
    { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true, copy: projectIdentifier },
    { label: "Plans", href: `#/${projectIdentifier}/plans` },
    // The trail ends in the identifier, not the title, matching issues and
    // pages: the title already reads as the heading directly below, while the
    // identifier had nowhere else to surface. `copy` stays unset until the
    // plan loads so nobody copies the `PLAN-3` placeholder.
    { label: plan && plan.id === planId ? plan.identifier : "Plan", mono: true, copy: plan && plan.id === planId ? plan.identifier : undefined },
  ]}
  editable={canEdit}
  title={plan?.title ?? ""}
  titleSize="md"
  onSaveTitle={saveTitle}
  body=""
  {saving}
  {savedAt}
  deleteNoun="plan"
  deleteLabel={plan?.identifier ?? ""}
  onDelete={removePlan}
  menuItems={linkMenuItems((kind) => (planningPicking = kind))}
  {activity}
  {bodyContent}
  {belowTitle}
  {sidebar}
  layout="two-column"
/>

{#if plan}
  <IssuePickerModal
    bind:open={pickerOpen}
    projectId={plan.project_id}
    {projectIdentifier}
    title={pickerTitle}
    currentIdentifier={pickerCurrent}
    allowClear={pickerAllowClear}
    onSelect={onPickerSelect}
    onClear={onPickerClear}
  />
{/if}

{#if deletingStep}
  <DeleteStepDialog
    step={deletingStep}
    busy={deleteBusy}
    error={deleteError}
    onConfirm={removeStep}
    onCancel={cancelRemoveStep}
  />
{/if}

{#snippet bodyContent()}
  {#if plan}
    {#if notice}
      <div class="mb-3 text-body-sm text-[var(--accent)] bg-[var(--accent-subtle)] rounded-md px-3 py-1.5">
        {notice}
      </div>
    {/if}

    <div class="step-tree mt-2">
      <div role="list" aria-label="Steps">
        {#each plan.steps as step (step.id)}
          {@render stepNode(step, 0)}
        {/each}
      </div>

      {#if plan.steps.length === 0}
        <p class="py-2 text-body-sm text-[var(--text-muted)]">
          {canEdit ? "No steps yet. Add the first one, then nest sub-steps under it." : "No steps yet."}
        </p>
      {/if}

      {#if canEdit}
        {#each strayDrafts as [key, draft] (key)}
          <div class="py-2">
            <p class="m-0 text-body-sm text-[var(--error)]" role="alert">Someone deleted the step you wrote this for.</p>
            <div class="step-text mt-1.5">{draft.value}</div>
            <button class="step-cancel mt-1.5" onclick={() => closeDraft(key, ROOT)}>Discard</button>
          </div>
        {/each}
        {#if drafts[`add:${ROOT}`]}
          {@render addField(ROOT, drafts[`add:${ROOT}`])}
        {:else}
          <button class="step-add text-body-sm" onclick={() => startAdd(ROOT)}>
            <span class="step-gutter" aria-hidden="true"></span>
            <span class="step-gutter" aria-hidden="true"><Plus size={14} /></span>
            Add step
          </button>
        {/if}
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet belowTitle(openDetails: () => void, docked: boolean)}
  {#if failures.title}
    <div class="mb-4 -mt-2">{@render planProblem("title")}</div>
  {/if}
  {#if plan && !docked}
    <!-- When the details are a drawer, this strip says what it holds. -->
    <button type="button" class="plan-strip" aria-label="Open plan details" onclick={openDetails}>
      <span class="size-2 rounded-full shrink-0 {plan.status === 'active' ? 'bg-[var(--accent)]' : plan.status === 'done' ? 'bg-[var(--success)]' : 'bg-[var(--text-faint)]'}"></span>
      <span class="capitalize">{plan.status}</span>
      <span class="plan-strip-bar" aria-hidden="true"><span style="width: {progress * 100}%"></span></span>
      <span class="tabular-nums">{plan.done_count}/{plan.step_count}</span>
      {#if plan.anchor_identifier}<span class="font-mono text-[var(--text-faint)]">{plan.anchor_identifier}</span>{/if}
    </button>
  {/if}
{/snippet}

<!-- One "couldn't save" line, wherever the edit was made. -->
{#snippet problem(message: string, onRetry: () => void, dropLabel: string, onDrop: () => void, retryLabel = "Try again")}
  <div class="step-problem">
    <span role="alert">{message}</span>
    <span class="step-problem-actions">
      <button type="button" onclick={onRetry}>{retryLabel}</button>
      <button type="button" onclick={onDrop}>{dropLabel}</button>
    </span>
  </div>
{/snippet}

{#snippet addField(parent: number, draft: Draft)}
  {@const noun = parent === ROOT ? "step" : "sub-step"}
  <div role={parent === ROOT ? undefined : "listitem"} class={parent === ROOT ? "step-new-root" : ""} in:reveal={parent === ROOT}>
    {#each unsentUnder(parent) as [spot, failure] (spot)}
      <div class="step-new-problem">
        {@render problem(
          failure.message,
          () => { draftField(`add:${parent}`)?.focus(); failure.retry(); },
          "Discard",
          () => { draftField(`add:${parent}`)?.focus(); delete failures[spot]; },
        )}
      </div>
    {/each}
    <div class="step-row step-new">
      <span class="step-gutter" aria-hidden="true"></span>
      <span class="step-gutter" aria-hidden="true"><Plus size={14} /></span>
      <input
        class="step-input text-body"
        placeholder={parent === ROOT ? "Step title…" : "Sub-step title…"}
        aria-label="New {noun} title"
        aria-invalid={draft.error ? "true" : undefined}
        enterkeyhint="done"
        data-draft={`add:${parent}`}
        bind:value={draft.value}
        use:focusField={draft.focus}
        onkeydown={(e) => {
          if (e.isComposing) return;
          // Prevented, or the key goes on to press the button that takes focus.
          if (e.key === "Enter") { e.preventDefault(); submitAdd(parent); }
          if (e.key === "Escape") escape(e, () => discardAdd(parent));
        }}
        onblur={(e) => blurAdd(e, parent)}
      />
    </div>
    {#if draft.error}
      <div class="step-new-problem">
        {@render problem(draft.error, () => { draftField(`add:${parent}`)?.focus(); submitAdd(parent); }, "Discard", () => closeDraft(`add:${parent}`, parent))}
      </div>
    {/if}
  </div>
{/snippet}

{#snippet planProblem(spot: string)}
  {#if failures[spot]}
    {@render problem(failures[spot].message, failures[spot].retry, failures[spot].dropLabel ?? "Dismiss", () => delete failures[spot], failures[spot].retryLabel)}
  {/if}
{/snippet}

{#snippet stepNode(step: PlanStep, depth: number)}
  {@const prov = provenance(step)}
  {@const expanded = isExpanded(step)}
  {@const hasBody = step.description.trim().length > 0}
  {@const hasChildren = step.children.length > 0}
  {@const titleDraft = canEdit ? drafts[`title:${step.id}`] : undefined}
  {@const noteDraft = canEdit ? drafts[`note:${step.id}`] : undefined}
  {@const addDraft = canEdit ? drafts[`add:${step.id}`] : undefined}
  {@const failure = failures[`step:${step.id}`]}
  <div class="plan-step" role="listitem">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="step-row" oncontextmenu={(e) => openStepMenu(e, step)}>
      {#if hasChildren || hasBody}
        <button
          class="step-gutter step-caret"
          onclick={() => toggleExpand(step.id)}
          title={expanded ? "Collapse" : "Expand"}
          aria-expanded={expanded}
          aria-label="{expanded ? 'Collapse' : 'Expand'} {step.title}"
        >
          {#if expanded}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
        </button>
      {:else}
        <span class="step-gutter" aria-hidden="true"></span>
      {/if}

      <!-- checkbox (LIF-234: static for viewers — done state still shows) -->
      <button
        class="step-gutter step-check {canEdit ? '' : 'cursor-default'}"
        onclick={() => { if (canEdit) toggleDone(step); }}
        title={canEdit ? (step.done ? "Mark not done" : "Mark done") : (step.done ? "Done" : "Not done")}
        aria-pressed={step.done}
        aria-label="{step.done ? 'Done' : 'Not done'}: {step.title}"
      >
        <span class="step-box {step.done ? 'step-box-done' : ''}">
          {#if step.done}<Check size={11} />{/if}
        </span>
      </button>

      <div class="step-main">
        <div class="step-line {canEdit ? 'step-line-editable' : ''}">
          <div class="step-heading">
            <!-- The title keeps its place, unseen, under the field: a wrapped
                 title or a chip would otherwise move the rows below. -->
            <button
              class="step-title text-body {step.done ? 'step-title-done' : ''} {canEdit ? '' : 'cursor-default'} {titleDraft ? 'invisible' : ''}"
              data-step-title={step.id}
              ondblclick={() => { if (canEdit) startEditTitle(step); }}
              onkeydown={(e) => { if (canEdit && e.key === "F2") { e.preventDefault(); startEditTitle(step); } }}
              title={canEdit ? "Double-click to rename" : undefined}
            >
              {step.title}
            </button>
            {#if titleDraft}
              <input
                class="step-input step-rename text-body"
                aria-label="Step title"
                data-draft={`title:${step.id}`}
                aria-invalid={titleDraft.error ? "true" : undefined}
                bind:value={titleDraft.value}
                readonly={titleDraft.saving}
                use:focusField={titleDraft.focus}
                onkeydown={(e) => {
                  if (e.isComposing) return;
                  if (e.key === "Enter") { e.preventDefault(); void commitEditTitle(step.id); }
                  if (e.key === "Escape") escape(e, () => closeDraft(`title:${step.id}`, step.id));
                }}
                onblur={() => commitEditTitle(step.id, true)}
              />
            {/if}

            {#if prov}
              <button
                class="step-chip text-micro {titleDraft ? 'invisible' : ''} {prov.tone === 'warn'
                  ? 'text-[var(--warn-text)] bg-[color-mix(in_srgb,var(--warn)_14%,transparent)]'
                  : prov.tone === 'muted'
                    ? 'text-[var(--text-faint)] bg-[var(--bg-subtle)]'
                    : 'text-[var(--accent)] bg-[var(--accent-subtle)]'}"
                title="Shift-click to preview"
                onclick={(e) => step.issue_identifier && openIssueChip(e, step.issue_identifier)}
              >
                <span class="truncate">{prov.text}</span><ArrowUpRight size={10} class="shrink-0" />
              </button>
            {/if}
          </div>

          <!-- row actions (LIF-234: hidden for viewers) -->
          {#if canEdit}
            <!-- Wide column with a mouse: revealed over the line end on hover
                 or keyboard focus. Phones and narrow columns: one "…" menu. -->
            <div class="step-actions {titleDraft ? 'invisible' : ''}">
              {#if !hasBody}
                <button class="step-action" title="Add details" onclick={() => startEditDesc(step)}><AlignLeft size={13} /></button>
              {/if}
              {#if step.issue_identifier}
                <button class="step-action" title="Detach issue" onclick={() => detachIssue(step)}><Unlink size={13} /></button>
              {:else}
                <button class="step-action" title="Link an issue" onclick={() => attachIssue(step)}><Link2 size={13} /></button>
              {/if}
              <button class="step-action" title="Add sub-step" onclick={() => startAdd(step.id)}><Plus size={13} /></button>
              <button class="step-action step-action-danger" title="Delete step…" onclick={() => askRemoveStep(step)}><X size={13} /></button>
              <button class="step-action" title="More step actions" aria-haspopup="menu" onclick={(e) => openStepMenu(e, step)}><Ellipsis size={13} /></button>
            </div>
            <button
              class="step-more {titleDraft ? 'invisible' : ''}"
              title="Step actions"
              aria-label="Actions for {step.title}"
              aria-haspopup="menu"
              onclick={(e) => openStepMenu(e, step)}
            >
              <Ellipsis size={15} />
            </button>
          {/if}
        </div>

        {#if titleDraft?.conflict}
          {@render problem(
            `${titleDraft.conflict.who} changed this title to “${titleDraft.conflict.text}”.`,
            () => keepMine(`title:${step.id}`, () => commitEditTitle(step.id)),
            "Keep theirs",
            () => closeDraft(`title:${step.id}`, step.id),
            "Save mine",
          )}
        {:else if titleDraft?.error}
          {@render problem(titleDraft.error, () => { draftField(`title:${step.id}`)?.focus(); void commitEditTitle(step.id); }, "Discard", () => closeDraft(`title:${step.id}`, step.id))}
        {/if}
        {#if failure}
          {@render problem(
            failure.message,
            () => { stepTitleEl(step.id)?.focus({ preventScroll: true }); failure.retry(); },
            "Dismiss",
            () => { delete failures[`step:${step.id}`]; void restoreFocus(step.id); },
          )}
        {/if}

        {#if expanded && (hasBody || noteDraft)}
          <!-- description body -->
          <div class="mt-1 mb-1" in:reveal>
            {#if !canEdit}
              <!-- LIF-234: viewer — render markdown read-only, no edit CTA. -->
              <div class="prose-step"><Markdown content={step.description} /></div>
            {:else if noteDraft}
              <textarea
                class="step-textarea text-body-sm"
                aria-label="Step details"
                data-draft={`note:${step.id}`}
                bind:value={noteDraft.value}
                aria-invalid={noteDraft.error ? "true" : undefined}
                readonly={noteDraft.saving}
                use:focusField={noteDraft.focus}
                placeholder="Describe this step… (markdown supported)"
                onkeydown={(e) => { if (e.isComposing) return; if (e.key === 'Escape') escape(e, () => closeDraft(`note:${step.id}`, step.id)); if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); commitEditDesc(step.id); } }}
              ></textarea>
              {#if noteDraft.conflict}
                <p class="m-0 mt-1.5 text-body-sm text-[var(--error)] [overflow-wrap:anywhere]" role="alert">
                  {noteDraft.conflict.who} changed these details after you started. They now read:
                </p>
                <div class="step-text mt-1.5">{noteDraft.conflict.text || "Nothing. The text was removed."}</div>
              {:else if noteDraft.error}
                <p class="m-0 mt-1.5 text-body-sm text-[var(--error)] [overflow-wrap:anywhere]" role="alert">{noteDraft.error}</p>
              {/if}
              <div class="flex flex-wrap items-center gap-2 mt-1.5">
                {#if noteDraft.conflict}
                  <button class="step-save" onclick={() => keepMine(`note:${step.id}`, () => commitEditDesc(step.id))}>Save mine</button>
                {:else}
                  <button class="step-save" onclick={() => commitEditDesc(step.id)}>{noteDraft.error ? "Try again" : "Save"}</button>
                {/if}
                <button class="step-cancel" onclick={() => closeDraft(`note:${step.id}`, step.id)}>{noteDraft.conflict ? "Keep theirs" : "Cancel"}</button>
                <span class="max-md:hidden pointer-coarse:hidden text-micro text-[var(--text-faint)] ml-auto">Markdown · Esc to cancel · ⌘S to save</span>
              </div>
            {:else}
              <button class="block w-full text-left prose-step" onclick={() => startEditDesc(step)} title="Click to edit">
                <Markdown content={step.description} />
              </button>
            {/if}
          </div>
        {/if}
      </div>
    </div>

    {#if (expanded && hasChildren) || addDraft}
      <div class="step-children {depth >= 2 ? 'step-children-deep' : ''}" role="list" in:reveal>
        {#if expanded}
          {#each step.children as child (child.id)}
            {@render stepNode(child, depth + 1)}
          {/each}
        {/if}
        {#if addDraft}
          {@render addField(step.id, addDraft)}
        {/if}
      </div>
    {/if}
  </div>
{/snippet}

{#snippet sidebar()}
  {#if plan}
    <div class="issue-meta-aside">
      <!-- Status (LIF-234: read-only for viewers) -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Status</p>
        <div class="relative">
          <button
            bind:this={statusEl}
            class="flex items-center gap-2 text-body-sm rounded-md px-2 py-1 -mx-2 w-full text-left {canEdit ? 'hover:bg-[var(--bg-subtle)]' : 'cursor-default'}"
            onclick={(e) => { if (!canEdit) return; e.stopPropagation(); statusOpen = !statusOpen; }}
          >
            <span class="size-2 rounded-full {plan.status === 'active' ? 'bg-[var(--accent)]' : plan.status === 'done' ? 'bg-[var(--success)]' : 'bg-[var(--text-faint)]'}"></span>
            <span class="capitalize text-[var(--text)]">{plan.status}</span>
          </button>
          {#if statusOpen && canEdit}
            <div class="absolute left-0 top-full mt-1 z-20 w-[160px] bg-[var(--surface)] border border-[var(--border)] rounded-md shadow-lg py-1"
                 role="presentation" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
              {#each STATUSES as s}
                <button
                  class="w-full flex items-center gap-2 px-3 py-1.5 text-left text-body-sm capitalize
                         {s === plan.status ? 'text-[var(--accent)] bg-[var(--accent-subtle)]' : 'text-[var(--text)] hover:bg-[var(--bg-subtle)]'}"
                  onclick={() => setStatus(s)}
                >
                  {s}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </div>

      {@render planProblem("status")}

      <!-- Progress -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Progress</p>
        <div class="flex items-center gap-2">
          <div class="flex-1 h-1.5 rounded-full bg-[var(--bg-subtle)] overflow-hidden">
            <div class="h-full bg-[var(--accent)] rounded-full transition-all" style="width: {progress * 100}%"></div>
          </div>
          <span class="text-caption text-[var(--text-muted)] tabular-nums">{plan.done_count}/{plan.step_count}</span>
        </div>
      </div>

      <!-- Anchor issue -->
      <div class="issue-meta-field">
        <p class="issue-meta-field-label">Anchor issue</p>
        <div bind:this={anchorEl} class="flex items-center gap-1.5 -mx-2 px-2">
          {#if plan.anchor_identifier}
            <button class="text-body-sm font-mono text-[var(--accent)] hover:underline flex items-center gap-1"
                    title="Shift-click to preview"
                    onclick={(e) => plan?.anchor_identifier && openIssueChip(e, plan.anchor_identifier)}>
              {plan.anchor_identifier}<ArrowUpRight size={12} />
            </button>
            {#if canEdit}
              <button class="ml-auto text-[var(--text-faint)] hover:text-[var(--text)] text-caption" onclick={setAnchor}>change</button>
            {/if}
          {:else if canEdit}
            <button class="text-body-sm text-[var(--text-faint)] hover:text-[var(--text)]" onclick={setAnchor}>Set anchor…</button>
          {:else}
            <span class="text-body-sm text-[var(--text-faint)]">None</span>
          {/if}
        </div>
      </div>

      {@render planProblem("anchor")}

      <!-- 4.0: only when linked; the "…" menu links on demand. -->
      <PlanningLinks
        subject={{ kind: "plan", id: plan.id, identifier: plan.identifier, projectId: plan.project_id, title: plan.title }}
        project={projectIdentifier}
        {navigate}
        editable={canEdit}
        bind:picking={planningPicking}
        onChange={() => void refreshActivity()}
      />

      <div class="border-t border-[var(--border)] -mx-5 px-5 py-0 my-1"></div>

      <div class="issue-meta-dates">
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Created</p>
          <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">{formatDate(plan.created_at)}</p>
        </div>
        <div class="issue-meta-field">
          <p class="issue-meta-field-label">Updated</p>
          <p class="text-body-sm text-[var(--text-muted)] leading-snug m-0">{formatDate(plan.updated_at)}</p>
        </div>
      </div>
    </div>
  {/if}
{/snippet}

<svelte:window
  onclick={() => (statusOpen = false)}
  onmousedowncapture={() => (pressing = true)}
  onmouseupcapture={() => (pressing = false)}
/>

<style>
  /* The tree measures its own column, so a docked sidebar or the details
     aside narrows the indents the same way a phone does. */
  .step-tree {
    container: steps / inline-size;
    --gutter: 1.25rem;
    --indent: 0.75rem;
  }
  @media (pointer: coarse) {
    .step-tree { --gutter: 1.5rem; }
  }
  @container steps (width < 30rem) {
    .step-children { --indent: 0.375rem; }
    .step-children-deep { margin-left: 0; padding-left: 0.1875rem; }
  }

  .step-row {
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: 0.25rem;
    padding: 0.25rem 0.25rem 0.25rem 0;
    border-radius: 6px;
    transition: background-color 120ms var(--ease-out-expo);
  }
  /* Hover tints only where hover exists, so a tapped row does not stay lit. */
  @media (hover: hover) {
    .step-row:hover { background: var(--bg-subtle); }
  }

  /* A guide line under each parent's caret; past the third level the indent
     tightens so a deep step keeps room for its title. */
  .step-children {
    margin-left: calc(var(--gutter) / 2 - 0.5px);
    padding-left: var(--indent);
    border-left: 1px solid var(--border);
  }
  .step-children-deep {
    margin-left: 0.125rem;
    padding-left: 0.25rem;
  }

  .step-gutter {
    flex-shrink: 0;
    width: var(--gutter);
    height: 1.375rem;
    display: grid;
    place-items: center;
    border-radius: 4px;
    color: var(--text-faint);
  }
  .step-caret { transition: color 120ms var(--ease-out-expo); }
  .step-caret:hover { color: var(--text); }
  .step-box {
    width: 1rem;
    height: 1rem;
    display: grid;
    place-items: center;
    border-radius: 4px;
    border: 1px solid color-mix(in srgb, var(--text-faint) 70%, transparent);
    color: var(--accent-text);
    transition:
      background-color 160ms var(--ease-out-expo),
      border-color 160ms var(--ease-out-expo),
      transform 120ms var(--ease-out-expo);
  }
  .step-check:not(.cursor-default):hover .step-box { border-color: var(--accent); }
  .step-check:not(.cursor-default):active .step-box { transform: scale(0.88); }
  .step-box-done { background: var(--accent); border-color: var(--accent); }

  .step-main { flex: 1; min-width: 0; }
  .step-line { display: flex; align-items: flex-start; gap: 0.25rem; }
  .step-heading {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: 0.5rem;
    row-gap: 0.125rem;
    min-height: 1.375rem;
  }
  /* Titles wrap in full, long identifiers included: a step is read, not
     skimmed, and a truncated one at depth 6 was unreadable. */
  .step-title {
    min-width: 0;
    max-width: 100%;
    text-align: left;
    color: var(--text);
    line-height: 1.375rem;
    overflow-wrap: anywhere;
  }
  .step-title-done { color: var(--text-faint); text-decoration: line-through; }
  .step-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    max-width: 100%;
    min-width: 0;
    padding: 0.0625rem 0.375rem;
    border-radius: 4px;
    font-family: var(--font-mono);
  }

  .step-input {
    flex: 1;
    min-width: 0;
    width: 100%;
    background: transparent;
    outline: none;
    color: var(--text);
    height: 1.375rem;
    line-height: 1.375rem;
    /* Drawn, not laid out: a border would make the row a pixel taller. */
    box-shadow: 0 1px 0 var(--accent);
  }
  .step-rename { position: absolute; inset: 0 0 auto; }
  /* The root field stands exactly where the Add step button was. */
  .step-new-root { margin-top: 0.5rem; }
  .step-new .step-gutter { color: var(--accent); }

  .step-problem {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: 0.75rem;
    row-gap: 0.125rem;
    font-size: 0.8125rem;
    line-height: 1.375rem;
    color: var(--error);
    overflow-wrap: anywhere;
  }
  .step-problem > span { min-width: 0; }
  .step-problem-actions { display: inline-flex; gap: 0.75rem; }
  .step-problem button { min-height: 1.5rem; color: var(--text); text-decoration: underline; text-underline-offset: 2px; }
  @media (pointer: coarse) {
    .step-problem button { min-height: 2.75rem; }
  }
  /* Under the new step's text, past the two gutters. */
  .step-new-problem { padding-left: calc(var(--gutter) * 2 + 0.5rem); }

  .step-textarea {
    display: block;
    width: 100%;
    min-height: 5rem;
    resize: vertical;
    padding: 0.5rem;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    line-height: 1.6;
    outline: none;
  }
  /* Text to compare or copy, exactly as it was typed. */
  .step-text {
    max-height: 12rem;
    overflow-y: auto;
    padding: 0.5rem;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    color: var(--text);
    font-size: 0.8125rem;
    line-height: 1.6;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .step-textarea:focus { border-color: var(--accent); }
  .step-save,
  .step-cancel {
    min-height: 1.75rem;
    padding: 0 0.625rem;
    border-radius: 6px;
    font-size: 0.8125rem;
    transition: background-color 120ms var(--ease-out-expo);
  }
  .step-save { font-weight: 500; color: var(--btn-success-text); background: var(--btn-success); }
  .step-save:hover { background: var(--btn-success-hover); }
  .step-cancel { color: var(--text-muted); }
  .step-cancel:hover { background: var(--bg-subtle); }
  @media (pointer: coarse) {
    .step-save, .step-cancel { min-height: 2.25rem; padding: 0 0.875rem; }
  }

  /* Mouse in a wide column: actions appear at the end of the title line on
     hover or keyboard focus, in space the title leaves free. */
  .step-actions {
    position: absolute;
    top: 0.25rem;
    right: 0.25rem;
    display: flex;
    gap: 0.125rem;
    background: var(--bg-subtle);
    border-radius: 6px;
    opacity: 0;
    pointer-events: none;
    transition: opacity 120ms var(--ease-out-expo);
  }
  /* Reserve the actions' width so hovering never hides a title or the
     issue chip under them. */
  .step-line-editable .step-heading { padding-right: 8rem; }
  .step-row:hover .step-actions,
  .step-line:focus-within .step-actions {
    opacity: 1;
    pointer-events: auto;
  }
  .step-action,
  .step-more {
    display: grid;
    place-items: center;
    border-radius: 4px;
    color: var(--text-faint);
    transition: color 120ms var(--ease-out-expo), background-color 120ms var(--ease-out-expo);
  }
  .step-action { width: 1.5rem; height: 1.375rem; }
  .step-action:hover { color: var(--text); background: color-mix(in srgb, var(--text) 8%, transparent); }
  .step-action-danger:hover { color: var(--error); }
  .step-more {
    display: none;
    flex-shrink: 0;
    width: 1.75rem;
    height: 1.375rem;
  }
  @media (hover: hover) {
    .step-more:hover { color: var(--text); background: var(--bg-subtle); }
  }

  /* Touch, or a column too narrow to cover a title line: one menu button,
     always visible, instead of hover-only icons. */
  @media (pointer: coarse) {
    .step-actions { display: none; }
    .step-line-editable .step-heading { padding-right: 0; }
    .step-more { display: grid; width: 2rem; height: 1.75rem; margin-top: -0.1875rem; }
  }
  @container steps (width < 30rem) {
    .step-actions { display: none; }
    .step-line-editable .step-heading { padding-right: 0; }
    .step-more { display: grid; }
  }

  .step-add {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    width: 100%;
    margin-top: 0.5rem;
    padding: 0.25rem 0.25rem 0.25rem 0;
    border-radius: 6px;
    color: var(--text-muted);
    text-align: left;
    transition: color 120ms var(--ease-out-expo), background-color 120ms var(--ease-out-expo);
  }
  @media (hover: hover) {
    .step-add:hover { color: var(--text); background: var(--bg-subtle); }
  }
  .step-add .step-gutter { color: inherit; }

  :is(.step-tree, .step-problem) :is(button, input):focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  /* The ring hugs the visible box, not the wider tap column around it. */
  .step-tree .step-check:focus-visible { outline: none; }
  .step-check:focus-visible .step-box { outline: 2px solid var(--accent); outline-offset: 2px; }

  /* Long identifiers in step notes wrap instead of running off the column;
     code blocks keep their own horizontal scroll. */
  .prose-step :global(:not(pre) > code) { overflow-wrap: anywhere; white-space: normal; }
  .prose-step :global(pre) { max-width: 100%; overflow-x: auto; }
  .step-row :is(.step-title, .prose-step):focus-visible { outline-offset: 2px; }

  .plan-strip {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem 0.625rem;
    margin: -0.25rem 0 1rem;
    font-size: 0.8125rem;
    color: var(--text-muted);
    text-align: left;
  }
  .plan-strip-bar {
    width: 4rem;
    height: 0.375rem;
    border-radius: 999px;
    background: var(--bg-subtle);
    overflow: hidden;
  }
  .plan-strip-bar > span { display: block; height: 100%; background: var(--accent); border-radius: inherit; }

  /* Durations are already zeroed app-wide under reduced motion; the press
     scale is a transform, so drop it too. */
  :global(html[data-motion="reduced"]) .step-check:active .step-box { transform: none; }
</style>
