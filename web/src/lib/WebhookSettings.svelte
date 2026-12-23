<script lang="ts">
  // Webhook settings for one scope: the instance (Settings, Instance,
  // Webhooks) or one project (project settings, Webhooks). The parent decides
  // who sees it; the server enforces the same gate.
  //
  // Unlike the other settings this one has a Save button. The server stores
  // the whole configuration in one write, and a new URL travels with its new
  // signing secret, so the pieces cannot save one field at a time.
  //
  // An unsaved draft is kept per scope for the life of the tab (see
  // webhookDraft.ts), so moving to another project or tab and back does not
  // lose it, and a draft is never sent to a scope it was not made for.
  import { untrack } from "svelte";
  import { readModelAccountRevision } from "./sync/account";
  import { getWebhook, saveWebhook, sendWebhookTest } from "./webhooks";
  import {
    buildWebhookPut,
    clearedBySave,
    draftFromConfig,
    generateWebhookSecret,
    isDirty,
    modesFor,
    scopeKey,
    secretRequired,
    storeDraft,
    storedDraft,
    usesOwnUrl,
    SECRET_MAX,
    URL_MAX,
    type DeliveryStatus,
    type DraftErrors,
    type WebhookConfig,
    type WebhookDraft,
    type WebhookMode,
    type WebhookPut,
    type WebhookScope,
  } from "./webhookDraft";
  import {
    RECENT_AUTH_ERROR,
    needsReauth,
    reauthenticateWithoutPassword,
    reauthenticateWithPassword,
    retryOnceAfterReauth,
  } from "./reauth";
  import { copyToClipboard } from "./clipboard";
  import { toast } from "./toast/toast.svelte";
  import Skeleton from "./Skeleton.svelte";
  import TimeAgo from "./TimeAgo.svelte";
  import {
    AlertTriangle,
    Copy,
    Dices,
    Eye,
    EyeOff,
    Lock,
    RefreshCw,
    Send,
    Webhook,
  } from "lucide-svelte";

  let {
    scope,
    userId,
    webAutoLogin,
    isAdmin = false,
  }: {
    scope: WebhookScope;
    /** The signed-in user, for re-authentication. */
    userId: number | null;
    /** Effective passwordless sign-in, from `/api/instance`. */
    webAutoLogin: boolean;
    /** Only an admin can turn the instance webhook on. */
    isAdmin?: boolean;
  } = $props();

  const uid = $props.id();
  const key = $derived(scopeKey(scope));
  const isProject = $derived(scope.kind === "project");

  let saved = $state<WebhookConfig | null>(null);
  let draft = $state<WebhookDraft | null>(null);
  let loading = $state(true);
  let loadError = $state("");
  let restored = $state(false);

  let errors = $state<DraftErrors>({});
  let saving = $state(false);
  let saveError = $state("");
  let testing = $state(false);
  let testError = $state("");
  let refreshing = $state(false);
  let refreshError = $state("");

  let revealSecret = $state(false);
  let replacingSecret = $state(false);

  // A save or test refused for staleness waits here with its exact inputs,
  // so confirming the password resumes that request and nothing else.
  type Pending =
    | { kind: "save"; body: WebhookPut; cleared: string[] }
    | { kind: "test" };
  let pending = $state<Pending | null>(null);
  let reauthPassword = $state("");
  let reauthBusy = $state(false);
  let reauthError = $state("");
  let autoReauthNote = $state("");

  // Bumped whenever the scope changes, so a response for the previous scope
  // is dropped instead of landing on this one.
  let generation = 0;

  $effect(() => {
    void key;
    const current = untrack(() => scope);
    const revision = readModelAccountRevision();
    untrack(() => begin(current));
    return () => {
      generation++;
      if (readModelAccountRevision() === revision && !saving) untrack(() => stash(current));
    };
  });

  function stash(s: WebhookScope) {
    if (saved && draft && isDirty(s, draft, saved)) storeDraft(s, draft);
    else storeDraft(s, null);
  }

  async function begin(s: WebhookScope) {
    const gen = ++generation;
    saved = null;
    draft = null;
    loading = true;
    loadError = "";
    restored = false;
    errors = {};
    saveError = "";
    testError = "";
    refreshError = "";
    pending = null;
    reauthPassword = "";
    reauthError = "";
    autoReauthNote = "";
    revealSecret = false;
    replacingSecret = false;

    const stored = storedDraft(s);
    const res = await getWebhook(s);
    if (gen !== generation) return;
    loading = false;
    if (!res.ok) {
      loadError = res.error;
      return;
    }
    saved = res.data;
    if (stored && isDirty(s, stored, res.data)) {
      draft = stored;
      restored = true;
      replacingSecret = stored.secret !== "" && !secretRequired(s, stored, res.data);
    } else {
      draft = draftFromConfig(s, res.data);
    }
    storeDraft(s, null);
  }

  /** The project is set to send, but through an instance webhook that is off. */
  const instanceOff = $derived(isProject && saved !== null && !saved.enabled && saved.mode !== "off");

  const dirty = $derived(saved && draft ? isDirty(scope, draft, saved) : false);
  const ownUrl = $derived(draft ? usesOwnUrl(scope, draft) : false);
  const needSecret = $derived(saved && draft ? secretRequired(scope, draft, saved) : false);
  const cleared = $derived(saved && draft ? clearedBySave(scope, draft, saved) : []);
  const busy = $derived(saving || testing || reauthBusy || refreshing);
  const formLocked = $derived(saving || pending?.kind === "save");

  // Leaving the page with an unsaved draft: the browser asks first.
  $effect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => {
      e.preventDefault();
    };
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  });

  // ── Editing ────────────────────────────────────────────
  function setMode(mode: WebhookMode) {
    if (!draft || formLocked) return;
    draft.mode = mode;
    errors = {};
  }

  function setEventsSource(source: WebhookDraft["eventsSource"]) {
    if (!draft || !saved) return;
    draft.eventsSource = source;
    // Starting a pick from everything ticked reads as "untick what you do
    // not want", which is the usual intent.
    if (source === "pick" && draft.events.length === 0) draft.events = [...saved.available_events];
    errors = { ...errors, events: undefined };
  }

  function toggleEvent(event: string, on: boolean) {
    if (!draft) return;
    draft.events = on ? [...draft.events, event] : draft.events.filter((e) => e !== event);
    errors = { ...errors, events: undefined };
  }

  function generateSecret() {
    if (!draft) return;
    draft.secret = generateWebhookSecret();
    revealSecret = true;
    errors = { ...errors, secret: undefined };
  }

  async function copySecret() {
    if (!draft?.secret) return;
    await copyToClipboard(draft.secret, { label: "the signing secret" });
  }

  function keepSavedSecret() {
    if (!draft) return;
    draft.secret = "";
    replacingSecret = false;
    revealSecret = false;
    errors = { ...errors, secret: undefined };
  }

  function discard() {
    if (!saved || formLocked) return;
    draft = draftFromConfig(scope, saved);
    errors = {};
    saveError = "";
    restored = false;
    replacingSecret = false;
    revealSecret = false;
  }

  // ── Re-authentication ─────────────────────────────────
  async function autoReauth() {
    if (!webAutoLogin || userId == null) {
      return { ok: false as const, error: RECENT_AUTH_ERROR, recoverable: true };
    }
    const auto = await reauthenticateWithoutPassword(userId);
    if (!auto.ok) autoReauthNote = auto.error;
    return auto;
  }

  const finalTry = () =>
    Promise.resolve({ ok: false as const, error: RECENT_AUTH_ERROR, recoverable: false });

  // ── Save ──────────────────────────────────────────────
  async function save() {
    if (!saved || !draft || busy || pending) return;
    const built = buildWebhookPut(scope, draft, saved);
    if (!built.ok) {
      errors = built.errors;
      const first = built.errors.url ? "url" : built.errors.events ? "events" : "secret";
      document.getElementById(`${uid}-${first}`)?.focus();
      return;
    }
    errors = {};
    await runSave(built.body, clearedBySave(scope, draft, saved), true);
  }

  async function runSave(body: WebhookPut, lost: string[], recover: boolean): Promise<boolean> {
    const gen = generation;
    const s = scope;
    saving = true;
    saveError = "";
    const res = await retryOnceAfterReauth(() => saveWebhook(s, body), recover ? autoReauth : finalTry);
    saving = false;
    if (gen !== generation) return false;
    if (res.ok) {
      saved = res.data;
      draft = draftFromConfig(s, res.data);
      restored = false;
      replacingSecret = false;
      revealSecret = false;
      pending = null;
      toast(savedMessage(body.mode, lost), { kind: "success" });
      return true;
    }
    if (needsReauth(res)) {
      pending = { kind: "save", body, cleared: lost };
      return false;
    }
    pending = null;
    saveError = res.error;
    return false;
  }

  function savedMessage(mode: WebhookMode, lost: string[]): string {
    const head =
      mode === "off"
        ? "Webhook turned off."
        : mode === "inherit"
          ? "This project now uses the instance webhook."
          : "Webhook saved.";
    return lost.length ? `${head} Its own ${joinWords(lost)} ${lost.length === 1 ? "was" : "were"} deleted.` : head;
  }

  function joinWords(words: string[]): string {
    if (words.length <= 1) return words.join("");
    return `${words.slice(0, -1).join(", ")} and ${words[words.length - 1]}`;
  }

  // ── Test and refresh ──────────────────────────────────
  async function sendTest() {
    if (!saved?.enabled || dirty || busy || pending) return;
    await runTest(true);
  }

  async function runTest(recover: boolean): Promise<boolean> {
    const gen = generation;
    const s = scope;
    testing = true;
    testError = "";
    const res = await retryOnceAfterReauth(() => sendWebhookTest(s), recover ? autoReauth : finalTry);
    testing = false;
    if (gen !== generation) return false;
    if (res.ok) {
      adoptServerState(res.data);
      pending = null;
      toast("Test delivery queued. Refresh the log to see how it went.", { kind: "success" });
      return true;
    }
    if (needsReauth(res)) {
      pending = { kind: "test" };
      return false;
    }
    pending = null;
    testError = res.error;
    return false;
  }

  async function refresh() {
    if (busy || pending) return;
    const gen = generation;
    const s = scope;
    refreshing = true;
    refreshError = "";
    const res = await getWebhook(s);
    refreshing = false;
    if (gen !== generation) return;
    if (!res.ok) {
      refreshError = res.error;
      return;
    }
    adoptServerState(res.data);
  }

  /** Take a fresh server state without touching an unsaved draft. */
  function adoptServerState(next: WebhookConfig) {
    const keepDraft = dirty;
    saved = next;
    if (!keepDraft) draft = draftFromConfig(scope, next);
  }

  async function confirmReauth() {
    const p = pending;
    if (!p || userId == null || reauthBusy || !reauthPassword) return;
    reauthBusy = true;
    reauthError = "";
    const refreshed = await reauthenticateWithPassword(reauthPassword, userId);
    reauthPassword = "";
    if (!refreshed.ok) {
      reauthError = refreshed.error;
      reauthBusy = false;
      return;
    }
    autoReauthNote = "";
    const landed = p.kind === "save" ? await runSave(p.body, p.cleared, false) : await runTest(false);
    if (!landed && pending && !reauthError) {
      reauthError = "That still was not accepted. Sign out and sign back in, then try again.";
    }
    reauthBusy = false;
  }

  function cancelReauth() {
    pending = null;
    reauthPassword = "";
    reauthError = "";
    autoReauthNote = "";
  }

  // ── Display ───────────────────────────────────────────
  const modeLabel: Record<WebhookMode, string> = { off: "Off", inherit: "Use instance webhook", custom: "Custom" };
  // The instance has no "inherit": its webhook is either off or its own.
  const instanceModeLabel: Record<WebhookMode, string> = { off: "Off", inherit: "Inherit", custom: "On" };

  function modeHelp(mode: WebhookMode): string {
    if (!isProject) {
      return mode === "off"
        ? "Only projects with their own URL can send events."
        : "Lific posts each selected event to this URL, signed with the secret below.";
    }
    if (mode === "off") return "Skip this project, even when the instance webhook is on.";
    if (mode === "inherit") return "This project uses the instance webhook: its URL, secret and events.";
    return "Choose a different URL, a different set of events, or both.";
  }

  const statusTone: Record<DeliveryStatus, string> = {
    delivered: "text-[var(--success)] bg-[var(--success-bg)]",
    failed: "text-[var(--error)] bg-[var(--error-bg)]",
    pending: "text-[var(--accent)] bg-[var(--accent-subtle)]",
    cancelled: "text-[var(--text-muted)] bg-[var(--bg-subtle)]",
  };

  const statusLabel: Record<DeliveryStatus, string> = {
    delivered: "Delivered",
    failed: "Failed",
    pending: "Pending",
    cancelled: "Cancelled",
  };

  const testBlocker = $derived(
    !saved
      ? ""
      : !saved.enabled
        ? instanceOff
          ? "Turn on the instance webhook or give this project its own URL before testing."
          : "Turn the webhook on and save before sending a test."
        : dirty
          ? "Save or discard your changes before sending a test."
          : "",
  );

  const inputClass =
    "w-full text-body-sm rounded-md border border-[var(--border)] bg-[var(--bg)] text-[var(--text)] " +
    "px-2.5 py-1.5 outline-none transition-colors focus:border-[var(--accent)] " +
    "focus-visible:ring-2 focus-visible:ring-[var(--accent-subtle)] disabled:opacity-60";
  const labelClass = "block text-body-sm font-medium text-[var(--text)]";
  const helpClass = "text-caption text-[var(--text-muted)] mt-1 leading-relaxed";
  const errorClass = "text-caption text-[var(--error)] mt-1.5 flex items-center gap-1";
</script>

{#snippet reauthPrompt()}
  <div class="flex flex-col gap-2 rounded-md bg-[var(--bg-subtle)] px-3 py-2.5 mt-4">
    <p class="flex items-start gap-2 text-caption text-[var(--text)] leading-relaxed">
      <Lock size={13} class="shrink-0 mt-0.5 text-[var(--text-muted)]" />
      <span>
        Verify it's you to {pending?.kind === "test" ? "send a test delivery" : "save this webhook"}. Webhooks send
        project data to another server, so this needs a recent sign-in, and you have been signed in for a while.
      </span>
    </p>
    {#if autoReauthNote}
      <p class="text-caption text-[var(--text-muted)]" role="status">
        Signing you in automatically did not work ({autoReauthNote}).
      </p>
    {/if}
    {#if reauthError}
      <p class="text-caption text-[var(--error)] flex items-center gap-1" role="alert">
        <AlertTriangle size={12} class="shrink-0" /> {reauthError}
      </p>
    {/if}
    <div class="flex items-center gap-2 flex-wrap">
      <label class="flex-1 min-w-[170px]">
        <span class="sr-only">Your current password</span>
        <input
          bind:value={reauthPassword}
          type="password"
          placeholder="your current password"
          autocomplete="current-password"
          disabled={reauthBusy || userId == null}
          class={inputClass}
          onkeydown={(e) => { if (e.key === "Enter") confirmReauth(); }}
        />
      </label>
      <button
        type="button"
        class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
               px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors
               disabled:opacity-40 disabled:cursor-not-allowed shrink-0"
        disabled={reauthBusy || !reauthPassword || userId == null}
        onclick={confirmReauth}
      >
        {reauthBusy ? "Verifying…" : "Confirm and continue"}
      </button>
      <button
        type="button"
        class="text-body-sm text-[var(--text-muted)] px-3 py-1.5 rounded-md hover:bg-[var(--surface)] transition-colors disabled:opacity-50 shrink-0"
        disabled={reauthBusy}
        onclick={cancelReauth}
      >
        Cancel
      </button>
    </div>
  </div>
{/snippet}

{#if loading}
  <div class="flex flex-col gap-3" aria-busy="true">
    <Skeleton variant="block" class="h-[260px] w-full rounded-xl" />
    <Skeleton variant="block" class="h-[120px] w-full rounded-xl" />
  </div>
{:else if loadError || !saved || !draft}
  <div class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] px-4 py-4 flex flex-wrap items-center gap-3">
    <p class="flex-1 min-w-[200px] text-body-sm text-[var(--error)] flex items-center gap-1.5" role="alert">
      <AlertTriangle size={14} class="shrink-0" /> Couldn't load webhook settings: {loadError || "no answer"}
    </p>
    <button type="button" class="toolbar-pill" onclick={() => begin(scope)}>
      <RefreshCw size={14} /> Try again
    </button>
  </div>
{:else}
  <div class="flex flex-col gap-6">
    <!-- ── CONFIGURATION ───────────────────────────────── -->
    <div class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]">
      <div class="flex items-start gap-3 px-4 py-3.5 border-b border-[var(--border)]">
        <Webhook size={15} class="mt-0.5 shrink-0 text-[var(--text-muted)]" />
        <div class="flex-1 min-w-0">
          <h3 class="text-body-sm font-semibold text-[var(--text)]">
            {isProject ? "Project webhook" : "Instance webhook"}
          </h3>
          {#if isProject && saved.enabled && !saved.url}
            <p class="text-caption text-[var(--text-muted)] mt-0.5">Using the instance receiver.</p>
          {:else if instanceOff}
            <p class="text-caption text-[var(--text-muted)] mt-0.5 leading-relaxed">
              Instance webhook is off, so this project sends nothing.
              {#if isAdmin}
                <a href="#/settings/instance" class="text-[var(--accent)] underline underline-offset-2">Open instance settings</a>
              {:else}
                An instance admin can turn it on.
              {/if}
            </p>
          {/if}
        </div>
        {#if !instanceOff}
          <span
            class="shrink-0 text-micro font-semibold uppercase tracking-wide px-1.5 py-0.5 rounded-full
                   {saved.enabled ? 'text-[var(--success)] bg-[var(--success-bg)]' : 'text-[var(--text-muted)] bg-[var(--bg-subtle)]'}"
          >
            {saved.enabled ? "Enabled" : "Disabled"}
          </span>
        {/if}
      </div>

      <fieldset disabled={formLocked} class="px-4 py-4 flex flex-col gap-6 min-w-0">
        <legend class="sr-only">{isProject ? "Project webhook settings" : "Instance webhook settings"}</legend>

        {#if restored}
          <p class="text-caption text-[var(--text)] rounded-md bg-[var(--bg-subtle)] px-3 py-2" role="status">
            Your unsaved changes from earlier are back. Save them, or discard them to return to what is stored.
          </p>
        {/if}

        <!-- Mode -->
        <div>
          <span id="{uid}-mode-label" class={labelClass}>Webhook</span>
          <div
            role="group"
            aria-labelledby="{uid}-mode-label"
            class="mt-1.5 flex flex-wrap gap-1 p-1 rounded-xl bg-[var(--bg)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)] w-fit max-w-full"
          >
            {#each modesFor(scope) as mode (mode)}
              <button
                type="button"
                aria-pressed={draft.mode === mode}
                class="px-3.5 py-1.5 rounded-lg text-body-sm font-semibold transition-all motion-safe:active:scale-[0.98]
                       {draft.mode === mode
                  ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.10)] ring-1 ring-[var(--border)]'
                  : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
                onclick={() => setMode(mode)}
              >
                {isProject ? modeLabel[mode] : instanceModeLabel[mode]}
              </button>
            {/each}
          </div>
          <p class={helpClass}>{modeHelp(draft.mode)}</p>
        </div>

        {#if draft.mode === "custom"}
          <!-- URL -->
          <div>
            {#if isProject}
              <fieldset>
                <legend class={labelClass}>Where to send</legend>
                <div class="mt-1.5 flex flex-col gap-1.5">
                  <label class="flex items-center gap-2 text-body-sm text-[var(--text)]">
                    <input type="radio" name="{uid}-url-source" value="inherit" bind:group={draft.urlSource} class="accent-[var(--accent)]" />
                    The instance webhook's URL and secret
                  </label>
                  <label class="flex items-center gap-2 text-body-sm text-[var(--text)]">
                    <input type="radio" name="{uid}-url-source" value="own" bind:group={draft.urlSource} class="accent-[var(--accent)]" />
                    A URL of this project's own
                  </label>
                </div>
              </fieldset>
            {/if}
            {#if ownUrl}
              <div class={isProject ? "mt-3" : ""}>
                <label for="{uid}-url" class={labelClass}>Payload URL</label>
                <input
                  id="{uid}-url"
                  type="url"
                  inputmode="url"
                  bind:value={draft.url}
                  oninput={() => { errors = { ...errors, url: undefined }; }}
                  maxlength={URL_MAX}
                  placeholder="https://example.com/hooks/lific"
                  autocomplete="off"
                  spellcheck="false"
                  aria-invalid={errors.url ? "true" : undefined}
                  aria-describedby="{uid}-url-help{errors.url ? ` ${uid}-url-error` : ''}"
                  class="{inputClass} font-mono mt-1.5"
                />
                <p id="{uid}-url-help" class={helpClass}>Lific sends a POST with a JSON body for each event.</p>
                {#if errors.url}
                  <p id="{uid}-url-error" class={errorClass} role="alert"><AlertTriangle size={12} class="shrink-0" /> {errors.url}</p>
                {/if}
              </div>
            {/if}
          </div>

          <!-- Secret -->
          {#if ownUrl}
            <div>
              <label for="{uid}-secret" class={labelClass}>Signing secret</label>
              {#if needSecret || replacingSecret}
                <div class="mt-1.5 flex flex-wrap items-center gap-2">
                  <input
                    id="{uid}-secret"
                    type={revealSecret ? "text" : "password"}
                    bind:value={draft.secret}
                    oninput={() => { errors = { ...errors, secret: undefined }; }}
                    maxlength={SECRET_MAX}
                    autocomplete="off"
                    autocapitalize="off"
                    spellcheck="false"
                    aria-invalid={errors.secret ? "true" : undefined}
                    aria-describedby="{uid}-secret-help{errors.secret ? ` ${uid}-secret-error` : ''}"
                    class="{inputClass} font-mono flex-1 min-w-[200px]"
                  />
                  <div class="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      class="size-8 grid place-items-center rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors"
                      aria-pressed={revealSecret}
                      aria-label={revealSecret ? "Hide the secret" : "Show the secret"}
                      title={revealSecret ? "Hide" : "Show"}
                      onclick={() => { revealSecret = !revealSecret; }}
                    >
                      {#if revealSecret}<EyeOff size={15} />{:else}<Eye size={15} />{/if}
                    </button>
                    <button
                      type="button"
                      class="size-8 grid place-items-center rounded-md text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-40"
                      aria-label="Copy the secret"
                      title="Copy"
                      disabled={!draft.secret}
                      onclick={copySecret}
                    >
                      <Copy size={15} />
                    </button>
                    <button type="button" class="toolbar-pill" onclick={generateSecret}>
                      <Dices size={14} /> Generate
                    </button>
                  </div>
                </div>
                <p id="{uid}-secret-help" class={helpClass}>
                  32 to 128 printable ASCII characters, no spaces. Copy it into the receiving service now: once
                  saved, Lific never shows it again.
                  {#if needSecret && saved.has_secret}A new URL needs a new secret.{/if}
                </p>
                {#if errors.secret}
                  <p id="{uid}-secret-error" class={errorClass} role="alert"><AlertTriangle size={12} class="shrink-0" /> {errors.secret}</p>
                {/if}
                {#if !needSecret}
                  <button
                    type="button"
                    class="mt-2 text-caption text-[var(--text-muted)] hover:text-[var(--text)] underline underline-offset-2"
                    onclick={keepSavedSecret}
                  >
                    Keep the saved secret
                  </button>
                {/if}
              {:else}
                <div class="mt-1.5 flex flex-wrap items-center gap-3">
                  <span id="{uid}-secret" class="text-body-sm text-[var(--text)]">Saved. It is never shown again.</span>
                  <button type="button" class="toolbar-pill" onclick={() => { replacingSecret = true; }}>
                    Replace secret
                  </button>
                </div>
              {/if}
            </div>
          {/if}

          <!-- Events -->
          <fieldset>
            <legend class={labelClass}>Events</legend>
            <div class="mt-1.5 flex flex-col gap-1.5">
              <label class="flex items-center gap-2 text-body-sm text-[var(--text)]">
                <input
                  type="radio"
                  name="{uid}-events"
                  checked={draft.eventsSource !== "pick"}
                  onchange={() => setEventsSource(isProject ? "inherit" : "all")}
                  class="accent-[var(--accent)]"
                />
                {isProject ? "The instance webhook's events" : "Every event"}
              </label>
              <label class="flex items-center gap-2 text-body-sm text-[var(--text)]">
                <input
                  type="radio"
                  name="{uid}-events"
                  checked={draft.eventsSource === "pick"}
                  onchange={() => setEventsSource("pick")}
                  class="accent-[var(--accent)]"
                />
                Only the events I pick
              </label>
            </div>
            {#if draft.eventsSource === "pick"}
              <div
                id="{uid}-events"
                tabindex="-1"
                class="mt-3 grid sm:grid-cols-2 gap-x-4 gap-y-1.5 rounded-md bg-[var(--bg-subtle)] px-3 py-2.5 outline-none"
                aria-describedby={errors.events ? `${uid}-events-error` : undefined}
              >
                {#each saved.available_events as event (event)}
                  <label class="flex items-center gap-2 text-body-sm text-[var(--text)] min-w-0">
                    <input
                      type="checkbox"
                      checked={draft.events.includes(event)}
                      onchange={(e) => toggleEvent(event, e.currentTarget.checked)}
                      class="accent-[var(--accent)] shrink-0"
                    />
                    <span class="font-mono text-caption truncate">{event}</span>
                  </label>
                {/each}
              </div>
              {#if errors.events}
                <p id="{uid}-events-error" class={errorClass} role="alert"><AlertTriangle size={12} class="shrink-0" /> {errors.events}</p>
              {/if}
            {/if}
          </fieldset>
        {/if}

        <!-- Saving off or inherit (or moving a project to the instance URL)
             deletes this scope's own configuration. Say so before it happens. -->
        {#if dirty && cleared.length}
          <div class="flex items-start gap-2 text-caption text-[var(--warn-text)] bg-[color-mix(in_oklab,var(--warn)_12%,var(--bg))] px-3 py-2 rounded-lg" role="status">
            <AlertTriangle size={13} class="shrink-0 mt-0.5" />
            <span>
              Saving deletes {isProject ? "this project's own" : "the saved"} {joinWords(cleared)}.
              {isProject
                ? "Giving the project its own URL again later needs a new secret."
                : "Turning the webhook on again later needs the URL and a new secret."}
            </span>
          </div>
        {/if}

        {#if saveError}
          <p class="text-caption text-[var(--error)] flex items-center gap-1" role="alert">
            <AlertTriangle size={12} class="shrink-0" /> {saveError}
          </p>
        {/if}

        <div class="flex items-center gap-2 flex-wrap">
          <button
            type="button"
            class="text-body-sm font-medium text-[var(--btn-success-text)] bg-[var(--btn-success)]
                   px-3 py-1.5 rounded-md hover:bg-[var(--btn-success-hover)] transition-colors
                   disabled:opacity-40 disabled:cursor-not-allowed"
            disabled={!dirty || busy || pending !== null}
            onclick={save}
          >
            {saving ? "Saving…" : "Save"}
          </button>
          <button
            type="button"
            class="text-body-sm text-[var(--text-muted)] px-3 py-1.5 rounded-md hover:bg-[var(--bg-subtle)] transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
            disabled={!dirty || busy || pending !== null}
            onclick={discard}
          >
            Discard changes
          </button>
          <span class="text-caption text-[var(--text-muted)]" aria-live="polite">
            {dirty ? "Unsaved changes" : ""}
          </span>
        </div>
      </fieldset>

      {#if pending?.kind === "save"}
        <div class="px-4 pb-4 -mt-4">{@render reauthPrompt()}</div>
      {/if}
    </div>

    <!-- ── DELIVERIES ──────────────────────────────────── -->
    <div class="rounded-xl bg-[var(--surface)] shadow-[0_1px_2px_rgba(0,0,0,0.06)] overflow-hidden">
      <div class="flex flex-wrap items-center gap-2 px-4 py-3 border-b border-[var(--border)]">
        <h3 id="{uid}-log" class="flex-1 min-w-[10rem] text-body-sm font-semibold text-[var(--text)]">Recent deliveries</h3>
        <button type="button" class="toolbar-pill" onclick={refresh} disabled={busy || pending !== null} aria-label="Refresh the delivery log">
          <RefreshCw size={14} class={refreshing ? "animate-spin" : ""} />
          Refresh
        </button>
        <button
          type="button"
          class="toolbar-pill"
          onclick={sendTest}
          disabled={!saved.enabled || dirty || busy || pending !== null}
          aria-describedby={testBlocker ? `${uid}-test-note` : undefined}
        >
          <Send size={14} />
          {testing ? "Sending…" : "Send test"}
        </button>
      </div>

      {#if testBlocker}
        <p id="{uid}-test-note" class="px-4 pt-3 text-caption text-[var(--text-muted)]">{testBlocker}</p>
      {/if}
      {#if testError}
        <p class="px-4 pt-3 text-caption text-[var(--error)] flex items-center gap-1" role="alert">
          <AlertTriangle size={12} class="shrink-0" /> {testError}
        </p>
      {/if}
      {#if refreshError}
        <p class="px-4 pt-3 text-caption text-[var(--error)] flex items-center gap-1" role="alert">
          <AlertTriangle size={12} class="shrink-0" /> Couldn't refresh: {refreshError}
        </p>
      {/if}
      {#if pending?.kind === "test"}
        <div class="px-4 pb-1">{@render reauthPrompt()}</div>
      {/if}

      {#if saved.deliveries.length === 0}
        <p class="px-4 py-6 text-body-sm text-[var(--text-faint)] text-center">No deliveries yet.</p>
      {:else}
        <ul aria-labelledby="{uid}-log" class="mt-1">
          {#each saved.deliveries as d, i (d.id)}
            <li class="px-4 py-2.5 {i > 0 ? 'border-t border-[var(--border)]' : ''}">
              <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
                <span class="text-micro font-semibold uppercase tracking-wide px-1.5 py-0.5 rounded-full shrink-0 {statusTone[d.status]}">
                  {statusLabel[d.status]}
                </span>
                <span class="flex-1 min-w-[8rem] font-mono text-caption text-[var(--text)] truncate">{d.event}</span>
                <span class="text-caption text-[var(--text-muted)] tabular-nums shrink-0">
                  {#if d.http_status != null}HTTP {d.http_status} · {/if}{d.attempts} {d.attempts === 1 ? "attempt" : "attempts"}
                </span>
                <span class="text-caption text-[var(--text-faint)] tabular-nums shrink-0">
                  <TimeAgo date={d.created_at} />
                </span>
              </div>
              {#if d.error}
                <p class="mt-1 text-caption text-[var(--error)] break-words">{d.error}</p>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
{/if}
