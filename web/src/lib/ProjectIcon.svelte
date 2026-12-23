<script lang="ts">
  import { Icon as LucideIcon, Folder } from "lucide-svelte";
  import { projectIcon } from "./projectIcons";

  let {
    value,
    size = 16,
    class: className = "",
  }: {
    value: string | null | undefined;
    size?: number;
    class?: string;
  } = $props();

  let icon = $derived(projectIcon(value));
</script>

{#if icon === "lific:logo"}
  <img
    src="/logo.webp"
    alt="Lific"
    class="{className} object-contain inline-block"
    style="width: {size}px; height: {size}px;"
  />
{:else if typeof icon === "string"}
  <!-- Emoji ink can extend past the em square. Center the font's natural
       line box without clipping it to the space reserved for the icon. -->
  <span
    class="{className} inline-flex shrink-0 items-center justify-center"
    style="width: {size}px; height: {size}px; font-size: {size}px; line-height: normal; font-family: 'Apple Color Emoji', 'Segoe UI Emoji', 'Noto Color Emoji', emoji, sans-serif;"
  >{icon}</span>
{:else if icon === undefined}
  <!-- Its box, so nothing moves when the shape arrives. -->
  <svg width={size} height={size} class="lucide-icon lucide {className}" aria-hidden="true"></svg>
{:else if icon}
  <LucideIcon iconNode={icon} {size} class={className} />
{:else if value}
  <Folder {size} class={className} />
{/if}
