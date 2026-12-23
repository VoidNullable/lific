<script lang="ts">
  // One audit row's words, after the actor's name.
  import type { ActivityWords } from "./activityWords";
  import ActivityText, { openRecord } from "./ActivityText.svelte";

  let {
    words,
    href,
    stretched = false,
  }: {
    words: Pick<ActivityWords, "verb" | "target" | "detail" | "parts">;
    /** Where the target opens. */
    href?: string;
    /** The target's link covers its nearest positioned ancestor, so the whole
     *  row opens it while the other links in the row stay their own. */
    stretched?: boolean;
  } = $props();
</script>

<ActivityText text={words.verb} parts={words.parts.filter((p) => p.in === "verb")} />
{#if words.target && href}
  <a
    {href}
    class="font-mono text-caption text-[var(--accent)]
           {stretched ? "after:absolute after:inset-0 after:content-['']" : 'hover:underline'}"
    onclick={(e) => openRecord(e, words.target!)}>{words.target}</a>
{:else if words.target}
  <span class="font-mono text-caption text-[var(--text)]">{words.target}</span>
{/if}
{#if words.detail}<span class="text-[var(--text)]"><ActivityText text={words.detail} parts={words.parts.filter((p) => p.in === "detail")} /></span>{/if}
