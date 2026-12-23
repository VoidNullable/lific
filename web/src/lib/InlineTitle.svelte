<script lang="ts">
  // LIF-123 — click-to-edit document title, shared by IssueDetail,
  // PageDetail and ModuleDetail. Owns its own draft/editing state and
  // commits via `onSave` (which only fires when the trimmed value
  // actually changed). Enter / blur / Ctrl+S commit; Esc cancels.
  //
  // Pages keep the same type and spacing while the title is being edited.

  let {
    value,
    editable = true,
    size = "md",
    onSave,
    onContinue,
  }: {
    value: string;
    editable?: boolean;
    size?: "md" | "lg" | "document" | "page";
    /** `opened` is the title as it stood when editing began. */
    onSave: (next: string, opened: string) => Promise<void> | void;
    onContinue?: () => void;
  } = $props();

  // Full class strings so Tailwind's scanner keeps them.
  const sizeClass = $derived(
    size === "document"
      ? "text-[1.3125rem] sm:text-[1.625rem] leading-[1.24] font-[550] mb-2"
      : size === "lg" ? "text-display mb-3" : "text-title mb-4",
  );

  let editing = $state(false);
  let draft = $state("");
  let opened = "";
  let field = $state<HTMLTextAreaElement | null>(null);

  function start() {
    if (!editable) return;
    draft = value;
    opened = value;
    editing = true;
  }

  // The editor wraps like the title it replaces, so a long title stays
  // readable instead of scrolling sideways in a one-line box. It grows with
  // its text; a title is still one line of text, so line breaks become spaces.
  function grow() {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight}px`;
  }
  $effect(() => {
    if (!field) return;
    grow();
    const end = field.value.length;
    field.setSelectionRange(end, end);
  });
  function onInput() {
    if (/[\r\n]/.test(draft)) draft = draft.replace(/\s*[\r\n]+\s*/g, " ");
    grow();
  }

  async function commit() {
    // Enter and Ctrl+S remove the input, which can dispatch blur before the
    // save resolves. Escape also removes it, but has already cancelled editing.
    if (!editing) return;
    editing = false;
    const trimmed = draft.trim();
    // Untouched text is not an edit, even if the title changed underneath.
    if (trimmed && trimmed !== value && trimmed !== opened.trim()) {
      await onSave(trimmed, opened);
    }
  }

  function onKey(e: KeyboardEvent) {
    // Enter that confirms an IME composition is not a commit.
    if (e.isComposing) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void commit();
      onContinue?.();
    } else if (e.key === "Escape") {
      e.preventDefault();
      editing = false;
    } else if ((e.ctrlKey || e.metaKey) && e.key === "s") {
      e.preventDefault();
      commit();
    }
  }
</script>

{#if editing}
  <!-- Same box as the title it replaces, so opening it moves nothing: inline,
       or its margin collapses into the next one, with the line drawn outside. -->
  <!-- svelte-ignore a11y_autofocus -->
  <textarea
    bind:this={field}
    bind:value={draft}
    rows="1"
    aria-label="Title"
    data-display-field
    class:page-title={size === "page"}
    class="inline-block align-top w-full {sizeClass} font-display tracking-tight resize-none overflow-hidden
           bg-transparent border-0 shadow-[0_2px_0_var(--accent)] outline-none
           text-[var(--text)] py-1 [overflow-wrap:anywhere]"
    onblur={commit}
    onkeydown={onKey}
    oninput={onInput}
    autofocus
  ></textarea>
{:else if editable}
  <button
    type="button"
    class:page-title={size === "page"}
    class:balanced={size === "document"}
    class="{sizeClass} font-display tracking-tight text-[var(--text)]
           py-1 rounded transition-colors w-full text-left [overflow-wrap:anywhere]
           bg-transparent border-0 cursor-text hover:bg-[var(--bg-subtle)]"
    onclick={start}
    onkeydown={(e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        start();
      }
    }}
  >
    {value}
  </button>
{:else}
  <h1
    class:page-title={size === "page"}
    class:balanced={size === "document"}
    class="{sizeClass} font-display tracking-tight text-[var(--text)] py-1 [overflow-wrap:anywhere]"
  >
    {value}
  </h1>
{/if}

<style>
  .page-title, button.page-title:hover {
    display: block;
    box-shadow: none;
    padding: 0;
    margin: 0;
    border: 0;
    background: transparent;
    color: var(--page-title, var(--text));
    font-size: 2.4375rem;
    line-height: 1.13;
    font-weight: 650;
    letter-spacing: -0.044em;
    text-wrap: balance;
    caret-color: var(--accent);
  }
  textarea.page-title {
    text-wrap: wrap;
    field-sizing: content;
  }
  @media (max-width: 767px) {
    .page-title, button.page-title:hover {
      font-size: 1.875rem !important;
      line-height: 1.17;
      letter-spacing: -0.039em;
    }
  }
  @media (max-width: 370px) {
    .page-title, button.page-title:hover { font-size: 1.6875rem !important; }
  }
  .balanced { text-wrap: pretty; }
  @media (min-width: 768px) {
    .balanced { text-wrap: balance; }
  }
</style>
