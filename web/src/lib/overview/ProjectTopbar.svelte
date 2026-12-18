<script lang="ts">
  // The project overview, its insights and project settings share one
  // topbar: where you are, a switch back to the overview, and the page's own
  // actions on the right.
  import { ChartColumn, LayoutDashboard, Settings2 } from "lucide-svelte";
  import { navLink } from "../navLink";
  import { isSignedOut } from "../signedOut";

  let {
    identifier,
    current,
    navigate,
    actions,
  }: {
    identifier: string;
    current: "overview" | "insights" | "settings";
    navigate: (path: string) => void;
    actions?: import("svelte").Snippet;
  } = $props();

  // Insights belongs to the Overview, so the two always show a switch,
  // signed out too (both are readable on a published project). Settings
  // needs an account (LIF-583); its switch leads back to Overview.
  const signedOut = isSignedOut();
  const TABS = $derived(
    current === "settings"
      ? signedOut
        ? []
        : ([
            ["overview", "Overview", LayoutDashboard],
            ["settings", "Settings", Settings2],
          ] as const)
      : ([
          ["overview", "Overview", LayoutDashboard],
          ["insights", "Insights", ChartColumn],
        ] as const),
  );
</script>

<div class="@container w-full min-w-0">
<div class="flex items-center gap-1 @lg:gap-3 px-2 @lg:px-5 h-12 md:h-[3.25rem]">
  <div class="hidden @lg:flex items-baseline gap-2 min-w-0">
    <a
      href="#/{identifier}/issues"
      use:navLink={navigate}
      class="truncate font-mono text-caption text-[var(--text-faint)] hover:text-[var(--text)] transition-colors"
      title={identifier}
    >
      {identifier}
    </a>
    <span class="text-[var(--text-faint)] opacity-60" aria-hidden="true">/</span>
  </div>

  {#if TABS.length > 0}
  <nav
    aria-label={current === "settings" ? "Project overview and settings" : "Project overview and insights"}
    class="shrink-0 flex items-center gap-0.5 p-[3px] rounded-lg bg-[var(--bg)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.10)]"
    data-testid="project-view-switch"
  >
    {#each TABS as [slug, label, Icon] (slug)}
      <a
        href="#/{identifier}/{slug}"
        aria-current={current === slug ? "page" : undefined}
        data-project-view={slug}
        class="flex items-center gap-1.5 h-7 px-1.5 @lg:px-2.5 rounded-md text-body-sm font-medium whitespace-nowrap
               transition-[background,color,box-shadow] duration-150 motion-reduce:transition-none
               focus-visible:outline-2 focus-visible:outline-[var(--accent)] focus-visible:outline-offset-1
               pointer-coarse:h-9
               {current === slug
          ? 'bg-[var(--surface)] text-[var(--text)] shadow-[0_1px_2px_rgba(0,0,0,0.16),0_1px_1px_rgba(0,0,0,0.10)]'
          : 'text-[var(--text-muted)] hover:text-[var(--text)]'}"
        use:navLink={navigate}
      >
        <Icon size={13} class="shrink-0 hidden @2xl:block" aria-hidden="true" />
        {label}
      </a>
    {/each}
  </nav>
  {/if}

  <div class="flex-1"></div>

  {#if actions}
    <div class="flex items-center gap-1 @lg:gap-2 shrink-0">
      {@render actions()}
    </div>
  {/if}
</div>
</div>
