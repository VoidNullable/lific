<script lang="ts">
  // Milestone detail (LIF-507, LIF-527): "can we call it done?". The page
  // leads with one verdict and the line-and-gate instrument, so a pilot with
  // every Issue closed and a failed check reads as unready at a glance.
  // Under it, acceptance first (why not), then the explicit scope and what
  // changed since the start, with the dates and blockers beside them.
  //
  // Dashboard family (Home, Overview): same container, header and split.
  // The single primary action is Activate while planned and Complete while
  // active; Complete stays locked, and says why, while a required check is
  // failed or pending. Completing is always a deliberate step: passing the
  // last check or closing the last Issue never does it.

  import {
    activateMilestone,
    cancelMilestone,
    completeMilestone,
    deleteMilestone,
    getMilestone,
    listMilestoneActivity,
    newIdempotencyKey,
    resolveMilestone,
    type Activity,
    type Milestone,
  } from "../lib/api";
  import { getContext, onDestroy, tick, untrack } from "svelte";
  import { pageTitle, PAGE_TITLE_CONTEXT } from "../lib/pageTitle";
  import Breadcrumbs from "../lib/Breadcrumbs.svelte";
  import DeleteMenu, { type MenuItem } from "../lib/DeleteMenu.svelte";
  import ActivityTimeline from "../lib/ActivityTimeline.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import Tooltip from "../lib/Tooltip.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import DeliveryInstrument from "../lib/planning/shared/DeliveryInstrument.svelte";
  import AcceptanceChecks from "../lib/planning/checks/AcceptanceChecks.svelte";
  import ScopeSection from "../lib/planning/milestones/ScopeSection.svelte";
  import MilestoneAside from "../lib/planning/milestones/MilestoneAside.svelte";
  import ConfirmPanel from "../lib/planning/milestones/ConfirmPanel.svelte";
  import { headerMeta } from "../lib/planning/milestones/model";
  import { milestoneIsClosed, milestoneStatus } from "../lib/planning/shared/marks";
  import {
    blockingChecks,
    blockingReason,
    deliveryModel,
    milestoneVerdict,
  } from "../lib/planning/shared/milestoneModel";
  import { checkLabel, milestoneRoute, milestonesRoute } from "../lib/planning/shared/routes";
  import { GuardedEdit, milestoneField } from "../lib/planning/shared/guardedEdit.svelte";
  import EditNotice from "../lib/planning/shared/EditNotice.svelte";
  import { refreshPresence } from "../lib/planning/shared/presence.svelte";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import { copyToClipboard } from "../lib/clipboard";
  import { toast } from "../lib/toast/toast.svelte";
  import { navLink } from "../lib/navLink";
  import {
    ArrowRight,
    Ban,
    CircleCheckBig,
    CircleDashed,
    CircleDot,
    CircleX,
    Link2,
    Lock,
    Play,
  } from "lucide-svelte";

  let {
    navigate,
    projectIdentifier,
    milestoneIdentifier,
    checkNumber,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
    /** Full identifier, normalized by the router (`PAY-MS-1`, also from a
     *  bare `/PAY/milestones/1`). */
    milestoneIdentifier: string;
    /** From `?check=N`: the acceptance section opens that check. Changes in
     *  place (a stamp click) without a remount. */
    checkNumber: number | null;
  } = $props();

  const topbarCtx = getContext<{ set: (s: import("svelte").Snippet | undefined) => void } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  const titleCtx = getContext<{ set: (title?: string) => void } | undefined>(PAGE_TITLE_CONTEXT);

  let milestone = $state<Milestone | null>(null);
  let activity = $state<Activity[]>([]);
  let loading = $state(true);
  let error = $state("");
  let notFound = $state(false);
  let request = 0;

  $effect(() => {
    if (!milestone) return;
    titleCtx?.set(pageTitle(milestone.identifier, milestone.title, projectIdentifier));
  });

  // Only the route drives a load; what the load writes must not re-run it.
  $effect(() => {
    const ident = milestoneIdentifier;
    untrack(() => void load(ident));
  });

  let signedOut = $derived(isSignedOut());
  let canEdit = $derived(!signedOut && projectRole.canEdit);
  let closed = $derived(milestone ? milestoneIsClosed(milestone.status) : false);
  let editable = $derived(canEdit && !closed);

  // ── Load ──
  async function load(ident: string) {
    const mine = ++request;
    if (milestone && milestone.identifier !== ident) {
      titleEdit.leave();
      goalEdit.leave();
      confirming = null;
      milestone = null;
      activity = [];
    }
    loading = true;
    error = "";
    notFound = false;
    const res = await resolveMilestone(ident);
    if (mine !== request) return;
    if (!res.ok) {
      error = res.error;
      notFound = res.status === 404 || res.status === 403;
      loading = false;
      return;
    }
    milestone = res.data;
    loadProjectRole(res.data.project_id);
    loading = false;
    void refreshActivity();
  }

  async function reload() {
    if (!milestone) return;
    const mine = request;
    const seen = writes;
    const res = await resolveMilestone(milestone.identifier);
    if (mine !== request || !res.ok) return;
    // A write answered meanwhile, so this copy may be older than the page's.
    if (seen !== writes) return void reload();
    milestone = res.data;
    void refreshActivity();
  }

  async function refreshActivity() {
    if (!milestone) return;
    const id = milestone.id;
    const res = await listMilestoneActivity(id);
    if (res.ok && milestone?.id === id) activity = res.data.items;
  }

  let writes = 0;

  /** Every write answers with the whole record. */
  function replace(next: Milestone) {
    if (milestone?.id !== next.id) return;
    writes++;
    milestone = next;
    void refreshActivity();
  }

  // ── Header editing ──
  const titleEdit = new GuardedEdit();
  const goalEdit = new GuardedEdit();
  let titleButton = $state<HTMLSpanElement | null>(null);
  let goalButton = $state<HTMLButtonElement | null>(null);

  onDestroy(() => {
    titleEdit.leave();
    goalEdit.leave();
  });

  function startRename() {
    if (milestone) titleEdit.start(milestone.title, milestoneField(milestone, "title", replace));
  }

  function startGoal() {
    if (milestone) goalEdit.start(milestone.goal, milestoneField(milestone, "goal", replace));
  }

  /** Back to the text that opened the edit, unless focus already moved on. */
  async function endEdit(edit: GuardedEdit) {
    await tick();
    if (document.activeElement && document.activeElement !== document.body) return;
    (edit === titleEdit ? titleButton : goalButton)?.focus();
  }

  async function commit(edit: GuardedEdit) {
    if (edit === titleEdit && !edit.draft.trim()) return cancelEdit(edit);
    if (await edit.save()) await endEdit(edit);
  }

  /** After a failure the notice decides, and reaching for it blurs the field. */
  function blurred(edit: GuardedEdit) {
    if (!edit.error) void commit(edit);
  }

  async function keepMine(edit: GuardedEdit) {
    if (await edit.keepMine()) await endEdit(edit);
  }

  function cancelEdit(edit: GuardedEdit) {
    if (edit.saving) return;
    const stale = edit.theirs !== null;
    edit.discard();
    if (stale) void reload();
    void endEdit(edit);
  }

  // ── Status moves ──
  type Move = "activate" | "complete" | "cancel";
  let confirming = $state<Move | null>(null);
  let moveBusy = $state(false);
  let moveError = $state("");
  let moveKey = "";
  let primaryEl = $state<HTMLButtonElement | null>(null);

  let askedAt = 0;
  /** The last try got no answer, so it may have gone through. */
  let moveSent = false;
  let verdictEl = $state<HTMLHeadingElement | null>(null);

  function ask(move: Move) {
    moveError = "";
    moveSent = false;
    askedAt = performance.now();
    moveKey = newIdempotencyKey();
    confirming = move;
  }

  /** The second click of a double click must not close what the first opened. */
  function toggleMove(move: Move) {
    if (confirming !== move) ask(move);
    else if (performance.now() - askedAt > 400) void dismiss();
  }

  /** What a confirmation is agreeing to. */
  function terms(m: Milestone): string {
    return JSON.stringify([m.status, m.figures, m.can_complete]);
  }

  async function endMove() {
    confirming = null;
    await tick();
    verdictEl?.focus();
  }

  async function dismiss() {
    confirming = null;
    moveError = "";
    await tick();
    primaryEl?.focus();
  }

  async function runMove() {
    if (!milestone || !confirming || moveBusy) return;
    const move = confirming;
    const shown = milestone;
    const id = milestone.id;
    moveBusy = true;
    moveError = "";
    if (!moveSent) {
      const fresh = await getMilestone(id);
      if (milestone?.id !== id) {
        moveBusy = false;
        return;
      }
      if (!fresh.ok) {
        moveBusy = false;
        moveError = fresh.error;
        return;
      }
      if (terms(fresh.data) !== terms(shown)) {
        moveBusy = false;
        replace(fresh.data);
        if (fresh.data.status !== shown.status) {
          toast(`${fresh.data.identifier} is already ${fresh.data.status}`, { kind: "info" });
          await endMove();
        } else if (move === "complete" && !fresh.data.can_complete) {
          moveError = `Locked while this was open: ${blockingReason(fresh.data)}.`;
        } else {
          moveError = "The milestone changed while this was open. Check the figures, then confirm again.";
        }
        return;
      }
    }
    const opts = { idempotencyKey: moveKey };
    const res =
      move === "activate"
        ? await activateMilestone(id, opts)
        : move === "complete"
          ? await completeMilestone(id, opts)
          : await cancelMilestone(id, opts);
    moveBusy = false;
    moveSent = !res.ok && res.status === null;
    if (!res.ok) {
      moveError = res.error;
      // The server's answer is the truth: refresh, so a lock shows why.
      void reload();
      return;
    }
    replace(res.data);
    if (milestone?.id === id) void endMove();
    toast(
      move === "activate"
        ? `Started ${res.data.identifier} with ${res.data.figures.baseline ?? 0} ${res.data.figures.baseline === 1 ? "Issue" : "Issues"}`
        : move === "complete"
          ? `Completed ${res.data.identifier}`
          : `Cancelled ${res.data.identifier}`,
      { kind: "success" },
    );
  }

  let blocking = $derived(milestone ? blockingChecks(milestone) : []);
  let lockReason = $derived(milestone ? blockingReason(milestone) : "");

  let acceptance = $state<{ reveal: (n: number) => Promise<boolean> } | null>(null);

  /** The route already names this check (it was opened, then closed):
   *  following the same link changes nothing, so open it in place. */
  function revealInPlace(number: number): boolean {
    if (number !== checkNumber || !acceptance) return false;
    void acceptance.reveal(number);
    return true;
  }

  function openCheck(number: number) {
    if (!milestone || revealInPlace(number)) return;
    navigate(milestoneRoute(projectIdentifier, milestone.identifier, number));
  }

  /** A locked Complete takes you to the first thing in the way. */
  function openFirstBlocker() {
    const first = blocking[0];
    if (first) openCheck(first.number);
  }

  let confirmCopy = $derived.by(() => {
    const m = milestone;
    if (!m || !confirming) return null;
    if (confirming === "activate") {
      // The server copies every Issue in scope to the starting scope,
      // cancelled ones included, so the count here must match the count
      // the toast and the aside report afterwards.
      const issues = m.figures.scope;
      const cancelled = m.figures.cancelled;
      const of = cancelled > 0 ? `, including ${cancelled} cancelled` : "";
      return {
        title: `Activate ${m.identifier}?`,
        body: `This records the starting scope: ${issues} ${issues === 1 ? "Issue" : "Issues"}${of}. From then on, work added or removed shows as a change against it. It is recorded once and can’t be redone.`,
        label: "Activate",
        tone: "primary" as const,
      };
    }
    if (confirming === "complete") {
      const model = deliveryModel(m);
      const open = m.figures.open;
      return {
        title: `Complete ${m.identifier}?`,
        body: `${model.delivered} of ${model.counted} delivered${open > 0 ? `; ${open} ${open === 1 ? "Issue stays" : "Issues stay"} open and ${open === 1 ? "is" : "are"} recorded as not delivered` : ""}. Today becomes its completion date and its figures are frozen.`,
        label: "Complete milestone",
        tone: "primary" as const,
      };
    }
    return {
      title: `Cancel ${m.identifier}?`,
      body: "It takes no new work, and its figures freeze as they are now. The Issues themselves don’t change. This can’t be undone.",
      label: "Cancel milestone",
      tone: "destructive" as const,
    };
  });

  // ── Menu ──
  async function copyLink() {
    if (!milestone) return;
    // The canonical link, without a check the reader happens to have open.
    const url = location.href.replace(/[?&]check=\d+/, "");
    await copyToClipboard(url, { label: "link" });
  }

  let menuItems = $derived.by((): MenuItem[] => {
    const items: MenuItem[] = [{ label: "Copy link", icon: Link2, run: copyLink }];
    if (editable && milestone) {
      items.push({ label: "Cancel milestone…", icon: Ban, run: () => ask("cancel") });
    }
    return items;
  });

  async function remove(): Promise<boolean> {
    if (!milestone) return false;
    const res = await deleteMilestone(milestone.id);
    if (!res.ok) {
      toast(res.error, { kind: "error" });
      return false;
    }
    void refreshPresence(milestone.project_id);
    navigate(milestonesRoute(projectIdentifier));
    return true;
  }

  // ── Realtime ──
  $effect(() =>
    startAutoRefresh({
      refresh: reload,
      // Not while a picker, dialog or confirmation is open over the page:
      // they hold choices made against the copy they opened with.
      isBusy: () =>
        moveBusy ||
        titleEdit.open ||
        goalEdit.open ||
        confirming !== null ||
        document.querySelector("[data-record-picker], [data-plan-scope-dialog], [data-feature-scope-dialog], [role='dialog']") !== null,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.project_id === "number" && event.project_id === milestone?.project_id),
    }),
  );

  let verdict = $derived(milestone ? milestoneVerdict(milestone) : null);
  // Once closed, the line shows the figures frozen at that moment, not the
  // Issues' statuses today (an Issue reopened later must not move it). The
  // shared model draws from figures when it gets no rows.
  let instrumentView = $derived(
    (milestone && milestone.figures_final ? { ...milestone, issues: [] } : milestone) as Milestone,
  );
  let firstFailed = $derived(blocking.find((c) => c.result === "failed") ?? null);
  let meta = $derived(milestone ? headerMeta(milestone) : []);
  let status = $derived(milestone ? milestoneStatus(milestone.status) : null);
</script>

{#snippet topbarContent()}
  <div class="flex items-center gap-2 sm:gap-3 px-3 sm:px-6 py-2 w-full">
    <div class="flex items-center gap-1.5 min-w-0">
      <Breadcrumbs
        segments={[
          { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true },
          { label: "Milestones", href: `#${milestonesRoute(projectIdentifier)}` },
          { label: milestone?.identifier ?? milestoneIdentifier, mono: true, copy: milestone?.identifier ?? milestoneIdentifier },
        ]}
      />
    </div>
    <div class="ml-auto flex items-center gap-1 sm:gap-2 shrink-0">
      {#if signedOut}<SignInButton />{/if}
      <!-- Holds its place until the record arrives. -->
      <div class:invisible={!milestone}>
        <DeleteMenu
          noun="milestone"
          label={milestoneIdentifier}
          confirmBody="Its scope links, starting scope and check history go with it. The Issues, Plans and Features stay."
          onDelete={canEdit ? remove : undefined}
          items={menuItems}
          align="right"
        />
      </div>
    </div>
  </div>
{/snippet}

{#snippet notice(edit: GuardedEdit, noun: string)}
  {#if edit.theirs !== null}
    <EditNotice
      message="Someone changed the {noun} while you were editing. Yours isn’t saved."
      texts={[{ label: `Current ${noun}`, text: edit.theirs }]}
      actions={[
        { label: "Save mine", run: () => void keepMine(edit) },
        { label: "Use the current one", run: () => cancelEdit(edit) },
      ]}
    />
  {:else if edit.error}
    <EditNotice
      message="Your {noun} isn’t saved: {edit.error}"
      actions={[
        { label: "Try again", run: () => void commit(edit) },
        { label: "Discard", run: () => cancelEdit(edit) },
      ]}
      busy={edit.saving}
    />
  {/if}
{/snippet}

<div class="milestone relative h-full overflow-y-auto" data-milestone-detail>
  <div class="page max-w-[1320px] mx-auto pt-7 pb-14">
    {#if loading && !milestone}
      <div class="pb-5 border-b border-[var(--border)] flex flex-col gap-2.5" aria-busy="true">
        <Skeleton variant="bar" class="h-8 w-72 max-w-full" />
        <Skeleton variant="bar" class="h-4 w-full max-w-[52ch]" />
        <Skeleton variant="bar" class="h-3.5 w-64" />
      </div>
      <div class="py-6 border-b border-[var(--border)] flex flex-col gap-4">
        <Skeleton variant="bar" class="h-6 w-56" />
        <Skeleton variant="bar" class="h-2.5 w-full" />
      </div>
      <div class="pt-6 flex flex-col gap-4">
        {#each [0, 1, 2] as row (row)}
          <div class="flex items-center gap-3">
            <Skeleton variant="bar" class="h-3 w-[8ch] shrink-0" />
            <Skeleton variant="bar" class="h-3 flex-1 max-w-[420px]" />
          </div>
        {/each}
      </div>
    {:else if error && !milestone}
      <ErrorState
        title={notFound ? `Couldn't find ${milestoneIdentifier}` : "Couldn’t load this milestone"}
        message={notFound ? "It may have been deleted, or you may not have access to it." : error}
      >
        {#if !notFound}
          <button
            class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
            onclick={() => load(milestoneIdentifier)}
          >
            Try again
          </button>
        {/if}
        <a
          href="#{milestonesRoute(projectIdentifier)}"
          use:navLink={navigate}
          class="text-body-sm text-[var(--text-muted)] border border-[var(--border)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
        >
          All milestones
        </a>
      </ErrorState>
    {:else if milestone && verdict && status}
      {@const m = milestone}
      <!-- ── HEADER ─────────────────────────────────────────── -->
      <header class="header pb-5 border-b border-[var(--border)]">
        <div class="min-w-0 flex-1">
          {#if titleEdit.open}
            <!-- svelte-ignore a11y_autofocus -->
            <input
              bind:value={titleEdit.draft}
              readonly={titleEdit.saving}
              aria-label="Milestone name"
              class="title-size font-display font-semibold tracking-tight leading-tight bg-transparent outline-none text-[var(--text)]
                     w-full rounded px-1 -mx-1 focus-visible:ring-2 focus-visible:ring-[var(--accent)]"
              autofocus
              onblur={() => blurred(titleEdit)}
              onkeydown={(e) => {
                if (e.isComposing) return;
                if (e.key === "Enter") void commit(titleEdit);
                if (e.key === "Escape") cancelEdit(titleEdit);
              }}
            />
            {@render notice(titleEdit, "name")}
          {:else}
            <!-- The status word runs on after the last word of the name, on
                 its baseline, however many lines a long name takes. -->
            <div class="title-size font-display font-semibold tracking-tight leading-tight text-[var(--text)] break-words">
              <h1 class="inline">
                {#if canEdit}
                  <!-- A span, not a button: a button is always one box, so a
                       long name would push the status onto a line of its own. -->
                  <span
                    bind:this={titleButton}
                    role="button"
                    tabindex="0"
                    class="group rounded cursor-text hover:bg-[var(--chart-hover)] focus-visible:outline-2 focus-visible:outline-[var(--accent)] transition-colors box-decoration-clone"
                    title="Rename"
                    onclick={startRename}
                    onkeydown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        startRename();
                      }
                    }}
                  >{m.title}</span>
                {:else}
                  {m.title}
                {/if}
              </h1>
              <!-- Inline, not inline-flex: a flex box takes its baseline from
                   the icon, which lifted the word off the name's baseline. -->
              <span
                class="status ml-3 whitespace-nowrap font-body text-body-sm font-medium tracking-normal align-baseline"
                style:color={status.color}
                data-milestone-status={m.status}
              >
                <status.icon size={14} class="inline-block align-[-2px] mr-1" />{status.label}
              </span>
            </div>
          {/if}

          {#if goalEdit.open}
            <!-- svelte-ignore a11y_autofocus -->
            <textarea
              bind:value={goalEdit.draft}
              readonly={goalEdit.saving}
              aria-label="Goal"
              rows="2"
              class="mt-2 w-full max-w-[72ch] text-[0.95rem] bg-transparent border border-[var(--border)] rounded-md px-2.5 py-1.5
                     text-[var(--text)] outline-none resize-none focus-visible:ring-2 focus-visible:ring-[var(--accent)]"
              placeholder="The agreed outcome, in one sentence"
              autofocus
              onblur={() => blurred(goalEdit)}
              onkeydown={(e) => {
                if (e.isComposing) return;
                if (e.key === "Escape") cancelEdit(goalEdit);
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void commit(goalEdit);
                }
              }}
            ></textarea>
            {@render notice(goalEdit, "goal")}
          {:else if canEdit && (m.goal || !closed)}
            <!-- A closed record can still be reworded, but it never asks
                 for a goal it was closed without. -->
            <button
              bind:this={goalButton}
              class="group block text-left mt-1.5 max-w-[72ch] [overflow-wrap:anywhere] rounded px-1 -mx-1 cursor-text hover:bg-[var(--chart-hover)] transition-colors"
              onclick={startGoal}
            >
              {#if m.goal}
                <span class="text-[0.95rem] text-[var(--text-muted)] leading-relaxed">{m.goal}</span>
              {:else}
                <span class="text-[0.95rem] text-[var(--text-faint)]">Add the goal: what counts as delivered</span>
              {/if}
            </button>
          {:else if m.goal}
            <p class="text-[0.95rem] text-[var(--text-muted)] leading-relaxed mt-1.5 max-w-[72ch] [overflow-wrap:anywhere]">{m.goal}</p>
          {/if}

          {#if meta.length > 0 || m.features.length > 0}
            <p class="flex flex-wrap gap-x-4 gap-y-1 mt-3 text-body-sm text-[var(--text-muted)] [overflow-wrap:anywhere]" data-milestone-meta>
              {#each meta as part, i (i)}
                <span>{part.before}<span class={part.draft ? "draft" : "text-[var(--text)]"}>{part.value}</span>{part.after ?? ""}</span>
              {/each}
              {#each m.features as feature (feature.id)}
                <a
                  href="#/{projectIdentifier}/features/{feature.identifier}"
                  use:navLink={navigate}
                  class="text-[var(--text-muted)] hover:text-[var(--text)] transition-colors"
                >{feature.title} feature</a>
              {/each}
            </p>
          {/if}
        </div>

        {#if canEdit && (m.status === "planned" || m.status === "active")}
          <div class="primary relative flex flex-col gap-2">
            {#if m.status === "planned"}
              <button
                bind:this={primaryEl}
                class="inline-flex items-center gap-1.5 h-8 px-3 rounded-md text-body-sm font-medium
                       text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]
                       transition-colors motion-safe:active:scale-[0.97]"
                aria-expanded={confirming === "activate"}
                onclick={() => toggleMove("activate")}
                data-primary="activate"
              >
                <Play size={14} class="shrink-0" /> Activate
              </button>
            {:else if m.can_complete}
              <!-- Green only when it is genuinely ready: with work still open,
                   completing is allowed but is not the obvious next step. -->
              <button
                bind:this={primaryEl}
                class="inline-flex items-center gap-1.5 h-8 px-3 rounded-md text-body-sm font-medium transition-colors
                       {m.figures.open > 0
                  ? 'text-[var(--text-muted)] border border-[var(--border)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)]'
                  : 'text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)] motion-safe:active:scale-[0.97]'}"
                aria-expanded={confirming === "complete"}
                onclick={() => toggleMove("complete")}
                data-primary="complete"
              >
                <CircleCheckBig size={14} class="shrink-0" /> Complete milestone
              </button>
            {:else}
              <Tooltip content={`Locked: ${lockReason}`} placement="bottom">
                <button
                  bind:this={primaryEl}
                  class="inline-flex items-center gap-1.5 h-8 px-3 rounded-md text-body-sm font-medium
                         text-[var(--text-muted)] border border-[var(--border)] hover:text-[var(--text)]
                         hover:bg-[var(--bg-subtle)] transition-colors"
                  aria-disabled="true"
                  aria-describedby="ms-lock-reason"
                  onclick={openFirstBlocker}
                  data-primary="complete-locked"
                >
                  <Lock size={14} class="shrink-0" /> Complete milestone
                </button>
              </Tooltip>
              <span id="ms-lock-reason" class="sr-only">Locked until every required check passes: {lockReason}. Opens the first one.</span>
            {/if}
            {#if confirming && confirmCopy}
              <div class="confirm-slot">
                <ConfirmPanel
                  title={confirmCopy.title}
                  body={confirmCopy.body}
                  confirmLabel={confirmCopy.label}
                  tone={confirmCopy.tone}
                  busy={moveBusy}
                  error={moveError}
                  onConfirm={runMove}
                  onCancel={dismiss}
                />
              </div>
            {/if}
          </div>
        {/if}

      </header>

      <!-- ── READINESS ─────────────────────────────────────────── -->
      <section class="py-6 border-b border-[var(--border)]" aria-labelledby="ms-verdict" data-milestone-readiness data-verdict={verdict.tone}>
        <div class="flex items-start gap-3">
          <span class="verdict-glyph shrink-0">
            {#if verdict.tone === "ready" || verdict.tone === "completed"}
              <CircleCheckBig size={20} class="text-[var(--success)]" />
            {:else if verdict.tone === "blocked" && firstFailed}
              <CircleX size={20} class="text-[var(--error)]" />
            {:else if verdict.tone === "open"}
              <CircleDot size={20} class="text-[var(--accent)]" />
            {:else if verdict.tone === "cancelled"}
              <CircleX size={20} class="text-[var(--text-faint)]" />
            {:else}
              <CircleDashed size={20} class="text-[var(--text-faint)]" />
            {/if}
          </span>
          <div class="min-w-0">
            <h2 bind:this={verdictEl} id="ms-verdict" tabindex="-1" class="outline-none font-display text-[1.35rem] font-semibold tracking-tight leading-tight text-[var(--text)]">
              {verdict.title}
            </h2>
            <p class="mt-1 text-[0.95rem] text-[var(--text-muted)] leading-relaxed">
              {verdict.detail}
              {#if m.status === "active" && firstFailed}
                <a
                  href="#{milestoneRoute(projectIdentifier, m.identifier, firstFailed.number)}"
                  use:navLink={navigate}
                  onclick={(e) => {
                    if (revealInPlace(firstFailed!.number)) e.preventDefault();
                  }}
                  class="inline-flex items-center gap-1 text-[var(--text)] underline decoration-[var(--border)] underline-offset-4 hover:decoration-[var(--text)] whitespace-nowrap"
                  data-evidence-link
                >
                  See the {checkLabel(firstFailed)} evidence <ArrowRight size={13} class="shrink-0" />
                </a>
              {/if}
            </p>
          </div>
        </div>
        {#if m.status !== "planned"}
          <div class="mt-6">
            <DeliveryInstrument milestone={instrumentView} project={projectIdentifier} {navigate} labels onStamp={(s) => revealInPlace(s.number)} />
          </div>
        {/if}
      </section>

      <!-- ── ACCEPTANCE + SCOPE | FACTS ────────────────────────── -->
      <div class="ms-split border-b border-[var(--border)]">
        <div class="py-6 min-w-0 flex flex-col gap-9">
          <AcceptanceChecks
            bind:this={acceptance}
            milestone={m}
            project={projectIdentifier}
            editable={canEdit}
            openCheck={checkNumber}
            onChange={replace}
          />
          <ScopeSection
            milestone={m}
            project={projectIdentifier}
            projectId={m.project_id}
            {editable}
            {navigate}
            onChange={replace}
          />
        </div>
        <div class="ms-aside py-6 min-w-0">
          <MilestoneAside milestone={m} project={projectIdentifier} editable={canEdit} {navigate} onChange={replace} onStale={() => void reload()} />
        </div>
      </div>

      <!-- ── ACTIVITY ─────────────────────────────────────────── -->
      {#if activity.length > 0}
        <!-- The timeline brings its own label and top margin. -->
        <section class="-mt-2 max-w-[72ch]" aria-label="Activity">
          <ActivityTimeline items={activity} self={m.identifier} />
        </section>
      {/if}
    {/if}
  </div>
</div>

<style>
  .milestone {
    --chart-grid: color-mix(in oklab, var(--text) 7%, transparent);
    --chart-hover: color-mix(in oklab, var(--text) 4.5%, transparent);
    --chart-tile: color-mix(in oklab, var(--text) 7.5%, transparent);
    /* Every breakpoint below reads the space the dock leaves, not the
       viewport: an 820px tablet with the sidebar open is a phone column. */
    container: ms-page / inline-size;
  }
  .page {
    padding-inline: 1rem;
  }
  .title-size {
    font-size: 1.5rem;
  }
  .header {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 1rem;
  }
  .primary {
    align-items: flex-start;
  }
  .verdict-glyph {
    padding-top: 0.3rem;
  }
  @container ms-page (min-width: 480px) {
    .page {
      padding-inline: 1.5rem;
    }
    .title-size {
      font-size: var(--text-display);
    }
  }
  /* Title and primary share the header's first line when the column has
     room for both; under that the action drops below the meta, left
     aligned, not full width. */
  @container ms-page (min-width: 720px) {
    .page {
      padding-inline: 2.5rem;
    }
    .header {
      grid-template-columns: minmax(0, 1fr) auto;
      column-gap: 2rem;
    }
    .primary {
      align-items: flex-end;
      padding-top: 0.35rem;
    }
    .confirm-slot {
      position: absolute;
      top: calc(100% + 0.5rem);
      right: 0;
      z-index: 30;
    }
  }
  .draft {
    color: var(--text-muted);
    text-decoration: underline dashed var(--text-faint);
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }
  .ms-split {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .ms-aside {
    border-top: 1px solid var(--border);
  }
  @container ms-page (min-width: 1060px) {
    .ms-split {
      grid-template-columns: minmax(0, 1fr) minmax(320px, 380px);
    }
    .ms-split > :first-child {
      padding-right: 2rem;
    }
    .ms-aside {
      border-top: 0;
      border-left: 1px solid var(--border);
      padding-left: 2rem;
    }
  }
</style>
