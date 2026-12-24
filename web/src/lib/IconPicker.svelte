<script module lang="ts">
  import { part } from "./parts/part";
  import { whenQuiet } from "./parts/quiet";
  import { allIcons } from "./projectIcons";

  // The panel, every icon and the emoji names: several hundred kB nobody
  // needs until they open it, so it is fetched on its own.
  const panel = part(async () => {
    const [module, icons] = await Promise.all([import("./IconPanel.svelte"), allIcons()]);
    return { Panel: module.default, icons };
  });

  let asked = false;
  /** For whatever can open the picker: have it here before the click. */
  export function prepareIconPicker() {
    if (asked) return;
    asked = true;
    whenQuiet(() => void panel.load().catch(() => {}));
  }
</script>

<script lang="ts">
  import ProjectIcon from "./ProjectIcon.svelte";

  let {
    value = "",
    onchange,
    size = "md",
    empty,
    anchor,
    onclose,
  }: {
    value?: string;
    onchange?: (value: string) => void;
    /** md is the 40px field trigger; lg the 48px tile a project header uses. */
    size?: "md" | "lg";
    /** What the trigger shows with no icon chosen; a plus by default. */
    empty?: import("svelte").Snippet;
    /** An existing trigger can mount just the panel when opened, even inside a scrolling list. */
    anchor?: HTMLButtonElement;
    onclose?: () => void;
  } = $props();

  let open = $state(false);
  let tab = $state<"icons" | "emoji">("icons");
  let trigger = $state<HTMLButtonElement>();
  let loaded = $state.raw(panel.ready());

  // With an anchor it was mounted because its owner opened it.
  $effect(() => {
    if (anchor) void show();
    else prepareIconPicker();
  });

  async function show() {
    try {
      loaded ??= await panel.need();
    } catch {
      close();
    }
  }

  function toggle(e: Event) {
    e.stopPropagation();
    open = !open;
    if (open) void show();
  }

  function close(restoreFocus = false) {
    if (!open && !anchor) return;
    open = false;
    if (restoreFocus) (anchor ?? trigger)?.focus({ preventScroll: true });
    onclose?.();
  }
</script>

<svelte:window onclick={() => close()} />

<div class={anchor ? "contents" : "relative"}>
  <!-- Trigger button -->
  {#if !anchor}
    <button
      bind:this={trigger}
      type="button"
      class="{size === 'lg' ? 'size-12 rounded-xl' : 'size-10 rounded-lg'} border border-[var(--border)] bg-[var(--bg-subtle)]
             flex items-center justify-center text-title
             hover:border-[var(--accent)] transition-colors"
      onclick={toggle}
      title="Choose icon"
      aria-label="Choose icon"
      aria-expanded={open}
    >
      {#if value}
        <ProjectIcon {value} size={size === "lg" ? 22 : 20} class="text-[var(--text)]" />
      {:else if empty}
        {@render empty()}
      {:else}
        <span class="text-[var(--text-faint)] text-body">+</span>
      {/if}
    </button>
  {/if}

  <!-- Picker dropdown -->
  {#if (open || anchor) && loaded}
    {@const Panel = loaded.Panel}
    <Panel
      icons={loaded.icons}
      {value}
      bind:tab
      button={(anchor ?? trigger)!}
      inline={!anchor}
      onselect={(next) => {
        onchange?.(next);
        close(true);
      }}
      {close}
    />
  {/if}
</div>
