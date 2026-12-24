#!/usr/bin/env bun
// Run `bun run dock-preview` in e2e after building the web app and binary.
// Every launch gets a fresh database. Never reuse a configured server.
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ADMIN, PASSWORD, startFixture } from "./dock-fixture";

const bin = resolve(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"));
if (!existsSync(bin)) throw new Error("Build Lific with cargo build or set LIFIC_BIN first.");
const scratch = mkdtempSync(join(tmpdir(), "lific-dock-preview-"));
let finish!: () => void;
const stopped = new Promise<void>((resolve) => { finish = resolve; });
process.once("SIGINT", finish);
process.once("SIGTERM", finish);

try {
  const fixture = await startFixture(bin, scratch);
  try {
    const headers = { Authorization: `Bearer ${fixture.token}`, "Content-Type": "application/json" };
    for (const [identifier, name, emoji] of [
      ["LAB", "Flight lab", "🛩️"],
      ["SND", "Audio tools", "lucide:Headphones"],
      ["KIT", "Workshop", "lucide:Wrench"],
    ]) {
      const reply = await fetch(`${fixture.base}/api/projects`, {
        method: "POST", headers, body: JSON.stringify({ identifier, name, emoji }),
      });
      if (!reply.ok) throw new Error(`Could not add ${name}: ${reply.status} ${await reply.text()}`);
    }
    console.log(`\nLific Dock preview: ${fixture.base}/#/login?next=%2FPAY%2Foverview`);
    console.log(`Sample account: ${ADMIN}   Password: ${PASSWORD}`);
    console.log(`Read-only view in a private window: ${fixture.base}/#/PAY/overview`);
    console.log("Ctrl+C stops the server and discards this preview's data.\n");
    await stopped;
  } finally {
    await fixture.stop();
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
