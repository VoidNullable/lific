<script lang="ts">
  import SettingRow from "./SettingRow.svelte";
  import type { RecentAuth } from "./recentAuth.svelte";
  import { controlId, type SettingsForm, type TextField } from "./settingsForm.svelte";
  import { cardClass, inputClass } from "./styles";

  let { form, auth }: { form: SettingsForm; auth: RecentAuth } = $props();
  const host = window.location.host;

  function onkeydown(e: KeyboardEvent & { currentTarget: HTMLElement }, field: TextField) {
    if (e.key === "Escape") form.restore(field);
    else if (e.key !== "Enter" || (e.currentTarget instanceof HTMLTextAreaElement && !e.metaKey && !e.ctrlKey)) return;
    e.currentTarget.blur();
  }
</script>

<div class={cardClass}>
  <SettingRow label="Name" help="Shown on the sign-in screen. Leave blank to use the address." field="instance_name" {form} {auth}>
    <input
      id={controlId("instance_name")}
      bind:value={form.text.instance_name}
      placeholder={host}
      maxlength="60"
      autocomplete="off"
      class="{inputClass} max-w-[36ch]"
      aria-describedby="{controlId('instance_name')}-help"
      onblur={() => form.commitText("instance_name")}
      onkeydown={(e) => onkeydown(e, "instance_name")}
    />
  </SettingRow>
  <SettingRow label="Sign-in message" help="A short note under the name on the sign-in screen, such as who to ask for access." field="login_message" {form} {auth}>
    <textarea
      id={controlId("login_message")}
      bind:value={form.text.login_message}
      rows="2"
      maxlength="280"
      class="{inputClass} block resize-y leading-relaxed"
      aria-describedby="{controlId('login_message')}-help"
      onblur={() => form.commitText("login_message")}
      onkeydown={(e) => onkeydown(e, "login_message")}
    ></textarea>
  </SettingRow>
  <div class="flex flex-col @xl:flex-row @xl:items-center gap-2 @xl:gap-8 px-4 py-4 border-t border-[var(--border)]">
    <p class="@xl:w-52 shrink-0 text-body-sm font-medium text-[var(--text)]">Version</p>
    <p class="text-body-sm font-mono text-[var(--text)]">{__APP_VERSION__}</p>
  </div>
</div>
