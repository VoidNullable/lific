// Builds the icon and emoji data the app loads on demand, from the packages
// that own it. vite.config.ts and tests/setup.ts use it; the app never does.
import emojiData from "unicode-emoji-json";
import { icons } from "lucide";
import { ICON_SHARDS, iconShard } from "./shard";

const SHARDS = "virtual:icon-shards";
const SHARD = /^virtual:icons-(\d+)$/;
const EMOJI = "virtual:emoji";

export function iconModule(id: string): string | null {
  if (id === SHARDS) {
    const loaders = Array.from({ length: ICON_SHARDS }, (_, n) => `() => import("virtual:icons-${n}")`);
    return `export default [${loaders.join(",")}];`;
  }
  const shard = SHARD.exec(id);
  if (shard) {
    const own = Object.entries(icons).filter(([name]) => iconShard(name) === Number(shard[1]));
    return `export default ${JSON.stringify(Object.fromEntries(own))};`;
  }
  if (id === EMOJI) {
    // Skin tones and flags are left out of the picker.
    const rows = Object.entries(emojiData)
      .filter(([, v]) => !v.skin_tone_support && v.group !== "Flags")
      .map(([emoji, v]) => [emoji, v.name, v.group]);
    return `export default ${JSON.stringify(rows)};`;
  }
  return null;
}

export default function iconData() {
  return {
    name: "lific-icon-data",
    resolveId: (id: string) => (id === SHARDS || id === EMOJI || SHARD.test(id) ? `\0${id}` : undefined),
    load: (id: string) => (id.startsWith("\0virtual:") ? iconModule(id.slice(1)) : null),
  };
}
