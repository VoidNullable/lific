<script lang="ts">
  import { AlertTriangle } from "lucide-svelte";
  import AccessChoice from "./AccessChoice.svelte";
  import SettingRow from "./SettingRow.svelte";
  import type { RecentAuth } from "./recentAuth.svelte";
  import { controlId, type SettingsForm, type TextField } from "./settingsForm.svelte";
  import { cardClass, inputClass } from "./styles";

  let { form, auth }: { form: SettingsForm; auth: RecentAuth } = $props();
  const domains = $derived(form.stored.signup_email_domains);

  function onkeydown(e: KeyboardEvent & { currentTarget: HTMLElement }, field: TextField) {
    if (e.key === "Escape") form.restore(field);
    else if (e.key !== "Enter") return;
    e.currentTarget.blur();
  }
</script>

<div class={cardClass}>
  <SettingRow
    label="Sign-ups"
    help={form.stored.allow_signup
      ? `Anyone who can reach this site can create an account${domains.length ? " with an allowed email domain" : ""}.`
      : "Only an admin can create accounts."}
    field="allow_signup"
    labelled={false}
    {form}
    {auth}
  >
    <AccessChoice
      field="allow_signup"
      {form}
      {auth}
      options={[{ value: false, label: "Closed" }, { value: true, label: "Open" }]}
      title="Anyone who can reach this site will be able to create an account."
      acknowledge="I want people to create their own accounts."
      action="Open sign-ups"
    >
      {#snippet effects()}
        {#if domains.length}
          <li class="[overflow-wrap:anywhere]">
            They need an email address at {domains.join(", ")}. Lific does not check that the address is theirs.
          </li>
        {:else}
          <li>Any email address works, and Lific does not check that it is theirs.</li>
        {/if}
        <li>A new account can create projects and read published ones. Other projects stay hidden until someone adds it.</li>
      {/snippet}
    </AccessChoice>
  </SettingRow>

  <SettingRow label="Allowed domains" help="Email domains that may sign up, separated by commas. Leave blank for any." field="signup_email_domains" {form} {auth}>
    <input
      id={controlId("signup_email_domains")}
      bind:value={form.text.signup_email_domains}
      placeholder="example.com, team.example.com"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      inputmode="url"
      class="{inputClass} font-mono"
      aria-describedby="{controlId('signup_email_domains')}-help"
      onblur={() => form.commitText("signup_email_domains")}
      onkeydown={(e) => onkeydown(e, "signup_email_domains")}
    />
  </SettingRow>

  <SettingRow label="Session lifetime" help="How long a sign-in lasts, from 1 to 365 days." field="session_lifetime_days" {form} {auth}>
    <div class="flex items-center gap-2">
      <input
        id={controlId("session_lifetime_days")}
        type="number"
        bind:value={form.text.session_lifetime_days}
        min="1"
        max="365"
        class="{inputClass} !w-24"
        aria-describedby="{controlId('session_lifetime_days')}-help"
        onblur={() => form.commitText("session_lifetime_days")}
        onkeydown={(e) => onkeydown(e, "session_lifetime_days")}
      />
      <span class="text-body-sm text-[var(--text-muted)]">days</span>
    </div>
  </SettingRow>

  <SettingRow
    label="Single-user mode"
    help="For an instance only you can reach. The browser signs in as the admin without asking."
    field="web_auto_login"
    labelled={false}
    {form}
    {auth}
  >
    <AccessChoice
      field="web_auto_login"
      {form}
      {auth}
      options={[{ value: false, label: "Require sign-in" }, { value: true, label: "Skip web sign-in" }]}
      title="Anyone who can reach this site will become an admin without a password."
      acknowledge="Only people I trust as admins can reach this site."
      action="Skip web sign-in"
    >
      {#snippet effects()}
        <li>They can read and change every project, manage members and change these settings.</li>
        <li>What they do is recorded under the first admin's name.</li>
        <li>API and MCP clients still need their own key.</li>
      {/snippet}
    </AccessChoice>
    {#if form.stored.web_auto_login}
      <p class="mt-2 flex items-start gap-1.5 text-caption text-[var(--warn-text)] leading-relaxed">
        <AlertTriangle size={13} class="shrink-0 mt-0.5" aria-hidden="true" />
        Anyone who can reach this site is an admin, without a password.
      </p>
    {:else if auth.passwordless}
      <p class="mt-2 flex items-start gap-1.5 text-caption text-[var(--warn-text)] leading-relaxed">
        <AlertTriangle size={13} class="shrink-0 mt-0.5" aria-hidden="true" />
        <span>Web sign-in is skipped anyway: the server's configuration has <code class="font-mono">[auth] required = false</code>.</span>
      </p>
    {/if}
  </SettingRow>
</div>
