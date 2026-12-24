<script lang="ts">
  // The password prompt, beside the change that needs it.
  import { AlertTriangle, Lock } from "lucide-svelte";
  import { focusOpened, type RecentAuth } from "./recentAuth.svelte";
  import { inputClass, openedClass, primaryButton, quietButton } from "./styles";

  let { auth }: { auth: RecentAuth } = $props();
  const uid = $props.id();
  let field: HTMLInputElement;
  let panel: HTMLFormElement;

  $effect(() => focusOpened(field, panel));

  // A wrong password clears the field and leaves it ready to type in again.
  $effect(() => {
    if (auth.error && !auth.step) field.focus({ preventScroll: true });
  });
</script>

<!-- Pressing Confirm disables it, which leaves focus on the body. -->
<svelte:window
  onkeydown={(e) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    if (e.target !== document.body && !panel.contains(e.target as Node)) return;
    e.preventDefault();
    void auth.cancel();
  }}
/>

<form
  bind:this={panel}
  data-reauth
  class="{openedClass} gap-2.5 bg-[var(--bg-subtle)]"
  aria-label="Confirm it's you"
  onsubmit={(e) => { e.preventDefault(); void auth.confirm(); }}
>
  <p id="{uid}-why" class="flex items-start gap-2 text-body-sm text-[var(--text)] leading-relaxed" role="status">
    <Lock size={14} class="shrink-0 mt-1 text-[var(--text-muted)]" aria-hidden="true" />
    <span class="min-w-0 [overflow-wrap:anywhere]">
      You signed in more than 15 minutes ago. Enter your password to {auth.held?.to}.
    </span>
  </p>
  {#if auth.note}
    <p class="text-caption text-[var(--text-muted)]" role="status">Signing you in automatically did not work ({auth.note}).</p>
  {/if}
  <div class="flex flex-wrap items-center gap-2">
    <label class="flex-1 min-w-[11rem] max-w-[36ch]">
      <span class="sr-only">Your current password</span>
      <input
        bind:this={field}
        bind:value={auth.password}
        type="password"
        placeholder="Current password"
        autocomplete="current-password"
        aria-describedby="{uid}-why"
        aria-invalid={auth.error ? "true" : undefined}
        readonly={auth.step !== null}
        class={inputClass}
      />
    </label>
    <div class="flex items-center gap-1">
      <button type="submit" class={primaryButton} disabled={auth.step !== null || !auth.password}>
        {auth.step === "checking" ? "Checking…" : auth.step === "sending" ? "Saving…" : "Confirm"}
      </button>
      <button type="button" class={quietButton} disabled={auth.step === "sending"} onclick={() => auth.cancel()}>Cancel</button>
    </div>
  </div>
  {#if auth.error}
    <p class="text-caption text-[var(--error)] flex items-start gap-1" role="alert">
      <AlertTriangle size={12} class="shrink-0 mt-0.5" aria-hidden="true" /> {auth.error}
    </p>
  {/if}
</form>
