<script lang="ts">
  // LIF-157 — audit-log timeline for issue/page detail.
  //
  // A quiet, text-first history: each entry is one line of "who did what
  // via which door", newest first, with a hairline gutter rail tying the
  // entries together. Field changes render old → new; status/priority
  // reuse the shared icon vocabulary; long values (descriptions, page
  // content) collapse behind a details-style expander instead of flooding
  // the page. Collapsed to the latest few entries by default — history
  // should be available, not loud.

  import type { Activity } from "./api";
  import { formatDate } from "./format";
  import { ownedName } from "./agentName";
  import TimeAgo from "./TimeAgo.svelte";
  import StatusIcon from "./StatusIcon.svelte";
  import PriorityIcon from "./PriorityIcon.svelte";
  import { History, ChevronDown } from "lucide-svelte";
  import { assignActivity } from "./issues/assignees";
  import { fieldLabel, parseStoredDiff, STORED_DIFF_FIELD } from "./linediff";
  import { isPlanningActivity, planningActivityText } from "./planning/shared/activity";

  let {
    items,
    /** How many entries show before the "Show all" expander. */
    initialCount = 6,
    /** The Feature or Milestone whose own feed this is: its rows leave out
     *  their own identifier ("marked C1 failed", not "... on PAY-MS-1"). */
    self,
  }: {
    items: Activity[];
    initialCount?: number;
    self?: string;
  } = $props();

  let expanded = $state(false);
  let visible = $derived(expanded ? items : items.slice(0, initialCount));

  /** Per-entry expansion for long old→new values (description/content). */
  let openValues = $state<Set<number>>(new Set());

  function toggleValue(id: number) {
    const next = new Set(openValues);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    openValues = next;
  }

  function actorName(a: Activity): string {
    return ownedName(a.actor_display_name || a.actor_username || "system", a.actor_owner_username);
  }

  /** Long-form fields get the expandable old/new treatment. */
  function isLongField(a: Activity): boolean {
    return a.field === "description" || a.field === "content" || a.field === STORED_DIFF_FIELD;
  }

  function shortValue(v: string | null, max = 80): string {
    if (!v) return "(none)";
    const flat = v.replace(/\n+/g, " ").trim();
    if (!flat) return "(none)";
    return flat.length > max ? flat.slice(0, max) + "…" : flat;
  }

  /** Human verb for the entry, excluding the value rendering. */
  function verb(a: Activity): string {
    // ── Plans: phrase step/plan mutations as readable diffs, not raw
    //    "created this plan_step" noise (LIF-177 follow-up). ──
    if (a.entity_type === "plan_step") {
      switch (a.action) {
        case "create":
          return "added step";
        case "delete":
          return "removed step";
        case "auto-complete":
          return "auto-completed a step (issue closed)";
        case "auto-reopen":
          return "reopened a step (issue reopened)";
        case "update":
          if (a.field === "done")
            return a.new_value === "1" ? "completed a step" : "reopened a step";
          if (a.field === "title") return "renamed a step";
          if (a.field === "description") return "edited a step’s description";
          if (a.field === "issue")
            return a.new_value ? "linked a step to" : "unlinked a step from";
          return `changed a step’s ${a.field}`;
      }
    }
    if (a.entity_type === "plan") {
      switch (a.action) {
        case "create":
          return "created this plan";
        case "delete":
          return "deleted the plan";
        case "auto-archive":
          return "archived the plan (anchor issue closed)";
        case "auto-complete":
          return "completed the plan (every step resolved)";
        case "auto-reopen":
          return "reopened the plan (a step reopened)";
        case "update":
          if (a.field === "status") return "set status to";
          if (a.field === "title") return "renamed the plan";
          if (a.field === "anchor_issue")
            return a.new_value ? "set anchor to" : "cleared the anchor";
          return `changed ${a.field}`;
      }
    }

    switch (a.action) {
      case "create":
        return a.entity_type === "comment" ? "commented" : `created this ${a.entity_type}`;
      case "delete":
        return a.entity_type === "comment" ? "deleted a comment" : `deleted ${a.entity_type}`;
      case "update":
        return a.entity_type === "comment"
          ? "edited a comment"
          : `changed ${fieldLabel(a.field)}`;
      case "attach":
        return "added label";
      case "detach":
        return "removed label";
      case "link":
        return `linked ${(a.field ?? "relates_to").replace("_", " ")}`;
      case "unlink":
        return `unlinked ${(a.field ?? "relates_to").replace("_", " ")}`;
      // LIF-484: user and date blockers. The value is the rendered wait.
      case "wait":
        return "started waiting on";
      case "unwait":
        return "stopped waiting on";
      // LIF-147: the value is "@username" or "human".
      case "assign":
      case "unassign":
        return assignActivity(a.action, a.action === "assign" ? a.new_value : a.old_value).verb;
      default:
        return a.action;
    }
  }

  /** Steps/plans carry a title in new_value (create) / old_value (delete);
   *  show it in quotes so "added step" reads as "added step “schema”". */
  function titleValue(a: Activity): string | null {
    if (a.entity_type !== "plan_step" && a.entity_type !== "plan") return null;
    if (a.action === "create") return a.new_value;
    if (a.action === "delete") return a.old_value;
    return null;
  }
</script>

{#if items.length > 0}
  <section class="mt-10">
    <!-- Header: same uppercase-tracking vocabulary as the sidebar field
         labels and list group headers. -->
    <div class="flex items-center gap-2 mb-4 pb-2 border-b border-[var(--border)]">
      <History size={13} class="text-[var(--text-faint)]" />
      <h2
        class="text-micro font-semibold uppercase tracking-widest
               text-[var(--text-muted)]"
      >
        Activity
      </h2>
      <span class="text-micro text-[var(--text-faint)] tabular-nums">
        {items.length}
      </span>
    </div>

    <ol class="m-0 p-0 list-none relative">
      <!-- Gutter rail: ties entries into one history, mirroring the
           comment thread's connector vocabulary. -->
      <div
        class="absolute left-[3px] top-1.5 bottom-1.5 w-px bg-[var(--border)]"
        aria-hidden="true"
      ></div>

      {#each visible as a (a.id)}
        <li class="relative pl-5 pb-3 last:pb-0">
          <!-- Timeline dot -->
          <span
            class="absolute left-0 top-[0.4375rem] size-[7px] rounded-full
                   border border-[var(--border)] bg-[var(--surface)]"
            aria-hidden="true"
          ></span>

          <div class="text-body-sm leading-relaxed wrap-anywhere text-[var(--text-muted)]">
            <!-- Actor -->
            <span class="font-medium text-[var(--text)]">{actorName(a)}</span>
            {#if a.actor_is_bot}
              <span
                class="inline-block align-middle text-micro font-semibold
                       uppercase tracking-wider px-1 py-px rounded
                       bg-[var(--accent-subtle)] text-[var(--accent)] mx-0.5"
              >
                agent
              </span>
            {/if}

            <!-- Verb + values -->
            {#if isPlanningActivity(a)}
              <!-- Feature and Milestone rows name both sides, so they read
                   right in the record's feed and in a linked Issue's. -->
              {@const planning = planningActivityText(a)!}
              {planning.verb}
              {#if planning.value}
                <span class="{/\s/.test(planning.value) ? '' : 'font-mono text-caption'} text-[var(--text)]">{planning.value}</span>
              {/if}
              {#if self && planning.target === self}
                {#if !planning.value}this {a.entity_type}{/if}
              {:else}
              {#if planning.joiner}{planning.joiner}{/if}
              {#if planning.target && planning.targetRoute}
                <a href={`#${planning.targetRoute}`} class="font-mono text-caption text-[var(--accent)] hover:underline">{planning.target}</a>
              {:else if planning.target}
                <span class="font-mono text-caption text-[var(--text)]">{planning.target}</span>
              {/if}
              {/if}
            {:else}
            {verb(a)}
            {/if}
            {#if isPlanningActivity(a)}
              <!-- phrased above -->
            {:else if titleValue(a)}
              <span class="text-[var(--text-faint)] italic">“{shortValue(titleValue(a), 60)}”</span>
            {:else if a.action === "update" && a.field === "done"}
              <!-- verb already reads "completed/reopened a step" -->
            {:else if a.action === "update" && (a.field === "issue" || a.field === "anchor_issue")}
              <span class="font-mono text-caption text-[var(--accent)]">{a.new_value ?? a.old_value}</span>
            {:else if a.action === "update" && a.field === "status" && a.entity_type === "plan"}
              <span class="capitalize text-[var(--text)] mx-0.5">{a.new_value}</span>
            {:else if a.action === "update" && a.field === "status"}
              <span class="inline-flex items-center gap-1 align-middle mx-0.5">
                <StatusIcon status={a.old_value ?? ""} size={12} />
                <span class="capitalize">{a.old_value}</span>
              </span>
              <span class="text-[var(--text-faint)]">→</span>
              <span class="inline-flex items-center gap-1 align-middle mx-0.5">
                <StatusIcon status={a.new_value ?? ""} size={12} />
                <span class="capitalize text-[var(--text)]">{a.new_value}</span>
              </span>
            {:else if a.action === "update" && a.field === "priority"}
              <span class="inline-flex items-center gap-1 align-middle mx-0.5">
                <PriorityIcon priority={a.old_value ?? "none"} size={12} />
                <span class="capitalize">{a.old_value}</span>
              </span>
              <span class="text-[var(--text-faint)]">→</span>
              <span class="inline-flex items-center gap-1 align-middle mx-0.5">
                <PriorityIcon priority={a.new_value ?? "none"} size={12} />
                <span class="capitalize text-[var(--text)]">{a.new_value}</span>
              </span>
            {:else if a.action === "update" && isLongField(a)}
              <button
                class="text-caption text-[var(--accent)] hover:underline
                       inline-flex items-center gap-0.5 align-baseline"
                onclick={() => toggleValue(a.id)}
              >
                {openValues.has(a.id) ? "hide" : "show"} change
                <ChevronDown
                  size={11}
                  class="transition-transform {openValues.has(a.id) ? 'rotate-180' : ''}"
                />
              </button>
            {:else if a.action === "update"}
              <span class="text-[var(--text-faint)]">{shortValue(a.old_value, 40)}</span>
              <span class="text-[var(--text-faint)]">→</span>
              <span class="text-[var(--text)]">{shortValue(a.new_value, 40)}</span>
            {:else if a.action === "attach" || a.action === "detach"}
              <span
                class="text-micro font-medium px-1.5 py-0.5 rounded-full
                       border border-[var(--border)] align-middle"
              >
                {a.action === "attach" ? a.new_value : a.old_value}
              </span>
            {:else if a.action === "link" || a.action === "unlink"}
              <span class="font-mono text-caption text-[var(--accent)]">
                {a.action === "link" ? a.new_value : a.old_value}
              </span>
            {:else if a.action === "wait" || a.action === "unwait"}
              <span class="text-[var(--text)]">
                {shortValue(a.action === "wait" ? a.new_value : a.old_value, 60)}
              </span>
            {:else if a.action === "assign" || a.action === "unassign"}
              {@const subject = assignActivity(a.action, a.action === "assign" ? a.new_value : a.old_value).subject}
              {#if subject}
                <span class="text-[var(--text)]">{subject}</span>
              {/if}
            {:else if a.action === "create" && a.entity_type === "comment"}
              <span class="text-[var(--text-faint)] italic">
                “{shortValue(a.new_value, 60)}”
              </span>
            {/if}

            <!-- Time + transport, quiet, at the end of the line -->
            <span
              class="text-caption text-[var(--text-faint)] whitespace-nowrap"
              title="{formatDate(a.ts)} · via {a.transport}"
            >
              · <TimeAgo date={a.ts} /> via {a.transport}
            </span>
          </div>

          <!-- Expanded old/new blocks for description/content edits -->
          {#if a.action === "update" && a.field === STORED_DIFF_FIELD && openValues.has(a.id)}
            <!-- Page content edits are stored as a diff (LIF-486) -->
            <div
              class="mt-2 mb-1 max-w-[640px] text-caption leading-relaxed rounded-md
                     border border-[var(--border)] overflow-hidden max-h-[200px] overflow-y-auto"
            >
              {#each parseStoredDiff(a.new_value ?? "") as row, i (i)}
                {#if row.kind === "fold"}
                  <div class="px-3 py-0.5 bg-[var(--bg-subtle)] text-micro text-[var(--text-faint)] select-none">
                    {row.count} unchanged line{row.count === 1 ? "" : "s"}
                  </div>
                {:else}
                  <div
                    class="px-3 whitespace-pre-wrap break-words min-h-[1.5em]
                           {row.kind === 'removed'
                      ? 'bg-[var(--error-bg)] text-[var(--text-muted)]'
                      : row.kind === 'added'
                        ? 'bg-[var(--success-bg)] text-[var(--text)]'
                        : 'text-[var(--text-muted)]'}"
                  >{row.text}</div>
                {/if}
              {/each}
            </div>
          {:else if a.action === "update" && isLongField(a) && openValues.has(a.id)}
            <div class="mt-2 mb-1 flex flex-col gap-1.5 max-w-[640px]">
              <div
                class="text-caption leading-relaxed px-3 py-2 rounded-md
                       border border-[var(--border)] bg-[var(--error-bg)]
                       text-[var(--text-muted)] whitespace-pre-wrap break-words
                       max-h-[200px] overflow-y-auto"
              >{a.old_value || "(empty)"}</div>
              <div
                class="text-caption leading-relaxed px-3 py-2 rounded-md
                       border border-[var(--border)] bg-[var(--success-bg)]
                       text-[var(--text)] whitespace-pre-wrap break-words
                       max-h-[200px] overflow-y-auto"
              >{a.new_value || "(empty)"}</div>
            </div>
          {/if}
        </li>
      {/each}
    </ol>

    {#if items.length > initialCount}
      <button
        class="mt-2 ml-5 text-caption text-[var(--text-muted)]
               hover:text-[var(--text)] inline-flex items-center gap-1
               transition-colors"
        onclick={() => { expanded = !expanded; }}
      >
        <ChevronDown
          size={12}
          class="transition-transform {expanded ? 'rotate-180' : ''}"
        />
        {expanded ? "Show recent only" : `Show all ${items.length} entries`}
      </button>
    {/if}
  </section>
{/if}
