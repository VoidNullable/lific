<script lang="ts">
  // A two-way choice about who can get in. The open side explains itself and
  // waits for an acknowledgement; the closed side saves at once. The pressed
  // option is always the stored one, never the one being considered.
  import { tick, type Snippet } from "svelte";
  import { AlertTriangle } from "lucide-svelte";
  import { focusOpened, refocus, type RecentAuth } from "./recentAuth.svelte";
  import { controlId, type AccessField, type SettingsForm } from "./settingsForm.svelte";
  import { openedClass, primaryButton, quietButton } from "./styles";

  let {
    field,
    form,
    auth,
    options,
    title,
    acknowledge,
    action,
    effects,
  }: {
    field: AccessField;
    form: SettingsForm;
    auth: RecentAuth;
    options: { value: boolean; label: string }[];
    /** The one-line effect of the open side (`true`). */
    title: string;
    acknowledge: string;
    action: string;
    /** List items spelling the effect out. */
    effects: Snippet;
  } = $props();

  const id = $derived(controlId(field));
  const stored = $derived(form.stored[field]);
  const prompting = $derived(auth.held?.owner === "settings" && auth.held.at === field);
  const saving = $derived(form.status(field) === "saving");
  let considering = $state(false);
  let acknowledged = $state(false);
  let checkbox = $state<HTMLInputElement>();
  let panel = $state<HTMLDivElement>();
  let submit = $state<HTMLButtonElement>();

  /** The prompt returns focus to the option that was chosen. */
  const optionId = (value: boolean) => (value ? id : `${id}-off`);

  async function choose(value: boolean) {
    // The closed side always answers: it calls off a change that is waiting,
    // and follows one that has already been sent.
    if (!value) {
      considering = false;
      void form.commit(field, false);
      return;
    }
    if (saving || auth.step || prompting) return;
    if (stored) {
      void form.commit(field, true);
      return;
    }
    acknowledged = false;
    considering = true;
    await tick();
    if (checkbox && panel) focusOpened(checkbox, panel);
  }

  async function confirm() {
    if (!acknowledged || saving) return;
    const landed = await form.commit(field, true);
    // An old sign-in puts the password prompt here instead. It either saves
    // the change or is cancelled, and both end the question.
    if (landed || form.status(field) === "waiting") {
      considering = false;
      await tick();
      if (landed) refocus(optionId(true));
      return;
    }
    await tick();
    submit?.focus({ preventScroll: true });
  }

  async function cancel() {
    if (saving) return;
    considering = false;
    form.errors[field] = undefined;
    await tick();
    document.getElementById(optionId(true))?.focus({ preventScroll: true });
  }
</script>

<div role="group" aria-labelledby="{id}-label" aria-describedby="{id}-help"
  class="inline-flex flex-wrap p-0.5 rounded-lg bg-[var(--bg)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)]">
  {#each options as option (option.label)}
    <button
      type="button"
      id={optionId(option.value)}
      aria-pressed={stored === option.value}
      aria-expanded={option.value && !stored ? considering : undefined}
      class="flex-auto whitespace-nowrap px-3 py-1.5 pointer-coarse:min-h-11! rounded-md text-body-sm font-medium transition-colors outline-none
             focus-visible:ring-2 focus-visible:ring-[var(--accent)]
             {stored === option.value
        ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.12)]'
        : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
      onclick={() => choose(option.value)}
    >
      {option.label}
    </button>
  {/each}
</div>

{#if considering && !prompting}
  <div
    bind:this={panel}
    class="{openedClass} gap-3 border
           border-[color-mix(in_oklab,var(--warn)_35%,transparent)] bg-[color-mix(in_oklab,var(--warn)_8%,transparent)]"
    role="group"
    aria-labelledby="{id}-effect"
  >
    <div class="flex gap-2.5 text-body-sm leading-relaxed">
      <AlertTriangle size={15} class="shrink-0 mt-1 text-[var(--warn)]" aria-hidden="true" />
      <div class="min-w-0">
        <p id="{id}-effect" class="font-medium text-[var(--text)]">{title}</p>
        <ul id="{id}-effects" class="mt-1 list-disc pl-4 flex flex-col gap-1 text-[var(--text-muted)]">
          {@render effects()}
        </ul>
      </div>
    </div>
    <label class="flex items-start gap-2.5 pointer-coarse:py-2.5 text-body-sm text-[var(--text)] cursor-pointer">
      <input
        bind:this={checkbox}
        bind:checked={acknowledged}
        type="checkbox"
        disabled={saving}
        aria-describedby="{id}-effect {id}-effects"
        class="shrink-0 mt-1 accent-[var(--accent)]"
      />
      <span>{acknowledge}</span>
    </label>
    <div class="flex flex-wrap items-center gap-1">
      <button bind:this={submit} type="button" class={primaryButton} disabled={!acknowledged || saving} onclick={confirm}>
        {saving ? "Saving…" : action}
      </button>
      <button type="button" class={quietButton} disabled={saving} onclick={cancel}>Cancel</button>
    </div>
  </div>
{/if}

<svelte:window
  onkeydown={(e) => {
    if (e.key !== "Escape" || e.defaultPrevented || !considering || prompting) return;
    const at = e.target as HTMLElement;
    if (at !== document.body && !at.closest(`[data-setting="${field}"]`)) return;
    e.preventDefault();
    void cancel();
  }}
/>
