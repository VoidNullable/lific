<script lang="ts">
  // LIF-157 — audit-log timeline for issue/page detail.
  //
  // A quiet, text-first history: each entry is one line of "who did what
  // via which door", newest first, with a hairline gutter rail tying the
  // entries together. The words are activityWords.ts's, with the replaced
  // value after them; long values (descriptions, page content) collapse
  // behind a details-style expander instead of flooding the page.
  // Collapsed to the latest few entries by default: history
  // should be available, not loud.

  import type { Activity } from "./api";
  import { formatDate } from "./format";
  import { ownedName } from "./agentName";
  import TimeAgo from "./TimeAgo.svelte";
  import ActivitySentence from "./ActivitySentence.svelte";
  import ActivityText from "./ActivityText.svelte";
  import { activityRoute, isLongText, pageRecord, previousParts, previousValue, wordsOnPage } from "./activityWords";
  import { History, ChevronDown } from "lucide-svelte";
  import { parseStoredDiff, STORED_DIFF_FIELD } from "./linediff";

  let {
    items,
    /** How many entries show before the "Show all" expander. */
    initialCount = 6,
    embedded = false,
    /** The Feature or Milestone whose own feed this is: its rows leave out
     *  their own identifier ("marked C1 failed", not "... on PAY-MS-1").
     *  The history of an issue, page or plan is recognized by its rows. */
    self,
  }: {
    items: Activity[];
    initialCount?: number;
    /** In a discussion the tab already carries the heading and count. */
    embedded?: boolean;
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

  function shortValue(v: string | null, max = 80): string {
    if (!v) return "(none)";
    const flat = v.replace(/\n+/g, " ").trim();
    if (!flat) return "(none)";
    return flat.length > max ? flat.slice(0, max) + "…" : flat;
  }

  const page = $derived(pageRecord(items, self, embedded));

  /** The page of another record a row names. Its identifier starts with its
   *  project's, which can differ from this page's. */
  function hrefOf(a: Activity): string | undefined {
    const route = activityRoute(a, a.entity_label?.split("-")[0] ?? "");
    return route ? `#${route}` : undefined;
  }
</script>

{#if items.length > 0}
  <section class={embedded ? "" : "mt-10"} aria-label="Activity">
    {#if !embedded}
      <div class="flex items-center gap-2 mb-4 pb-2 border-b border-[var(--border)]">
        <History size={13} class="text-[var(--text-faint)]" />
        <h2 class="text-micro font-semibold uppercase tracking-widest text-[var(--text-muted)]">
          Activity
        </h2>
        <span class="text-micro text-[var(--text-faint)] tabular-nums">
          {items.length}
        </span>
      </div>
    {/if}
    <ol class="m-0 p-0 list-none relative [overflow-wrap:anywhere]">
      <div
        class="absolute left-[3px] top-1.5 bottom-1.5 w-px bg-[var(--border)]"
        aria-hidden="true"
      ></div>

      {#each visible as a (a.id)}
        {@const words = wordsOnPage(a, page)}
        {@const was = previousValue(a)}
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

            <ActivitySentence {words} href={hrefOf(a)} />
            {#if a.entity_type === "comment" && a.action === "create"}
              <span class="text-[var(--text-faint)] italic">“{shortValue(a.new_value, 60)}”</span>
            {:else if words.title}
              <span class="text-[var(--text-faint)]">{words.title}</span>
            {/if}
            {#if was}<span class="text-[var(--text-faint)]">(was <ActivityText text={was} parts={previousParts(a, was)} quiet />)</span>{/if}
            {#if isLongText(a)}
              <button
                class="text-caption text-[var(--accent)] hover:underline
                       inline-flex items-center gap-0.5 align-baseline"
                aria-expanded={openValues.has(a.id)}
                onclick={() => toggleValue(a.id)}
              >
                {openValues.has(a.id) ? "hide" : "show"} change
                <ChevronDown
                  size={11}
                  class="transition-transform {openValues.has(a.id) ? 'rotate-180' : ''}"
                />
              </button>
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
          {:else if isLongText(a) && openValues.has(a.id)}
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
