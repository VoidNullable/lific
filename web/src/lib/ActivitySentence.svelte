<script lang="ts">
  // One audit row's words, after the actor's name.
  import type { ActivityWords } from "./activityWords";

  let {
    words,
    linked = false,
    href,
    onOpen,
  }: {
    words: Pick<ActivityWords, "verb" | "target" | "detail" | "failed">;
    /** The whole row is a link, so its target looks like one. */
    linked?: boolean;
    /** Makes the target a link of its own, for a row that does nothing else. */
    href?: string;
    /** The same, for a row that already answers a click. */
    onOpen?: () => void;
  } = $props();

  // "marked C1 failed on": only the result itself takes the error color.
  const verb = $derived(words.failed ? words.verb.split(/\b(failed)\b/) : [words.verb]);
</script>

{#each verb as part, i (i)}{#if i === 1}<span class="font-medium text-[var(--error)]">{part}</span>{:else}{part}{/if}{/each}
{#if words.target && href}
  <a {href} class="font-mono text-caption text-[var(--accent)] hover:underline">{words.target}</a>
{:else if words.target && onOpen}
  <button
    class="font-mono text-caption text-[var(--accent)] hover:underline"
    onclick={(e) => { e.stopPropagation(); onOpen(); }}
  >{words.target}</button>
{:else if words.target}
  <span class="font-mono text-caption {linked ? 'text-[var(--accent)]' : 'text-[var(--text)]'}">{words.target}</span>
{/if}
{#if words.detail}<span class="text-[var(--text)]">{words.detail}</span>{/if}
