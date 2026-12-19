<script lang="ts">
  // LIF-543: newest agent actions in the window, as a vertical timeline.
  // Each item links to its entity through the hash route and navLink, so
  // modified clicks still open a new tab; gone entities render unlinked.

  import { FileText, Pencil, Plus, Check, Eye, Search, List, MessageSquare } from "lucide-svelte";
  import type { AgentActionKind, AgentRecentItem } from "../api";
  import { now } from "../now.svelte";
  import { navLink } from "../navLink";
  import { ownedName } from "../agentName";
  import { SERIES, groupReads, recentVerb, shortAgo } from "./activity";

  let {
    items,
    navigate,
  }: { items: AgentRecentItem[]; navigate: (path: string) => void } = $props();

  let groups = $derived(groupReads(items));
  const time = new Intl.DateTimeFormat(undefined, {
    day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit",
  });
  const ICON = { edit: Pencil, create: Plus, close: Check } as const;
  const COLOR = Object.fromEntries(SERIES.map((s) => [s.key, s.color])) as Record<AgentActionKind, string>;

  function iconFor(item: AgentRecentItem) {
    if (item.tool === "search") return Search;
    if (item.tool === "list_issues" || item.tool === "list_resources") return List;
    if (item.detail === "comment" || item.tool === "list_comments") return MessageSquare;
    if (item.kind === "read") return item.entity_type === "page" ? FileText : Eye;
    return ICON[item.kind];
  }
</script>

{#snippet body(item: AgentRecentItem, count: number)}
  {@const Icon = iconFor(item)}
  {@const age = shortAgo(item.at, now())}
  {@const at = new Date(item.at)}
  <span
    class="relative z-[1] size-8 shrink-0 rounded-lg bg-[var(--aa-tile)] flex items-center justify-center"
    style="color: {item.kind === 'read' ? 'var(--aa-text-2)' : COLOR[item.kind]}"
  >
    <Icon size={16} strokeWidth={2} />
  </span>
  <span class="min-w-0 flex-1 leading-snug pt-0.5">
    <span class="block text-[0.95rem] text-[var(--aa-text)] break-words">
      <span class="font-semibold">{ownedName(item.agent.display_name, item.agent.owner_username)}</span>
      {recentVerb(item)}
      {#if count > 1}
        <span class="inline-block px-1.5 rounded text-caption tabular-nums bg-[var(--aa-tile)] text-[var(--aa-text-2)]"
              title={`${count} reads of this scope at this time`}>×{count}</span>
      {/if}
    </span>
    <span class="block text-[0.95rem] text-[var(--aa-text)] break-words">
      {#if item.identifier}
        <span class="font-medium text-[var(--aa-link)] mr-1">{item.identifier}</span>
      {/if}
      {item.title ?? (item.identifier ? "" : "Untitled")}
    </span>
    {#if !Number.isNaN(at.getTime())}
      <time datetime={item.at} class="block text-[0.85rem] text-[var(--aa-text-2)] mt-1">
        {time.format(at)}{#if age} · {age}{/if}
      </time>
    {/if}
  </span>
{/snippet}

<ol class="relative flex flex-col">
  {#each groups as { item, count }, i (`${item.at}:${item.kind}:${item.entity_type}:${item.identifier ?? item.title}:${i}`)}
    <li class="relative">
      {#if i < groups.length - 1}
        <span aria-hidden="true" class="absolute left-4 top-[2.875rem] -bottom-0.5 w-px bg-[var(--aa-line)]"></span>
      {/if}
      {#if item.route}
        <a
          href="#{item.route}"
          use:navLink={navigate}
          class="flex items-start gap-3.5 px-2 py-2.5 -mx-2 rounded-lg hover:bg-[var(--aa-hover)] transition-colors"
        >
          {@render body(item, count)}
        </a>
      {:else}
        <div class="flex items-start gap-3.5 px-2 py-2.5 -mx-2">
          {@render body(item, count)}
        </div>
      {/if}
    </li>
  {/each}
</ol>
