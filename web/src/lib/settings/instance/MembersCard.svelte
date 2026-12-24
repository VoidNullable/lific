<script lang="ts">
  // Everyone with an account on this instance. Admin only, and the server
  // enforces the guard rails (the last admin cannot be demoted or
  // deactivated), so a refusal is shown on the row it was about.
  import { tick } from "svelte";
  import {
    createUser,
    deactivateUser,
    demoteUser,
    promoteUser,
    reactivateUser,
    type RequestResult,
    type UserSummary,
  } from "../../api";
  import { needsReauth } from "../../reauth";
  import { openContextMenu, type ContextMenuItem } from "../../contextMenuState.svelte";
  import TimeAgo from "../../TimeAgo.svelte";
  import { AlertTriangle, Ellipsis, RotateCcw, ShieldMinus, ShieldPlus, UserMinus, UserPlus } from "lucide-svelte";
  import ReauthPrompt from "./ReauthPrompt.svelte";
  import { refocus, type Outcome, type RecentAuth } from "./recentAuth.svelte";
  import type { SettingsForm } from "./settingsForm.svelte";
  import { cardClass, dangerButton, inputClass, openedClass, outlineButton, primaryButton, quietButton } from "./styles";

  let {
    users = $bindable(),
    userId,
    form,
    auth,
    busy = $bindable(false),
  }: {
    users: UserSummary[];
    /** The signed-in admin, whose own row has no actions. */
    userId: number;
    form: SettingsForm;
    auth: RecentAuth;
    /** A request that may need the password prompt is in flight. */
    busy?: boolean;
  } = $props();

  type Action = "promote" | "demote" | "deactivate" | "restore";
  let asking = $state<{ id: number; action: Exclude<Action, "restore"> } | null>(null);
  let working = $state<number | null>(null);
  let rowError = $state<{ id: number; message: string } | null>(null);

  const nameOf = (u: UserSummary) => u.display_name || u.username;
  const menuId = (id: number) => `member-menu-${id}`;
  const promptAt = (at: string) => auth.held?.owner === "members" && auth.held.at === at;
  // There is one password prompt. Demoting and deactivating never need it, so
  // they stay available whatever else is waiting.
  const promptTaken = $derived(auth.held !== null || auth.step !== null || form.busy || busy);

  function initials(name: string): string {
    return name.split(/[\s_-]+/).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("");
  }

  function openMenu(u: UserSummary, trigger: HTMLElement) {
    const hint = auth.held ? "Password needed first" : undefined;
    const ask = (action: "promote" | "demote" | "deactivate") => () => {
      rowError = null;
      asking = { id: u.id, action };
    };
    const items: ContextMenuItem[] = [
      u.is_admin
        ? { label: "Remove admin", icon: ShieldMinus, action: ask("demote") }
        : { label: "Make admin", icon: ShieldPlus, disabled: promptTaken, hint, action: ask("promote") },
      u.is_active
        ? { label: "Deactivate account", icon: UserMinus, action: ask("deactivate") }
        : { label: "Restore account", icon: RotateCcw, disabled: promptTaken, hint, action: () => void run(u, "restore") },
    ];
    const r = trigger.getBoundingClientRect();
    openContextMenu(r.right, r.bottom + 4, items, trigger);
  }

  const REQUESTS: Record<Action, (id: number) => Promise<RequestResult<UserSummary>>> = {
    promote: promoteUser,
    demote: demoteUser,
    deactivate: deactivateUser,
    restore: reactivateUser,
  };

  // One request at a time, so a row never ends on the older of two answers.
  let previous: Promise<unknown> = Promise.resolve();
  function inOrder<T>(request: () => Promise<T>): Promise<T> {
    const next = previous.then(request);
    previous = next.catch(() => {});
    return next;
  }

  async function attempt(id: number, username: string, action: Action, last = false): Promise<Outcome> {
    const res = await auth.attempt(() => inOrder(() => REQUESTS[action](id)), last);
    if (res.ok) {
      users = users.map((u) => (u.id === id ? res.data : u));
      return "done";
    }
    if (needsReauth(res)) {
      auth.hold({
        owner: "members",
        at: String(id),
        to: action === "promote" ? `make @${username} an admin` : `restore @${username}`,
        resume: () => attempt(id, username, action, true),
        returnTo: menuId(id),
      });
      return "stale";
    }
    rowError = { id, message: res.error };
    auth.report(`@${username} was not changed: ${res.error}`);
    return "failed";
  }

  async function run(u: UserSummary, action: Action) {
    const grants = action === "promote" || action === "restore";
    if (working !== null || (grants && promptTaken)) return;
    // Shutting an account out also calls off making it an admin.
    if (action === "deactivate" && promptAt(String(u.id))) void auth.cancel();
    working = u.id;
    if (grants) busy = true;
    rowError = null;
    await attempt(u.id, u.username, action);
    working = null;
    if (grants) busy = false;
    asking = null;
    await tick();
    if (!promptAt(String(u.id))) refocus(menuId(u.id));
  }

  async function cancel() {
    if (!asking || working !== null) return;
    const { id } = asking;
    asking = null;
    await tick();
    document.getElementById(menuId(id))?.focus({ preventScroll: true });
  }

  // ── New account ─────────────────────────────────────────
  let username = $state("");
  let password = $state("");
  let creating = $state(false);
  let createError = $state("");
  let created = $state("");

  async function attemptCreate(account: { username: string; password: string }, last = false): Promise<Outcome> {
    const res = await auth.attempt(() => createUser(account), last);
    if (res.ok) {
      users = [...users, res.data];
      created = res.data.username;
      username = password = "";
      return "done";
    }
    if (needsReauth(res)) {
      auth.hold({
        owner: "members",
        at: "create",
        to: `create @${account.username}`,
        resume: () => attemptCreate(account, true),
        returnTo: "new-member-username",
      });
      return "stale";
    }
    createError = res.error;
    auth.report(`@${account.username} was not created: ${res.error}`);
    return "failed";
  }

  async function create() {
    const account = { username: username.trim(), password };
    if (!account.username || !account.password || promptTaken) return;
    creating = busy = true;
    createError = created = "";
    await attemptCreate(account);
    creating = busy = false;
    await tick();
    if (!promptAt("create")) refocus("new-member-username");
  }

  /** Focus the question itself, so it is read out before its buttons. */
  function focusQuestion(node: HTMLElement) {
    node.focus({ preventScroll: true });
    node.scrollIntoView({ block: "nearest" });
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key !== "Escape" || e.defaultPrevented || !asking) return;
    const at = e.target as HTMLElement;
    if (at !== document.body && !at.closest(`[data-member="${asking.id}"]`)) return;
    e.preventDefault();
    void cancel();
  }}
/>

<div class={cardClass}>
  <div data-setting="create" class="px-4 py-4">
    <form class="flex flex-wrap items-end gap-2" onsubmit={(e) => { e.preventDefault(); void create(); }}>
      <label class="flex-1 min-w-[10rem]">
        <span class="block text-caption text-[var(--text-muted)] mb-1">Username</span>
        <input
          id="new-member-username"
          bind:value={username}
          disabled={promptAt("create")}
          autocomplete="off"
          autocapitalize="off"
          spellcheck="false"
          class="{inputClass} font-mono"
        />
      </label>
      <label class="flex-1 min-w-[10rem]">
        <span class="block text-caption text-[var(--text-muted)] mb-1">Password</span>
        <input bind:value={password} disabled={promptAt("create")} type="password" autocomplete="new-password" class={inputClass} />
      </label>
      <button type="submit" class="{outlineButton} shrink-0" disabled={!username.trim() || !password || promptTaken}>
        <UserPlus size={14} aria-hidden="true" />
        {creating ? "Creating…" : "Create account"}
      </button>
    </form>
    {#if promptAt("create")}
      <ReauthPrompt {auth} />
    {:else if createError}
      <p class="mt-2 text-caption text-[var(--error)] flex items-start gap-1" role="alert">
        <AlertTriangle size={12} class="shrink-0 mt-0.5" aria-hidden="true" />
        <span class="min-w-0 [overflow-wrap:anywhere]">Not created: {createError}</span>
      </p>
    {:else if created}
      <p class="mt-2 text-caption text-[var(--text-muted)] [overflow-wrap:anywhere]" role="status">
        Created <span class="font-mono text-[var(--text)]">@{created}</span>. Give them the password; they can change it in their settings.
      </p>
    {/if}
  </div>

  <ul aria-label="Accounts">
    {#each users as u (u.id)}
      <li data-member={u.id} data-setting="member" class="px-4 py-3 border-t border-[var(--border)]">
        <div class="flex items-center gap-3">
          <div
            aria-hidden="true"
            class="size-8 shrink-0 rounded-full grid place-items-center text-micro font-semibold tracking-wide
                   {u.is_active ? 'bg-[var(--accent)] text-[var(--accent-text)]' : 'bg-[var(--bg-subtle)] text-[var(--text-muted)]'}"
          >
            {initials(nameOf(u))}
          </div>
          <div class="flex-1 min-w-0">
            <p class="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-body-sm font-medium text-[var(--text)]">
              <span class="min-w-0 [overflow-wrap:anywhere]">{nameOf(u)}</span>
              {#if u.is_admin}
                <span class="text-caption font-normal px-1.5 py-px rounded-full text-[var(--accent)] bg-[var(--accent-subtle)]">Admin</span>
              {/if}
              {#if !u.is_active}
                <span class="text-caption font-normal px-1.5 py-px rounded-full text-[var(--text-muted)] bg-[var(--bg-subtle)]">Deactivated</span>
              {/if}
            </p>
            <p class="mt-0.5 text-caption text-[var(--text-muted)] [overflow-wrap:anywhere]">
              <span class="font-mono">@{u.username}</span> · {#if u.id === userId}you{:else}joined <TimeAgo date={u.created_at} />{/if}
            </p>
          </div>
          <!-- Not on your own row: another admin, or the CLI, can do it. -->
          {#if u.id !== userId}
            <button
              type="button"
              id={menuId(u.id)}
              class="touch-target size-8 shrink-0 grid place-items-center rounded-md text-[var(--text-muted)] transition-colors outline-none
                     hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] focus-visible:ring-2 focus-visible:ring-[var(--accent)]"
              aria-haspopup="menu"
              aria-label="Actions for {nameOf(u)}"
              title="Actions"
              onclick={(e) => { e.stopPropagation(); openMenu(u, e.currentTarget); }}
            >
              <Ellipsis size={16} aria-hidden="true" />
            </button>
          {/if}
        </div>

        {#if asking?.id === u.id}
          {@const danger = asking.action !== "promote"}
          <div
            use:focusQuestion
            tabindex="-1"
            role="group"
            aria-labelledby="member-question-{u.id}"
            class="{openedClass} gap-2.5 outline-none {danger ? 'bg-[var(--error-bg)]' : 'bg-[var(--bg-subtle)]'}"
          >
            <p id="member-question-{u.id}" class="text-body-sm text-[var(--text)] leading-relaxed [overflow-wrap:anywhere]">
              {#if asking.action === "promote"}
                Make {nameOf(u)} an admin? An admin can read and change every project, manage accounts, make other
                admins and change these settings.
              {:else if asking.action === "demote"}
                Remove admin from {nameOf(u)}? They keep the projects they are a member of and lose access to the
                rest, to accounts and to these settings.
              {:else}
                Deactivate {nameOf(u)}? They are signed out everywhere, and their API keys and OAuth sign-ins are
                revoked. Their agents stop working until the account is restored. Everything they wrote stays.
              {/if}
            </p>
            <div class="flex flex-wrap items-center gap-1">
              <button
                type="button"
                class={danger ? dangerButton : primaryButton}
                disabled={working !== null || (!danger && promptTaken)}
                onclick={() => run(u, asking!.action)}
              >
                {#if working === u.id}Working…
                {:else if asking.action === "promote"}Make admin
                {:else if asking.action === "demote"}Remove admin
                {:else}Deactivate{/if}
              </button>
              <button type="button" class={quietButton} disabled={working !== null} onclick={cancel}>Cancel</button>
            </div>
          </div>
        {/if}
        {#if promptAt(String(u.id))}
          <ReauthPrompt {auth} />
        {:else if rowError?.id === u.id}
          <p class="mt-2 text-caption text-[var(--error)] flex items-start gap-1" role="alert">
            <AlertTriangle size={12} class="shrink-0 mt-0.5" aria-hidden="true" />
            <span class="min-w-0 [overflow-wrap:anywhere]">Not changed: {rowError.message}</span>
          </p>
        {/if}
      </li>
    {/each}
  </ul>
</div>
