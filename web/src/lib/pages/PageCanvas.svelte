<script lang="ts">
  import type { Snippet } from "svelte";
  import InlineTitle from "../InlineTitle.svelte";
  import type EditableMarkdown from "../EditableMarkdown.svelte";

  let {
    title, editable, onSaveTitle, bodyRef, notice, children,
    article = $bindable(null), height,
  }: {
    title: string;
    editable: boolean;
    onSaveTitle: (next: string, opened: string) => Promise<void> | void;
    bodyRef: EditableMarkdown | null;
    notice?: Snippet;
    children: Snippet;
    article?: HTMLElement | null;
    height: number;
  } = $props();

  let headingHeight = $state(0);
</script>

<article
  bind:this={article}
  class="page-canvas"
  style:--writing-room="{Math.max(0, height - headingHeight)}px"
>
  <header bind:clientHeight={headingHeight}>
    <InlineTitle value={title} size="page" {editable} onSave={onSaveTitle}
      onContinue={() => bodyRef?.focusStart()} />
    {@render notice?.()}
  </header>
  {@render children()}
</article>

<style>
  /* Let CodeMirror itself own the blank space, including dropping files,
     selecting text and positioning the caret below the last line. */
  .page-canvas {
    --measure: 41rem;
    --md-editor-size: 1.0625rem;
    --page-h1: 1.8125rem;
    --page-h2: 1.5rem;
    --page-h3: 1.25rem;
    --page-body-floor: max(8rem, calc(var(--writing-room) - 2.5rem));
    max-width: 57.5rem;
    margin-inline: auto;
    padding-bottom: 2rem;
    overflow-wrap: anywhere;
  }
  header {
    padding-block: clamp(2.875rem, 7.5dvh, 5.5rem) 1.5rem;
  }
  header,
  .page-canvas :global(.em-live .cm-line:not(.cm-md-codeblock)),
  .page-canvas :global(.md-editor__footer),
  .page-canvas :global(.md-editor__placeholder),
  .page-canvas :global(.em-conflict),
  .page-canvas :global(.prose > :not(table, pre, .code-block-wrapper, .mermaid-block)) {
    max-width: var(--measure);
    margin-inline: auto;
  }
  .page-canvas :global(.cm-scroller),
  .page-canvas :global(.prose),
  .page-canvas :global(.md-editor__placeholder) {
    font-size: var(--md-editor-size);
    line-height: 1.68;
    letter-spacing: -0.006em;
  }
  .page-canvas :global(.cm-placeholder),
  .page-canvas :global(.md-editor__placeholder) { font-style: normal; }
  .page-canvas :global(.cm-line.cm-md-blank) { line-height: 0.87; }
  .page-canvas :global(.prose li:has(> input[type="checkbox"]:first-child)) { list-style: none; }
  .page-canvas :global(.cm-line.cm-md-h),
  .page-canvas :global(.prose :is(h1,h2,h3,h4)) {
    color: var(--page-title);
    font-weight: 625;
    letter-spacing: -0.032em;
  }
  .page-canvas :global(.cm-line.cm-md-h) {
    padding-top: 0.75em !important;
    padding-bottom: 0.04em !important;
  }
  .page-canvas :global(.cm-line.cm-md-h:first-child) { padding-top: 0.17em !important; }
  .page-canvas :global(:is(.cm-md-h1, .prose h1)) { font-size: var(--page-h1); }
  .page-canvas :global(:is(.cm-md-h2, .prose h2)) { font-size: var(--page-h2); }
  .page-canvas :global(:is(.cm-md-h3, .prose h3)) { font-size: var(--page-h3); }
  .page-canvas :global(:is(.cm-md-strong, .prose strong)) {
    color: var(--page-title);
    font-weight: 650;
  }
  .page-canvas :global(.cm-md-task) { width: 1rem; height: 1rem; vertical-align: -1px; }
  .page-canvas :global(.cm-md-codeblock) {
    background: var(--bg-subtle);
    border-color: transparent;
  }
  /* A table wider than the text is centered in the same space as code.
     Keep the table's own horizontal scroller for narrow screens. */
  .page-canvas :global(.prose table) {
    margin: 0.25rem auto;
    min-width: min(100%, var(--measure));
    font-size: var(--text-body-lg);
    line-height: 1.52;
  }
  .page-canvas :global(.prose table:not(:has(th:nth-child(3)))) {
    width: min(100%, var(--measure));
  }
  .page-canvas :global(.prose :is(th,td)) {
    border: 0;
    border-bottom: 1px solid var(--border);
    padding: 0.6875rem 1rem 0.6875rem 0;
    vertical-align: top;
    text-align: left;
  }
  .page-canvas :global(.prose th) {
    font-size: var(--text-body-sm);
    color: var(--text-muted);
    background: transparent;
  }
  .page-canvas :global(.prose td code) { background: transparent; border: 0; padding: 0; }
  .page-canvas :global(.files-other) {
    margin-inline: auto;
    width: min(100%, var(--measure));
    padding-inline-start: 0;
  }
  .page-canvas :global(.md-editor__hint) { display: none; }
  .page-canvas :global(.md-editor__footer) { border: 0; flex-wrap: wrap; }
  @media (max-width: 767px) {
    .page-canvas {
      --md-editor-size: 1rem;
      --page-h1: 1.5rem;
      --page-h2: 1.3125rem;
      --page-h3: 1.125rem;
      --page-body-floor: max(6rem, calc(var(--writing-room) - 2.125rem));
    }
    header { padding-block: 2.0625rem 1.25rem; }
    .page-canvas :global(.cm-scroller),
    .page-canvas :global(.prose) { line-height: 1.61; }
    .page-canvas :global(.prose table) { font-size: var(--text-body); }
  }
  /* Leave space for the attachment button and save feedback on short
     documents. The resting editor can use almost the whole viewport. */
  .page-canvas:has(:global(.md-editor__footer--shown)) {
    --page-body-floor: max(6rem, calc(var(--writing-room) - 4rem));
    padding-bottom: 0.5rem;
  }
  .page-canvas :global(.em-status) { flex-shrink: 1; min-width: 0; }
</style>
