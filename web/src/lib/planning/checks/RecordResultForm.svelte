<script lang="ts" module>
  // The key of the last send per check, with the draft it carried. Kept
  // outside the component so closing and reopening the form between a lost
  // reply and the retry still reuses it.
  const attempts = new Map<number, { signature: string; key: string }>();
</script>

<script lang="ts">
  // Recording a new result for one acceptance check, inline under its
  // evidence (never a modal). The person chooses Passed, Failed or Pending
  // explicitly, writes what they saw, and can add a link and one file. The
  // previous result stays in the history: results are never edited.
  //
  // Nothing is lost on the way: the draft belongs to the caller and survives
  // closing the form, an unchanged draft resends with the same
  // Idempotency-Key, and every failure keeps the draft with the reason next
  // to the button.

  import { onMount, tick, untrack } from "svelte";
  import {
    formatBytes,
    getMilestoneCheck,
    newIdempotencyKey,
    recordMilestoneCheckResult,
    uploadAttachment,
    type CheckResult,
    type Milestone,
    type MilestoneCheck,
  } from "../../api";
  import { CircleCheckBig, CircleDashed, CircleX, Link2, LoaderCircle, Paperclip, RotateCw, X } from "lucide-svelte";
  import { checkLabel } from "../shared/routes";
  import {
    draftInput,
    draftSignature,
    judgedDifferently,
    submitLabel,
    urlProblem,
    type ResultDraft,
  } from "./checksModel";

  let {
    milestone,
    check,
    draft = $bindable(),
    onRecorded,
    onCancel,
  }: {
    milestone: Milestone;
    check: MilestoneCheck;
    /** Owned by the caller so it outlives the form. */
    draft: ResultDraft;
    /** The whole Milestone after the write. */
    onRecorded: (m: Milestone) => void;
    /** Escape or Cancel. The draft stays as it is. */
    onCancel: () => void;
  } = $props();

  const CHOICES: { value: CheckResult; label: string; icon: typeof CircleX; color: string; hint: string }[] = [
    { value: "passed", label: "Passed", icon: CircleCheckBig, color: "var(--success)", hint: "It did what the check asks." },
    { value: "failed", label: "Failed", icon: CircleX, color: "var(--error)", hint: "It did not. Say what you saw." },
    { value: "pending", label: "Pending", icon: CircleDashed, color: "var(--text-faint)", hint: "Clear the result until someone checks again." },
  ];

  // The check as the person read it when they started judging.
  let judged = $state.raw(untrack(() => check));
  let changed = $state("");
  let changedAt = 0;
  let saving = $state(false);
  let error = $state("");
  let urlTouched = $state(false);
  let uploading = $state<File | null>(null);
  let failedUpload = $state<File | null>(null);
  let uploadError = $state("");
  let dragging = $state(false);
  let formEl = $state<HTMLFormElement | null>(null);
  let fileInput = $state<HTMLInputElement | null>(null);
  let noteEl = $state<HTMLTextAreaElement | null>(null);

  let label = $derived(checkLabel(check));
  let ids = $derived(`check-${check.id}-record`);
  let urlError = $derived(urlTouched ? urlProblem(draft.url) : null);
  let choice = $derived(CHOICES.find((c) => c.value === draft.result) ?? null);

  onMount(() => {
    // Start where the person most likely is: the result if none is chosen,
    // else the note they were writing.
    const target = draft.result
      ? noteEl
      : formEl?.querySelector<HTMLElement>('[role="radio"]');
    target?.focus({ preventScroll: true });
    autosize();
  });

  function choose(value: CheckResult) {
    draft.result = value;
    error = "";
  }

  function onRadioKey(event: KeyboardEvent, index: number) {
    const step = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = CHOICES[(index + step + CHOICES.length) % CHOICES.length];
    choose(next.value);
    void tick().then(() => formEl?.querySelector<HTMLElement>(`[data-result="${next.value}"]`)?.focus());
  }

  function autosize() {
    if (!noteEl) return;
    noteEl.style.height = "auto";
    noteEl.style.height = `${Math.min(noteEl.scrollHeight + 2, 320)}px`;
  }

  async function upload(file: File) {
    uploading = file;
    failedUpload = null;
    uploadError = "";
    const res = await uploadAttachment(file);
    uploading = null;
    if (!res.ok) {
      failedUpload = file;
      uploadError = res.error || "The upload failed.";
      return;
    }
    draft.file = { id: res.data.id, filename: res.data.filename, mime: res.data.mime, size: res.data.size };
  }

  function takeFiles(files: FileList | File[] | null | undefined): boolean {
    const file = files ? Array.from(files)[0] : undefined;
    if (!file) return false;
    void upload(file);
    return true;
  }

  function onPaste(event: ClipboardEvent) {
    const files = event.clipboardData?.files;
    if (files && files.length > 0 && takeFiles(files)) event.preventDefault();
  }

  function onDrop(event: DragEvent) {
    event.preventDefault();
    dragging = false;
    takeFiles(event.dataTransfer?.files);
  }

  function removeFile() {
    draft.file = null;
    failedUpload = null;
    uploadError = "";
    fileInput && (fileInput.value = "");
  }

  async function submit(event?: SubmitEvent) {
    event?.preventDefault();
    if (saving || uploading) return;
    urlTouched = true;
    const prepared = draftInput(draft);
    if (!prepared.ok) {
      error = prepared.error;
      return;
    }
    const signature = draftSignature(draft);
    const previous = attempts.get(check.id);
    const retry = previous?.signature === signature;
    // The second click of a double click can't have read what the first one found.
    if (changed && performance.now() - changedAt < 600) return;
    saving = true;
    error = "";
    changed = "";
    // A resend may already be recorded: its key settles that, not this read.
    if (!retry) {
      const stored = await getMilestoneCheck(milestone.id, check.id);
      const difference = stored.ok ? judgedDifferently(judged, stored.data) : null;
      if (stored.ok && difference) {
        saving = false;
        judged = stored.data;
        changed = difference;
        changedAt = performance.now();
        return;
      }
    }
    const key = retry ? previous!.key : newIdempotencyKey();
    attempts.set(check.id, { signature, key });
    const res = await recordMilestoneCheckResult(milestone.id, check.id, prepared.input, { idempotencyKey: key });
    saving = false;
    if (!res.ok) {
      error = res.status === null
        ? "Couldn't reach the server. Nothing was recorded twice: try again when you're back online."
        : res.error;
      return;
    }
    attempts.delete(check.id);
    onRecorded(res.data);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (!saving) onCancel();
    } else if (event.key === "Enter" && !event.repeat && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      void submit();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form
  bind:this={formEl}
  class="record"
  class:dragging
  aria-labelledby="{ids}-title"
  onsubmit={submit}
  onkeydown={onKeydown}
  ondragover={(e) => {
    if (e.dataTransfer?.types.includes("Files")) {
      e.preventDefault();
      dragging = true;
    }
  }}
  ondragleave={(e) => {
    if (!formEl?.contains(e.relatedTarget as Node | null)) dragging = false;
  }}
  ondrop={onDrop}
  data-record-form={check.number}
>
  <p id="{ids}-title" class="sr-only">Record a new result for {label}</p>

  <div class="choices" role="radiogroup" aria-label="Result for {label}">
    {#each CHOICES as option, index (option.value)}
      {@const selected = draft.result === option.value}
      <button
        type="button"
        role="radio"
        aria-checked={selected}
        tabindex={selected || (draft.result === null && index === 0) ? 0 : -1}
        class="choice"
        class:selected
        style="--tone: {option.color}"
        data-result={option.value}
        onclick={() => choose(option.value)}
        onkeydown={(e) => onRadioKey(e, index)}
      >
        <option.icon size={14} class="shrink-0" aria-hidden="true" />
        {option.label}
      </button>
    {/each}
    {#if choice}
      <span class="choice-hint">{choice.hint}</span>
    {/if}
  </div>

  <label class="sr-only" for="{ids}-note">Evidence</label>
  <textarea
    bind:this={noteEl}
    id="{ids}-note"
    class="input-field note"
    rows="3"
    placeholder={draft.result === "failed"
      ? "What failed? Store, run, IDs, numbers. Markdown works."
      : "What you ran and what you saw. Markdown works."}
    bind:value={draft.note}
    oninput={autosize}
    onpaste={onPaste}
  ></textarea>

  <div class="attach-row">
    <div class="url">
      <Link2 size={14} class="url-icon shrink-0" aria-hidden="true" />
      <label class="sr-only" for="{ids}-url">Link to evidence</label>
      <input
        id="{ids}-url"
        class="input-field url-input"
        type="url"
        inputmode="url"
        autocomplete="off"
        spellcheck="false"
        placeholder="Link to a report, run or log"
        bind:value={draft.url}
        onblur={() => (urlTouched = true)}
        aria-invalid={urlError ? "true" : undefined}
        aria-describedby={urlError ? `${ids}-url-error` : undefined}
      />
    </div>
    <input
      bind:this={fileInput}
      type="file"
      class="sr-only"
      tabindex="-1"
      aria-hidden="true"
      onchange={(e) => takeFiles((e.currentTarget as HTMLInputElement).files)}
    />
    {#if !draft.file && !uploading && !failedUpload}
      <button type="button" class="ghost" onclick={() => fileInput?.click()}>
        <Paperclip size={14} class="shrink-0" aria-hidden="true" />
        Attach a file
      </button>
    {/if}
  </div>
  {#if urlError}
    <p id="{ids}-url-error" class="field-error">{urlError}</p>
  {/if}

  {#if uploading || draft.file || failedUpload}
    <div class="file" class:problem={!!failedUpload} aria-live="polite">
      {#if uploading}
        <LoaderCircle size={14} class="shrink-0 spin" aria-hidden="true" />
        <span class="file-name">{uploading.name}</span>
        <span class="file-meta">Uploading…</span>
      {:else if failedUpload}
        <Paperclip size={14} class="shrink-0" aria-hidden="true" />
        <span class="file-name">{failedUpload.name}</span>
        <span class="file-meta file-error">{uploadError}</span>
        <button type="button" class="icon" aria-label="Try the upload again" title="Try again" onclick={() => failedUpload && upload(failedUpload)}>
          <RotateCw size={13} />
        </button>
        <button type="button" class="icon" aria-label="Remove {failedUpload.name}" title="Remove" onclick={removeFile}>
          <X size={13} />
        </button>
      {:else if draft.file}
        <Paperclip size={14} class="shrink-0" aria-hidden="true" />
        <span class="file-name">{draft.file.filename}</span>
        <span class="file-meta">{formatBytes(draft.file.size)}</span>
        <button type="button" class="icon" aria-label="Remove {draft.file.filename}" title="Remove" onclick={removeFile}>
          <X size={13} />
        </button>
      {/if}
    </div>
  {/if}

  {#if changed}
    <p class="changed" role="alert" data-check-changed>{changed} Your result isn’t recorded yet. Record it again to add it.</p>
  {/if}
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}

  <div class="actions">
    <span class="hint" aria-hidden="true">The current result stays in the history.</span>
    <button type="button" class="ghost" onclick={onCancel} disabled={saving}>Cancel</button>
    <button type="submit" class="primary" disabled={saving || !!uploading}>
      {submitLabel(draft.result, saving)}
    </button>
  </div>
</form>

<style>
  .record {
    container: record / inline-size;
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
    padding: 0.875rem;
    border: 1px solid var(--border);
    border-radius: 0.625rem;
    background: var(--surface);
    transition: border-color 0.15s var(--ease-out-expo);
  }
  .record.dragging {
    border-color: var(--accent);
    border-style: dashed;
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem;
  }
  .choice {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    height: 2rem;
    padding: 0 0.75rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: transparent;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text-muted);
    transition:
      color 0.15s var(--ease-out-expo),
      background 0.15s var(--ease-out-expo),
      border-color 0.15s var(--ease-out-expo);
  }
  @media (hover: hover) {
    .choice:not(.selected):hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .choice.selected {
    color: var(--text);
    border-color: color-mix(in oklab, var(--tone) 60%, var(--border));
    background: color-mix(in oklab, var(--tone) 12%, transparent);
  }
  .choice.selected :global(svg) {
    color: var(--tone);
  }
  .choice:focus-visible,
  .ghost:focus-visible,
  .primary:focus-visible,
  .icon:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .choice-hint {
    font-size: var(--text-caption);
    color: var(--text-faint);
    margin-left: 0.25rem;
  }
  .note {
    width: 100%;
    min-height: 4.75rem;
    resize: vertical;
    padding: 0.5rem 0.625rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: var(--bg);
    font-size: var(--text-body);
    line-height: 1.5;
    color: var(--text);
  }
  .attach-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }
  .url {
    position: relative;
    flex: 1 1 16rem;
    min-width: 0;
  }
  .url :global(.url-icon) {
    position: absolute;
    left: 0.625rem;
    top: 50%;
    transform: translateY(-50%);
    color: var(--text-faint);
    pointer-events: none;
  }
  .url-input {
    width: 100%;
    height: 2.125rem;
    padding: 0 0.625rem 0 2rem;
    border: 1px solid var(--border);
    border-radius: 0.375rem;
    background: var(--bg);
    font-size: var(--text-body-sm);
    color: var(--text);
  }
  .ghost {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    height: 2rem;
    padding: 0 0.625rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--text-muted);
    transition: color 0.15s, background 0.15s;
  }
  @media (hover: hover) {
    .ghost:hover:not(:disabled) {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .file {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    padding: 0.375rem 0.375rem 0.375rem 0.625rem;
    border: 1px solid var(--border);
    border-radius: 0.5rem;
    color: var(--text-muted);
    align-self: flex-start;
    max-width: 100%;
  }
  .file.problem {
    border-color: color-mix(in oklab, var(--error) 50%, var(--border));
  }
  .file-name {
    font-size: var(--text-body-sm);
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .file-meta {
    font-size: var(--text-micro);
    color: var(--text-faint);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .file-error {
    color: var(--error);
    white-space: normal;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 1.75rem;
    height: 1.75rem;
    flex-shrink: 0;
    border-radius: 0.375rem;
    color: var(--text-muted);
  }
  @media (hover: hover) {
    .icon:hover {
      color: var(--text);
      background: var(--bg-subtle);
    }
  }
  .field-error,
  .error {
    margin: 0;
    font-size: var(--text-body-sm);
    color: var(--error);
  }
  .error {
    background: var(--error-bg);
    border-radius: 0.375rem;
    padding: 0.375rem 0.625rem;
  }
  .changed {
    margin: 0;
    padding: 0.375rem 0.625rem;
    border-radius: 0.375rem;
    background: color-mix(in srgb, var(--warn) 12%, var(--surface));
    font-size: var(--text-body-sm);
    color: var(--text);
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
  }
  .hint {
    margin-right: auto;
    font-size: var(--text-caption);
    color: var(--text-faint);
  }
  .primary {
    height: 2rem;
    padding: 0 0.875rem;
    border-radius: 0.375rem;
    font-size: var(--text-body-sm);
    font-weight: 500;
    color: var(--btn-success-text);
    background: var(--btn-success);
    transition: background 0.15s;
  }
  .primary:hover:not(:disabled) {
    background: var(--btn-success-hover);
  }
  .primary:disabled,
  .ghost:disabled {
    opacity: 0.6;
  }
  .record :global(.spin) {
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  /* Sized by the form's own width, not the viewport: the dock, the aside and
     the check's indent all take room. The three results split one line
     evenly, the hints and the history note get their own lines, and the
     record button takes the rest of the last line. */
  @container record (max-width: 440px) {
    .choices {
      display: grid;
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
    .choice {
      justify-content: center;
      padding: 0 0.375rem;
      min-width: 0;
      white-space: nowrap;
    }
    .hint {
      flex-basis: 100%;
    }
    .choice-hint {
      grid-column: 1 / -1;
      margin-left: 0;
    }
    .primary {
      flex: 1 1 auto;
      white-space: nowrap;
    }
  }
  /* Smallest phones at large type: the word carries the choice, the colour
     of the selected one still matches its result. */
  @container record (max-width: 300px) {
    .choice :global(svg) {
      display: none;
    }
  }
  @media (pointer: coarse) {
    .choice,
    .ghost,
    .primary {
      height: 2.5rem;
    }
    .url-input {
      height: 2.5rem;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .record,
    .choice {
      transition: none;
    }
    .record :global(.spin) {
      animation: none;
    }
  }
</style>
