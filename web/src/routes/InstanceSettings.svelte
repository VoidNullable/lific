<script lang="ts">
  // Instance settings, for admins: one page with a section index, laid out
  // like the Account and Project settings pages. Each section is a component
  // in lib/settings/instance; this file loads the data and places them.
  import {
    getInstance,
    getInstanceSettings,
    listArchivedProjects,
    listUsers,
    me,
    type ArchivedProject,
    type AuthUser,
    type UserSummary,
  } from "../lib/api";
  import SettingsTabs from "../lib/SettingsTabs.svelte";
  import SectionNav from "../lib/settings/SectionNav.svelte";
  import WebhookSettings from "../lib/WebhookSettings.svelte";
  import ErrorState from "../lib/ErrorState.svelte";
  import Skeleton from "../lib/Skeleton.svelte";
  import GeneralCard from "../lib/settings/instance/GeneralCard.svelte";
  import SignInCard from "../lib/settings/instance/SignInCard.svelte";
  import MembersCard from "../lib/settings/instance/MembersCard.svelte";
  import ArchivedCard from "../lib/settings/instance/ArchivedCard.svelte";
  import { RecentAuth } from "../lib/settings/instance/recentAuth.svelte";
  import { SettingsForm } from "../lib/settings/instance/settingsForm.svelte";
  import { cardClass, outlineButton, primaryButton } from "../lib/settings/instance/styles";
  import { Lock } from "lucide-svelte";
  import { getContext, onMount, tick } from "svelte";

  let { navigate }: { navigate: (path: string) => void } = $props();

  const topbarCtx = getContext<{
    set: (s: import("svelte").Snippet | undefined) => void;
  } | undefined>("lific:topbar");
  $effect(() => {
    topbarCtx?.set(topbarContent);
    return () => topbarCtx?.set(undefined);
  });

  const host = window.location.host;
  const sections = [
    { id: "general", label: "General" },
    { id: "signin", label: "Sign-in" },
    { id: "members", label: "Members" },
    { id: "webhooks", label: "Webhooks" },
    { id: "archived", label: "Archived projects" },
  ];

  let loading = $state(true);
  let loadError = $state("");
  let user = $state.raw<AuthUser | null>(null);
  let auth = $state.raw<RecentAuth | null>(null);
  let form = $state.raw<SettingsForm | null>(null);
  let users = $state.raw<UserSummary[]>([]);
  let usersError = $state("");
  let archived = $state.raw<ArchivedProject[]>([]);
  let archivedError = $state("");
  let membersBusy = $state(false);
  let scroller = $state<HTMLElement | null>(null);

  const people = $derived(users.filter((u) => u.is_active).length);
  const admins = $derived(users.filter((u) => u.is_active && u.is_admin).length);
  const count = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

  onMount(load);

  async function load() {
    loading = true;
    loadError = "";
    const meRes = await me();
    if (!meRes.ok) {
      loadError = meRes.error;
      loading = false;
      return;
    }
    user = meRes.data;
    if (user.is_admin) {
      const recent = new RecentAuth(user.id);
      const [settings, , usersRes, archivedRes] = await Promise.all([
        getInstanceSettings(),
        readSignInMode(recent),
        listUsers(),
        listArchivedProjects(),
      ]);
      if (!settings.ok) {
        loadError = settings.error;
        loading = false;
        return;
      }
      auth = recent;
      form = new SettingsForm(settings.data, recent, (patch) => {
        if (patch.web_auto_login !== undefined) void readSignInMode(recent);
      });
      if (usersRes.ok) users = usersRes.data;
      usersError = usersRes.ok ? "" : usersRes.error;
      if (archivedRes.ok) archived = archivedRes.data;
      archivedError = archivedRes.ok ? "" : archivedRes.error;
    }
    loading = false;
    await tick();
    openLinkedSection();
  }

  /** The public payload has the mode in effect, which the stored setting alone
   *  does not say: `[auth] required = false` skips the password too. */
  async function readSignInMode(recent: RecentAuth) {
    const res = await getInstance();
    if (res.ok) recent.passwordless = res.data.web_auto_login;
  }

  async function reloadUsers() {
    const res = await listUsers();
    if (res.ok) users = res.data;
    usersError = res.ok ? "" : res.error;
  }

  // ── Links to a section ──────────────────────────────────
  // `?section=archived`, like project settings. `?tab=webhooks` is the older
  // form, from when these were tabs.
  let stopFollowing = () => {};
  $effect(() => () => stopFollowing());

  function openLinkedSection() {
    stopFollowing();
    const query = new URLSearchParams(window.location.hash.split("?")[1] ?? "");
    const id = query.get("section") ?? query.get("tab");
    const target = sections.some((s) => s.id === id) ? document.getElementById(`settings-${id}`) : null;
    if (!target || !scroller) return;
    // The webhook section loads on its own and changes height above the last
    // section, so hold the linked one in place until it settles or the reader
    // takes over.
    const root = scroller;
    const place = () => target.scrollIntoView({ block: "start" });
    const observer = new ResizeObserver(place);
    observer.observe(root.firstElementChild!);
    const timer = window.setTimeout(() => stopFollowing(), 3000);
    const events = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
    stopFollowing = () => {
      observer.disconnect();
      window.clearTimeout(timer);
      for (const event of events) root.removeEventListener(event, stopFollowing);
      stopFollowing = () => {};
    };
    for (const event of events) root.addEventListener(event, stopFollowing, { passive: true });
    place();
  }
</script>

<svelte:window onhashchange={openLinkedSection} />

{#snippet topbarContent()}
  <div class="hidden md:flex items-center gap-3 px-6 py-2 w-full">
    <span class="text-body-sm font-medium text-[var(--text)]">Settings</span>
  </div>
{/snippet}

{#snippet sectionHead(id: string, title: string, note: string)}
  <div class="mb-3">
    <h2 id="settings-{id}-heading" class="text-[1.15rem] font-semibold tracking-tight text-[var(--text)]">{title}</h2>
    <p class="text-body-sm text-[var(--text-muted)] mt-0.5 max-w-[62ch] leading-relaxed">{note}</p>
  </div>
{/snippet}

<!-- The page is its own size container, so the index and the rows follow the
     width left beside the dock rather than the viewport's. -->
<div class="@container relative flex-1 h-full overflow-y-auto" bind:this={scroller}>
  <div class="w-full max-w-[1100px] mx-auto px-4 @3xl:px-10 pt-6 @3xl:pt-10 pb-24">
    {#if loading}
      <div class="flex items-center gap-6 border-b border-[var(--border)] mb-8">
        <Skeleton variant="bar" class="h-4 w-16 mb-2.5 mt-1" />
        <Skeleton variant="bar" class="h-4 w-16 mb-2.5 mt-1" />
      </div>
      <Skeleton variant="bar" class="h-7 w-32 mb-2" />
      <Skeleton variant="bar" class="h-4 w-56 mb-8" />
      <div class="@4xl:pl-56 flex flex-col gap-3">
        <Skeleton variant="bar" class="h-5 w-28" />
        <Skeleton variant="block" class="h-[220px] w-full max-w-[780px] rounded-xl" />
      </div>
    {:else if loadError}
      <ErrorState title="Couldn't load instance settings" message={loadError}>
        <button type="button" class={primaryButton} onclick={load}>Try again</button>
      </ErrorState>
    {:else}
      <SettingsTabs active="instance" isAdmin={user?.is_admin ?? false} {navigate} />

      {#if !user || !auth || !form}
        <div class="flex flex-col items-center text-center py-20">
          <div class="size-12 rounded-full bg-[var(--bg-subtle)] grid place-items-center mb-4">
            <Lock size={20} class="text-[var(--text-faint)]" aria-hidden="true" />
          </div>
          <h1 class="text-[1rem] font-semibold text-[var(--text)]">Admins only</h1>
          <p class="text-body-sm text-[var(--text-muted)] mt-1 mb-5 max-w-[36ch]">
            Ask an admin of this instance if something here needs to change.
          </p>
          <button type="button" class={primaryButton} onclick={() => navigate("/settings")}>Back to account</button>
        </div>
      {:else}
        <header class="mb-6 @4xl:mb-10">
          <h1 class="text-[1.6rem] font-semibold tracking-tight text-[var(--text)] leading-tight">Instance</h1>
          <p class="text-body-sm text-[var(--text-muted)] mt-1 [overflow-wrap:anywhere]">
            For everyone who uses <span class="font-mono text-[var(--text)]">{host}</span>.
          </p>
        </header>

        <div class="@4xl:flex @4xl:gap-12">
          <SectionNav {sections} {scroller} />

          <div class="flex-1 min-w-0 max-w-[780px] flex flex-col gap-12">
            <!-- A member change waiting for the password keeps these from
                 replacing it: there is one prompt. -->
            <fieldset class="contents" disabled={membersBusy || auth.held?.owner === "members"}>
              <section id="settings-general" class="scroll-mt-20 @4xl:scroll-mt-6" aria-labelledby="settings-general-heading">
                {@render sectionHead("general", "General", "Each field saves when you leave it.")}
                <GeneralCard {form} {auth} />
              </section>

              <section id="settings-signin" class="scroll-mt-20 @4xl:scroll-mt-6" aria-labelledby="settings-signin-heading">
                {@render sectionHead("signin", "Sign-in", "Who can get in, and for how long.")}
                <SignInCard {form} {auth} />
              </section>
            </fieldset>

            <section id="settings-members" class="scroll-mt-20 @4xl:scroll-mt-6" aria-labelledby="settings-members-heading">
              {#if usersError}
                {@render sectionHead("members", "Members", "Everyone with an account here.")}
                <div class="{cardClass} flex flex-wrap items-center gap-3 px-4 py-4">
                  <p class="flex-1 min-w-[12rem] text-body-sm text-[var(--error)]" role="alert">Couldn't load members: {usersError}</p>
                  <button type="button" class={outlineButton} onclick={reloadUsers}>Try again</button>
                </div>
              {:else}
                {@render sectionHead(
                  "members",
                  "Members",
                  `${count(people, "person", "people")} can sign in, ${count(admins, "admin", "admins")} among them.`,
                )}
                <MembersCard bind:users bind:busy={membersBusy} userId={user.id} {form} {auth} />
              {/if}
            </section>

            <section id="settings-webhooks" class="scroll-mt-20 @4xl:scroll-mt-6" aria-labelledby="settings-webhooks-heading">
              {@render sectionHead(
                "webhooks",
                "Webhooks",
                "Send a signed POST to another service when something happens here. Every project uses this webhook unless its lead turns webhooks off or sets another in the project's settings.",
              )}
              <WebhookSettings scope={{ kind: "instance" }} userId={user.id} webAutoLogin={auth.passwordless} />
            </section>

            <section id="settings-archived" class="scroll-mt-20 @4xl:scroll-mt-6" aria-labelledby="settings-archived-heading">
              {@render sectionHead(
                "archived",
                "Archived projects",
                "Unarchiving brings a project back with its members and history, as a private project.",
              )}
              <ArchivedCard bind:projects={archived} bind:error={archivedError} />
            </section>
          </div>
        </div>
      {/if}
    {/if}
  </div>
</div>
