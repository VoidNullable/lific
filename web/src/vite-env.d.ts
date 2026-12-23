/// <reference types="svelte" />
/// <reference types="vite/client" />

// Injected by vite.config.ts at build time from Cargo.toml's [package] version.
declare const __APP_VERSION__: string;

// Built by src/lib/icons/build.ts from the icon and emoji packages.
declare module "virtual:icon-shards" {
  const shards: (() => Promise<{ default: Record<string, import("lucide-svelte").IconNode> }>)[];
  export default shards;
}
declare module "virtual:emoji" {
  const emoji: [emoji: string, name: string, group: string][];
  export default emoji;
}
