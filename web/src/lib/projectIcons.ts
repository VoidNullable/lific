import { icons } from "lucide";
import type { IconNode } from "lucide-svelte";
import emojiData from "unicode-emoji-json";

export function projectIcon(value: string | null | undefined): IconNode | string | null {
  if (!value) return null;
  if (value === "lific:logo") return value;
  if (value.startsWith("lucide:")) {
    const name = value.slice(7);
    return Object.hasOwn(icons, name)
      ? (icons as Record<string, IconNode>)[name]
      : null;
  }
  if (Object.hasOwn(emojiData, value)) return value;
  // The dataset indexes unmodified sequences. Keep the original skin
  // tone for display, but only when its base is a known emoji sequence.
  const base = value.replace(/(\p{Emoji_Modifier_Base})\p{Emoji_Modifier}/gu, "$1");
  if (base === value) return null;
  return Object.hasOwn(emojiData, base) || Object.hasOwn(emojiData, base + "\uFE0F") ? value : null;
}
