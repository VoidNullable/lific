<script lang="ts" module>
  /** A Details field the summary can open at. */
  export type SummaryField = "priority" | "due" | "assignee" | "holds";
</script>

<script lang="ts">
  // The line under an issue's title: what a reader needs before deciding
  // whether they can act, without opening Details. Status (the route's own
  // control, passed as `status`), module, a human owner, urgent or high
  // priority, the due date, a live claim and linked features or milestones.
  // Below it, one line per live hold: an open blocking issue or an
  // uncleared wait. Only a completed prerequisite clears a block.
  //
  // Everything else (labels, start date, low priorities, closed relations)
  // lives in Details. Items here either link to their record or open
  // Details at the matching field.
  import type { Snippet } from "svelte";
  import { CalendarDays, Lock, User, Hourglass, CalendarClock, CalendarCheck, CircleAlert } from "lucide-svelte";
  import type { Issue, Module } from "../api";
  import ProjectIcon from "../ProjectIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import StatusIcon from "../StatusIcon.svelte";
  import TimeAgo from "../TimeAgo.svelte";
  import { navLink } from "../navLink";
  import { now } from "../now.svelte";
  import { projectCodeOf } from "../references";
  import { ensureServerClock, serverDay, serverNow } from "../serverClock.svelte";
  import FeatureIcon from "../planning/features/FeatureIcon.svelte";
  import { MilestoneMark } from "../planning/shared/marks";
  import type { PlanningLinkState } from "../planning/shared/links";
  import { featureRoute, milestoneRoute } from "../planning/shared/routes";
  import PersonAvatar from "./PersonAvatar.svelte";
  import { assignmentKind, personName } from "./assignees";
  import { claimHolder, claimRemaining, claimTitle, liveClaim } from "./claims";
  import { TERMINAL_STATUSES, priorityLabel } from "./grouping";
  import { openPeek } from "./peek.svelte";
  import { describeWait, formatDay, localDay } from "./waits";

  let {
    issue,
    project,
    navigate,
    module,
    related,
    relatedReady,
    planning,
    status,
    onOpenDetails,
  }: {
    issue: Issue;
    /** Project identifier, for module and planning links. */
    project: string;
    navigate: (path: string) => void;
    module: Module | undefined;
    /** Linked issues by identifier, for each blocker's status and title. */
    related: Map<string, Issue>;
    /** Whether `related` has been read for this issue. Until then a blocker
     *  missing from it may still be done, so it is not shown yet. */
    relatedReady: boolean;
    planning: PlanningLinkState;
    /** The status control, first on the line. */
    status: Snippet;
    /** Show Details, at `field` when given. */
    onOpenDetails: (field?: SummaryField) => void;
  } = $props();

  const MAX_HOLDS = 3;

  const clock = $derived(now());
  $effect(() => {
    if (issue.claim || issue.waits?.length) ensureServerClock(now());
  });

  // ── The line ─────────────────────────────────────────

  const people = $derived(assignmentKind(issue) === "people" ? (issue.assignees ?? []) : []);
  const anyPerson = $derived(assignmentKind(issue) === "human");
  const loud = $derived(issue.priority === "urgent" || issue.priority === "high");
  const claimAt = $derived(serverNow(clock));
  const claim = $derived(liveClaim(issue.claim, claimAt));

  const today = $derived(localDay(new Date(clock)));
  const due = $derived.by(() => {
    const day = issue.target_date;
    if (!day) return null;
    const date = formatDay(day);
    if (TERMINAL_STATUSES.includes(issue.status)) return { text: `Due ${date}`, tone: "" };
    if (day < today) return { text: `Overdue, due ${date}`, tone: "text-[var(--error)] font-medium" };
    if (day === today) return { text: "Due today", tone: "text-[var(--warn-text)]" };
    const ahead = (days: number) => {
      const d = new Date(clock);
      d.setDate(d.getDate() + days);
      return localDay(d);
    };
    if (day === ahead(1)) return { text: "Due tomorrow", tone: "text-[var(--warn-text)]" };
    if (day <= ahead(3)) return { text: `Due ${date}`, tone: "text-[var(--warn-text)]" };
    return { text: `Due ${date}`, tone: "" };
  });

  const firstFeature = $derived(planning.features[0]);
  const firstMilestone = $derived(planning.milestones[0]);

  // The line keeps the updated time only while it has room: when nothing
  // beyond status and module needs saying.
  const busy = $derived(
    people.length > 0 || anyPerson || loud || due !== null || claim !== null || !!firstFeature || !!firstMilestone,
  );

  // ── Holds ────────────────────────────────────────────

  const blockers = $derived(
    [...new Set(issue.blocked_by ?? [])]
      .map((id) => ({ id, other: related.get(id) }))
      .filter(({ other }) => (other ? other.status !== "done" : relatedReady)),
  );

  const waitDay = $derived(serverDay(clock));
  const PROMINENCE = { overdue: 0, holding: 1, due: 2 } as const;
  const waits = $derived(
    (issue.waits ?? [])
      .map((wait) => ({ wait, ...describeWait(wait, waitDay) }))
      .sort((a, b) => PROMINENCE[a.state] - PROMINENCE[b.state]),
  );

  const shownBlockers = $derived(blockers.slice(0, MAX_HOLDS));
  const shownWaits = $derived(waits.slice(0, Math.max(0, MAX_HOLDS - shownBlockers.length)));
  const moreHolds = $derived(blockers.length + waits.length - shownBlockers.length - shownWaits.length);

  const WAIT_TONE = {
    holding: "hold-warn",
    due: "hold-accent",
    overdue: "hold-error",
  } as const;

  function open(field: SummaryField | undefined, e: MouseEvent) {
    // The window's click closes open menus; this one opens one.
    e.stopPropagation();
    onOpenDetails(field);
  }

  /** Shift-click previews; a related issue may live in another project. */
  function peek(e: MouseEvent, id: string) {
    if (!e.shiftKey) return;
    e.preventDefault();
    openPeek(id);
  }
</script>

<div class="-mt-1 mb-4 flex flex-col gap-3 min-w-0" data-testid="issue-summary">
  <div class="summary-line">
    {@render status()}

    {#if module}
      <a
        href={`#/${project}/modules/${module.id}`}
        use:navLink={navigate}
        class="summary-item summary-link" class:compact-module={busy}
        title={`Module: ${module.name}`}
        data-testid="issue-summary-module"
      >
        {#if module.emoji}<ProjectIcon value={module.emoji} size={14} class="shrink-0 text-[var(--text-muted)]" />{/if}
        <span class="summary-text">{module.name}</span>
      </a>
    {/if}

    {#if people.length > 0}
      {@const names = people.map(personName).join(", ")}
      <button
        type="button"
        class="summary-item summary-link"
        title={`Assigned to ${names}`}
        aria-label={`Assigned to ${names}. Show in Details`}
        data-testid="issue-summary-owner"
        onclick={(e) => open("assignee", e)}
      >
        <PersonAvatar person={people[0]} size="xs" />
        <span class="summary-text text-[var(--text)]">{personName(people[0])}</span>
        {#if people.length > 1}<span class="shrink-0 text-[var(--text-faint)]">+{people.length - 1}</span>{/if}
      </button>
    {:else if anyPerson}
      <button
        type="button"
        class="summary-item summary-link"
        title="A person must do this"
        aria-label="Assigned to any person. Show in Details"
        data-testid="issue-summary-owner"
        onclick={(e) => open("assignee", e)}
      >
        <User size={14} class="shrink-0 text-[var(--accent)]" />
        <span class="summary-text">Any person</span>
      </button>
    {/if}

    {#if loud}
      <button
        type="button"
        class="summary-item summary-link {issue.priority === 'urgent' ? 'text-[var(--error)]' : 'text-[var(--warn-text)]'}"
        title="Priority"
        aria-label={`Priority: ${priorityLabel(issue.priority)}. Show in Details`}
        data-testid="issue-summary-priority"
        onclick={(e) => open("priority", e)}
      >
        <PriorityIcon priority={issue.priority} />
        <span class="summary-text">{priorityLabel(issue.priority)}</span>
      </button>
    {/if}

    {#if due}
      <button
        type="button"
        class="summary-item summary-link {due.tone}"
        title={`Due ${formatDay(issue.target_date ?? "")}`}
        aria-label={`${due.text}. Show in Details`}
        data-testid="issue-summary-due"
        onclick={(e) => open("due", e)}
      >
        <CalendarDays size={14} class="shrink-0" />
        <span class="summary-text">{due.text}</span>
      </button>
    {/if}

    {#if claim}
      <span
        class="summary-item text-[var(--accent)]"
        title={claimTitle(claim)}
        data-testid="issue-summary-claim"
      >
        <Lock size={13} class="shrink-0" />
        <span class="summary-text">{claimHolder(claim)}</span>
        <span class="shrink-0 tabular-nums text-[var(--text-faint)]">{claimRemaining(claim, claimAt ?? clock)}</span>
      </span>
    {/if}

    {#if firstFeature}
      {@const all = planning.features.map((f) => f.title).join(", ")}
      <a
        href={`#${featureRoute(project, firstFeature.identifier)}`}
        use:navLink={navigate}
        class="summary-item summary-link"
        title={planning.features.length > 1 ? `Features: ${all}` : `Feature: ${firstFeature.title}`}
        data-testid="issue-summary-feature"
      >
        <FeatureIcon value={firstFeature.emoji} size={14} />
        <span class="summary-text">{firstFeature.title}</span>
        {#if planning.features.length > 1}<span class="shrink-0 text-[var(--text-faint)]">+{planning.features.length - 1}</span>{/if}
      </a>
    {/if}

    {#if firstMilestone}
      {@const all = planning.milestones.map((m) => m.title).join(", ")}
      <a
        href={`#${milestoneRoute(project, firstMilestone.identifier)}`}
        use:navLink={navigate}
        class="summary-item summary-link"
        title={planning.milestones.length > 1 ? `Milestones: ${all}` : `Milestone: ${firstMilestone.title}`}
        data-testid="issue-summary-milestone"
      >
        <MilestoneMark size={13} class="shrink-0" />
        <span class="summary-text">{firstMilestone.title}</span>
        {#if planning.milestones.length > 1}<span class="shrink-0 text-[var(--text-faint)]">+{planning.milestones.length - 1}</span>{/if}
      </a>
    {/if}

    {#if !busy}
      <span class="summary-item text-[var(--text-faint)]">
        <span aria-hidden="true">·</span>
        <span>Updated <TimeAgo date={issue.updated_at.replace(" ", "T")} /></span>
      </span>
    {/if}
  </div>

  {#if shownBlockers.length || shownWaits.length}
    <ul class="holds" data-testid="issue-holds" aria-label="What this issue is waiting on">
      {#each shownBlockers as { id, other } (id)}
        <li class="hold hold-warn" data-testid="issue-hold-blocker">
          <a
            href={`#/${projectCodeOf(id)}/issues/${id}`}
            use:navLink={navigate}
            class="hold-link"
            title={`${id}${other ? `: ${other.title}` : ""}  ·  Shift-click to preview`}
            onclick={(e) => peek(e, id)}
          >
            <span class="hold-kind">Blocked by</span>
            {#if other}<span class="hold-icon"><StatusIcon status={other.status} size={12} /></span>{/if}
            <span class="font-mono text-caption text-[var(--accent)] shrink-0">{id}</span>
            {#if other}<span class="hold-title">{other.title}</span>{/if}
          </a>
        </li>
      {/each}
      {#each shownWaits as { wait, state, headline } (wait.id)}
        <li class="hold {WAIT_TONE[state]}" data-testid="issue-hold-wait" data-wait-state={state}>
          <button type="button" class="hold-link" title="Show in Details" onclick={(e) => open("holds", e)}>
            <span class="hold-icon">
              {#if state === "overdue"}
                <CircleAlert size={13} />
              {:else if wait.kind === "user"}
                <Hourglass size={13} />
              {:else if state === "due"}
                <CalendarCheck size={13} />
              {:else}
                <CalendarClock size={13} />
              {/if}
            </span>
            <span class="hold-kind">{headline}</span>
            {#if wait.note}<span class="hold-title">{wait.note}</span>{/if}
          </button>
        </li>
      {/each}
      {#if moreHolds > 0}
        <li>
          <button type="button" class="hold-more" onclick={(e) => open("holds", e)}>
            {moreHolds} more in Details
          </button>
        </li>
      {/if}
    </ul>
  {/if}
</div>

<style>
  .summary-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: 0.625rem;
    row-gap: 0.375rem;
    min-width: 0;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
  }
  .summary-item {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
    max-width: min(16rem, 100%);
    white-space: nowrap;
    border-radius: 0.375rem;
    text-decoration: none;
  }
  .summary-link {
    padding: 0.125rem 0.375rem;
    margin-left: -0.375rem;
    transition: background-color 120ms;
    cursor: pointer;
  }
  .summary-link:focus-visible,
  .hold-link:focus-visible,
  .hold-more:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  @media (hover: hover) {
    .summary-link:hover {
      background: var(--bg-subtle);
    }
    .hold-link:hover .hold-title {
      color: var(--text);
    }
    .hold-more:hover {
      color: var(--text);
    }
  }
  /* Ellipsis on the text only; icons and counts keep their box. */
  .summary-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .summary-item > :global(:not(.summary-text)) {
    flex-shrink: 0;
  }

  .holds {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
  }
  .hold {
    border-left: 2px solid var(--border);
    padding: 0.125rem 0 0.125rem 0.75rem;
    min-width: 0;
  }
  .hold-warn {
    border-color: var(--warn);
    --hold-kind: var(--warn-text);
  }
  .hold-accent {
    border-color: var(--accent);
    --hold-kind: var(--accent);
  }
  .hold-error {
    border-color: var(--error);
    --hold-kind: var(--error);
  }
  .hold-link {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: 0.5rem;
    row-gap: 0.125rem;
    width: fit-content;
    max-width: 100%;
    min-width: 0;
    text-align: left;
    text-decoration: none;
    border-radius: 0.25rem;
    cursor: pointer;
  }
  .hold-kind {
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--hold-kind, var(--text-muted));
  }
  .hold-icon {
    display: inline-flex;
    align-self: center;
    flex-shrink: 0;
    color: var(--hold-kind, var(--text-muted));
  }
  .hold-title {
    min-width: 0;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    overflow-wrap: anywhere;
    transition: color 120ms;
  }
  /* A phone gives the title its own line under the label. */
  @media (max-width: 639px) {
    .summary-item.compact-module { display: none; }
    .summary-line :global(.summary-status) { margin-right: 0; }
    .hold-title {
      flex-basis: 100%;
    }
  }
  @media (max-width: 359px) {
    .summary-item > span[aria-hidden="true"] { display: none; }
  }
  .hold-more {
    font-size: var(--text-caption);
    color: var(--text-faint);
    padding-left: 0.875rem;
    border-radius: 0.25rem;
  }
</style>
