<script lang="ts">
  // The Acceptance section of a Milestone (LIF-527): why a Milestone whose
  // Issues are all closed can still be unready. Each check is a row that
  // opens to its evidence; the first failed one is open on arrival, and a
  // deep link (`?check=N`, a gate stamp, the Overview band) opens, scrolls
  // to and focuses its check. Editors record results and word checks in
  // place; everyone else reads the same evidence.
  //
  // Recording the last passing result never completes anything: the note
  // under the heading says that completing is still its own step, and the
  // Milestone page owns that step.
  //
  // Mounted by MilestoneDetail:
  //   <AcceptanceChecks bind:this={acceptance} {milestone} project={projectIdentifier}
  //     editable={projectRole.canEdit} openCheck={checkNumber} onChange={(m) => (milestone = m)} />
  // `acceptance.reveal(n)` opens a check in place, for a stamp handled
  // without navigating.

  import { tick, untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import type { Milestone } from "../../api";
  import { Plus } from "lucide-svelte";
  import SectionHeading from "../shared/SectionHeading.svelte";
  import { checkLabel } from "../shared/routes";
  import { copyToClipboard } from "../../clipboard";
  import EditNotice from "../shared/EditNotice.svelte";
  import CheckForm from "./CheckForm.svelte";
  import CheckRow from "./CheckRow.svelte";
  import {
    canChange,
    draftText,
    emptyDraft,
    initiallyOpen,
    orderedChecks,
    recordedAnnouncement,
    sectionNote,
    type CheckSeed,
    type ResultDraft,
    type RowMode,
  } from "./checksModel";

  let {
    milestone,
    project,
    editable,
    openCheck = null,
    onChange,
  }: {
    /** A single read (with `checks`), replaced after every write. */
    milestone: Milestone;
    /** Project identifier, for check links. */
    project: string;
    /** The caller may write (Maintainer). Viewers and signed-out readers
     *  read the same evidence without the controls. */
    editable: boolean;
    /** Check number from the route (`?check=N`): open, scroll to and focus
     *  it. Changes in place. */
    openCheck?: number | null;
    /** The whole Milestone after a write. */
    onChange: (m: Milestone) => void;
  } = $props();

  let sectionEl = $state<HTMLElement | null>(null);
  const openIds = new SvelteSet<number>();
  const modes = new SvelteMap<number, RowMode>();
  let drafts = $state<Record<number, ResultDraft>>({});
  let adding = $state(false);
  // Wording a new check starts from, when it replaces one with results.
  let seed = $state<CheckSeed | null>(null);
  let arrived = $state<number | null>(null);
  let missing = $state<number | null>(null);
  let announcement = $state("");
  let arrivedTimer: ReturnType<typeof setTimeout> | undefined;

  let checks = $derived(orderedChecks(milestone));
  let changeable = $derived(canChange(milestone, editable));
  let note = $derived(
    checks.length === 0
      ? "No checks. Add one when closed Issues are not proof enough, like a pilot replay that has to pass."
      : sectionNote(milestone),
  );
  let idWidth = $derived(`${Math.max(2, ...checks.map((c) => checkLabel(c).length)) + 0.5}ch`);

  // Every check has a draft to bind to before its row renders.
  $effect.pre(() => {
    for (const check of checks) {
      if (!untrack(() => drafts[check.id])) drafts[check.id] = emptyDraft();
    }
  });

  // Someone else can delete the check, or close the milestone, under an open
  // form. The form goes; what was typed in it stays until it is dismissed.
  const wording = new SvelteMap<number | "new", CheckSeed>();
  const labels = new Map<number, string>();
  $effect.pre(() => {
    for (const check of checks) labels.set(check.id, checkLabel(check));
  });
  let stranded = $derived.by(() => {
    const closed = milestone.status === "completed" || milestone.status === "cancelled";
    const why = closed ? `The milestone was ${milestone.status}` : "You can’t change this milestone any more";
    const lines = (s: CheckSeed | undefined) => (s ? [s.title, s.description].filter(Boolean).join("\n") : "");
    const out: { key: number | "new"; message: string; text: string }[] = [];
    for (const [id, mode] of modes) {
      const gone = !checks.some((c) => c.id === id);
      if (!gone && changeable) continue;
      const text = mode === "record" ? (drafts[id] ? draftText(drafts[id]) : "") : lines(wording.get(id));
      const reason = gone ? `${labels.get(id) ?? "The check"} was deleted` : why;
      if (text) out.push({ key: id, message: `${reason} while you were writing. This wasn’t saved.`, text });
    }
    const added = adding && !changeable ? lines(wording.get("new")) : "";
    if (added) out.push({ key: "new", message: `${why} while you were writing. This wasn’t saved.`, text: added });
    return out;
  });

  function dismissStranded(key: number | "new") {
    if (key === "new") adding = false;
    else {
      modes.delete(key);
      delete drafts[key];
      if (checks.some((c) => c.id === key)) drafts[key] = emptyDraft();
    }
  }

  function keepWording(key: number | "new", draft: CheckSeed | null) {
    if (draft) wording.set(key, draft);
    else wording.delete(key);
  }

  // Arrival: a deep link opens its check; otherwise the first failed check
  // opens once, without taking focus.
  let applied: number | null | undefined = undefined;
  let autoOpened = false;
  $effect(() => {
    const wanted = openCheck;
    void milestone.checks;
    untrack(() => {
      if (wanted === applied) return;
      applied = wanted;
      if (wanted !== null) {
        autoOpened = true;
        void reveal(wanted);
      } else if (!autoOpened) {
        autoOpened = true;
        const first = initiallyOpen(milestone);
        if (first) openIds.add(first.id);
      }
    });
  });

  /** Open check `number`, bring it to the top of the view and focus its
   *  row. Returns false when the Milestone has no such check. */
  export async function reveal(number: number): Promise<boolean> {
    const check = milestone.checks.find((c) => c.number === number);
    if (!check) {
      missing = number;
      return false;
    }
    missing = null;
    openIds.add(check.id);
    await tick();
    const row = sectionEl?.querySelector<HTMLElement>(`[data-check-row="${number}"]`);
    if (!row) return false;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    row.querySelector<HTMLElement>("[data-check-head]")?.focus({ preventScroll: true });
    row.scrollIntoView({ block: "start", behavior: reduced ? "auto" : "smooth" });
    clearTimeout(arrivedTimer);
    arrived = number;
    arrivedTimer = setTimeout(() => (arrived = null), 1400);
    return true;
  }

  function toggle(id: number) {
    if (openIds.has(id)) openIds.delete(id);
    else openIds.add(id);
  }

  function setMode(id: number, mode: RowMode) {
    if (mode === "view") modes.delete(id);
    else modes.set(id, mode);
  }

  function recorded(id: number, m: Milestone) {
    modes.delete(id);
    drafts[id] = emptyDraft();
    onChange(m);
    const check = m.checks.find((c) => c.id === id);
    if (check) announcement = recordedAnnouncement(m, check);
  }

  function saved(id: number, m: Milestone) {
    modes.delete(id);
    onChange(m);
    const check = m.checks.find((c) => c.id === id);
    if (check) announcement = `Saved ${checkLabel(check)}.`;
  }

  async function deleted(id: number, m: Milestone) {
    const index = checks.findIndex((c) => c.id === id);
    const label = index >= 0 ? checkLabel(checks[index]) : "The check";
    modes.delete(id);
    openIds.delete(id);
    delete drafts[id];
    onChange(m);
    announcement = `Deleted ${label}.`;
    await tick();
    const rows = sectionEl?.querySelectorAll<HTMLElement>("[data-check-head]") ?? [];
    const next = rows[Math.min(index, rows.length - 1)] ?? sectionEl?.querySelector<HTMLElement>("[data-add-check]");
    next?.focus();
  }

  /** A check with results keeps its wording: the different criterion is a
   *  new check, started from the old wording. */
  function replace(id: number, from: CheckSeed) {
    modes.delete(id);
    seed = from;
    adding = true;
  }

  function startAdding() {
    seed = null;
    adding = true;
  }

  async function created(m: Milestone, check: { id: number; number: number } | null) {
    adding = false;
    seed = null;
    onChange(m);
    if (!check) return;
    announcement = `Added ${checkLabel(check)}.`;
    await tick();
    void reveal(check.number);
  }

  async function cancelAdd() {
    adding = false;
    seed = null;
    await tick();
    sectionEl?.querySelector<HTMLElement>("[data-add-check]")?.focus();
  }
</script>

{#if checks.length > 0 || changeable || stranded.length > 0}
  <section
    bind:this={sectionEl}
    class="acceptance"
    aria-labelledby="acceptance-heading"
    data-acceptance
    style="--id-col: {idWidth}"
  >
    <SectionHeading title="Acceptance" count={checks.length || undefined} note={note ?? undefined} id="acceptance-heading">
      {#snippet action()}
        {#if changeable && !adding}
          <button type="button" class="add" data-add-check onclick={startAdding}>
            <Plus size={14} class="shrink-0" aria-hidden="true" />
            Add a check
          </button>
        {/if}
      {/snippet}
    </SectionHeading>

    {#if missing !== null}
      <p class="missing" role="status">{milestone.identifier} has no check C{missing}. It may have been deleted.</p>
    {/if}

    {#each stranded as item (item.key)}
      <EditNotice
        message={item.message}
        texts={[{ label: "What you wrote", text: item.text }]}
        actions={[
          { label: "Copy my text", run: () => void copyToClipboard(item.text, { label: "your text" }) },
          { label: "Dismiss", run: () => dismissStranded(item.key) },
        ]}
      />
    {/each}

    {#if checks.length > 0}
      <ol class="list">
        {#each checks as check (check.id)}
          {#if drafts[check.id]}
            <CheckRow
              {milestone}
              {project}
              {check}
              {changeable}
              open={openIds.has(check.id)}
              mode={modes.get(check.id) ?? "view"}
              arrived={arrived === check.number}
              bind:draft={drafts[check.id]}
              onToggle={() => toggle(check.id)}
              onMode={(mode) => setMode(check.id, mode)}
              onRecorded={(m) => recorded(check.id, m)}
              onSaved={(m) => saved(check.id, m)}
              onDeleted={(m) => deleted(check.id, m)}
              onReplace={(from) => replace(check.id, from)}
              onDraft={(draft) => keepWording(check.id, draft)}
            />
          {/if}
        {/each}
      </ol>
    {/if}

    {#if adding && changeable}
      <div class="adding">
        {#key seed}
          <CheckForm {milestone} {seed} onSaved={created} onCancel={cancelAdd} onDraft={(draft) => keepWording("new", draft)} />
        {/key}
      </div>
    {/if}

    <p class="sr-only" aria-live="polite">{announcement}</p>
  </section>
{/if}

<style>
  .acceptance {
    container: acceptance / inline-size;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--border);
  }
  .add {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    height: 1.875rem;
    padding: 0 0.5rem;
    margin-right: -0.5rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text-muted);
    transition: color 0.15s, background 0.15s;
  }
  @media (hover: hover) {
    .add:hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .add:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .missing {
    margin: 0 0 0.75rem;
    font-size: var(--text-body-sm);
    color: var(--text-muted);
  }
  .adding {
    margin-top: 0.75rem;
  }
  @media (pointer: coarse) {
    .add {
      height: 2.5rem;
    }
  }
</style>
