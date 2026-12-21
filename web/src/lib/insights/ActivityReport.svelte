<script lang="ts">
  import { ArrowRight, Bot, UserRound } from "lucide-svelte";
  import type { InsightsReport } from "../api";
  import type { PageRow } from "../sync/types";
  import { ownedName } from "../agentName";
  import TimeAgo from "../TimeAgo.svelte";
  import { navLink } from "../navLink";
  import { statusLabel } from "../issues/grouping";
  import { count, pageRow, type Inspect } from "./report";

  let { data, project, inspect, navigate }: {
    data: InsightsReport;
    project: string;
    inspect: Inspect;
    navigate: (path: string) => void;
  } = $props();

  const pages = $derived(data.details.pages.filter(p => !p.conventions)
    .sort((a, b) => b.updated_at.localeCompare(a.updated_at) || b.id - a.id));
  const start = $derived(data.details.weeks[0].week_start);
  const recent = $derived(pages.filter(p => p.updated_at >= start));
  const created = $derived(pages.filter(p => p.created_at >= start));
  const groups = $derived(["draft", "active", "complete", "archived"].map(status => ({
    status, pages: pages.filter(p => p.status === status),
  })).filter(s => s.pages.length));

  function show(title: string, rows: PageRow[]) {
    inspect({ title: `${title} · ${rows.length}`, note: "Most recently edited first.", rows: rows.map(p => pageRow(project, p)) });
  }
</script>

{#if pages.length}
  <section class="ir-section" aria-labelledby="ir-pages" data-testid="insight-pages">
    <div class="ir-head">
      <h2 id="ir-pages">Pages</h2>
      <a class="ir-action" href="#/{project}/pages" use:navLink={navigate}>Browse pages <ArrowRight size={14} /></a>
    </div>
    <div class="counts">
      <button onclick={() => show("All pages", pages)}>{count(pages.length, "page")}</button>
      <button disabled={!created.length} onclick={() => show("Created in this period", created)}>{created.length} created</button>
      <button disabled={!recent.length} onclick={() => show("Last edited in this period", recent)}>{recent.length} edited</button>
    </div>
    <div class="counts types">
      {#each groups as g}
        <button onclick={() => show(statusLabel(g.status), g.pages)}>{statusLabel(g.status)} <b>{g.pages.length}</b></button>
      {/each}
    </div>
    {#each recent.slice(0, 4) as p (p.id)}
      <a class="line" href="#/{project}/pages/{p.id}" use:navLink={navigate}>
        <span class="title">{p.title}</span>
        <TimeAgo date={p.updated_at} class="shrink-0 text-caption text-[var(--text-faint)]" />
      </a>
    {/each}
    <p class="ir-note">Edited includes newly created pages. This list counts each page once, including archived pages. Changes to Conventions appear only in the chart.</p>
  </section>
{/if}

<section class="ir-section" aria-labelledby="ir-actors" data-testid="insight-actors">
  <div class="ir-head">
    <h2 id="ir-actors">People and agents</h2>
    <a class="ir-action" href="#/{project}/activity" use:navLink={navigate}>Activity log <ArrowRight size={14} /></a>
  </div>
  {#if data.top_actors.length}
    <p class="ir-note">Up to ten accounts by recorded changes in this period. One edit can change several fields.</p>
    {#each data.top_actors as a (a.actor_user_id)}
      <div class="line">
        {#if a.is_bot}<Bot size={16} class="shrink-0 text-[var(--accent)]" aria-label="Agent" />
        {:else}<UserRound size={15} class="shrink-0 text-[var(--text-muted)]" />{/if}
        <span class="title">
          {ownedName(a.display_name || a.username || "System", a.owner_username)}
          <span class="last">Last change <TimeAgo date={a.last_ts} /></span>
        </span>
        <span class="actions">{count(a.actions, "change")}</span>
      </div>
    {/each}
  {:else}
    <p class="ir-note">No changes recorded in this period.</p>
  {/if}
</section>

<style>
  .counts, .line { display: flex; align-items: center; gap: 0.55rem; font-size: var(--text-body); }
  .counts { flex-wrap: wrap; gap: 0.2rem 1.1rem; }
  .counts button { padding-block: 0.45rem; }
  .counts button:disabled { color: var(--text-faint); cursor: default; }
  .types { color: var(--text-muted); font-size: var(--text-body-sm); margin-bottom: 0.8rem; }
  .types b { font-weight: 550; margin-left: 0.3rem; color: var(--text); }
  .line { padding-block: 0.8rem; border-top: 1px solid var(--border); color: var(--text); }
  .title { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .last, .actions { font-size: var(--text-body-sm); color: var(--text-muted); }
  .last { margin-left: 0.6rem; font-size: var(--text-caption); }
  .ir-note { margin-block: 0.4rem 0.95rem; }
  @media (hover:hover) {
    button:enabled:hover, a.line:hover { text-decoration: underline; text-underline-offset: 3px; }
  }
  @container (width < 37rem) {
    .last { display: block; margin: 0.2rem 0 0; }
    .counts { font-size: var(--text-body-sm); }
    .actions { font-size: var(--text-caption); }
  }
</style>
