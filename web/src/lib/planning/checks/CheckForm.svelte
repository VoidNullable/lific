<script lang="ts">
  // Writing or rewording an acceptance check, inline where it lives. A new
  // check is required unless the person says otherwise. A check with results
  // keeps its history: its wording is what those results verified, so the
  // title and description are shown as recorded, read-only, with a way to
  // add a new check for a different criterion. It also stays required and
  // cannot be deleted. The form says so instead of offering controls that
  // would only be refused.
  //
  // Escape or Cancel discards the edit and puts focus back where it was.

  import { onMount, untrack } from "svelte";
  import {
    createMilestoneCheck,
    deleteMilestoneCheck,
    getMilestoneCheck,
    updateMilestoneCheck,
    type Milestone,
    type MilestoneCheck,
  } from "../../api";
  import { checkLabel } from "../shared/routes";
  import EditNotice from "../shared/EditNotice.svelte";
  import { canDelete, newestCheck, requiredIsLocked, wordingIsFixed, type CheckSeed } from "./checksModel";

  let {
    milestone,
    check = null,
    seed = null,
    onSaved,
    onDeleted,
    onReplace,
    onCancel,
    onDraft,
  }: {
    milestone: Milestone;
    /** Edit this check; null writes a new one. */
    check?: MilestoneCheck | null;
    /** A new check's starting wording, when it replaces a fixed one. */
    seed?: CheckSeed | null;
    /** The whole Milestone after the write, and the check it created. */
    onSaved: (m: Milestone, created: MilestoneCheck | null) => void;
    onDeleted?: (m: Milestone) => void;
    /** Start a new check from this one's wording. */
    onReplace?: (seed: CheckSeed) => void;
    onCancel: () => void;
    /** The unsaved wording, so it outlives the form. Null when unchanged. */
    onDraft?: (draft: CheckSeed | null) => void;
  } = $props();

  // Seeded once from the check (or the seed); the form edits a copy.
  const initialSeed = untrack(() => (check ? null : seed));
  const initial = untrack(() => check ?? seed);
  let title = $state(initial?.title ?? "");
  let description = $state(initial?.description ?? "");
  let required = $state(untrack(() => check?.required) ?? true);
  let saving = $state(false);
  let confirmingDelete = $state(false);
  let error = $state("");
  let titleEl = $state<HTMLInputElement | null>(null);

  // The wording this edit started from. A save compares it with what is
  // stored, so newer wording from someone else is never replaced unseen.
  let base = $state.raw({
    title: initial?.title ?? "",
    description: (initial?.description ?? "").trim(),
    required: untrack(() => check?.required) ?? true,
  });
  let reworded = $derived(title.trim() !== base.title || description.trim() !== base.description);
  /** Stored wording that conflicts with this edit. */
  let theirs = $state.raw<MilestoneCheck | null>(null);
  /** The newest read, when it is ahead of the page's copy. */
  let latest = $state.raw<MilestoneCheck | null>(null);
  let now = $derived(latest && check && latest.history.length > check.history.length ? latest : check);

  $effect(() => {
    onDraft?.(reworded && title.trim() ? { title: title.trim(), description: description.trim() } : null);
  });

  let ids = $derived(`check-form-${check?.id ?? "new"}`);
  let locked = $derived(now ? requiredIsLocked(now) : false);
  let fixed = $derived(now ? wordingIsFixed(now) : false);
  /** A result arrived mid-edit: the new wording can only be a new check. */
  let outrun = $derived(fixed && reworded);
  // A required check with results has nothing left to change here.
  let readOnly = $derived(fixed && locked);
  let deletable = $derived(now ? canDelete(now) : false);
  let unchanged = $derived(
    !!check &&
      !reworded &&
      required === base.required,
  );

  // A replacement opens below the list, away from the check it came from,
  // so it scrolls into view.
  onMount(() => titleEl?.focus({ preventScroll: !initialSeed }));

  async function save(event?: SubmitEvent) {
    event?.preventDefault();
    if (saving || theirs || outrun) return;
    const name = title.trim();
    if (!name) {
      error = "Name the check: what has to be true.";
      titleEl?.focus();
      return;
    }
    if (unchanged) {
      onCancel();
      return;
    }
    saving = true;
    error = "";
    // Only what this edit changed, so another field changed by someone else stays.
    const changes = {
      ...(name !== base.title ? { title: name } : {}),
      ...(description.trim() !== base.description ? { description: description.trim() } : {}),
      ...(required !== base.required ? { required } : {}),
    };
    if (check) {
      const stored = await getMilestoneCheck(milestone.id, check.id);
      if (!stored.ok) {
        saving = false;
        error = stored.error;
        return;
      }
      latest = stored.data;
      if (conflicts(stored.data).length > 0) {
        saving = false;
        theirs = stored.data;
        return;
      }
      if (outrun) {
        saving = false;
        return;
      }
    }
    const res = check
      ? await updateMilestoneCheck(milestone.id, check.id, changes)
      : await createMilestoneCheck(milestone.id, { title: name, description: description.trim(), required });
    saving = false;
    if (!res.ok) {
      error = res.error;
      return;
    }
    onSaved(res.data, check ? null : newestCheck(milestone, res.data));
  }

  /** Fields changed here and, differently, by someone else. */
  function conflicts(stored: MilestoneCheck): { label: string; text: string }[] {
    const mine = { title: title.trim(), description: description.trim() };
    const stale = { title: stored.title, description: stored.description.trim() };
    return ([["title", "Current check"], ["description", "Current steps"]] as const)
      .filter(([field]) => mine[field] !== base[field] && stale[field] !== base[field] && stale[field] !== mine[field])
      .map(([field, label]) => ({ label, text: stale[field] }));
  }

  function settle(stored: MilestoneCheck, mine: boolean) {
    const clashing = conflicts(stored).map((c) => c.label);
    // Fields this edit left alone follow the stored check.
    if (title.trim() === base.title || (!mine && clashing.includes("Current check"))) title = stored.title;
    if (description.trim() === base.description || (!mine && clashing.includes("Current steps"))) {
      description = stored.description;
    }
    if (required === base.required) required = stored.required;
    base = { title: stored.title, description: stored.description.trim(), required: stored.required };
    theirs = null;
    if (mine) void save();
    else titleEl?.focus();
  }

  function replace() {
    if (outrun) onReplace?.({ title: title.trim(), description: description.trim() });
    else if (now) onReplace?.({ title: now.title, description: now.description });
  }

  async function remove() {
    if (!check || saving) return;
    saving = true;
    error = "";
    const res = await deleteMilestoneCheck(milestone.id, check.id);
    saving = false;
    if (!res.ok) {
      confirmingDelete = false;
      error = res.error;
      return;
    }
    onDeleted?.(res.data);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (confirmingDelete) confirmingDelete = false;
      else if (!saving) onCancel();
    } else if (event.key === "Enter" && !event.repeat && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void save();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="check-form" onsubmit={save} onkeydown={onKeydown} aria-label={check ? `Edit ${checkLabel(check)}` : "New check"} data-check-form={check?.number ?? "new"}>
  <label class="field-label" for="{ids}-title">{check ? `${checkLabel(check)} checks that` : "The milestone is ready when"}</label>
  <input
    bind:this={titleEl}
    id="{ids}-title"
    class="input-field title"
    placeholder="Replaying each accepted refund 100 times credits once"
    bind:value={title}
    maxlength="300"
    readonly={fixed && !outrun}
    aria-describedby={fixed ? `${ids}-fixed` : undefined}
    aria-invalid={error && !title.trim() ? "true" : undefined}
  />

  {#if !fixed || description.trim()}
    <label class="field-label" for="{ids}-description">How to verify it {#if !fixed}<span class="optional">optional</span>{/if}</label>
    <textarea
      id="{ids}-description"
      class="input-field description"
      rows="2"
      placeholder={fixed ? "" : "Steps, the bar to clear, and where the report goes."}
      bind:value={description}
      readonly={fixed && !outrun}
      aria-describedby={fixed ? `${ids}-fixed` : undefined}
    ></textarea>
  {/if}

  {#if check && fixed}
    <div class="wording-note" id="{ids}-fixed">
      <p>
        {#if outrun}
          {checkLabel(check)} got a result while you were editing, so its wording can’t change now.
          Your text is still here: add it as a new check.
        {:else}
          {checkLabel(check)} already has results, so its wording stays as recorded.
          To verify something different, add a new check.
        {/if}
      </p>
      {#if onReplace}
        <button type="button" class="ghost replace" onclick={replace}>
          Add a new check
        </button>
      {/if}
    </div>
  {/if}

  <label class="required" class:locked>
    <input type="checkbox" bind:checked={required} disabled={locked} />
    <span>
      <span class="required-label">Required to complete the milestone</span>
      <span class="required-hint">
        {#if locked}
          It already has results, so it stays required.
        {:else if required}
          Until it passes, the milestone cannot be completed.
        {:else}
          Recorded for the team; it never blocks completing.
        {/if}
      </span>
    </span>
  </label>

  {#if theirs && check}
    {@const stored = theirs}
    <EditNotice
      message="Someone changed {checkLabel(check)} while you were editing. Yours isn’t saved."
      texts={conflicts(stored)}
      actions={[
        { label: "Save mine", run: () => settle(stored, true) },
        { label: "Use the current text", run: () => settle(stored, false) },
      ]}
    />
  {/if}

  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}

  <div class="actions">
    {#if check && deletable}
      {#if confirmingDelete}
        <span class="confirm" role="group" aria-label="Confirm delete">
          <span>Delete {checkLabel(check)}? Its number is not reused.</span>
          <button type="button" class="danger" onclick={remove} disabled={saving}>Delete</button>
          <button type="button" class="ghost" onclick={() => (confirmingDelete = false)}>Keep</button>
        </span>
      {:else}
        <button type="button" class="ghost lead" onclick={() => (confirmingDelete = true)}>Delete check</button>
      {/if}
    {/if}
    <span class="spacer"></span>
    <button type="button" class="ghost" onclick={onCancel} disabled={saving}>{readOnly ? "Close" : "Cancel"}</button>
    {#if !readOnly && !outrun}
      <button type="submit" class="primary" disabled={saving || !!theirs}>
        {saving ? "Saving…" : check ? "Save" : "Add check"}
      </button>
    {/if}
  </div>
</form>

<style>
  .check-form {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    padding: 0.875rem;
    border: 1px solid var(--border);
    border-radius: 0.625rem;
    background: var(--surface);
  }
  .field-label {
    font-size: var(--text-caption);
    font-weight: 500;
    color: var(--text-muted);
  }
  .field-label + * {
    margin-bottom: 0.375rem;
  }
  .optional {
    font-weight: 400;
    color: var(--text-faint);
  }
  .title,
  .description {
    width: 100%;
    padding: 0.4375rem 0.625rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: var(--bg);
    color: var(--text);
  }
  .title {
    font-size: var(--text-body);
    font-weight: 500;
  }
  .description {
    font-size: var(--text-body-sm);
    line-height: 1.5;
    resize: vertical;
  }
  .title[readonly],
  .description[readonly] {
    color: var(--text-muted);
    background: var(--bg-subtle);
    border-style: dashed;
    cursor: default;
    resize: none;
  }
  .wording-note {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.25rem 0.75rem;
    margin-bottom: 0.25rem;
    padding: 0.5rem 0.625rem;
    border-radius: 0.375rem;
    background: var(--bg-subtle);
  }
  .wording-note p {
    flex: 1 1 16rem;
    margin: 0;
    font-size: var(--text-body-sm);
    line-height: 1.45;
    color: var(--text-muted);
  }
  .ghost.replace {
    color: var(--text);
    border: 1px solid var(--border);
  }
  .required {
    display: flex;
    align-items: flex-start;
    gap: 0.625rem;
    padding: 0.25rem 0;
    cursor: pointer;
  }
  .required.locked {
    cursor: default;
  }
  .required input {
    margin-top: 0.1875rem;
    width: 1rem;
    height: 1rem;
    flex-shrink: 0;
    accent-color: var(--accent);
  }
  .required-label {
    display: block;
    font-size: var(--text-body-sm);
    color: var(--text);
  }
  .required-hint {
    display: block;
    font-size: var(--text-caption);
    color: var(--text-faint);
  }
  .error {
    margin: 0;
    font-size: var(--text-body-sm);
    color: var(--error);
    background: var(--error-bg);
    border-radius: 0.375rem;
    padding: 0.375rem 0.625rem;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    margin-top: 0.25rem;
  }
  .spacer {
    flex: 1;
  }
  .confirm {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    font-size: var(--text-body-sm);
    color: var(--text);
  }
  .ghost,
  .primary,
  .danger {
    height: 2rem;
    padding: 0 0.75rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    transition: color 0.15s, background 0.15s;
  }
  .ghost {
    color: var(--text-muted);
  }
  .ghost.lead {
    margin-left: -0.5rem;
  }
  @media (hover: hover) {
    .ghost:hover:not(:disabled) {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .primary {
    color: var(--btn-success-text);
    background: var(--btn-success);
  }
  .primary:hover:not(:disabled) {
    background: var(--btn-success-hover);
  }
  .danger {
    color: var(--error-text);
    background: var(--error);
  }
  button:disabled {
    opacity: 0.6;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  @media (pointer: coarse) {
    .ghost,
    .primary,
    .danger {
      height: 2.5rem;
    }
  }
</style>
