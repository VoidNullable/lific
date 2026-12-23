<script lang="ts" module>
  import { openPeek } from "./issues/peek.svelte";

  /** A link inside a row that may answer clicks itself. Shift-click previews
   *  an issue, as it does on every other issue link. */
  export function openRecord(e: MouseEvent, identifier: string) {
    e.stopPropagation();
    if (!e.shiftKey || !/^[A-Za-z]\w*-\d+$/.test(identifier)) return;
    e.preventDefault();
    openPeek(identifier);
  }
</script>

<script lang="ts">
  // Part of an audit row's sentence, with its values drawn as themselves.
  import type { ActivityPart } from "./activityWords";
  import StatusIcon from "./StatusIcon.svelte";
  import PriorityIcon from "./PriorityIcon.svelte";

  let {
    text,
    parts,
    quiet = false,
  }: {
    text: string;
    parts: ActivityPart[];
    /** Values keep the color around them, for one that has been replaced. */
    quiet?: boolean;
  } = $props();

  const strong = $derived(quiet ? "" : "text-[var(--text)]");

  const pieces = $derived.by(() => {
    const out: { text: string; part?: ActivityPart }[] = [];
    let end = 0;
    for (const part of [...parts].sort((a, b) => a.at - b.at)) {
      if (part.at > end) out.push({ text: text.slice(end, part.at) });
      out.push({ text: part.text, part });
      end = part.at + part.text.length;
    }
    if (end < text.length) out.push({ text: text.slice(end) });
    return out;
  });
</script>

{#each pieces as { text, part }, i (i)}{#if !part}{text}{:else if part.kind === "record"}<a
      href="#{part.route}"
      class="relative z-[1] font-mono text-caption text-[var(--accent)] hover:underline"
      onclick={(e) => openRecord(e, text)}>{text}</a>{:else if part.kind === "label"}<span
      class="text-micro font-medium px-1.5 py-0.5 rounded-full border border-[var(--border)] align-middle text-[var(--text)]"
      >{text}</span>{:else if part.kind === "status" || part.kind === "priority"}<span class="whitespace-nowrap {strong}"
      ><span class="inline-block align-[-1px] mr-1"
        >{#if part.kind === "status"}<StatusIcon status={part.value ?? ""} size={12} />{:else}<PriorityIcon
            priority={part.value ?? "none"}
            size={12}
          />{/if}</span>{text}</span>{:else}<span
      class={part.kind === "failed" ? "font-medium text-[var(--error)]" : strong}>{text}</span>{/if}{/each}
