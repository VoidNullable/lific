<script lang="ts">
  // LIF-245 — Shortcut Help overlay. Renders straight from the
  // lib/shortcuts.ts registry, grouped by scope, so it can't drift from
  // what the handlers actually bind. Mounted once in Layout.svelte
  // (alongside CommandPalette) so it's reachable from anywhere: the global
  // "?" keydown binding, the sidebar footer's "?" button, and the issue
  // list topbar's Shortcuts button all call the same open function.
  //
  // Styling deliberately mirrors CommandPalette.svelte's modal (same
  // scrim, corner radius, shadow, border) so the two overlays read as one
  // family rather than two different modal languages.
  import { tick } from "svelte";
  import { shortcutHelpState, closeShortcutHelp } from "./shortcutHelpState.svelte";
  import { SHORTCUTS, SCOPE_ORDER, SCOPE_LABEL } from "./shortcuts";
  import { X } from "lucide-svelte";

  let grouped = $derived(
    SCOPE_ORDER.map((scope) => ({
      scope,
      label: SCOPE_LABEL[scope],
      entries: SHORTCUTS.filter((s) => s.scope === scope),
    })).filter((g) => g.entries.length > 0),
  );

  let dialogEl = $state<HTMLDivElement | null>(null);
  let closeEl = $state<HTMLButtonElement | null>(null);

  // Focus moves into the dialog when it opens (the dialog is its own scroll
  // container, so arrow keys and Page Down read the list straight away) and
  // goes back to whatever opened it when it closes, if that still exists.
  $effect(() => {
    if (!shortcutHelpState.open || !dialogEl) return;
    const active = document.activeElement;
    const opener = active instanceof HTMLElement && active !== document.body ? active : null;
    dialogEl.focus({ preventScroll: true });
    return () => {
      if (!opener) return;
      void tick().then(() => {
        const now = document.activeElement;
        if (opener.isConnected && (!now || now === document.body || !now.isConnected)) {
          opener.focus({ preventScroll: true });
        }
      });
    };
  });

  // Esc closes. Guarded on `shortcutHelpState.open` the same way
  // PeekPanel/CommandPalette guard their own Esc handlers, so this
  // permanently-mounted listener is a no-op while the overlay is closed.
  // Tab stays on the close button, the only control, instead of walking
  // into the page behind the scrim.
  function handleKeydown(e: KeyboardEvent) {
    if (!shortcutHelpState.open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeShortcutHelp();
    } else if (e.key === "Tab") {
      e.preventDefault();
      closeEl?.focus();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if shortcutHelpState.open}
  <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
  <div
    class="help-scrim fixed inset-0 z-[100] bg-black/25 flex items-end justify-center
           sm:items-start sm:pt-[10dvh] sm:px-4 sm:pb-4"
    onclick={closeShortcutHelp}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions a11y_click_events_have_key_events -->
    <!-- LIF-227: bottom sheet on phones. Read-only reference content, no
         input, so nothing here fights the keyboard. It sits above the
         bottom navigation, so only the safe area is padded. -->
    <div
      bind:this={dialogEl}
      tabindex="-1"
      class="help-panel w-full max-h-[85dvh] flex flex-col bg-[var(--surface)]
             border-t border-[var(--border)] rounded-t-2xl outline-none
             shadow-[0_-8px_48px_rgba(0,0,0,0.28)] overflow-y-auto overscroll-contain
             sm:max-w-[560px] sm:max-h-[min(76dvh,100%)] sm:border sm:rounded-xl
             sm:shadow-[0_16px_48px_rgba(0,0,0,0.28)]"
      onclick={(e) => e.stopPropagation()}
      role="dialog"
      aria-modal="true"
      aria-label="Keyboard shortcuts"
    >
      <div class="sticky top-0 z-10 shrink-0 bg-[var(--surface)] border-b border-[var(--border)]">
        <div class="sm:hidden flex justify-center pt-2 pb-0.5">
          <div class="h-1 w-9 rounded-full bg-[var(--border)]"></div>
        </div>
        <div class="flex items-center gap-2.5 px-4 py-3 max-sm:pt-1.5 max-sm:pb-1.5">
          <span class="flex-1 min-w-0 text-body-lg font-medium text-[var(--text)]">
            Keyboard shortcuts
          </span>
          <kbd
            class="hidden sm:inline px-1.5 py-0.5 rounded border border-[var(--border)]
                   bg-[var(--bg-subtle)] text-[var(--text-faint)]
                   font-mono text-micro leading-none shrink-0"
          >
            esc
          </kbd>
          <button
            bind:this={closeEl}
            class="size-11 -mr-2 sm:mr-0 sm:size-6 shrink-0 flex items-center justify-center rounded-md
                   text-[var(--text-faint)] hover:text-[var(--text)]
                   hover:bg-[var(--bg-subtle)] transition-colors"
            aria-label="Close"
            onclick={closeShortcutHelp}
          >
            <X size={14} />
          </button>
        </div>
      </div>

      <div
        class="p-4 grid sm:grid-cols-2 gap-x-6 gap-y-5
               pb-[max(1rem,env(safe-area-inset-bottom))] sm:pb-4"
      >
        {#each grouped as group (group.scope)}
          <div class="min-w-0">
            <div
              class="text-micro font-semibold uppercase tracking-widest
                     text-[var(--text-faint)] mb-2"
            >
              {group.label}
            </div>
            <ul class="space-y-1.5">
              {#each group.entries as entry (entry.scope + entry.label + entry.keys)}
                <li class="flex items-center justify-between gap-3 text-body-sm">
                  <span class="min-w-0 [overflow-wrap:anywhere] text-[var(--text-muted)]">{entry.label}</span>
                  <span class="flex flex-wrap justify-end items-center gap-1 shrink-0 max-w-[50%]">
                    <!-- Keyed by position: a chord can repeat a key ("Tab ⇧ Tab"). -->
                    {#each entry.keys.split(" ") as chip, i (i)}
                      <kbd
                        class="px-1.5 py-0.5 rounded border border-[var(--border)]
                               bg-[var(--bg-subtle)] text-[var(--text)]
                               font-mono text-micro leading-none whitespace-nowrap"
                      >
                        {chip}
                      </kbd>
                    {/each}
                  </span>
                </li>
              {/each}
            </ul>
          </div>
        {/each}
      </div>
    </div>
  </div>
{/if}

<style>
  /* Entrance only; html[data-motion="reduced"] (app.css) flattens both. */
  .help-scrim {
    animation: help-fade 120ms var(--ease-out-expo);
  }
  .help-panel {
    animation: help-sheet 180ms var(--ease-out-expo);
  }
  @media (width >= 40rem) {
    .help-panel {
      animation-name: help-rise;
      animation-duration: 160ms;
    }
  }
  @keyframes help-fade {
    from { opacity: 0; }
  }
  @keyframes help-sheet {
    from { opacity: 0; transform: translateY(16px); }
  }
  @keyframes help-rise {
    from { opacity: 0; transform: translateY(-6px) scale(0.985); }
  }
</style>
