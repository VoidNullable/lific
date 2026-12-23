#!/usr/bin/env bun
// The live body editor (EditableMarkdown), mounted alone in Chromium:
//
//   - the body reads like the rendered page until the caret reaches an
//     element, and the stored Markdown is untouched by the decorations;
//   - typing saves on its own after a pause with the seq it last synced with,
//     and a body opened and saved without changes round-trips byte-for-byte;
//   - a remote edit elsewhere in the body applies in place (caret kept), and
//     one that overlaps unsaved typing raises the conflict notice;
//   - images render in place and reveal their Markdown under the caret;
//   - task checkboxes toggle the marker; the slash menu inserts blocks;
//   - the selection toolbar formats text;
//   - selected text stays visible in inline code, references and attachments;
//   - each code block copies its literal contents without editing the body;
//   - an empty body's prompt wraps without overlapping and typing starts in place;
//   - a phone-width viewport does not overflow.
//
// Run:  cd e2e && bun body-editor.ts   (SHOTS=dir saves screenshots)
import { strict as assert } from "node:assert";
import { resolve } from "node:path";
import { chromium, type Page } from "playwright";
import { png } from "./png";
import { createServer } from "../web/node_modules/vite/dist/node/index.js";

const root = resolve(import.meta.dir, "../web");
const fixtureId = root + "/src/BodyEditorFixture.svelte";
const SHOTS = process.env.SHOTS;

const BODY = [
  "# Release checklist",
  "",
  "Ship **2.12** once the *editor* lands. See LIF-12 and [the docs](https://lific.dev/docs).",
  "",
  "- [ ] Write the changelog",
  "- [x] Run `cargo test`",
  "- Plain bullet",
  "",
  "> Quotes stay quotes.",
  "",
  "![screenshot|240](/api/attachments/1)",
  "",
  "| Area | Owner |",
  "| --- | --- |",
  "| Web | Blake |",
  "",
  "```rust",
  "fn main() {}",
  "```",
  "",
  "---",
  "",
  "Last line.",
].join("\n");

const fixture = `<script>
  import EditableMarkdown from './lib/EditableMarkdown.svelte';
  import { EditorView } from '@codemirror/view';
  window.__view = () => EditorView.findFromDOM(document.querySelector('.cm-editor'));
  let value = $state(window.__initial);
  let seq = $state(1);
  let ref = $state(null);
  window.__saves = [];
  window.__pending = [];
  window.__remote = (text, s) => { value = text; seq = s; };
  window.__ref = () => ref;
  function onSave(next, expected) {
    window.__saves.push({ next, expected });
    if (window.__manual) return new Promise((r) => window.__pending.push(r));
    seq += 1;
    value = next;
    return Promise.resolve({ ok: true, body: next, seq });
  }
</script>
<main style="max-width: 700px; margin: 40px auto; padding: 0 16px;">
  <EditableMarkdown bind:this={ref} {value} {seq} docId={7} noun="The description" {onSave} />
  <p id="after">After the body</p>
</main>`;

const originalHtml = await Bun.file(root + "/index.html").text();
const html = originalHtml.replace(
  '<script type="module" src="/src/main.ts"></script>',
  `<script type="module">window.__initial = ${JSON.stringify(BODY)}; import {mount} from 'svelte'; import Fixture from '/src/BodyEditorFixture.svelte'; import '/src/app.css'; mount(Fixture,{target:document.getElementById('app')});</script>`,
);
const server = await createServer({
  root,
  logLevel: "error",
  server: { host: "127.0.0.1", port: 0, strictPort: false },
  plugins: [
    {
      name: "body-editor-fixture",
      enforce: "pre",
      resolveId(id) {
        if (id === "/src/BodyEditorFixture.svelte") return fixtureId;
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
  console.error("Body editor test deadline exceeded");
  process.exit(1);
}, 120_000);

const doc = (page: Page) =>
  page.evaluate(() => {
    const view = (window as unknown as { __view(): { state: { doc: { toString(): string } } } }).__view();
    return view.state.doc.toString();
  });
const saves = (page: Page) =>
  page.evaluate(() => (window as unknown as { __saves: { next: string; expected: number }[] }).__saves);
const shot = async (page: Page, name: string) => {
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/${name}.png`, fullPage: true });
};
/** Put the caret at `offset` in the document. */
const caretAt = (page: Page, offset: number) =>
  page.evaluate((pos) => {
    const view = (window as unknown as { __view(): { dispatch(t: unknown): void; focus(): void } }).__view();
    view.focus();
    view.dispatch({ selection: { anchor: pos } });
  }, offset);

let browser;
try {
  await server.listen();
  const executablePath = process.env.PLAYWRIGHT_EXECUTABLE_PATH;
  browser = await chromium.launch(
    executablePath ? { headless: true, executablePath } : { headless: true, channel: "chromium" },
  );
  const page = await browser.newPage({ viewport: { width: 1000, height: 1400 } });
  page.setDefaultTimeout(8_000);
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/api/**", (route) => route.fulfill({ json: [] }));
  await page.route("**/api/issues/resolve/LIF-12", (route) =>
    route.fulfill({ json: { id: 12, identifier: "LIF-12", title: "Ship editor", status: "todo" } }));
  await page.route(/\/api\/.*attachments\/\d+/, (route) => {
    const thumb = new URL(route.request().url()).pathname.endsWith("/thumbnail");
    return route.fulfill({ contentType: "image/png", body: thumb ? png(480, 270) : png(1600, 900) });
  });

  await page.goto(server.resolvedUrls!.local[0]);
  await page.locator(".cm-content").waitFor();

  // ── reads like the page ────────────────────────────────
  const view = await page.evaluate(() => {
    const content = document.querySelector(".cm-content")!;
    return {
      text: content.textContent,
      h1: !!content.querySelector(".cm-md-h1"),
      strong: content.querySelector(".cm-md-strong")?.textContent,
      checkboxes: content.querySelectorAll("input.cm-md-task").length,
      image: !!content.querySelector(".cm-md-image img"),
      table: !!content.querySelector(".cm-md-block table"),
      ref: content.querySelector(".cm-md-ref")?.textContent,
    };
  });
  await shot(page, "1-reading");
  assert.ok(!view.text?.includes("**"), "bold markers are hidden away from the caret");
  assert.ok(!view.text?.includes("# Release"), "the heading marker is hidden");
  assert.ok(view.h1, "the heading is styled");
  assert.equal(view.strong, "2.12");
  assert.equal(view.checkboxes, 2);
  assert.ok(view.image, "the image renders");
  assert.ok(view.table, "the table renders");
  assert.equal(view.ref, "LIF-12");
  assert.equal(await doc(page), BODY, "decorations never touch the text");

  // ── caret reveals syntax ───────────────────────────────
  await caretAt(page, BODY.indexOf("2.12") + 1);
  const revealed = await page.locator(".cm-line").nth(2).textContent();
  assert.ok(revealed?.includes("**2.12**"), `bold markers show under the caret: ${revealed}`);
  await caretAt(page, BODY.indexOf("![screenshot") + 3);
  assert.ok(
    (await page.locator(".cm-content").textContent())?.includes("![screenshot|240](/api/attachments/1)"),
    "the image source shows under the caret",
  );
  assert.equal(await page.locator(".cm-md-image img").count(), 1, "and the image still shows");
  await shot(page, "2-caret-in-image");

  // ── autosave ───────────────────────────────────────────
  await caretAt(page, BODY.length);
  await page.keyboard.type(" Typed.");
  assert.equal((await saves(page)).length, 0, "nothing saves mid-typing");
  await page.waitForFunction(() => (window as unknown as { __saves: unknown[] }).__saves.length === 1, null, {
    timeout: 5_000,
  });
  const first = (await saves(page))[0];
  assert.equal(first.next, BODY + " Typed.");
  assert.equal(first.expected, 1);

  // ── a task checkbox toggles its marker ─────────────────
  await page.locator(".cm-content").blur();
  await page.locator("input.cm-md-task").first().click();
  assert.ok((await doc(page)).includes("- [x] Write the changelog"));

  // ── remote edit applies in place ───────────────────────
  await caretAt(page, BODY.indexOf("Quotes") + 2);
  await page.evaluate(() => (window as unknown as { __ref(): { flush(): Promise<void> } }).__ref().flush());
  const before = await doc(page);
  const remote = before.replace("Last line.", "Last line, edited by an agent.");
  await page.evaluate((t) => (window as unknown as { __remote(t: string, s: number): void }).__remote(t, 99), remote);
  await page.waitForFunction((t) => {
    const v = (window as unknown as { __view(): { state: { doc: { toString(): string } } } }).__view();
    return v.state.doc.toString() === t;
  }, remote);
  const caret = await page.evaluate(() => {
    const v = (window as unknown as { __view(): { state: { selection: { main: { head: number } } } } }).__view();
    return v.state.selection.main.head;
  });
  assert.equal(caret, remote.indexOf("Quotes") + 2, "the caret stays put");
  await page.keyboard.type("zz");
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await doc(page), remote, "undo takes back the person's typing");
  // The step before that in the person's history is the task tick: the
  // remote edit in between is not theirs to undo.
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(
    await doc(page),
    remote.replace("- [x] Write the changelog", "- [ ] Write the changelog"),
    "undo skips the remote edit",
  );
  // A real keyboard reports Shift+Z as "Z"; a lowercase "z" would read as undo.
  await page.keyboard.press("ControlOrMeta+Shift+Z");
  assert.equal(await doc(page), remote, "redo brings the tick back");

  // ── overlapping edit raises a conflict ─────────────────
  await page.evaluate(() => ((window as unknown as { __manual: boolean }).__manual = true));
  await caretAt(page, remote.indexOf("Quotes stay") + "Quotes stay".length);
  await page.keyboard.type(" mostly");
  await page.evaluate(
    (t) => (window as unknown as { __remote(t: string, s: number): void }).__remote(t, 120),
    remote.replace("Quotes stay quotes.", "Quotes are gone."),
  );
  await page.locator(".em-conflict").waitFor();
  await shot(page, "3-conflict");
  await page.getByRole("button", { name: "Keep mine" }).click();
  await page.waitForFunction(() => (window as unknown as { __pending: unknown[] }).__pending.length === 1);
  const kept = (await saves(page)).at(-1)!;
  assert.ok(kept.next.includes("Quotes stay mostly quotes."));
  assert.equal(kept.expected, 120);
  await page.evaluate(() => {
    const w = window as unknown as { __pending: ((r: unknown) => void)[]; __manual: boolean; __saves: { next: string }[] };
    w.__manual = false;
    w.__pending[0]({ ok: true, body: w.__saves.at(-1)!.next, seq: 121 });
  });
  await page.locator(".em-conflict").waitFor({ state: "detached" });

  // ── slash menu ─────────────────────────────────────────
  const end = (await doc(page)).length;
  await caretAt(page, end);
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("/check");
  await page.locator(".cm-tooltip-autocomplete").waitFor();
  // CodeMirror ignores Enter for the first 75 ms a completion list is open.
  await page.waitForTimeout(120);
  await shot(page, "4-slash");
  await page.keyboard.press("Enter");
  await page.keyboard.type("New task");
  assert.ok((await doc(page)).endsWith("\n\n- [ ] New task"), JSON.stringify((await doc(page)).slice(-40)));

  // ── selection toolbar ──────────────────────────────────
  await page.keyboard.down("Shift");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.up("Shift");
  await page.locator(".fmt").waitFor();
  await shot(page, "5-toolbar");
  await page.getByRole("button", { name: "Bold" }).click();
  assert.ok((await doc(page)).endsWith("- [ ] New **task**"));

  // ── phone width ────────────────────────────────────────
  await page.setViewportSize({ width: 390, height: 1400 });
  await page.locator(".cm-content").blur();
  await shot(page, "6-phone");
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);

  // ── a wide table stays inside the column ───────────────
  // The table scrolls in its own box; it must not widen the editor, or every
  // paragraph wraps at the table's width and runs past the column.
  await page.setViewportSize({ width: 1000, height: 1400 });
  await page.evaluate(() => (window as unknown as { __ref(): { flush(): Promise<void> } }).__ref().flush());
  const cells = Array.from({ length: 14 }, (_, i) => `Column ${i} with a fairly long header`);
  const wide = [
    "A paragraph long enough to wrap several times over. ".repeat(8),
    "",
    `| ${cells.join(" | ")} |`,
    `| ${cells.map(() => "---").join(" | ")} |`,
    `| ${cells.map((c) => c.toUpperCase()).join(" | ")} |`,
  ].join("\n");
  await page.evaluate((t) => (window as unknown as { __remote(t: string, s: number): void }).__remote(t, 500), wide);
  await page.locator(".cm-md-block table").waitFor();
  await shot(page, "7-wide-table");
  const widths = await page.evaluate(() => {
    const main = document.querySelector("main")!;
    const cs = getComputedStyle(main);
    const column = main.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
    const table = document.querySelector(".cm-md-block table")!;
    return {
      column,
      content: document.querySelector(".cm-content")!.getBoundingClientRect().width,
      line: document.querySelector(".cm-line")!.getBoundingClientRect().width,
      table: table.getBoundingClientRect().width,
      tableScrolls: table.scrollWidth > table.clientWidth,
    };
  });
  assert.ok(widths.content <= widths.column + 1, `editor fits the column: ${JSON.stringify(widths)}`);
  assert.ok(widths.line <= widths.column + 1, `paragraphs wrap at the column: ${JSON.stringify(widths)}`);
  assert.ok(widths.table <= widths.column + 1, `the table fits the column: ${JSON.stringify(widths)}`);
  assert.ok(widths.tableScrolls, "the table scrolls sideways in its own box");

  // ── an empty body's prompt wraps legibly ───────────────
  const blankHeight = await page.evaluate(() => {
    const blank = document.querySelector(".cm-line.cm-md-blank")!;
    return parseFloat(getComputedStyle(blank).lineHeight) / parseFloat(getComputedStyle(blank).fontSize);
  });
  assert.ok(Math.abs(blankHeight - 0.75) < 0.01, `blank lines keep their short height: ${blankHeight}`);
  await page.setViewportSize({ width: 320, height: 900 });
  await page.locator(".cm-content").blur();
  await page.evaluate(() => (window as unknown as { __remote(t: string, s: number): void }).__remote("", 501));
  await page.locator(".cm-placeholder").waitFor();
  const promptRows = () =>
    page.evaluate(() => {
      const range = document.createRange();
      range.selectNodeContents(document.querySelector(".cm-placeholder") ?? document.querySelector(".cm-line")!);
      return [...range.getClientRects()].map((r) => ({ top: r.top, bottom: r.bottom }));
    });
  const resting = await promptRows();
  await shot(page, "8-empty-prompt");
  assert.ok(resting.length > 1, `the prompt wraps at 320px: ${JSON.stringify(resting)}`);
  for (let i = 1; i < resting.length; i++) {
    assert.ok(resting[i].top >= resting[i - 1].bottom - 1, `prompt lines do not overlap: ${JSON.stringify(resting)}`);
  }
  await page.locator(".cm-content").focus();
  assert.deepEqual(await promptRows(), resting, "focus does not move the prompt");
  await page.keyboard.type("R");
  assert.equal((await promptRows())[0].top, resting[0].top, "the first character stands where the prompt did");
  await page.evaluate(() => (window as unknown as { __ref(): { flush(): Promise<void> } }).__ref().flush());
  await page.setViewportSize({ width: 1000, height: 1400 });

  // ── copy fenced code ───────────────────────────────────
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const text = "  one line  ";
  const markdown = "See [link](url)\n\n  Use `code` here.";
  const blocks = [
    ["```text\n" + text + "\n```", text],
    ["```markdown\n" + markdown + "\n```", markdown],
    ["> ```\n> first\n>\n>   more\n> ```", "first\n\n  more"],
    ["- Steps\n\n  ~~~sh\n  echo hi\n    nested\n  ~~~", "echo hi\n  nested"],
    ["  ```\n  one\n   two\n\n  ```", "one\n two\n"],
    ["```\n\n```", ""],
    ["```text\nstill typing", "still typing"],
  ];
  const fences = ["Before", ...blocks.map(([source]) => source)].join("\n\n");
  const saveCount = (await saves(page)).length;
  await page.evaluate((t) => {
    // The mounted fixture exposes remote updates on window.
    const fixture = window as Window & { __remote(text: string, seq: number): void };
    fixture.__remote(t, 600);
  }, fences);
  const copy = page.getByRole("button", { name: "Copy code", exact: true });
  await copy.last().waitFor();
  assert.equal(await copy.count(), blocks.length);
  await caretAt(page, fences.indexOf(text));
  await page.keyboard.press("Shift+ArrowRight");
  for (const [index, [, expected]] of blocks.entries()) {
    if (index === 1) await copy.nth(index).press("Enter");
    else await copy.nth(index).click();
    await page.waitForFunction(async (value) => (await navigator.clipboard.readText()) === value, expected);
    if (index === 0) {
      assert.ok(await page.locator(".cm-content").evaluate((el) => el === document.activeElement));
      assert.equal(await page.evaluate(() => window.getSelection()?.toString()), " ");
    }
  }
  await page.evaluate(() => {
    // Flush the fixture's editor so a pending autosave cannot escape the assertion.
    const fixture = window as Window & { __ref(): { flush(): Promise<void> } };
    return fixture.__ref().flush();
  });
  assert.equal(await doc(page), fences);
  assert.equal((await saves(page)).length, saveCount, "copying does not save");

  // ── selection shows inside inline fills ────────────────
  // CodeMirror draws the selection behind the text, so an opaque background on
  // an inline element hides it. Compare pixels with and without a selection.
  const inline = "Before\n\nRun `cargo test` for LIF-12, see [notes.txt](/api/attachments/2).";
  await page.evaluate((t) => (window as unknown as { __remote(t: string, s: number): void }).__remote(t, 601), inline);
  await page.locator(".cm-md-attachment").waitFor();
  await page.addStyleTag({ content: ".cm-cursorLayer, .fmt { display: none !important }" });
  // The share of pixels that differ: a hidden selection still leaks a few
  // around the rounded corners, so "any difference" is not enough.
  const changedShare = (a: Buffer, b: Buffer) =>
    page.evaluate(
      async (shots) => {
        const [before, after] = await Promise.all(
          shots.map(async (data) => {
            const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
            const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d")!;
            context.drawImage(bitmap, 0, 0);
            return context.getImageData(0, 0, bitmap.width, bitmap.height).data;
          }),
        );
        let changed = 0;
        for (let i = 0; i < before.length; i += 4) {
          if ([0, 1, 2].some((c) => before[i + c] !== after[i + c])) changed++;
        }
        return changed / (before.length / 4);
      },
      [a.toString("base64"), b.toString("base64")],
    );
  for (const [selector, word] of [
    [".cm-md-code", "cargo test"],
    [".cm-md-ref", "LIF-12"],
    [".cm-md-attachment", "notes.txt"],
  ]) {
    const from = inline.indexOf(word);
    const target = page.locator(selector).first();
    await caretAt(page, from);
    await page.locator(".cm-selectionBackground").waitFor({ state: "detached" });
    const unselected = await target.screenshot();
    await page.evaluate(
      ([anchor, head]) => {
        const view = (window as unknown as { __view(): { dispatch(t: unknown): void } }).__view();
        view.dispatch({ selection: { anchor, head } });
      },
      [from, from + word.length],
    );
    await page.locator(".cm-selectionBackground").first().waitFor({ state: "attached" });
    const share = await changedShare(unselected, await target.screenshot());
    assert.ok(share > 0.4, `the selection shows in ${selector}: ${share.toFixed(2)} of its pixels changed`);
  }

  // Unselected, a reference stays readable on its fill in every accent.
  await caretAt(page, 0);
  await page.locator(".cm-selectionBackground").waitFor({ state: "detached" });
  for (const theme of ["light", "dark"]) {
    for (const accent of ["indigo", "teal", "rose", "amber", "green", "violet"]) {
      await page.evaluate(
        ([theme, accent]) => {
          document.documentElement.classList.toggle("dark", theme === "dark");
          document.documentElement.dataset.accent = accent;
        },
        [theme, accent],
      );
      const chip = page.locator(".cm-md-ref").first();
      const contrast = await chip.evaluate(async (el, data) => {
        const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
        const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d")!;
        context.drawImage(bitmap, 0, 0);
        const fill = context.getImageData(3, Math.floor(bitmap.height / 2), 1, 1).data;
        context.fillStyle = getComputedStyle(el).color;
        context.fillRect(0, 0, 1, 1);
        const ink = context.getImageData(0, 0, 1, 1).data;
        const luminance = (c: Uint8ClampedArray) => {
          const [r, g, b] = [c[0], c[1], c[2]].map((v) => {
            const s = v / 255;
            return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
          });
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const [a, b] = [luminance(fill), luminance(ink)];
        return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      }, (await chip.screenshot({ animations: "disabled" })).toString("base64"));
      assert.ok(contrast >= 4.5, `${accent} ${theme}: reference contrast ${contrast.toFixed(2)}`);
    }
  }

  assert.deepEqual(errors, []);
  console.log("body editor: ok");
} finally {
  clearTimeout(deadline);
  await browser?.close();
  await server.close();
}
process.exit(0);
