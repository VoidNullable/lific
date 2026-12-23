<script lang="ts">
  // Full filter modal (LIF-222 follow-up). Replaces the cramped 280px filter
  // popover with a roomy centered dialog so each status / priority can carry a
  // one-line description, making the vocabulary self-documenting. Chrome and
  // interaction model mirror IssuePickerModal / CommandPalette (dimmed
  // backdrop, centered card, Esc to close, click-outside to dismiss) so the
  // modals feel like one family.
  //
  // Reads + mutates the shared IssueListState (`view`) directly, same as the
  // old inline popover did; data-derived inputs (labels, modules) come in as
  // props.
  import { X, Check, Layers, CircleDotDashed, Bot, User, UserCheck, Search } from "lucide-svelte";
  import StatusIcon from "../StatusIcon.svelte";
  import PriorityIcon from "../PriorityIcon.svelte";
  import {
    STATUSES,
    PRIORITIES,
    STATUS_UNRESOLVED,
    STATUS_DESCRIPTIONS,
    UNRESOLVED_DESCRIPTION,
    PRIORITY_DESCRIPTIONS,
  } from "./grouping";
  import type { IssueListState } from "./state.svelte";
  import type { IssueAssignee, Label, Module } from "../api";
  import { safeLabelColor } from "../labelColors";
  import { currentUser } from "../userState";
  import { sheetDrag } from "../actions/sheetdrag";
  import PersonAvatar from "./PersonAvatar.svelte";
  import {
    ASSIGNEE_FILTER_HUMAN,
    ASSIGNEE_FILTER_ME,
    ASSIGNEE_FILTER_NONE,
    filterUsername,
    personFilter,
    personName,
  } from "./assignees";

  let {
    view,
    labels,
    modules,
    assignees = [],
    priorityCssColor,
  }: {
    view: IssueListState;
    labels: Label[];
    modules: Module[];
    /** LIF-147: people named on this project's issues. */
    assignees?: IssueAssignee[];
    priorityCssColor: (p: string) => string;
  } = $props();

  // LIF-147: "Me" has its own row, so the people list leaves you out. A
  // stored filter naming someone no longer assigned anywhere still gets a
  // row, so it can be seen and cleared.
  //
  // Every section is multi-select: an issue matches a section when it
  // matches any checked row ("urgent" and "high" shows both). "Any" clears
  // the section.
  const ASSIGNEE_CHOICES = [
    { value: ASSIGNEE_FILTER_ME, label: "Me", hint: "Issues that name you." },
    { value: ASSIGNEE_FILTER_HUMAN, label: "Needs a person", hint: "For any person or for named people." },
    { value: ASSIGNEE_FILTER_NONE, label: "Any agent", hint: "Unassigned. Agents can pick these up." },
  ];
  let filterPeople = $derived.by(() => {
    const others = assignees.filter((a) => a.user_id !== $currentUser?.id);
    for (const value of view.filterAssignee) {
      const stored = filterUsername(value);
      if (stored && !others.some((a) => a.username.toLowerCase() === stored.toLowerCase())) {
        others.push({ user_id: -1, username: stored });
      }
    }
    return others;
  });

  let filterCount = $derived(view.activeFilterCount() + (view.searchQuery.trim() ? 1 : 0));
  let panel = $state<HTMLDivElement | null>(null);
  $effect(() => {
    if (!panel) return;
    const opener = document.activeElement;
    panel.focus({ preventScroll: true });
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus({ preventScroll: true });
    };
  });

  function close() {
    view.filterOpen = false;
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab" && panel) {
      const controls = [...panel.querySelectorAll<HTMLElement>("button:enabled, input:enabled")]
        .filter((el) => el.getClientRects().length);
      const first = controls[0], last = controls.at(-1);
      if (e.shiftKey && (e.target === first || e.target === panel)) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && e.target === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }
</script>

{#if view.filterOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <div
    class="fixed inset-0 z-[100] bg-black/25 flex items-end justify-center
           sm:items-start sm:pt-[9dvh] sm:px-4"
    onclick={(e) => {
      e.stopPropagation();
      if (e.target === e.currentTarget) close();
    }}
    onkeydown={onKeydown}
  >
    <!-- On phones the search field comes first in the scrolling sheet. -->
    <div
      bind:this={panel}
      tabindex="-1"
      role="dialog"
      aria-modal="true"
      aria-label="Filters"
      class="w-full max-h-[85dvh] flex flex-col outline-none
             bg-[var(--surface)] border-t border-[var(--border)]
             rounded-t-2xl shadow-[0_-8px_48px_rgba(0,0,0,0.28)] overflow-hidden
             sm:max-w-[640px] sm:max-h-[82dvh] sm:border sm:rounded-xl
             sm:shadow-[0_16px_48px_rgba(0,0,0,0.28)]"
    >
      <!-- The handle and title row drag the sheet down to close it, while it
           is a bottom sheet. Mirrors PeekPanel. -->
      <div
        class="shrink-0"
        use:sheetDrag={{ sheet: () => (matchMedia("(width < 40rem)").matches ? panel : null), onDismiss: close }}
      >
      <div class="sm:hidden flex justify-center pt-2 pb-0.5">
        <div class="h-1 w-9 rounded-full bg-[var(--border)]"></div>
      </div>

      <!-- Header -->
      <div
        class="shrink-0 flex items-center gap-3 px-5 py-3.5 border-b border-[var(--border)]"
      >
        <h2 class="text-body-lg font-semibold text-[var(--text)]">Filters</h2>
        {#if filterCount > 0}
          <span
            class="grid place-items-center min-w-[1.05rem] h-[1.05rem] px-1
                   rounded-full bg-[var(--accent)] text-[var(--accent-text)]
                   font-mono text-micro leading-none tabular-nums"
          >
            {filterCount}
          </span>
          <button
            class="text-caption text-[var(--text-muted)] hover:text-[var(--text)]
                   transition-colors"
            onclick={() => view.clearFilters()}
          >
            Clear all
          </button>
        {/if}
        <button
          class="ml-auto size-11 sm:size-7 grid place-items-center rounded-md
                 text-[var(--text-muted)] hover:text-[var(--text)]
                 hover:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Close filters"
          onclick={close}
        >
          <X size={15} />
        </button>
      </div>
      </div>

      <!-- Body -->
      <div
        class="flex-1 min-h-0 overflow-y-auto overscroll-contain
               px-5 py-4 grid grid-cols-1 sm:grid-cols-2 gap-x-6 gap-y-5"
      >
        <!-- Issue search. Phones have no search field in the toolbar (the
             header's magnifier searches the workspace), so it lives here
             with the filters it combines with. -->
        <section class="md:hidden sm:col-span-2">
          <label class="relative block group/search">
            <span class="sr-only">Search issues</span>
            <span class="absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none text-[var(--text-faint)]
                         group-focus-within/search:text-[var(--accent)] transition-colors">
              <Search size={15} />
            </span>
            <input
              type="search"
              placeholder="Search issues"
              enterkeyhint="search"
              aria-label="Search issues"
              data-filter-search
              bind:value={view.searchQuery}
              onkeydown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  close();
                }
              }}
              class="w-full h-11 pl-10 pr-3 text-body rounded-lg
                     border border-[var(--border)] bg-[var(--bg)]
                     text-[var(--text)] placeholder:text-[var(--text-faint)]
                     focus:border-[var(--accent)] focus:shadow-[0_0_0_3px_var(--accent-subtle)]
                     outline-none transition-[border-color,box-shadow]"
            />
          </label>
        </section>

        <!-- STATUS -->
        <section>
          <div class="px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
            Status
          </div>
          <div class="flex flex-col gap-0.5">
            <!-- Any -->
            <button
              class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                     {view.filterStatus.length === 0
                ? 'bg-[var(--accent-subtle)]'
                : 'hover:bg-[var(--bg-subtle)]'}"
              onclick={() => (view.filterStatus = [])}
            >
              <span class="size-4 mt-0.5 shrink-0"></span>
              <span class="flex-1 min-w-0">
                <span class="block text-body-sm font-medium text-[var(--text)]">Any</span>
                <span class="block text-caption text-[var(--text-faint)]">No status filter.</span>
              </span>
              {#if view.filterStatus.length === 0}
                <Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />
              {/if}
            </button>

            <!-- Unresolved (status group) -->
            <button
              class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                     {view.filterStatus.includes(STATUS_UNRESOLVED)
                ? 'bg-[var(--accent-subtle)]'
                : 'hover:bg-[var(--bg-subtle)]'}"
              onclick={() => view.toggleStatusFilter(STATUS_UNRESOLVED)}
            >
              <CircleDotDashed size={16} class="mt-0.5 shrink-0 text-[var(--accent)]" />
              <span class="flex-1 min-w-0">
                <span class="block text-body-sm font-medium text-[var(--text)]">Unresolved</span>
                <span class="block text-caption text-[var(--text-faint)]">{UNRESOLVED_DESCRIPTION}</span>
              </span>
              {#if view.filterStatus.includes(STATUS_UNRESOLVED)}
                <Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />
              {/if}
            </button>

            {#each STATUSES as s (s)}
              {@const active = view.filterStatus.includes(s)}
              <button
                class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                onclick={() => view.toggleStatusFilter(s)}
              >
                <span class="mt-0.5 shrink-0"><StatusIcon status={s} size={16} /></span>
                <span class="flex-1 min-w-0">
                  <span class="block text-body-sm font-medium capitalize text-[var(--text)]">{s}</span>
                  <span class="block text-caption text-[var(--text-faint)]">{STATUS_DESCRIPTIONS[s] ?? ""}</span>
                </span>
                {#if active}
                  <Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />
                {/if}
              </button>
            {/each}
          </div>
        </section>

        <!-- PRIORITY -->
        <section>
          <div class="px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
            Priority
          </div>
          <div class="flex flex-col gap-0.5">
            <button
              class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                     {view.filterPriority.length === 0
                ? 'bg-[var(--accent-subtle)]'
                : 'hover:bg-[var(--bg-subtle)]'}"
              onclick={() => (view.filterPriority = [])}
            >
              <span class="size-4 mt-0.5 shrink-0"></span>
              <span class="flex-1 min-w-0">
                <span class="block text-body-sm font-medium text-[var(--text)]">Any</span>
                <span class="block text-caption text-[var(--text-faint)]">No priority filter.</span>
              </span>
              {#if view.filterPriority.length === 0}
                <Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />
              {/if}
            </button>

            {#each PRIORITIES as p (p)}
              {@const active = view.filterPriority.includes(p)}
              <button
                class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                onclick={() => view.togglePriorityFilter(p)}
              >
                <span class="mt-0.5 shrink-0"><PriorityIcon priority={p} size={16} /></span>
                <span class="flex-1 min-w-0">
                  <span
                    class="block text-body-sm font-medium capitalize"
                    style="color: {priorityCssColor(p)}"
                  >{p}</span>
                  <span class="block text-caption text-[var(--text-faint)]">{PRIORITY_DESCRIPTIONS[p] ?? ""}</span>
                </span>
                {#if active}
                  <Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />
                {/if}
              </button>
            {/each}
          </div>
        </section>

        <!-- ASSIGNEE (LIF-147) -->
        <section data-testid="filter-assignee">
          <div class="px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
            Assignee
          </div>
          <div class="flex flex-col gap-0.5">
            <button
              class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                     {view.filterAssignee.length === 0 ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
              onclick={() => (view.filterAssignee = [])}
            >
              <span class="size-4 mt-0.5 shrink-0"></span>
              <span class="flex-1 min-w-0">
                <span class="block text-body-sm font-medium text-[var(--text)]">Any</span>
                <span class="block text-caption text-[var(--text-faint)]">No assignee filter.</span>
              </span>
              {#if view.filterAssignee.length === 0}<Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />{/if}
            </button>
            {#each ASSIGNEE_CHOICES as choice (choice.value)}
              {@const active = view.filterAssignee.includes(choice.value)}
              <button
                class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                data-assignee-filter={choice.value}
                onclick={() => view.toggleAssigneeFilter(choice.value)}
              >
                <span class="mt-0.5 shrink-0 text-[var(--text-muted)]">
                  {#if choice.value === ASSIGNEE_FILTER_ME}
                    <UserCheck size={16} />
                  {:else if choice.value === ASSIGNEE_FILTER_HUMAN}
                    <User size={16} />
                  {:else}
                    <Bot size={16} />
                  {/if}
                </span>
                <span class="flex-1 min-w-0">
                  <span class="block text-body-sm font-medium text-[var(--text)]">{choice.label}</span>
                  <span class="block text-caption text-[var(--text-faint)]">{choice.hint}</span>
                </span>
                {#if active}<Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />{/if}
              </button>
            {/each}
            {#each filterPeople as person (person.username)}
              {@const value = personFilter(person.username)}
              {@const active = view.filterAssignee.some((v) => v.toLowerCase() === value.toLowerCase())}
              <button
                class="w-full flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                data-assignee-filter={value}
                onclick={() => view.toggleAssigneeFilter(value)}
              >
                <PersonAvatar {person} size="xs" />
                <span class="flex-1 min-w-0 truncate text-body-sm font-medium text-[var(--text)]">
                  {personName(person)}
                </span>
                {#if active}<Check size={14} class="shrink-0 text-[var(--accent)]" />{/if}
              </button>
            {/each}
          </div>
        </section>

        <!-- LABEL -->
        {#if labels.length > 0}
          <section>
            <div class="px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
              Label
            </div>
            <div class="flex flex-col gap-0.5">
              <button
                class="w-full flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {view.filterLabel.length === 0 ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                onclick={() => (view.filterLabel = [])}
              >
                <span class="size-2.5 shrink-0"></span>
                <span class="flex-1 text-body-sm font-medium text-[var(--text)]">Any</span>
                {#if view.filterLabel.length === 0}<Check size={14} class="shrink-0 text-[var(--accent)]" />{/if}
              </button>
              {#each labels as l (l.id)}
                {@const active = view.filterLabel.includes(l.name)}
                <button
                  class="w-full flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                         {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                  onclick={() => view.toggleLabelFilter(l.name)}
                >
                  <span class="size-2.5 rounded-full shrink-0" style="background: {safeLabelColor(l.color)}"></span>
                  <span class="flex-1 min-w-0 [overflow-wrap:anywhere] text-body-sm font-medium text-[var(--text)]">{l.name}</span>
                  {#if active}<Check size={14} class="shrink-0 text-[var(--accent)]" />{/if}
                </button>
              {/each}
            </div>
          </section>
        {/if}

        <!-- MODULE -->
        {#if modules.length > 0}
          <section>
            <div class="px-1 pb-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)]">
              Module
            </div>
            <div class="flex flex-col gap-0.5">
              <button
                class="w-full flex items-center gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                       {view.filterModule.length === 0 ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                onclick={() => (view.filterModule = [])}
              >
                <span class="size-4 shrink-0"></span>
                <span class="flex-1 text-body-sm font-medium text-[var(--text)]">Any</span>
                {#if view.filterModule.length === 0}<Check size={14} class="shrink-0 text-[var(--accent)]" />{/if}
              </button>
              {#each modules as m (m.id)}
                {@const active = view.filterModule.includes(m.name)}
                <button
                  class="w-full flex items-start gap-2.5 px-2.5 py-2 rounded-md text-left transition-colors
                         {active ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
                  onclick={() => view.toggleModuleFilter(m.name)}
                >
                  <Layers size={15} class="mt-0.5 shrink-0 text-[var(--text-muted)]" />
                  <span class="flex-1 min-w-0">
                    <span class="block text-body-sm font-medium text-[var(--text)] [overflow-wrap:anywhere]">{m.name}</span>
                    {#if m.description}
                      <span class="block text-caption text-[var(--text-faint)] line-clamp-2" title={m.description}>{m.description}</span>
                    {/if}
                  </span>
                  {#if active}<Check size={14} class="mt-0.5 shrink-0 text-[var(--accent)]" />{/if}
                </button>
              {/each}
            </div>
          </section>
        {/if}
      </div>

      <!-- Footer -->
      <div
        class="shrink-0 flex items-center gap-3 px-5 py-2.5 border-t border-[var(--border)]
               text-micro text-[var(--text-faint)]
               pb-[max(0.625rem,env(safe-area-inset-bottom))] sm:pb-2.5"
      >
        <span class="inline-flex items-center gap-1 pointer-coarse:hidden">
          <kbd class="font-mono">esc</kbd> close
        </span>
        <span class="hidden sm:inline">Pick several to match any of them</span>
        <span class="ml-auto">
          {filterCount > 0 ? `${filterCount} active` : "No filters applied"}
        </span>
      </div>
    </div>
  </div>
{/if}
