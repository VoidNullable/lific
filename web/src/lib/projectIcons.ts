import { createSubscriber } from "svelte/reactivity";
import type { IconNode } from "lucide-svelte";
import shards from "virtual:icon-shards";
import { iconShard } from "./icons/shard";

type Icons = Record<string, IconNode>;

const LONGEST_WAIT_MS = 4000;

const loaded = new Map<number, Icons>();
const pending = new Map<number, Promise<void>>();
const failed = new Set<number>();
const waiting = new Set<() => void>();
// Whatever drew a missing icon draws again when its shard arrives.
const watch = createSubscriber((update) => {
  waiting.add(update);
  return () => waiting.delete(update);
});

function loadShard(n: number): Promise<void> {
  if (loaded.has(n)) return Promise.resolve();
  let load = pending.get(n);
  if (!load) {
    const settle = (ok: boolean) => {
      pending.delete(n);
      if (ok) failed.delete(n);
      else failed.add(n);
      for (const update of [...waiting]) update();
    };
    load = shards[n]().then(
      (shard) => {
        loaded.set(n, shard.default);
        settle(true);
      },
      (error) => {
        settle(false);
        throw error;
      },
    );
    pending.set(n, load);
  }
  return load;
}

const iconName = (value: string | null | undefined) =>
  value?.startsWith("lucide:") ? value.slice(7) : null;

/** Fetch what these values need, so they draw in the same frame as the row
 *  around them. Never rejects and never holds the row back for long: an icon
 *  still on its way keeps its place, and one that can't load is a folder. */
export async function loadIcons(values: Iterable<string | null | undefined>): Promise<void> {
  const needed = new Set<number>();
  for (const value of values) {
    const name = iconName(value);
    if (name && !loaded.has(iconShard(name))) needed.add(iconShard(name));
  }
  if (needed.size === 0) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    Promise.allSettled([...needed].map(loadShard)),
    new Promise((resolve) => (timer = setTimeout(resolve, LONGEST_WAIT_MS))),
  ]);
  clearTimeout(timer);
}

/** The icons of the records in a response, however they are nested. */
export function iconsIn(data: unknown, found: string[] = []): string[] {
  if (Array.isArray(data)) for (const item of data) iconsIn(item, found);
  else if (data && typeof data === "object") {
    for (const [key, value] of Object.entries(data)) {
      if (typeof value === "object") iconsIn(value, found);
      else if (key === "emoji" && iconName(value)) found.push(value);
    }
  }
  return found;
}

/** Every icon by name, for the picker. */
export async function allIcons(): Promise<Icons> {
  await Promise.all(shards.map((_, n) => loadShard(n)));
  return Object.assign({}, ...loaded.values());
}

// One fully formed emoji: a flag, or pictographs with their presentation,
// skin tone, keycap or tag, joined by ZWJ. Bare digits, # and * are text.
const EMOJI =
  /^(?![\d#*]$)(?:\p{RI}\p{RI}|\p{Emoji}(?:\p{EMod}|\uFE0F\u20E3?|[\u{E0020}-\u{E007E}]+\u{E007F})?(?:\u200D\p{Emoji}(?:\p{EMod}|\uFE0F)?)*)$/u;

/** Where an uploaded picture is served from, or null for any other icon. */
export function iconImage(value: string | null | undefined): string | null {
  const hash = value?.match(/^image:([0-9a-f]{64})$/)?.[1];
  return hash ? `/api/icons/${hash}` : null;
}

/** What to draw for a stored icon: a picture, its shape, an emoji, null when it names
 *  nothing, or undefined while the file that would say is on its way. */
export function projectIcon(value: string | null | undefined): IconNode | string | null | undefined {
  if (!value) return null;
  if (value === "lific:logo" || iconImage(value)) return value;
  const name = iconName(value);
  if (name === null) return EMOJI.test(value) ? value : null;
  const n = iconShard(name);
  const shard = loaded.get(n);
  if (shard) return Object.hasOwn(shard, name) ? shard[name] : null;
  watch();
  if (failed.has(n)) return null;
  loadShard(n).catch(() => {});
  return undefined;
}
