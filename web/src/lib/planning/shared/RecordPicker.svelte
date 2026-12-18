<script lang="ts">
  // Pick a Feature, Milestone or Plan of one project. The same chrome and
  // keys as IssuePickerModal (and the command palette): a centered card on
  // desktop, full screen on a phone, arrows and Enter to pick, Escape to
  // close. Focus returns to whatever opened it.
  //
  // The list is the project's records, loaded when the picker opens and
  // filtered as you type. Records already linked stay visible, marked, so a
  // second link is never offered. When `onCreate` is given, a typed name no
  // record has can be created on the spot: that is how a first Feature or
  // Milestone gets made from an Issue without any setup.

  import { listFeatures, listMilestones, listPlans } from "../../api";
  import { canOfferCreate, filterRecords, pickerRecords, type PickerKind, type PickerRecord } from "./picker";
  import { MilestoneMark, milestoneStatus } from "./marks";
  import FeatureIcon from "../features/FeatureIcon.svelte";
  import { Check, CornerDownLeft, ListChecks, Plus, Search, X } from "lucide-svelte";
  import { tick, untrack } from "svelte";
  import { portal } from "../../actions/portal";
  import { takeOpener } from "./focusReturn";

  let {
    open = $bindable(false),
    kind,
    projectId,
    title,
    linkedIds = [],
    onSelect,
    onCreate,
  }: {
    open?: boolean;
    kind: PickerKind;
    projectId: number;
    /** The context line: what picking does ("Add PAY-1 to a milestone"). */
    title: string;
    /** Ids already linked, shown as linked and not offered. */
    linkedIds?: number[];
    /** Resolve with an error message to keep the picker open and show it. */
    onSelect: (record: PickerRecord) => Promise<string | null | void> | string | null | void;
    /** Offer "Create “name”" for a name no record has. Editors only. */
    onCreate?: (name: string) => Promise<string | null | void> | string | null | void;
  } = $props();

  const NOUN: Record<PickerKind, { one: string; many: string }> = {
    feature: { one: "feature", many: "features" },
    milestone: { one: "milestone", many: "open milestones" },
    plan: { one: "plan", many: "plans" },
  };

  let records = $state<PickerRecord[]>([]);
  let loading = $state(false);
  let loadError = $state("");
  let actionError = $state("");
  let busy = $state(false);
  let query = $state("");
  let selected = $state(0);
  let inputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let innerWidth = $state(1024);
  let returnFocus: HTMLElement | null = null;
  let session = 0;

  let shown = $derived(filterRecords(records, query));
  let createOffered = $derived(Boolean(onCreate) && canOfferCreate(records, query));
  /** Rows the keyboard moves over: the records, then the create row. */
  let rowCount = $derived(shown.length + (createOffered ? 1 : 0));

  $effect(() => {
    if (!open) return;
    // Only `open` drives this: what load() reads (kind, projectId, the
    // parent's props) must not restart the picker when the parent refreshes.
    const started = untrack(() => ++session);
    untrack(() => {
      returnFocus = takeOpener();
      query = "";
      selected = 0;
      actionError = "";
      void load(started);
    });
    void tick().then(() => inputEl?.focus());
    return () => {
      session += 1;
      const target = returnFocus;
      returnFocus = null;
      // After the card unmounts, so focus is not stolen back by it.
      queueMicrotask(() => target?.isConnected && target.focus());
    };
  });

  async function load(started: number) {
    loading = true;
    loadError = "";
    const res =
      kind === "feature"
        ? await listFeatures({ project_id: projectId, limit: 500 })
        : kind === "milestone"
          ? await listMilestones({ project_id: projectId, limit: 500 })
          : await listPlans(projectId, undefined, 500);
    if (started !== session) return;
    loading = false;
    if (res.ok) records = pickerRecords(kind, res.data, linkedIds);
    else loadError = res.error;
  }

  // Each new list (typing, or the load landing) starts on its first
  // pickable row.
  $effect(() => {
    selected = firstPickable();
  });

  /** The first row that can be picked: an already linked record is shown
   *  but never the default. */
  function firstPickable(): number {
    const index = shown.findIndex((r) => !r.linked);
    return index >= 0 ? index : shown.length;
  }

  function close() {
    if (!busy) open = false;
  }

  async function pick(record: PickerRecord) {
    if (record.linked || busy) return;
    await run(() => onSelect(record));
  }

  async function create() {
    if (!onCreate || busy) return;
    const name = query.trim();
    await run(() => onCreate!(name));
  }

  async function run(action: () => Promise<string | null | void> | string | null | void) {
    const started = session;
    busy = true;
    actionError = "";
    const error = await action();
    busy = false;
    if (started !== session) return;
    if (typeof error === "string" && error) actionError = error;
    else open = false;
  }

  function activate(index: number) {
    if (index < shown.length) void pick(shown[index]);
    else if (createOffered) void create();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      selected = Math.min(selected + 1, Math.max(rowCount - 1, 0));
      reveal();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      selected = Math.max(selected - 1, 0);
      reveal();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (rowCount > 0) activate(selected);
    }
  }

  function reveal() {
    requestAnimationFrame(() => listEl?.querySelector(`[data-idx="${selected}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  let narrow = $derived(innerWidth < 640);
  let placeholder = $derived(
    narrow ? `Search ${NOUN[kind].many}…` : `Search ${NOUN[kind].many} by name or number…`,
  );
</script>

<svelte:window bind:innerWidth />

{#if open}
  <!-- Portaled: it can be opened from the Issue aside, a translated drawer
       on a phone that would otherwise trap a fixed overlay. -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div
    use:portal
    class="fixed inset-0 z-[100] bg-black/25 flex items-start justify-center sm:pt-[14dvh] sm:px-4"
    onclick={close}
    data-record-picker={kind}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="w-full h-full flex flex-col bg-[var(--surface)] border-[var(--border)]
             shadow-[0_16px_48px_rgba(0,0,0,0.28)] overflow-hidden
             sm:h-auto sm:max-w-[520px] sm:border sm:rounded-xl"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <div
        class="shrink-0 flex items-center gap-2.5 px-4 py-3 border-b border-[var(--border)]
               pt-[max(0.75rem,env(safe-area-inset-top))] sm:pt-3"
      >
        <Search size={15} class="shrink-0 text-[var(--text-faint)]" />
        <input
          bind:this={inputEl}
          bind:value={query}
          type="text"
          role="combobox"
          aria-expanded="true"
          aria-controls="record-picker-list"
          aria-activedescendant={rowCount > 0 ? `record-picker-${selected}` : undefined}
          aria-autocomplete="list"
          class="flex-1 min-w-0 bg-transparent border-0 outline-none text-body-lg text-[var(--text)] placeholder:text-[var(--text-faint)]"
          {placeholder}
          onkeydown={onKeydown}
        />
        <kbd class="hidden sm:block px-1.5 py-0.5 rounded border border-[var(--border)] bg-[var(--bg-subtle)] text-[var(--text-faint)] font-mono text-micro leading-none shrink-0">esc</kbd>
        <button
          class="sm:hidden size-11 -mr-2 shrink-0 grid place-items-center rounded-lg text-[var(--text-muted)] active:bg-[var(--bg-subtle)] transition-colors"
          aria-label="Close"
          onclick={close}
        >
          <X size={20} />
        </button>
      </div>

      <p class="m-0 px-4 py-1.5 text-micro uppercase tracking-widest font-semibold text-[var(--text-faint)] truncate">
        {title}
      </p>

      {#if actionError || loadError}
        <p class="mx-4 mb-2 text-body-sm text-[var(--error)] bg-[var(--error-bg)] rounded-md px-3 py-1.5" role="alert">
          {actionError || loadError}
        </p>
      {/if}

      <div
        id="record-picker-list"
        role="listbox"
        aria-label={title}
        aria-busy={loading || busy}
        class="flex-1 min-h-0 overflow-y-auto overscroll-contain py-1.5 sm:flex-none sm:max-h-[360px]"
        bind:this={listEl}
      >
        {#if loading && records.length === 0}
          <p class="px-4 py-6 text-center text-body-sm text-[var(--text-faint)]">Loading…</p>
        {:else if rowCount === 0 && !loadError}
          <p class="px-4 py-6 text-center text-body-sm text-[var(--text-faint)]">
            {#if query.trim()}
              No {NOUN[kind].one} matches “{query.trim()}”
            {:else if onCreate}
              No {NOUN[kind].many} yet. Type a name to create one.
            {:else}
              No {NOUN[kind].many} yet.
            {/if}
          </p>
        {/if}
        {#each shown as record, i (record.id)}
          <!-- Options are reached with the input's arrow keys, not Tab. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div
            id={`record-picker-${i}`}
            role="option"
            tabindex="-1"
            aria-selected={i === selected}
            aria-disabled={record.linked || busy}
            data-idx={i}
            class="w-full flex items-center gap-2.5 px-4 py-2 text-left transition-colors
                   {record.linked ? 'cursor-default' : 'cursor-pointer'}
                   {i === selected ? 'bg-[var(--accent-subtle)]' : record.linked ? '' : 'hover:bg-[var(--bg-subtle)]'}"
            onclick={() => pick(record)}
            onmouseenter={() => (selected = i)}
          >
            <span class="size-5 grid place-items-center shrink-0">
              {#if kind === "plan"}
                <ListChecks size={14} class="text-[var(--text-muted)]" />
              {:else if kind === "feature"}
                <FeatureIcon value={record.emoji} size={15} />
              {:else}
                {@const meta = milestoneStatus(record.status)}
                <MilestoneMark size={14} style="color: {meta.color}" />
              {/if}
            </span>
            <span class="flex-1 min-w-0 text-body truncate {record.linked ? 'text-[var(--text-muted)]' : 'text-[var(--text)]'}" title={record.title}>
              {record.title}
            </span>
            {#if record.linked}
              <span class="inline-flex items-center gap-1 text-micro text-[var(--text-faint)] shrink-0"><Check size={12} />Linked</span>
            {:else if record.status !== "active"}
              <span class="text-micro text-[var(--text-faint)] capitalize shrink-0">{record.status}</span>
            {/if}
            <span class="font-mono text-micro text-[var(--text-faint)] shrink-0">{record.identifier}</span>
            {#if i === selected && !record.linked}
              <CornerDownLeft size={12} class="shrink-0 text-[var(--text-faint)]" />
            {/if}
          </div>
        {/each}
        {#if createOffered}
          {@const i = shown.length}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div
            id={`record-picker-${i}`}
            role="option"
            tabindex="-1"
            aria-selected={i === selected}
            data-idx={i}
            class="w-full flex items-center gap-2.5 px-4 py-2 text-left cursor-pointer transition-colors
                   {i === selected ? 'bg-[var(--accent-subtle)]' : 'hover:bg-[var(--bg-subtle)]'}"
            onclick={create}
            onmouseenter={() => (selected = i)}
          >
            <span class="size-5 grid place-items-center shrink-0"><Plus size={14} class="text-[var(--accent)]" /></span>
            <span class="flex-1 min-w-0 text-body text-[var(--text)] truncate">
              Create {NOUN[kind].one} <span class="font-medium">“{query.trim()}”</span>
            </span>
            {#if i === selected}<CornerDownLeft size={12} class="shrink-0 text-[var(--text-faint)]" />{/if}
          </div>
        {/if}
      </div>

      <div
        class="shrink-0 flex items-center gap-3 px-4 py-2.5 border-t border-[var(--border)] text-micro text-[var(--text-faint)]
               pb-[max(0.625rem,env(safe-area-inset-bottom))] sm:pb-2.5"
      >
        <span class="inline-flex items-center gap-1"><kbd class="font-mono">↑↓</kbd> navigate</span>
        <span class="inline-flex items-center gap-1"><kbd class="font-mono">↵</kbd> select</span>
      </div>
    </div>
  </div>
{/if}
