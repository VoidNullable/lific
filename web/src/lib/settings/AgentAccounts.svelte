<script lang="ts">
  import { onMount, tick } from "svelte";
  import { disconnectBot, deleteBot, listBots, listUsers, renameBot, type Bot, type UserSummary } from "../api";
  import ToolIcon from "../ToolIcon.svelte";
  import { formatRelative, formatDate } from "../format";
  import AgentKeyDialog, { type AgentDialogStart } from "./AgentKeyDialog.svelte";
  import { accountId, agentStatus } from "./agents";
  import { Plus, ArrowRight, AlertTriangle, Bot as BotIcon, KeyRound } from "lucide-svelte";

  let {
    bots,
    userId,
    isAdmin,
    username,
    webAutoLogin,
    reload,
    navigate,
  }: {
    bots: Bot[];
    userId: number;
    isAdmin: boolean;
    username: string;
    webAutoLogin: boolean;
    reload: () => Promise<void>;
    navigate: (path: string) => void;
  } = $props();

  let dialog = $state<AgentDialogStart | null>(null);
  let confirming = $state<{ id: number; action: "revoke" | "delete" } | null>(null);
  let renaming = $state<{ id: number; name: string } | null>(null);
  let busyId = $state<number | null>(null);
  let error = $state("");
  let owners = $state<UserSummary[]>([]);
  let otherOwner = $state<number | null>(null);
  let otherBots = $state<Bot[]>([]);
  let loadingOwner = $state(false);
  const own = $derived(!isAdmin || otherOwner === null);
  const visibleBots = $derived(own ? bots : otherBots);

  onMount(async () => {
    if (!isAdmin) return;
    const result = await listUsers();
    if (result.ok) owners = result.data.filter((owner) => owner.id !== userId);
    else error = result.error;
  });

  async function selectOwner(id: number) {
    confirming = null;
    error = "";
    otherBots = [];
    otherOwner = id === userId ? null : id;
    if (otherOwner === null) return;
    loadingOwner = true;
    const result = await listBots(id);
    loadingOwner = false;
    if (result.ok) otherBots = result.data.filter((bot) => bot.owner_id === id);
    else error = result.error;
  }

  async function revoke(bot: Bot) {
    busyId = bot.id;
    error = "";
    const res = await disconnectBot(bot.id);
    if (!res.ok) error = res.error;
    confirming = null;
    await reload();
    busyId = null;
  }

  async function remove(bot: Bot) {
    busyId = bot.id;
    error = "";
    const res = await deleteBot(bot.id);
    if (!res.ok) error = res.error;
    confirming = null;
    await reload();
    busyId = null;
  }

  function startRename(bot: Bot) {
    error = "";
    confirming = null;
    renaming = { id: bot.id, name: bot.display_name };
  }

  /** Close the name field and put focus back on the button that opened it. */
  async function endRename(bot: Bot) {
    error = "";
    renaming = null;
    await tick();
    document.getElementById(`agent-rename-${bot.id}`)?.focus();
  }

  async function rename(bot: Bot) {
    const name = renaming?.name.trim();
    if (!name || busyId !== null) return;
    if (name === bot.display_name) return endRename(bot);
    busyId = bot.id;
    error = "";
    const res = await renameBot(bot.id, name);
    // Reload before closing, so the row never shows the old name again.
    if (res.ok) {
      if (own) await reload();
      else otherBots = otherBots.map((b) => b.id === bot.id ? { ...b, display_name: res.data.display_name } : b);
    }
    busyId = null;
    if (res.ok) return endRename(bot);
    error = res.error;
    await tick();
    document.getElementById(`agent-name-${bot.id}`)?.focus();
  }

  /** Focus a field as it appears, with its text selected to type over. */
  function selectOnMount(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  function plural(n: number, word: string) {
    return `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
  }

  const quiet =
    "text-body-sm text-[var(--text-muted)] px-2.5 py-1.5 rounded-md hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-50";
</script>

<div class="flex flex-col sm:flex-row sm:items-end justify-between gap-x-6 gap-y-3 mb-3">
  <div class="flex-1 min-w-0 max-w-[62ch]">
    <h2 id="settings-agents-heading" class="text-[1.15rem] font-semibold tracking-tight text-[var(--text)]">Agents</h2>
    <p class="text-body-sm text-[var(--text-muted)] mt-0.5 leading-relaxed">
      Each agent works in Lific through its own account and API key. What it does is recorded
      under that account, so you can see which tool did what, and cut one off without touching
      the others.
    </p>
  </div>
  {#if own}
    <button
      class="self-start sm:self-auto shrink-0 inline-flex items-center gap-1.5 text-body-sm font-medium text-[var(--accent-text)] bg-[var(--accent)] px-3 py-1.5 rounded-md hover:bg-[var(--accent-hover)] transition-colors"
      disabled={busyId !== null || renaming !== null}
      onclick={() => (dialog = { kind: "new" })}
    >
      <Plus size={14} /> New agent account
    </button>
  {/if}
</div>

{#if isAdmin && owners.length}
  <label class="mb-3 flex flex-wrap items-center gap-2 text-body-sm text-[var(--text-muted)]">
    Agent owner
    <select
      class="max-w-full rounded-md border border-[var(--border)] bg-[var(--surface)] px-2 py-1 text-[var(--text)]"
      value={otherOwner ?? userId}
      disabled={loadingOwner || busyId !== null || renaming !== null || dialog !== null}
      onchange={(e) => selectOwner(Number(e.currentTarget.value))}
    >
      <option value={userId}>My agents</option>
      {#each owners as owner (owner.id)}
        <option value={owner.id}>@{owner.username}</option>
      {/each}
    </select>
  </label>
{/if}

<div class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]">
  {#if loadingOwner}
    <p class="px-5 py-4 text-body-sm text-[var(--text-muted)]" role="status">Loading agents…</p>
  {:else if !own && !visibleBots.length}
    {#if !error}<p class="px-5 py-4 text-body-sm text-[var(--text-muted)]">This person has no agent accounts.</p>{/if}
  {:else if visibleBots.length === 0}
    <div class="flex items-start gap-4 px-5 py-6">
      <span class="size-10 shrink-0 grid place-items-center rounded-lg bg-[var(--bg-subtle)] text-[var(--text-muted)]">
        <BotIcon size={18} />
      </span>
      <div class="min-w-0 max-w-[58ch]">
        <p class="text-body font-medium text-[var(--text)]">No agent accounts yet</p>
        <p class="text-body-sm text-[var(--text-muted)] mt-1 leading-relaxed">
          Create one for each tool that should work in Lific and paste its key into the tool's MCP
          settings. Running <code class="font-mono text-caption px-1 py-0.5 rounded bg-[var(--bg-subtle)] text-[var(--text)]">lific connect</code>
          on the agent's machine does the same from a terminal, and a client that signs in through
          OAuth gets an account when you approve it.
        </p>
      </div>
    </div>
  {:else}
    {#each visibleBots as bot (bot.id)}
      {@const id = accountId(bot)}
      {@const status = agentStatus(bot)}
      {@const isConfirming = confirming?.id === bot.id ? confirming.action : null}
      <div data-connection-id={id} class="px-4 py-3.5 border-t border-[var(--border)] first:border-t-0">
        <div class="flex flex-wrap items-center gap-x-4 gap-y-2.5">
          <div class="size-10 shrink-0 rounded-lg bg-[var(--bg-subtle)] grid place-items-center {status === 'none' ? 'text-[var(--text-faint)]' : 'text-[var(--text)]'}">
            <ToolIcon tool={id} size={20} fallback={BotIcon} />
          </div>
          <div class="flex-1 min-w-[12rem]">
            <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
              {#if renaming?.id === bot.id}
                <form
                  class="flex flex-wrap items-center gap-1.5"
                  onsubmit={(e) => { e.preventDefault(); rename(bot); }}
                >
                  <input
                    id="agent-name-{bot.id}"
                    use:selectOnMount
                    bind:value={renaming.name}
                    maxlength="80"
                    aria-label="Name for @{bot.username}"
                    readonly={busyId === bot.id}
                    onkeydown={(e) => { if (e.key === "Escape" && busyId !== bot.id) endRename(bot); }}
                    class="w-56 max-w-full text-body-sm rounded-md border border-[var(--border)] bg-[var(--bg)] text-[var(--text)] px-2.5 py-1 outline-none transition-colors focus:border-[var(--accent)] focus-visible:ring-2 focus-visible:ring-[var(--accent-subtle)]"
                  />
                  <button type="submit" class={quiet} disabled={busyId !== null || !renaming.name.trim()}>Save</button>
                  <button type="button" class={quiet} disabled={busyId === bot.id} onclick={() => endRename(bot)}>Cancel</button>
                </form>
              {:else}
                <span class="text-body font-medium text-[var(--text)] break-all">{bot.display_name}</span>
              {/if}
              {#if status === "key"}
                <span class="inline-flex items-center gap-1 text-caption text-[var(--success)] bg-[var(--success-bg)] px-1.5 py-px rounded-full">
                  <span class="size-1.5 rounded-full bg-[var(--success)]"></span> Key active
                </span>
              {:else if status === "oauth"}
                <span class="inline-flex items-center gap-1 text-caption text-[var(--success)] bg-[var(--success-bg)] px-1.5 py-px rounded-full">
                  <span class="size-1.5 rounded-full bg-[var(--success)]"></span> Signed in with OAuth
                </span>
              {:else}
                <span class="text-caption text-[var(--text-muted)] bg-[var(--bg-subtle)] px-1.5 py-px rounded-full">No key</span>
              {/if}
            </div>
            <p class="text-caption text-[var(--text-muted)] mt-0.5 flex flex-wrap gap-x-1.5">
              <span class="font-mono">@{bot.username}</span>
              {#if bot.key_created_at && status === "key"}
                <span aria-hidden="true">·</span>
                <span title={formatDate(bot.key_created_at)}>key issued {formatRelative(bot.key_created_at)}</span>
              {/if}
              <span aria-hidden="true">·</span>
              {#if bot.last_active}
                <span title={formatDate(bot.last_active)}>last active {formatRelative(bot.last_active)}</span>
              {:else}
                <span>not used yet</span>
              {/if}
              {#if bot.changes}
                <span aria-hidden="true">·</span>
                <span>{plural(bot.changes, "change")}</span>
              {/if}
            </p>
          </div>
          <div class="shrink-0 flex items-center gap-1 ml-auto">
            {#if renaming?.id !== bot.id}
              <button
                id="agent-rename-{bot.id}"
                class={quiet}
                disabled={busyId !== null || renaming !== null}
                aria-label="Rename {bot.display_name}"
                onclick={() => startRename(bot)}
              >
                Rename
              </button>
            {/if}
            {#if own && status !== "none"}
              <button
                class="{quiet} hover:!text-[var(--error)]"
                disabled={busyId !== null || renaming !== null}
                aria-expanded={isConfirming === "revoke"}
                onclick={() => (confirming = isConfirming === "revoke" ? null : { id: bot.id, action: "revoke" })}
              >
                {status === "oauth" ? "Revoke access" : "Revoke key"}
              </button>
            {:else if own}
              <button
                class="{quiet} hover:!text-[var(--error)]"
                disabled={busyId !== null || renaming !== null}
                aria-expanded={isConfirming === "delete"}
                onclick={() => (confirming = isConfirming === "delete" ? null : { id: bot.id, action: "delete" })}
              >
                Delete
              </button>
              <button
                class="inline-flex items-center gap-1.5 text-body-sm font-medium text-[var(--text)] border border-[var(--border)] px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors"
                disabled={busyId !== null || renaming !== null}
                onclick={() => (dialog = { kind: "rekey", bot })}
              >
                <KeyRound size={13} /> New key
              </button>
            {/if}
          </div>
        </div>

        {#if isConfirming}
          <div class="mt-3 sm:ml-14 flex flex-col gap-2.5 rounded-lg bg-[var(--error-bg)] px-3.5 py-3" role="alert">
            <p class="text-body-sm text-[var(--text)] leading-relaxed">
              {#if isConfirming === "revoke"}
                {bot.display_name} stops working in Lific until you give it a new key. The account and
                everything it did stay.
              {:else}
                This deletes <span class="font-mono">@{bot.username}</span>{#if bot.comments}
                  and the {plural(bot.comments, "comment")} it wrote{/if}. It can't be undone.
              {/if}
            </p>
            <div class="flex items-center gap-2">
              <button
                class="text-body-sm font-medium text-[var(--error-text)] bg-[var(--error)] px-3 py-1.5 rounded-md hover:opacity-90 transition-opacity disabled:opacity-50"
                disabled={busyId !== null}
                onclick={() => (isConfirming === "revoke" ? revoke(bot) : remove(bot))}
              >
                {#if busyId === bot.id}Working…{:else if isConfirming === "revoke"}Yes, revoke{:else}Delete account{/if}
              </button>
              <button class={quiet} disabled={busyId === bot.id} onclick={() => (confirming = null)}>Cancel</button>
            </div>
          </div>
        {/if}
      </div>
    {/each}
  {/if}
</div>

{#if error}
  <p role="alert" class="mt-3 text-body-sm text-[var(--error)] flex items-center gap-1.5"><AlertTriangle size={13} /> {error}</p>
{/if}

{#if visibleBots.length > 0}
  <button
    class="mt-3 inline-flex items-center gap-1 text-body-sm text-[var(--text-muted)] hover:text-[var(--accent)] rounded transition-colors"
    onclick={() => navigate("/agents")}
  >
    What they've been doing, in Agent activity <ArrowRight size={13} aria-hidden="true" />
  </button>
{/if}

{#if dialog}
  <AgentKeyDialog
    start={dialog}
    {bots}
    {userId}
    {username}
    {webAutoLogin}
    onclose={() => (dialog = null)}
    onchanged={reload}
  />
{/if}
