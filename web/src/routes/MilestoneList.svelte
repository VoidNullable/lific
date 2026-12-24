<script lang="ts">
  // Milestones index (LIF-507): the project's delivery commitments, as rows
  // in the dashboard family (Home, Agent Activity), never cards. Each row
  // answers the Milestone page's question in miniature: how much of the
  // work is delivered, and whether acceptance agrees. Active commitments
  // first, then planned ones, then the closed record.
  //
  // Nothing here is required: a project reaches this page on purpose (the
  // palette, a link, or the sidebar row that appears once one exists).

  import { listMilestones, listProjects, type Milestone, type Project } from "../lib/api";
  import { getContext, tick, untrack } from "svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import SectionHeading from "../lib/planning/shared/SectionHeading.svelte";
  import { MilestoneMark, milestoneStatus } from "../lib/planning/shared/marks";
  import { milestoneRoute } from "../lib/planning/shared/routes";
  import { createMilestoneNamed } from "../lib/planning/shared/create";
  import { acceptanceSummary, groupMilestones, rowDate, workCount } from "../lib/planning/milestones/model";
  import { idColumnWidth } from "../lib/issues/idColumn";
  import { navLink } from "../lib/navLink";
  import { projectRole, loadProjectRole } from "../lib/projectRole.svelte";
  import { isSignedOut } from "../lib/signedOut";
  import { isTypingContext } from "../lib/shortcuts";
  import { startAutoRefresh } from "../lib/autoRefresh.svelte";
  import Breadcrumbs from "../lib/Breadcrumbs.svelte";
  import SignInButton from "../lib/SignInButton.svelte";
  import KeyHints from "../lib/planning/shared/KeyHints.svelte";
  import { CircleCheckBig, CircleDashed, CircleX, Plus } from "lucide-svelte";

  let {
    navigate,
    projectIdentifier,
  }: {
    navigate: (path: string) => void;
    projectIdentifier: string;
  } = $props();

  const topbarCtx = getContext<{ set: (s: import("svelte").Snippet | undefined) => void } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  let project = $state<Project | null>(null);
  let milestones = $state<Milestone[]>([]);
  let loading = $state(true);
  let error = $state("");
  let request = 0;

  let signedOut = $derived(isSignedOut());
  let canEdit = $derived(!signedOut && projectRole.canEdit);

  $effect(() => {
    const ident = projectIdentifier;
    untrack(() => void load(ident));
  });

  async function load(ident: string) {
    const mine = ++request;
    loading = true;
    error = "";
    const projRes = await listProjects();
    if (mine !== request) return;
    if (!projRes.ok) {
      error = projRes.error;
      loading = false;
      return;
    }
    const found = projRes.data.find((p) => p.identifier.toUpperCase() === ident.toUpperCase());
    if (!found) {
      error = `Project ${ident} not found`;
      loading = false;
      return;
    }
    project = found;
    loadProjectRole(found.id);
    await reload(mine);
    if (mine === request) loading = false;
  }

  async function reload(mine = request) {
    if (!project) return;
    const res = await listMilestones({ project_id: project.id, limit: 500 });
    if (mine !== request) return;
    if (!res.ok) {
      error = res.error;
      return;
    }
    milestones = res.data;
    error = "";
  }

  $effect(() =>
    startAutoRefresh({
      refresh: () => reload(),
      isBusy: () => creating,
      shouldRefresh: (event) =>
        event.type === "resync.required" ||
        (typeof event.project_id === "number" && event.project_id === project?.id),
    }),
  );

  let groups = $derived(groupMilestones(milestones));
  let idWidth = $derived(idColumnWidth(milestones.map((m) => m.identifier)));

  // ── Create from a name ──
  let creating = $state(false);
  let draft = $state("");
  let createBusy = $state(false);
  let createError = $state("");
  let inputEl = $state<HTMLInputElement | null>(null);
  let newButton = $state<HTMLButtonElement | null>(null);

  let createOpener: HTMLElement | null = null;

  async function startCreate() {
    if (!canEdit) return;
    createOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    creating = true;
    createError = "";
    await tick();
    inputEl?.focus();
  }

  async function cancelCreate() {
    creating = false;
    draft = "";
    createError = "";
    await tick();
    const back = createOpener?.isConnected ? createOpener : newButton;
    createOpener = null;
    back?.focus();
  }

  async function submitCreate() {
    if (!project || createBusy) return;
    const name = draft.trim();
    if (!name) {
      createError = "Name it first: the outcome you are committing to.";
      return;
    }
    createBusy = true;
    const res = await createMilestoneNamed(project, name);
    createBusy = false;
    if (!res.ok) {
      createError = res.error;
      return;
    }
    creating = false;
    draft = "";
    if (res.route) navigate(res.route);
  }

  // ── Keyboard: j/k between rows, Enter opens (native) ──
  let listEl = $state<HTMLDivElement | null>(null);
  function onKey(e: KeyboardEvent) {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return;
    if (isTypingContext()) return;
    if (e.key === "c" && canEdit && project && !creating && !loading && !error) {
      e.preventDefault();
      void startCreate();
      return;
    }
    if (e.key !== "j" && e.key !== "k") return;
    const rows = [...(listEl?.querySelectorAll<HTMLAnchorElement>("a[data-milestone-row]") ?? [])];
    if (rows.length === 0) return;
    const at = rows.indexOf(document.activeElement as HTMLAnchorElement);
    const next = e.key === "j" ? Math.min(rows.length - 1, at + 1) : Math.max(0, at === -1 ? 0 : at - 1);
    e.preventDefault();
    rows[next].focus();
    rows[next].scrollIntoView({ block: "nearest" });
  }

  const GROUP_NOTE: Record<string, string> = {
    active: "Committed: the starting scope is recorded.",
    planned: "Being assembled. Nothing is committed until activated.",
    closed: "Completed or cancelled, with their final figures.",
  };
</script>

<svelte:window onkeydown={onKey} />

{#snippet topbarContent()}
  <div class="flex items-center gap-2 sm:gap-3 px-3 sm:px-6 py-2 w-full min-h-12">
    <div class="flex items-center gap-1.5 min-w-0">
      <Breadcrumbs
        segments={[
          { label: projectIdentifier, href: `#/${projectIdentifier}/overview`, mono: true, hideBelowSm: true },
          { label: "Milestones" },
        ]}
      />
    </div>
    <div class="ml-auto flex items-center gap-2 shrink-0">
      {#if signedOut}
        <SignInButton />
      {:else if canEdit && project && !loading && !error && milestones.length > 0}
        <button
          bind:this={newButton}
          title="New milestone (C)"
          class="inline-flex items-center gap-1 h-8 px-3 rounded-md text-body-sm font-medium
                 text-[var(--btn-success-text)] bg-[var(--btn-success)] hover:bg-[var(--btn-success-hover)]
                 transition-colors motion-safe:active:scale-[0.97]"
          onclick={startCreate}
          aria-expanded={creating}
          data-new-milestone
        >
          <Plus size={14} class="shrink-0" /> Milestone
        </button>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet composer()}
  <!-- The same inline name row as the Features index. -->
  <form
    class="composer flex flex-wrap items-center gap-x-3 gap-y-1.5 py-2.5 px-2 border-b border-[var(--border)]"
    onsubmit={(e) => {
      e.preventDefault();
      void submitCreate();
    }}
    data-milestone-composer
  >
    <MilestoneMark size={15} class="shrink-0 text-[var(--text-muted)]" />
    <label for="ms-new-name" class="sr-only">Milestone name</label>
    <input
      id="ms-new-name"
      bind:this={inputEl}
      bind:value={draft}
      class="flex-1 min-w-[12rem] bg-transparent outline-none text-body-sm font-medium text-[var(--text)]
             placeholder:text-[var(--text-faint)] placeholder:font-normal"
      placeholder="Name the outcome, like Refunds pilot"
      autocomplete="off"
      maxlength="200"
      aria-invalid={createError ? "true" : undefined}
      aria-describedby="ms-new-hint"
      disabled={createBusy}
      onkeydown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          void cancelCreate();
        }
      }}
    />
    <span class="pointer-coarse:hidden text-micro text-[var(--text-faint)]">Enter to create · Esc to cancel</span>
    <button
      type="submit"
      class="text-caption font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-2.5 py-1 rounded-md
             hover:bg-[var(--btn-success-hover)] transition-colors disabled:opacity-50"
      disabled={createBusy}
    >
      {createBusy ? "Creating…" : "Create"}
    </button>
    <button
      type="button"
      class="text-caption text-[var(--text-muted)] px-2 py-1 rounded-md hover:bg-[var(--bg-subtle)] hover:text-[var(--text)] transition-colors"
      onclick={cancelCreate}
    >
      Cancel
    </button>
    <p
      id="ms-new-hint"
      class="basis-full m-0 pl-[1.6rem] text-caption {createError ? 'text-[var(--error)]' : 'text-[var(--text-faint)]'}"
      role={createError ? "alert" : undefined}
    >
      {createError || "Goal, dates, work and checks are set on its page. Nothing is committed until you activate it."}
    </p>
  </form>
{/snippet}

<div class="milestones relative h-full overflow-y-auto" data-milestone-list>
  <div class="page max-w-[1320px] mx-auto pt-7 pb-14">
    <header class="pb-5 border-b border-[var(--border)]">
      <h1 class="font-display text-display font-semibold tracking-tight leading-tight text-[var(--text)]">Milestones</h1>
      <p class="mt-1 text-[0.95rem] text-[var(--text-muted)] max-w-[72ch]">
        Agreed outcomes: the work each one covers, and the checks that say it is done.
      </p>
    </header>

    {#if creating}{@render composer()}{/if}

    {#if loading}
      <div class="pt-6 flex flex-col gap-4" aria-busy="true">
        <Skeleton variant="bar" class="h-6 w-40 mb-1" />
        {#each [0, 1, 2] as row (row)}
          <div class="flex items-center gap-3">
            <Skeleton variant="bar" class="h-3 w-[8ch] shrink-0" />
            <Skeleton variant="bar" class="h-3 flex-1 max-w-[420px]" />
          </div>
        {/each}
      </div>
    {:else if error}
      <ErrorState title="Couldn’t load milestones" message={error}>
        <button
          class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)] px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors"
          onclick={() => load(projectIdentifier)}
        >
          Try again
        </button>
      </ErrorState>
    {:else if milestones.length === 0}
      {#if !creating}
        <section class="py-10 flex flex-col items-start gap-2 max-w-[56ch]" data-milestones-empty>
          <p class="text-heading font-medium text-[var(--text)]">No milestones in {projectIdentifier} yet</p>
          <p class="text-[0.95rem] text-[var(--text-muted)] leading-relaxed">
            Use one when people agree on an outcome and what would count as done, such as a pilot. Ordinary Issues and Plans don’t need one.
          </p>
          {#if canEdit}
            <button
              class="mt-2 inline-flex items-center gap-1.5 h-8 px-3 rounded-md text-body-sm text-[var(--text-muted)] border border-[var(--border)]
                     hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
              onclick={startCreate}
            >
              <Plus size={14} class="shrink-0" /> New milestone
            </button>
          {/if}
        </section>
      {/if}
    {:else}
      <div bind:this={listEl} class="list" style:--id-width={idWidth}>
        {#each groups as group (group.key)}
          <section class="pt-6" aria-labelledby="ms-group-{group.key}" data-milestone-group={group.key}>
            <SectionHeading id="ms-group-{group.key}" title={group.title} count={group.rows.length} note={GROUP_NOTE[group.key]} />
            <ol class="rows">
              {#each group.rows as m (m.id)}
                {@const status = milestoneStatus(m.status)}
                {@const work = workCount(m)}
                {@const acceptance = acceptanceSummary(m.check_summary)}
                {@const date = rowDate(m)}
                {@const pct = work.counted ? (work.delivered / work.counted) * 100 : 0}
                <li>
                  <a
                    href="#{milestoneRoute(projectIdentifier, m.identifier)}"
                    use:navLink={navigate}
                    class="row"
                    class:closed={m.status === "completed" || m.status === "cancelled"}
                    data-milestone-row={m.identifier}
                  >
                    <span class="glyph" style:color={status.color} title={status.label}>
                      <status.icon size={14} />
                      <span class="sr-only">{status.label}</span>
                    </span>
                    <span class="ident">{m.identifier}</span>
                    <span class="name">
                      <span class="title" title={m.title}>{m.title}</span>
                      {#if m.goal}<span class="goal" title={m.goal}>{m.goal}</span>{/if}
                    </span>
                    <span class="facts">
                      <span class="work" title="{work.delivered} of {work.counted} Issues delivered">
                        {#if m.status === "planned"}
                          <span class="text-[var(--text-faint)]">{work.counted} {work.counted === 1 ? "Issue" : "Issues"} planned</span>
                        {:else if work.counted === 0}
                          <span class="text-[var(--text-faint)]">No Issues</span>
                        {:else}
                          <span class="meter" aria-hidden="true">
                            <span class="fill" style:width="{pct}%"></span>
                          </span>
                          <span><b>{work.delivered} of {work.counted}</b> delivered</span>
                        {/if}
                      </span>
                      <span class="accept {acceptance.tone}">
                        {#if acceptance.tone === "failed"}
                          <CircleX size={13} class="shrink-0" />
                        {:else if acceptance.tone === "passed"}
                          <CircleCheckBig size={13} class="shrink-0" />
                        {:else if acceptance.tone === "pending"}
                          <CircleDashed size={13} class="shrink-0" />
                        {/if}
                        {acceptance.text}
                      </span>
                    </span>
                    <span class="date" class:draft={date?.draft}>{date?.text ?? ""}</span>
                  </a>
                </li>
              {/each}
            </ol>
          </section>
        {/each}
        <KeyHints
          hints={[
            { keys: ["J", "K"], label: "move" },
            { keys: ["Enter"], label: "open" },
            ...(canEdit ? [{ keys: ["C"], label: "new milestone" }] : []),
          ]}
        />
      </div>
    {/if}
  </div>
</div>

<style>
  .milestones {
    --chart-hover: color-mix(in oklab, var(--text) 4.5%, transparent);
    --chart-tile: color-mix(in oklab, var(--text) 7.5%, transparent);
    /* Sized by the space the dock leaves, not the viewport. */
    container: ms-index / inline-size;
  }
  .page {
    padding-inline: 1rem;
  }
  @container ms-index (min-width: 480px) {
    .page {
      padding-inline: 1.5rem;
    }
  }
  @container ms-index (min-width: 720px) {
    .page {
      padding-inline: 2.5rem;
    }
  }
  /* Wide rows: the two facts sit in their own grid columns. */
  .facts {
    display: contents;
  }
  .list {
    container-type: inline-size;
  }
  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
    border-top: 1px solid var(--border);
  }
  .row {
    display: grid;
    grid-template-columns: 16px var(--id-width, 9ch) minmax(0, 1fr) 11rem 11rem 7rem;
    column-gap: 0.75rem;
    align-items: center;
    padding: 0.625rem 0.25rem;
    border-bottom: 1px solid var(--border);
    color: inherit;
    text-decoration: none;
    outline: none;
    transition: background-color 120ms ease;
  }
  .row:active {
    background: var(--chart-tile);
  }
  .row:focus-visible {
    box-shadow: inset 0 0 0 2px var(--accent);
    border-radius: 0.375rem;
  }
  @media (hover: hover) {
    .row:hover {
      background: var(--chart-hover);
    }
  }
  .glyph {
    display: flex;
  }
  .ident {
    font-family: var(--font-mono);
    font-size: var(--text-caption);
    color: var(--text-faint);
    white-space: nowrap;
  }
  .name {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .title {
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .goal {
    font-size: var(--text-caption);
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .closed .title {
    color: var(--text-muted);
  }
  .work,
  .accept,
  .date {
    font-size: var(--text-caption);
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }
  .work b {
    color: var(--text);
    font-weight: 600;
  }
  .meter {
    width: 3rem;
    height: 4px;
    border-radius: 2px;
    background: var(--chart-tile);
    overflow: hidden;
    flex-shrink: 0;
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--success);
  }
  .accept {
    gap: 0.375rem;
  }
  .accept.failed {
    color: var(--error);
    font-weight: 500;
  }
  .accept.passed {
    color: var(--success);
  }
  .accept.pending,
  .accept.none {
    color: var(--text-faint);
  }
  .date {
    justify-content: flex-end;
    color: var(--text-faint);
  }
  .date.draft {
    text-decoration: underline dashed var(--text-faint);
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }
  /* Narrow: name and goal on their own lines, the three facts under them. */
  @container (max-width: 760px) {
    .row {
      grid-template-columns: 16px minmax(0, 1fr) auto;
      grid-template-areas:
        "glyph ident date"
        "glyph name name"
        "glyph facts facts";
      row-gap: 0.25rem;
      align-items: start;
      min-height: 2.5rem;
    }
    .glyph {
      grid-area: glyph;
      padding-top: 0.15rem;
    }
    .ident {
      grid-area: ident;
    }
    .date {
      grid-area: date;
    }
    .name {
      grid-area: name;
    }
    .title,
    .goal {
      white-space: normal;
    }
    /* Delivery and acceptance share a line while they fit, and wrap
       instead of overlapping when they don't. */
    .facts {
      grid-area: facts;
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 0.25rem 1rem;
      min-width: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .row {
      transition: none;
    }
  }
</style>
