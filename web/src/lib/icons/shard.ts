// The full icon set is split into this many files by name, so drawing one
// project's icon does not download all 1,900. build.ts makes them.
export const ICON_SHARDS = 16;

export function iconShard(name: string): number {
  let hash = 0;
  for (let i = 0; i < name.length; i++) hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  return hash % ICON_SHARDS;
}
