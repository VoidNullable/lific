#!/usr/bin/env bun
// The Files index (AttachmentSection). It asks for the comments' files too,
// groups every file once by where it is used, and jumps to a comment. The
// lightbox closes on Escape before the index does, focus comes back each
// time, and no Escape reaches the detail view's window shortcut. A file
// nothing shows gets a line under the text. Insert: Insert in a file's
// details closes the index and puts the image's Markdown (alt text included)
// at the end of the body editor with the caret after it; once saved, the file
// moves to the text's section. Details: the alt text can be edited and
// persists across a reload, and "Used in" links every issue that references
// the file. A document switch never shows the old document's files, a failed
// load reports -1 and can be retried, and the phone sheet does not overflow.
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/AttachmentInsertFixture.svelte";
const fixture = `<script>
  import EditableMarkdown from './lib/EditableMarkdown.svelte';
  import AttachmentSection from './lib/AttachmentSection.svelte';
  import { EditorView } from '@codemirror/view';
  let body = $state('Intro paragraph.');
  let editor = $state(null);
  let count = $state(0);
  let open = $state(false);
  let entityId = $state(1);
  let refresh = $state(0);
  window.saved = [];
  window.jumped = [];
  window.escapes = 0;
  window.addEventListener('keydown', (e) => { if (e.key === 'Escape') window.escapes += 1; });
  window.view = () => EditorView.findFromDOM(document.querySelector('.cm-editor'));
  window.setEntity = (id) => { entityId = id; };
  window.bump = () => { refresh += 1; };
</script>
<main style="max-width: 700px">
  <button id="files-btn" onclick={() => (open = true)}>Files <span id="count">{count}</span></button>
  <EditableMarkdown bind:this={editor} value={body}
    attachTo={{ entity_type: 'issue', entity_id: entityId }}
    onSave={async (next) => { window.saved.push(next); body = next; return { ok: true, body: next, seq: null }; }} />
  <AttachmentSection entityType="issue" {entityId} {body} identifier="APP-1"
    refreshKey={refresh} bind:count bind:open
    onJumpComment={(id) => window.jumped.push(id)}
    onInsert={(snippet) => editor?.insertMarkdown(snippet)} />
</main>`;
const originalHtml = await Bun.file(root + "/index.html").text();
const html = originalHtml.replace(
  '<script type="module" src="/src/main.ts"></script>',
  `<script type="module">import {mount} from 'svelte'; import Fixture from '/src/AttachmentInsertFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`,
);
const server = await createServer({
  root,
  logLevel: "error",
  server: { host: "127.0.0.1", port: 0, strictPort: false },
  plugins: [
    {
      name: "attachment-insert-fixture",
      enforce: "pre",
      resolveId(id) {
        if (id === "/src/AttachmentInsertFixture.svelte") return fixtureId;
      },
      load(id) {
        if (id === fixtureId) return fixture;
      },
      configureServer(vite) {
        vite.middlewares.use(async (req, res, next) => {
          if (req.url?.split("?")[0] !== "/") return next();
          res.setHeader("Content-Type", "text/html");
          res.end(await vite.transformIndexHtml("/", html));
        });
      },
    },
  ],
});
const deadline = setTimeout(() => {
  console.error("Attachment panel test deadline exceeded");
  process.exit(1);
}, 120_000);

// A 1x1 PNG.
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
  "base64",
);
const base = { mime: "image/png", size_bytes: PNG.length, uploader_id: 1, has_thumbnail: false };
const attachment: Record<string, unknown> = {
  ...base,
  id: 7,
  filename: "login.png",
  created_at: "2026-11-12T00:00:00Z",
  alt_text: "The login dialog",
  on_document: true,
  comments: [],
};
const decision = { id: 43, kind: "decision", created_at: "2026-11-14T00:00:00Z" };
const verification = { id: 40, kind: "verification", created_at: "2026-11-13T00:00:00Z" };
const rows = [
  attachment,
  {
    ...base,
    id: 8,
    filename: "before-after.png",
    created_at: "2026-11-14T00:00:00Z",
    alt_text: "Issue list before and after, with a long caption that has to wrap onto two lines",
    on_document: false,
    comments: [decision, verification],
  },
  {
    ...base,
    id: 9,
    filename: "phone.png",
    created_at: "2026-11-13T00:00:00Z",
    alt_text: null,
    on_document: false,
    comments: [verification],
  },
  {
    id: 10,
    filename: "a-very-long-server-log-name-that-should-never-push-the-sheet-sideways.log",
    mime: "text/plain",
    size_bytes: 2048,
    uploader_id: 1,
    created_at: "2026-11-13T00:00:00Z",
    alt_text: null,
    on_document: false,
    comments: [verification],
  },
];

let browser;
try {
  await server.listen();
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath ? { headless: true, executablePath } : { headless: true, channel: "chromium" },
  );
  const page = await browser.newPage({ viewport: { width: 1000, height: 900 } });
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const listQueries: string[] = [];
  let slowFirst = false;
  let failThird = true;
  // Playwright tries the most recently added route first.
  await page.route("**/api/**", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/auth/me") return route.fulfill({ json: { id: 1, username: "fixture" } });
    if (url.pathname === "/api/attachments") {
      listQueries.push(url.search);
      const id = url.searchParams.get("entity_id");
      if (id === "1") {
        if (slowFirst) await new Promise((r) => setTimeout(r, 600));
        return route.fulfill({ json: rows });
      }
      if (id === "3" && failThird) return route.fulfill({ status: 500, json: { error: "boom" } });
      return route.fulfill({ json: [] });
    }
    return route.fulfill({ json: [] });
  });
  const patches: unknown[] = [];
  await page.route(/\/api\/attachments\/\d+/, (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() === "PATCH") {
      const body = request.postDataJSON();
      patches.push(body);
      attachment.alt_text = body.alt_text;
      return route.fulfill({ json: { ...attachment, on_document: undefined, comments: undefined } });
    }
    if (path.endsWith("/links")) {
      return route.fulfill({
        json: {
          entities: [
            { entity_type: "issue", entity_id: 1, identifier: "APP-1", title: "Login fails", page_id: null },
            { entity_type: "issue", entity_id: 2, identifier: "OPS-9", title: "Audit screens", page_id: null },
            { entity_type: "page", entity_id: 7, identifier: "OPS-DOC-2", title: "Runbook", page_id: 7 },
            { entity_type: "comment", entity_id: 5, identifier: null, parent_identifier: "OPS-9", title: "See this", page_id: null },
          ],
          duplicates: [],
        },
      });
    }
    if (path.endsWith("/thumbnail")) return route.fulfill({ status: 404, body: "" });
    if (path.endsWith("/10")) return route.fulfill({ contentType: "text/plain", body: "line one\nline two\n" });
    return route.fulfill({ contentType: "image/png", body: PNG });
  });

  await page.goto(server.resolvedUrls!.local[0]);
  await page.locator(".cm-content").getByText("Intro paragraph.").waitFor();

  // Count and the pointer to the file nothing on the page shows.
  await page.locator("#count").getByText("4").waitFor();
  assert.ok(listQueries[0].includes("include_comments=true"), listQueries[0]);
  const other = page.getByRole("button", { name: "Also attached: login.png" });
  await other.waitFor();
  // Under the text it lists names only, not every thumbnail again.
  assert.equal(await page.locator("main img").count(), 0);

  const dialog = page.getByRole("dialog", { name: "Files" });
  const filesButton = page.locator("#files-btn");
  async function openFiles() {
    await filesButton.click();
    await dialog.waitFor();
  }

  // Sections: comments newest first, then the file the text does not show.
  await openFiles();
  await dialog.getByRole("heading", { name: "4 files" }).waitFor();
  assert.deepEqual(
    await dialog.locator(".files__group-label").allTextContents(),
    ["Decision", "Verification", "Other files"],
  );
  assert.deepEqual(
    await dialog.locator(".files__group-count").allTextContents(),
    ["1 file", "2 files", "1 file"],
  );
  // One tile per file, however many comments use it.
  assert.equal(await dialog.locator(".files__tile").count(), 4);
  await dialog.getByText("Issue list before and after, with a long caption").waitFor();

  // Jump to a comment: the index closes and the host gets the id.
  await dialog.getByRole("button", { name: "Go to comment #43" }).click();
  await dialog.waitFor({ state: "hidden" });
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  assert.deepEqual(await page.evaluate(() => (window as any).jumped), [43]);

  // Escape: the lightbox first, then the index, and focus comes back each time.
  await openFiles();
  const tile = dialog.getByRole("button", { name: "Issue list before and after" });
  await tile.click();
  const lightbox = page.getByRole("dialog", { name: "Image preview" });
  await lightbox.waitFor();
  await page.keyboard.press("Escape");
  await lightbox.waitFor({ state: "hidden" });
  assert.ok(await dialog.isVisible(), "the index stays open");
  await page.waitForFunction(() => document.activeElement?.closest(".files__thumb") !== null);
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  await page.waitForFunction(() => document.activeElement?.id === "files-btn");
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  assert.equal(await page.evaluate(() => (window as any).escapes), 0, "no Escape reached window");
  console.log("files index: ok");

  // A non-image file opens its details with its viewer only on demand.
  await openFiles();
  assert.equal(await dialog.locator(".files__viewer").count(), 0);
  await dialog.getByRole("button", { name: /^Details for a-very-long-server-log/ }).click();
  await dialog.locator(".files__viewer").waitFor();
  await dialog.getByRole("button", { name: "Close files" }).click();
  await dialog.waitFor({ state: "hidden" });

  // Insert from the "Also attached" line's section.
  await other.click();
  await dialog.waitFor();
  await dialog.getByRole("button", { name: "Details for login.png" }).click();
  const region = dialog.getByRole("region", { name: "Details for login.png" });
  await region.getByRole("button", { name: "Insert login.png into the body" }).click();
  await dialog.waitFor({ state: "hidden" });

  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const text = () => page.evaluate(() => (window as any).view().state.doc.toString() as string);
  const snippet = "![The login dialog](/api/attachments/7)";
  await page.waitForFunction(
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (s) => (window as any).view()?.state.doc.toString().includes(s),
    snippet,
  );
  const state = await page.evaluate(() => {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const view = (window as any).view();
    return {
      value: view.state.doc.toString() as string,
      caret: view.state.selection.main.head as number,
      focused: view.hasFocus as boolean,
    };
  });
  assert.equal(state.value, `Intro paragraph.\n\n${snippet}\n`, JSON.stringify(state));
  assert.equal(state.caret, state.value.length, JSON.stringify(state));
  assert.ok(state.focused, "the editor has focus");

  // A second insert while editing goes at the caret, joining the first image.
  await openFiles();
  await dialog.getByRole("button", { name: "Details for login.png" }).click();
  await region.getByRole("button", { name: "Insert login.png into the body" }).click();
  await page.waitForFunction(
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (s) => (window as any).view().state.doc.toString().split(s).length === 3,
    snippet,
  );
  assert.equal(await text(), `Intro paragraph.\n\n${snippet}\n${snippet}\n`);

  // Reopening the index between the inserts takes long enough for the
  // editor's autosave to send the first one; the last save holds both.
  await page.keyboard.press("Control+s");
  await page.waitForFunction(
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (expected) => (window as any).saved?.at(-1) === expected,
    `Intro paragraph.\n\n${snippet}\n${snippet}\n`,
  );
  await page.locator(".cm-md-image img[alt='The login dialog']").first().waitFor();
  assert.equal(await page.locator(".cm-md-image img").count(), 2);
  // The text shows it now: no pointer, and it heads the index.
  await other.waitFor({ state: "hidden" });
  await openFiles();
  assert.deepEqual(
    await dialog.locator(".files__group-label").allTextContents(),
    ["Description", "Decision", "Verification"],
  );
  console.log("attachment insert: ok");

  // Details: edit the alt text, then reload and find it persisted.
  await dialog.getByRole("button", { name: "Details for login.png" }).click();
  const altInput = region.getByRole("textbox", { name: "Alt text for login.png" });
  assert.equal(await altInput.inputValue(), "The login dialog");
  await altInput.fill("Login dialog showing the lockout error");
  await region.getByRole("button", { name: "Save" }).click();
  // Saved: the field now matches what is stored, so Save turns itself off.
  await region.getByRole("button", { name: "Save" }).and(page.locator(":disabled")).waitFor();
  assert.deepEqual(patches, [{ alt_text: "Login dialog showing the lockout error" }]);
  // The saved row keeps its section.
  assert.equal(await dialog.locator(".files__tile").count(), 4);
  // Escape in the field resets it and keeps the index open.
  await altInput.fill("draft");
  await altInput.press("Escape");
  assert.equal(await altInput.inputValue(), "Login dialog showing the lockout error");
  assert.ok(await dialog.isVisible());

  const uses = region.locator(".files__detail-uses a");
  await uses.first().waitFor();
  assert.deepEqual(
    await uses.evaluateAll((links) => links.map((a) => [a.textContent, a.getAttribute("href")])),
    [
      ["APP-1", "#/APP/issues/APP-1"],
      ["OPS-9", "#/OPS/issues/OPS-9"],
      ["OPS-DOC-2", "#/OPS/pages/7"],
      ["OPS-9 (comment)", "#/OPS/issues/OPS-9?comment=5"],
    ],
  );

  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT, fullPage: true });
  await page.reload();
  await page.locator("#count").getByText("4").waitFor();
  await openFiles();
  await dialog.locator(".files__thumb img[alt='Login dialog showing the lockout error']").waitFor();
  await dialog.getByRole("button", { name: "Close files" }).click();
  console.log("attachment details: ok");

  // A slow answer for the old document never lands on the new one.
  slowFirst = true;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  await page.evaluate(() => (window as any).bump());
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  await page.evaluate(() => (window as any).setEntity(2));
  await page.locator("#count").getByText("0").waitFor();
  await page.waitForTimeout(900);
  assert.equal(await page.locator("#count").textContent(), "0");
  slowFirst = false;

  // A failed load reports -1 and the index can retry it.
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  await page.evaluate(() => (window as any).setEntity(3));
  await page.locator("#count").getByText("-1").waitFor();
  await openFiles();
  await dialog.getByText("Couldn't load the files").waitFor();
  failThird = false;
  await dialog.getByRole("button", { name: "Try again" }).click();
  await dialog.getByText("Nothing is attached to this issue yet.").waitFor();
  await page.locator("#count").getByText("0").waitFor();
  await dialog.getByRole("button", { name: "Close files" }).click();
  console.log("files loading: ok");

  // Phone: a bottom sheet that never scrolls sideways.
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  await page.evaluate(() => (window as any).setEntity(1));
  await page.locator("#count").getByText("4").waitFor();
  await page.setViewportSize({ width: 360, height: 760 });
  await openFiles();
  await dialog.getByRole("button", { name: /^Details for a-very-long-server-log/ }).click();
  await dialog.locator(".files__viewer").waitFor();
  const box = await page.evaluate(() => {
    const el = document.querySelector("dialog.files") as HTMLElement;
    const list = el.querySelector(".files__list") as HTMLElement;
    const rect = el.getBoundingClientRect();
    return {
      left: rect.left,
      right: rect.right,
      bottom: rect.bottom,
      listOverflow: list.scrollWidth - list.clientWidth,
      columns: getComputedStyle(el.querySelector(".files__grid")!).gridTemplateColumns.split(" ").length,
    };
  });
  assert.equal(box.left, 0, JSON.stringify(box));
  assert.equal(box.right, 360, JSON.stringify(box));
  assert.equal(Math.round(box.bottom), 760, JSON.stringify(box));
  assert.ok(box.listOverflow <= 0, JSON.stringify(box));
  assert.equal(box.columns, 2, JSON.stringify(box));
  if (process.env.PHONE_SHOT) await page.screenshot({ path: process.env.PHONE_SHOT });
  console.log("files phone sheet: ok");

  assert.deepEqual(errors, []);
} finally {
  clearTimeout(deadline);
  await browser?.close();
  await server.close();
}
process.exit(0);
