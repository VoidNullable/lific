<script lang="ts">
  // LIF-203 v6: the auth screen IS Lific, signed out. It wears the real
  // application chrome so you feel like you are already inside the product:
  //
  //   - the 260px --chrome sidebar (real brand header + version pill, a
  //     signed-out footer identity slot, the real theme cycle)
  //   - the --chrome topbar with a breadcrumb (the host you are on, a plain
  //     fact for self-hosters, no decoration) and the exact segmented switcher
  //     the issue list uses for List/Board, here flipping Sign in / Create
  //     account
  //   - the recessed, rounded-tl content panel with the chrome's cast-shadow
  //     overlays, holding the page's headline + form
  //
  // No live-status dot, no glow, no "INSTANCE" eyebrow chrome: those were
  // decoration faking telemetry the page does not have. Below lg the sidebar
  // drops away and the panel goes full bleed so the form owns the phone. The
  // mascot rests silently in the corner at the app's empty-state scale.
  import GitHubLink from "./GitHubLink.svelte";
  import Mascot from "./Mascot.svelte";
  import Skeleton from "./Skeleton.svelte";
  import {
    getPreference,
    setPreference,
    resolveTheme,
    type ThemePreference,
  } from "./theme";
  import { LogIn, UserPlus, Sun, Moon, Monitor, ChevronRight } from "lucide-svelte";
  import { authRouteFor } from "./loginRedirect";

  let {
    mode,
    signups,
    navigate,
    next = "/",
    host,
    instanceName = null,
    loginMessage = null,
    title,
    subtitle,
    mascotSrc,
    mascotW,
    mascotH,
    children,
  }: {
    /** Which auth surface is active; drives the switcher + breadcrumb. */
    mode: "login" | "signup";
    /** Whether this instance takes new accounts: null while that is being
     *  asked, "unknown" when the answer could not be read. */
    signups: "open" | "closed" | "unknown" | null;
    navigate: (path: string) => void;
    /** The page to continue to after auth; kept when switching sign in / sign up. */
    next?: string;
    /** Host of the instance, shown plainly in the breadcrumb. */
    host: string;
    /** Admin-set instance name; replaces the host in the breadcrumb when set. */
    instanceName?: string | null;
    /** Admin-set message shown on the auth screen. */
    loginMessage?: string | null;
    title: string;
    subtitle: string;
    mascotSrc: string;
    mascotW: number;
    mascotH: number;
    children: import("svelte").Snippet;
  } = $props();

  // Nothing here offers or names account creation until the instance has said
  // it is open, so a closed one never shows it, not even for a moment.
  const pending = $derived(mode === "signup" && signups === null);
  const crumb = $derived(
    mode === "login" ? "Sign in" : pending ? "" : signups === "closed" ? "Signups closed" : "Create account",
  );
  const prompt = $derived(
    pending ? "" : mode === "signup" && signups !== "closed" ? "Create account to continue" : "Sign in to continue",
  );
  // Unknown keeps the way to the signup page, which can ask again.
  const canSwitch = $derived(signups === "open" || signups === "unknown");

  // Theme cycle, identical behavior to the real sidebar footer control.
  let themePref = $state<ThemePreference>(getPreference());
  let themeResolved = $derived(resolveTheme(themePref));
  function cycleTheme() {
    const order: ThemePreference[] = ["light", "dark", "system"];
    themePref = order[(order.indexOf(themePref) + 1) % order.length];
    setPreference(themePref);
  }
</script>

{#snippet themeButton(extra: string)}
  <button
    class="size-8 pointer-coarse:size-10 shrink-0 grid place-items-center rounded-md
           text-[var(--text-muted)] hover:text-[var(--text)] hover:bg-[var(--bg-subtle)] transition-colors {extra}"
    onclick={cycleTheme}
    title="Theme: {themePref}"
    aria-label="Cycle theme, current: {themePref}"
  >
    {#if themePref === "system"}
      <Monitor size={15} />
    {:else if themeResolved === "dark"}
      <Moon size={15} />
    {:else}
      <Sun size={15} />
    {/if}
  </button>
{/snippet}

{#snippet switcher()}
  <!-- Same segmented control the issue list uses for List/Board. -->
  <div
    class="flex items-center gap-0.5 p-0.5 rounded-md bg-[var(--bg)]
           shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)]"
  >
    <button
      class="flex items-center gap-1 px-1.5 sm:px-2.5 py-1 pointer-coarse:py-2 rounded text-caption font-medium whitespace-nowrap transition-colors
             {mode === 'login'
        ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.16),0_1px_1px_rgba(0,0,0,0.10)]'
        : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
      aria-pressed={mode === "login"}
      onclick={() => navigate(authRouteFor("login", next))}
    >
      <LogIn size={11} class="shrink-0 max-sm:hidden" />
      Sign in
    </button>
    <button
      class="flex items-center gap-1 px-1.5 sm:px-2.5 py-1 pointer-coarse:py-2 rounded text-caption font-medium whitespace-nowrap transition-colors
             {mode === 'signup'
        ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.16),0_1px_1px_rgba(0,0,0,0.10)]'
        : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
      aria-pressed={mode === "signup"}
      onclick={() => navigate(authRouteFor("signup", next))}
    >
      <UserPlus size={11} class="shrink-0 max-sm:hidden" />
      Create account
    </button>
  </div>
{/snippet}

<div class="h-dvh flex overflow-hidden bg-[var(--chrome)]">
  <!-- ── SIDEBAR (signed out) ──────────────────────────────── -->
  <aside class="hidden lg:flex w-[260px] shrink-0 flex-col bg-[var(--chrome)] select-none">
    <!-- Brand header, identical to the app. -->
    <div class="px-3 pt-3 pb-2">
      <div class="flex items-center gap-2.5 px-1 py-1">
        <img src="/logo.webp" alt="" width="26" height="26" class="rounded-md shrink-0" />
        <span class="font-display text-heading tracking-tight text-[var(--text)] leading-none flex-1">
          Lific
        </span>
        <GitHubLink size={15} />
        <span
          class="min-w-0 truncate -ml-1 font-mono text-micro tracking-tight text-[var(--text-faint)] px-1 py-0.5 rounded-md bg-[var(--bg-subtle)]"
          title={`v${__APP_VERSION__}`}
        >
          v{__APP_VERSION__}
        </span>
      </div>
    </div>

    <div class="flex-1"></div>

    <!-- Footer: signed-out identity placeholder + theme cycle. -->
    <div class="p-2 flex items-center gap-1">
      <div class="flex-1 min-w-0 flex items-center gap-2.5 px-2 py-1.5 rounded-md">
        <div class="size-7 rounded-full border border-[var(--border)] bg-[var(--bg-subtle)] grid place-items-center shrink-0">
          <LogIn size={13} class="text-[var(--text-faint)]" />
        </div>
        <div class="flex-1 min-w-0">
          <div class="text-body-sm text-[var(--text-muted)] truncate leading-tight">
            Not signed in
          </div>
          <div class="text-micro text-[var(--text-faint)] leading-tight mt-0.5">
            {prompt || "\u00a0"}
          </div>
        </div>
      </div>
      {@render themeButton("")}
    </div>
  </aside>

  <!-- ── Right column: topbar + recessed content panel ─────── -->
  <div class="flex-1 min-w-0 flex flex-col">
    <div class="shrink-0 flex items-center gap-1 sm:gap-3 px-2 sm:px-6 py-2 pt-[max(0.5rem,env(safe-area-inset-top))] bg-[var(--chrome)]">
      <!-- Breadcrumb: host (a plain fact) › current surface. On a phone the
           switcher beside it already names the surface, so only the logo stays. -->
      <div class="flex items-center gap-1.5 min-w-5">
        <img src="/logo.webp" alt="" width="20" height="20" class="size-5 rounded shrink-0 lg:hidden" />
        {#if instanceName}
          <span class="hidden sm:inline text-body-sm font-medium text-[var(--text-muted)] truncate max-w-[16rem]" title="{instanceName} ({host})">
            {instanceName}
          </span>
        {:else}
          <span class="hidden sm:inline font-mono text-body-sm font-medium text-[var(--text-muted)] truncate max-w-[16rem]" title={host}>
            {host}
          </span>
        {/if}
        {#if crumb}
          <ChevronRight size={12} class="hidden sm:inline text-[var(--text-faint)] shrink-0" />
          <span class="hidden sm:inline text-body-sm font-medium text-[var(--text)] whitespace-nowrap">{crumb}</span>
        {/if}
      </div>

      <div class="ml-auto flex items-center gap-1 sm:gap-2 shrink-0">
        <!-- Holds its height while hidden, so the bar never changes size. -->
        <div class={canSwitch ? "" : "invisible w-0 overflow-hidden"} inert={!canSwitch}>
          {@render switcher()}
        </div>
        {@render themeButton("lg:hidden")}
      </div>
    </div>

    <!-- Recessed content panel with the chrome's cast-shadow overlays. -->
    <div class="relative flex-1 min-w-0 lg:rounded-tl-xl overflow-hidden">
      <main class="absolute inset-0 bg-[var(--bg)] overflow-y-auto">
        <div class="min-h-full flex flex-col">
          <div class="flex-1 px-6 sm:px-10 lg:px-14 py-10 lg:py-14">
            <div class="w-full max-w-[28rem]">
              {#if pending}
                <div class="flex flex-col gap-4" role="status" aria-label="Checking whether signups are open">
                  <Skeleton variant="bar" class="h-9 w-64 max-w-full" />
                  <Skeleton variant="bar" class="h-4 w-72 max-w-full" />
                </div>
              {:else}
                <h1 class="font-display text-display font-semibold tracking-[-0.02em] text-[var(--text)] leading-[1.08] animate-reveal">
                  {title}
                </h1>
                <p class="text-body-lg text-[var(--text-muted)] leading-relaxed mt-2.5 max-w-[40ch] animate-reveal delay-100">
                  {subtitle}
                </p>
              {/if}

              {#if loginMessage}
                <div class="mt-5 text-body-sm text-[var(--text-muted)] leading-relaxed bg-[var(--bg-subtle)] border border-[var(--border)] rounded-lg px-3.5 py-2.5 max-w-[40ch] animate-reveal delay-100">
                  {loginMessage}
                </div>
              {/if}

              <!-- No reveal on the form itself: a field you can already type
                   into must never be invisible. -->
              {#if !pending}
                <div class="mt-8">
                  {@render children()}
                </div>
              {/if}
            </div>
          </div>

          <!-- Silent mascot, resting in the corner at app empty-state scale. -->
          <div class="pointer-events-none flex justify-end px-6 lg:px-10 pb-[max(1.5rem,env(safe-area-inset-bottom))] opacity-90">
            <Mascot src={mascotSrc} nativeW={mascotW} nativeH={mascotH} scale={0.16} />
          </div>
        </div>
      </main>
      <!-- Top edge cast shadow. -->
      <div class="pointer-events-none absolute top-0 left-0 right-0 h-6 z-10 bg-gradient-to-b from-[var(--shadow-recess)] to-transparent"></div>
      <!-- Left edge cast shadow (desktop, where the sidebar sits). -->
      <div class="pointer-events-none absolute top-0 left-0 bottom-0 w-6 z-10 bg-gradient-to-r from-[var(--shadow-recess)] to-transparent hidden lg:block"></div>
    </div>
  </div>
</div>
