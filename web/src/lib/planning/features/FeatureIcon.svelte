<script lang="ts">
  import IconPicker, { prepareIconPicker } from "../../IconPicker.svelte";
  import ProjectIcon from "../../ProjectIcon.svelte";
  import { projectIcon } from "../../projectIcons";
  import { colorForName } from "../../labelColors";
  import { FeatureMark } from "../shared/marks";

  let {
    value, title = "", size = 20, tile = false, label = "Choose icon", onchange,
  }: {
    value?: string | null;
    title?: string;
    size?: number;
    tile?: boolean;
    label?: string;
    onchange?: (value: string) => void;
  } = $props();

  let anchor = $state<HTMLButtonElement>();
  $effect(() => {
    if (onchange) prepareIconPicker();
  });
  const initials = $derived.by(() => {
    if (!tile || projectIcon(value) !== null) return "";
    const words = title.match(/[\p{L}\p{N}]+/gu) ?? [];
    return words.slice(0, 2).map((word) => [...word][0]).join("").toUpperCase();
  });
</script>

{#snippet glyph()}
  {#if projectIcon(value) !== null}
    <ProjectIcon {value} {size} />
  {:else if tile && initials}
    <span class="initials">{initials}</span>
  {:else}
    <FeatureMark {size} />
  {/if}
{/snippet}

{#if onchange}
  <button
    class="tile" type="button" style:--hue={colorForName(title)} aria-label={label}
    title={label} aria-haspopup="dialog" aria-expanded={!!anchor}
    onclick={(e) => {
      e.stopPropagation();
      anchor = anchor ? undefined : e.currentTarget;
    }}
  >
    {@render glyph()}
  </button>
  {#if anchor}
    <IconPicker {anchor} value={value ?? ""} {onchange} onclose={() => (anchor = undefined)} />
  {/if}
{:else}
  <span aria-hidden="true" class={tile ? "tile" : "inline-flex shrink-0 items-center"} style:--hue={colorForName(title)}>
    {@render glyph()}
  </span>
{/if}

<style>
  .tile {
    width: 2.5rem;
    height: 2.5rem;
    display: grid;
    place-items: center;
    flex: none;
    color: color-mix(in oklab, var(--hue) 54%, var(--text));
    background: color-mix(in oklab, var(--hue) 12%, var(--bg-subtle));
    border: 1px solid color-mix(in oklab, var(--hue) 16%, transparent);
    border-radius: 0.7rem;
  }
  .initials { font-size: 0.83rem; font-weight: 650; letter-spacing: 0.01em; }
  button.tile:hover, button.tile:focus-visible, button.tile[aria-expanded="true"] {
    border-color: currentColor;
    outline: 2px solid color-mix(in oklab, currentColor 20%, transparent);
  }
</style>
