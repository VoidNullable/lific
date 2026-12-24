<script lang="ts">
  // LIF-543: the agent roster. One row per bot: its tool's mark (a generic Bot
  // glyph for tools without one), name and owner, status pill, a sparkline of
  // the window, and the four action counts. The row lays itself out from the
  // roster's width in rem, so large text gets the narrow layout sooner.

  import { Bot } from "lucide-svelte";
  import ToolIcon from "../ToolIcon.svelte";
  import type { AgentSummary, AgentWindow } from "../api";
  import { now } from "../now.svelte";
  import Sparkline from "./Sparkline.svelte";
  import {
    SERIES,
    STATUS_LABEL,
    WINDOW_PHRASE,
    countNoun,
    possessive,
    statusDetail,
  } from "./activity";

  let { agents, win }: { agents: AgentSummary[]; win: AgentWindow } = $props();

  const DOT: Record<AgentSummary["status"], string> = {
    active: "var(--aa-active)",
    idle: "var(--aa-idle)",
    inactive: "var(--aa-text-3)",
  };
</script>

<ul class="flex flex-col border-t border-[var(--aa-line)]">
  {#each agents as agent (agent.user_id)}
    {@const name = agent.display_name || agent.username}
    {@const owner = agent.owner ? agent.owner.display_name || agent.owner.username : null}
    {@const detail = statusDetail(agent.status, agent.last_seen, now())}
    <li class="agent-row border-b border-[var(--aa-line)] py-4" data-agent={agent.username}>
      <span
        class="icon size-11 rounded-xl bg-[var(--aa-tile)] flex items-center justify-center
               {agent.status === 'inactive' ? 'text-[var(--aa-text-2)]' : 'text-[var(--aa-text)]'}"
        style="grid-area: icon"
      >
        <ToolIcon tool={agent.tool_id} size={20} fallback={Bot} />
      </span>

      <p class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 min-w-0 leading-tight [overflow-wrap:anywhere]" style="grid-area: name">
        <span class="text-[1rem] font-semibold text-[var(--aa-text)] min-w-0" title={agent.username}>{name}</span>
        {#if owner}
          <span class="text-[0.85rem] text-[var(--aa-text-2)] min-w-0">{possessive(owner)}</span>
        {/if}
      </p>

      <div class="flex flex-col items-start gap-1 mt-1.5 min-w-0" style="grid-area: status">
        <span
          class="inline-flex items-center gap-1.5 pl-2 pr-2.5 py-[3px] rounded-full text-[0.8rem] font-medium
                 text-[var(--aa-text)] bg-[var(--aa-tile)]"
        >
          <span class="size-2 rounded-full shrink-0" style="background: {DOT[agent.status]}"></span>
          {STATUS_LABEL[agent.status]}
        </span>
        {#if detail}
          <span class="text-[0.85rem] text-[var(--aa-text-2)] pl-1">{detail}</span>
        {/if}
      </div>

      <div class="spark" style="grid-area: spark">
        <Sparkline series={agent.series} label="{name}: actions over {WINDOW_PHRASE[win]}" class="w-full h-9" />
      </div>

      <dl class="counts grid grid-cols-4" style="grid-area: counts">
        {#each SERIES as s, i (s.key)}
          {@const v = agent.counts[s.key]}
          <div class="flex flex-col-reverse justify-end pl-3.5 border-[var(--aa-line)] {i > 0 ? 'border-l' : ''}">
            <dt class="text-[0.78rem] text-[var(--aa-text-2)] mt-0.5">{countNoun(s.key, v)}</dt>
            <dd class="text-[1.05rem] font-semibold tabular-nums leading-tight text-[var(--aa-text)] h-[1.3em] flex items-center">
              {#if v === 0}
                <span class="block w-2 h-[1.5px] rounded-full bg-[var(--aa-text-2)]" aria-label="none"></span>
              {:else}
                {v}
              {/if}
            </dd>
          </div>
        {/each}
      </dl>
    </li>
  {/each}
</ul>

<style>
  ul {
    container-type: inline-size;
  }
  .agent-row {
    display: grid;
    grid-template-columns: 2.75rem minmax(9rem, 1fr) minmax(5rem, 9rem) 18.5rem;
    grid-template-areas:
      "icon name spark counts"
      "icon status spark counts";
    align-items: center;
    column-gap: 1.25rem;
  }
  /* Too narrow for one line: the name takes the full width, the sparkline
     sits beside the status and the counts drop under both. */
  @container (max-width: 41.25rem) {
    .agent-row {
      grid-template-columns: 2.75rem minmax(0, 1fr) minmax(5.5rem, 25%);
      grid-template-areas:
        "icon name name"
        "icon status spark"
        ". counts counts";
      column-gap: 1rem;
    }
    .icon {
      align-self: start;
    }
    /* Lines the first count up with the name. */
    .counts {
      margin: 0.75rem 0 0 -0.875rem;
    }
  }
  /* Phones with large text: counts go two by two, with no dividers. */
  @container (max-width: 20rem) {
    .agent-row {
      grid-template-columns: 2.75rem minmax(0, 1fr);
      grid-template-areas:
        "icon name"
        "icon status"
        ". counts";
    }
    .spark {
      display: none;
    }
    .counts {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      row-gap: 0.75rem;
    }
    .counts > div {
      border-left-width: 0;
    }
  }
</style>
