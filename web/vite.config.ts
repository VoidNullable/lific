import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import iconData from "./src/lib/icons/build";

// Where the dev server proxies /api to. Override with VITE_API_TARGET, e.g.
//   VITE_API_TARGET=https://lific.example.com bun run dev
// to develop the UI against a remote Lific instance from another machine.
// Defaults to a local lific binary on 127.0.0.1:3456.
const API_TARGET = process.env.VITE_API_TARGET ?? "http://127.0.0.1:3456";
const PROXY_SECURE = process.env.VITE_API_INSECURE !== "1";
const API_PROXY = {
  target: API_TARGET,
  changeOrigin: true,
  secure: PROXY_SECURE,
};

// Pull the canonical version from Cargo.toml so the UI never drifts from the
// binary. Cargo.toml is the single source of truth (see AGENTS.md).
function readCargoVersion(): string {
  try {
    const cargoToml = readFileSync(resolve(__dirname, "../Cargo.toml"), "utf8");
    const match = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
    return match?.[1] ?? "0.0.0";
  } catch {
    return "0.0.0";
  }
}
const APP_VERSION = readCargoVersion();

// Every page is a file of its own (src/lib/parts/routes.ts). Left alone, the
// bundler also makes one for each set of pages that share something, down to
// single icons. These gather the pieces that travel together.
const WRITING = /\/web\/src\/lib\/(attachments|editor|detail|commentState|Markdown|QuoteSelection|mermaid|imageSize|tableCells)/;
const SHARED = /\/web\/src\/|\/node_modules\/lucide-svelte\//;
const CHUNKS = [
  // What every page needs, in the entry.
  { name: "app", tags: ["$initial" as const], priority: 3 },
  // Links to issues are on every page; the renderer that also uses them isn't.
  { name: "references", test: /\/web\/src\/lib\/references\.ts$/, priority: 3 },
  // Small pieces several pages share.
  {
    name: "common",
    test: (id: string) => SHARED.test(id) && !WRITING.test(id),
    minShareCount: 2,
    maxModuleSize: 10_000,
    priority: 2,
  },
  // Reading and writing Markdown: the renderer, composer and attachments.
  {
    name: "writing",
    test: (id: string) => WRITING.test(id) && !id.includes("/editor/cm/"),
    minShareCount: 2,
    priority: 1,
  },
];

export default defineConfig({
  plugins: [iconData(), tailwindcss(), svelte()],
  define: {
    __APP_VERSION__: JSON.stringify(APP_VERSION),
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rolldownOptions: { output: { codeSplitting: { groups: CHUNKS } } },
  },
  server: {
    // Keep the dev server local by default. Set VITE_HOST=0.0.0.0 when remote
    // access is intentional, and pair it with VITE_ALLOWED_HOSTS.
    host: process.env.VITE_HOST ?? "127.0.0.1",
    // Vite rejects Host headers it doesn't recognize (SSRF guard). Opt extra
    // hostnames in via VITE_ALLOWED_HOSTS (comma-separated; a leading dot
    // matches all subdomains, e.g. ".your-tailnet.ts.net").
    allowedHosts: process.env.VITE_ALLOWED_HOSTS?.split(",") ?? [],
    // If 5173 is taken, fail fast instead of switching ports (avoids "module load failed"
    // when the browser tab still points at the old URL).
    port: Number(process.env.VITE_PORT ?? 5173),
    strictPort: true,
    proxy: {
      "/api": API_PROXY,
    },
  },
});
