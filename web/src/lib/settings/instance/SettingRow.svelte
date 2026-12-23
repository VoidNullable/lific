<script lang="ts">
  // One setting: its name and help beside the control, with the save state,
  // the error and the password prompt for that setting in the same row.
  import type { Snippet } from "svelte";
  import { AlertTriangle, Check } from "lucide-svelte";
  import ReauthPrompt from "./ReauthPrompt.svelte";
  import type { RecentAuth } from "./recentAuth.svelte";
  import { controlId, type Field, type SettingsForm } from "./settingsForm.svelte";

  let {
    label,
    help,
    field,
    form,
    auth,
    labelled = true,
    children,
  }: {
    label: string;
    help: string;
    field: Field;
    form: SettingsForm;
    auth: RecentAuth;
    /** False when the control is a group that names itself by the label's id. */
    labelled?: boolean;
    children: Snippet;
  } = $props();

  const id = $derived(controlId(field));
  const status = $derived(form.status(field));
  const prompting = $derived(auth.held?.owner === "settings" && auth.held.at === field);
</script>

<div
  data-setting={field}
  class="flex flex-col @xl:flex-row @xl:items-start gap-2 @xl:gap-8 px-4 py-4 border-t border-[var(--border)] first:border-t-0"
>
  <div class="@xl:w-52 shrink-0">
    <div class="flex items-baseline gap-2">
      {#if labelled}
        <label for={id} class="block text-body-sm font-medium text-[var(--text)]">{label}</label>
      {:else}
        <p id="{id}-label" class="text-body-sm font-medium text-[var(--text)]">{label}</p>
      {/if}
      <span class="text-caption whitespace-nowrap" aria-live="polite">
        {#if status === "saving"}
          <span class="text-[var(--text-muted)]">Saving…</span>
        {:else if status === "saved"}
          <span class="inline-flex items-center gap-1 text-[var(--success)]"><Check size={12} aria-hidden="true" /> Saved</span>
        {/if}
      </span>
    </div>
    <p id="{id}-help" class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">{help}</p>
  </div>
  <div class="flex-1 min-w-0">
    {@render children()}
    {#if prompting}
      <ReauthPrompt {auth} />
    {:else if status === "waiting"}
      <p class="mt-1.5 text-caption text-[var(--text-muted)]" role="status">Not saved yet. Waiting for your password.</p>
    {:else if form.errors[field]}
      <p id="{id}-error" class="mt-2 text-caption text-[var(--error)] flex items-start gap-1 leading-relaxed" role="alert">
        <AlertTriangle size={12} class="shrink-0 mt-1" aria-hidden="true" />
        <span class="min-w-0 [overflow-wrap:anywhere]">Not saved: {form.errors[field]}</span>
      </p>
    {/if}
  </div>
</div>
