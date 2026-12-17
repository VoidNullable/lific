<script lang="ts">
  // One recorded result of an acceptance check: who recorded it, when and
  // how, then the evidence itself (note, link, file). The current result
  // renders in full, with the file in the app's own viewer (a text report
  // shows its first lines, an image its thumbnail and the lightbox); an
  // earlier result renders compact, its file as the download chip.

  import type { MilestoneCheckResult } from "../../api";
  import Markdown from "../../Markdown.svelte";
  import AttachmentView from "../../attachments/viewers/AttachmentView.svelte";
  import FileChip from "../../attachments/viewers/FileChip.svelte";
  import { ExternalLink } from "lucide-svelte";
  import { checkResult } from "../shared/marks";
  import { RESULT_WORD, displayUrl, recordSentence } from "./checksModel";

  let {
    record,
    compact = false,
    /** Draw the failure rule: the current result of a failed check. */
    failed = false,
  }: {
    record: MilestoneCheckResult;
    compact?: boolean;
    failed?: boolean;
  } = $props();

  let meta = $derived(checkResult(record.result));
  let sentence = $derived(recordSentence(record));
  let word = $derived(RESULT_WORD[record.result]);
  let hasEvidence = $derived(!!record.note.trim() || !!record.url || !!record.attachment);
</script>

<div class="evidence" class:compact class:failed data-check-evidence={record.id}>
  <p class="byline">
    {#if compact}
      <meta.icon size={13} class="shrink-0" style="color: {meta.color}" aria-hidden="true" />
    {/if}
    <span><span class="word" style="color: {meta.color}">{word}</span>{sentence.slice(word.length)}</span>
  </p>

  {#if record.note.trim()}
    <div class="note">
      <Markdown content={record.note} class={compact ? "prose text-sm" : "prose"} />
    </div>
  {/if}

  {#if record.url || record.attachment}
    <div class="files">
      {#if record.url}
        <a
          class="link"
          href={record.url}
          target="_blank"
          rel="noopener noreferrer"
          title={record.url}
        >
          <ExternalLink size={13} class="shrink-0" aria-hidden="true" />
          <span class="link-text">{displayUrl(record.url)}</span>
        </a>
      {/if}
      {#if record.attachment}
        <div class="file">
          {#if compact}
            <FileChip id={record.attachment.id} filename={record.attachment.filename} />
          {:else}
            <AttachmentView id={record.attachment.id} filename={record.attachment.filename} mime={record.attachment.mime} />
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  {#if !hasEvidence}
    <p class="none">No note, link or file with this result.</p>
  {/if}
</div>

<style>
  .evidence {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
  }
  .evidence.failed {
    /* The one place a side rule earns its keep: it ties the failure's
       evidence to the failed check above it (design brief §4.2). */
    border-left: 2px solid color-mix(in oklab, var(--error) 50%, transparent);
    padding-left: 0.875rem;
  }
  .byline {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 0.375rem;
    font-size: var(--text-caption);
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  .word {
    font-weight: 600;
  }
  .note {
    min-width: 0;
    color: var(--text);
  }
  .note :global(.prose > :first-child) {
    margin-top: 0;
  }
  .note :global(.prose > :last-child) {
    margin-bottom: 0;
  }
  .files {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.5rem;
    min-width: 0;
  }
  .file {
    max-width: 100%;
    min-width: 0;
  }
  .evidence:not(.compact) .file {
    width: min(100%, 40rem);
  }
  .file :global(.av__image) {
    max-height: 18rem;
    margin: 0;
  }
  .link {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    max-width: 100%;
    min-height: 1.75rem;
    font-size: var(--text-body-sm);
    color: var(--accent);
    text-decoration: none;
    border-radius: 0.375rem;
  }
  .link-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  @media (hover: hover) {
    .link:hover .link-text {
      text-decoration: underline;
      text-underline-offset: 2px;
    }
  }
  .link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .none {
    margin: 0;
    font-size: var(--text-body-sm);
    color: var(--text-faint);
  }
  .compact .note {
    color: var(--text-muted);
  }
</style>
