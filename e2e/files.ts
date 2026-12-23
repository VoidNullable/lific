#!/usr/bin/env bun
/**
 * The project Files page: search, previews, the viewer, source links,
 * filters, deleting and pending cleanup.
 *
 * Runs the real binary on the dock fixture's PAY project with a few more
 * uploads (Unicode names, `100%_done.png`, a file only a comment uses, one on
 * a page, one nothing uses), and checks that:
 *
 *   1. `/` focuses search, which matches names literally and in any case, and
 *      keeps focus while its results land;
 *   2. rows load thumbnails, never a large original, in a box of fixed size;
 *   3. an image opens in the lightbox and a log in the text viewer, and
 *      closing either returns focus to the row;
 *   4. a comment's file links to that comment, also at 390 and 320 px;
 *   5. a filter that matches nothing says so and clears itself;
 *   6. deleting asks first, and Pending cleanup shows only when it has files;
 *   7. a viewer and a signed-out reader get the page without Delete, and an
 *      empty project says so without search or filters;
 *
 * and, against mocked listings (the server limits uploads per minute), that a
 * slow older answer never replaces a newer one, that every uploader is
 * offered before their rows load, and that Load more survives a repeated row.
 *
 * Run:  cd e2e && bun files.ts      Binary: $LIFIC_BIN, else target/debug/lific
 * (it serves web/dist from disk, so build the web UI first).
 * Screenshots: $SHOTS, when set.
 */
import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium, type Browser, type BrowserContext, type Page } from "playwright";
import { ADMIN, EMPTY, PASSWORD, POPULATED, startFixture, type Fixture } from "./dock-fixture";
import { png } from "./png";

const BIN = process.env.LIFIC_BIN ?? join(resolve(import.meta.dir, ".."), "target", "debug", "lific");
const SHOTS = process.env.SHOTS;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });

const row = (page: Page, name: string) => page.locator("[data-file-row]", { has: page.getByRole("button", { name: `Open ${name}`, exact: true }) });
const names = (page: Page) => page.locator("[data-file-row] .name").allTextContents();
const search = (page: Page) => page.getByRole("textbox", { name: "Search files" });

async function until(what: string, check: () => Promise<boolean>) {
  const deadline = Date.now() + 8_000;
  while (!(await check())) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await Bun.sleep(40);
  }
}

async function shot(page: Page, name: string) {
  if (SHOTS) await page.screenshot({ path: join(SHOTS, `${name}.png`), caret: "hide" });
}

async function context(browser: Browser, f: Fixture, token: string | null, width = 1440, height = 900): Promise<BrowserContext> {
  const phone = width < 768;
  const ctx = await browser.newContext({
    viewport: { width, height }, deviceScaleFactor: phone ? 2 : 1, isMobile: phone, hasTouch: phone,
    colorScheme: phone ? "dark" : "light", reducedMotion: "reduce", serviceWorkers: "block",
  });
  ctx.setDefaultTimeout(8_000);
  await ctx.addInitScript((theme) => localStorage.setItem("lific_theme", theme), phone ? "dark" : "light");
  if (token) await ctx.addCookies([{ name: "lific_token", value: token, url: f.base, httpOnly: true, sameSite: "Lax" }]);
  return ctx;
}

async function openFiles(ctx: BrowserContext, f: Fixture, project = POPULATED): Promise<Page> {
  const page = await ctx.newPage();
  page.on("pageerror", (e) => { console.error(`page error: ${e.message}`); process.exitCode = 1; });
  await page.goto(`${f.base}/#/${project}/files`);
  await page.locator("[data-file-row], [data-testid=files-empty]").first().waitFor();
  return page;
}

async function seed(f: Fixture, browser: Browser) {
  const login = async (identity: string) => {
    const res = await fetch(`${f.base}/api/auth/login`, {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ identity, password: PASSWORD }),
    });
    const token = res.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean);
    if (!token) throw new Error(`login ${identity}: ${res.status}`);
    return token;
  };
  const max = await login("max");
  const call = async (token: string, method: string, path: string, body?: unknown) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method, headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body: body ? JSON.stringify(body) : undefined,
    });
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status} ${await res.text()}`);
    return res.json();
  };
  const upload = async (name: string, type: string, bytes: BlobPart, link: [string, number] | null, token = f.token) => {
    const form = new FormData();
    form.append("file", new File([bytes], name, { type }));
    if (link) { form.append("entity_type", link[0]); form.append("entity_id", String(link[1])); }
    const res = await fetch(`${f.base}/api/attachments`, { method: "POST", headers: { Authorization: `Bearer ${token}` }, body: form });
    if (!res.ok) throw new Error(`upload ${name}: ${res.status} ${await res.text()}`);
    return (await res.json()).id as number;
  };
  // A drawn screen, so the screenshots show whether a preview is recognizable.
  const painter = await browser.newPage();
  const screen = async (hue: number) => Buffer.from(await painter.evaluate((hue) => {
    const c = Object.assign(document.createElement("canvas"), { width: 1280, height: 800 });
    const g = c.getContext("2d")!;
    g.fillStyle = `hsl(${hue} 60% 94%)`; g.fillRect(0, 0, 1280, 800);
    g.fillStyle = `hsl(${hue} 55% 45%)`; g.fillRect(0, 0, 1280, 120); g.fillRect(80, 200, 520, 380);
    g.fillStyle = `hsl(${hue} 30% 70%)`; for (let y = 200; y < 700; y += 80) g.fillRect(680, y, 480, 36);
    return c.toDataURL("image/png").split(",")[1];
  }, hue), "base64");
  const issue = f.ids.issues;
  const comment = await call(f.token, "POST", `/issues/${issue.coupon.id}/comments`, { content: "The console output is attached." });
  await upload("100%_done.png", "image/png", await screen(210), ["issue", issue.reqid.id]);
  await upload("100X_done.png", "image/png", await screen(20), ["issue", issue.pilot.id]);
  await upload("Übersicht Straße.pdf", "application/pdf", "%PDF-1.4\n1 0 obj\n<<>>\nendobj\n%%EOF\n", ["issue", issue.vat.id]);
  await upload("отчёт.txt", "text/plain", "Все возвраты проверены.\n", ["page", f.ids.pages.runbook]);
  await upload("coupon-console.log", "text/plain", "POST /checkout 200\ncoupon: null\n".repeat(20), ["comment", comment.id], max);
  await upload("store-badge.png", "image/png", png(64, 48), ["issue", issue.receipt.id], max);
  const long = "Checkout after the 3-D Secure challenge, with the coupon missing from the order summary on a narrow phone.png";
  const shared = await upload(long, "image/png", await screen(150), ["issue", issue.coupon.id], max);
  await call(f.token, "PUT", `/issues/${issue.history.id}`, { description: `![again](/api/attachments/${shared})` });
  await painter.close();
  return { max, upload, long, commentId: comment.id as number, call };
}

const scratch = mkdtempSync(join(tmpdir(), "files-e2e-"));
let fixture: Fixture | undefined;
let browser: Browser | undefined;
try {
  const f = (fixture = await startFixture(BIN, scratch));
  browser = await chromium.launch();
  const s = await seed(f, browser);

  // ── Search, previews and the viewer ─────────────────────────────────
  const ctx = await context(browser, f, f.token);
  const page = await openFiles(ctx, f);
  const originals: string[] = [];
  page.on("request", (r) => { if (r.resourceType() === "image" && /\/api\/attachments\/\d+$/.test(r.url())) originals.push(r.url()); });
  await page.reload();
  await row(page, "100%_done.png").waitFor();
  assert.equal((await names(page)).length, 8);
  assert.equal(await page.getByText("Pending cleanup").count(), 0, "no cleanup section without anything to clean up");
  await page.waitForFunction(() => {
    const images = [...document.querySelectorAll<HTMLImageElement>("[data-file-row] img")];
    return images.length === 5 && images.every((i) => i.complete && i.naturalWidth > 0);
  });
  assert.equal(originals.length, 1, "only the 64 px image, which has no thumbnail, loads its original");
  const boxes = await page.locator(".thumb").evaluateAll((els) => [...new Set(els.map((e) => `${e.getBoundingClientRect().width}x${e.getBoundingClientRect().height}`))]);
  assert.equal(boxes.length, 1, `every preview box has one size: ${boxes}`);
  await shot(page, "list-desktop");
  await row(page, "100%_done.png").hover();
  await shot(page, "hover-desktop");

  await page.locator("body").press("/");
  assert.ok(await search(page).evaluate((el) => el === document.activeElement), "/ focuses search");
  for (const [text, expected] of [["100%_D", "100%_done.png"], ["übersicht", "Übersicht Straße.pdf"], ["ОТЧ", "отчёт.txt"]]) {
    await search(page).fill("");
    await search(page).pressSequentially(text, { delay: 15 });
    await until(`only ${expected}`, async () => (await names(page)).join("|") === expected);
    assert.equal(await search(page).inputValue(), text);
    assert.ok(await search(page).evaluate((el) => el === document.activeElement), "results leave the focus in search");
  }
  assert.match(await page.getByTestId("files-totals").innerText(), /^1\s/);
  await shot(page, "search-desktop");
  await search(page).fill("nothing%here");
  await page.getByText('No files match "nothing%here"').waitFor();
  assert.equal(await page.getByText("No files here yet").count(), 0);
  await shot(page, "no-match-desktop");
  await page.getByRole("button", { name: "Clear search" }).last().click();
  await until("the whole list", async () => (await names(page)).length === 8);
  await search(page).fill("100%");
  await search(page).press("Enter");
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Open 100%_done.png");
  await page.keyboard.press("Enter");
  await page.getByRole("dialog", { name: "Image preview" }).waitFor();
  await page.waitForTimeout(200);
  await shot(page, "lightbox-desktop");
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Open 100%_done.png");
  await page.locator("body").press("/");
  await search(page).press("Escape");
  await until("the whole list", async () => (await names(page)).length === 8);

  await row(page, "coupon-console.log").getByRole("button", { name: /^Open/ }).click();
  const dialog = page.getByTestId("file-dialog");
  await dialog.getByText("coupon: null").first().waitFor();
  await shot(page, "viewer-desktop");
  await page.keyboard.press("/");
  assert.ok(!(await search(page).evaluate((el) => el === document.activeElement)), "the page's shortcuts wait behind the viewer");
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "detached" });
  await page.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Open coupon-console.log");

  // Details for an image: every use, then its picture full screen on top.
  await row(page, s.long).getByRole("button", { name: /1 more place uses/ }).click();
  await dialog.getByRole("link", { name: /PAY-9/ }).waitFor();
  await shot(page, "details-desktop");
  await dialog.locator("img").click();
  await page.getByRole("dialog", { name: "Image preview" }).waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("dialog", { name: "Image preview" }).waitFor({ state: "detached" });
  assert.ok(await dialog.isVisible(), "Escape closes only the picture");
  await dialog.getByRole("button", { name: "Close" }).click();
  console.log("files search, previews and viewer: ok");

  // ── Filters ─────────────────────────────────────────────────────────
  await page.keyboard.press("f");
  const filter = page.getByTestId("files-filter");
  await filter.waitFor();
  assert.deepEqual(await filter.getByRole("group", { name: "Uploaded by" }).getByRole("button").allTextContents(), ["Anyone", ADMIN, "max"]);
  await shot(page, "filter-desktop");
  await filter.getByRole("button", { name: "PDF" }).click();
  await filter.getByRole("button", { name: "max" }).click();
  await page.getByText("No PDFs from max", { exact: true }).waitFor();
  await page.keyboard.press("Escape");
  await filter.waitFor({ state: "detached" });
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "Filter and sort");
  await shot(page, "no-filter-match-desktop");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await until("the whole list", async () => (await names(page)).length === 8);
  console.log("files filters: ok");

  // ── Deleting and cleanup ────────────────────────────────────────────
  const act = async (name: string, item: string) => {
    await row(page, name).getByRole("button", { name: /^Actions/ }).click();
    await page.getByRole("menuitem", { name: item }).click();
  };
  await act("100X_done.png", "Delete");
  await page.getByText("Removes the file and its 1 reference.").waitFor();
  await shot(page, "delete-desktop");
  await page.keyboard.press("Escape");
  assert.equal(await page.getByText("Removes the file").count(), 0);
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "Actions for 100X_done.png");
  assert.equal((await names(page)).length, 8, "Escape deletes nothing");
  await act("100X_done.png", "Delete");
  await page.getByRole("group", { name: /^Delete/ }).getByRole("button", { name: "Delete" }).click();
  await until("the row to go", async () => !(await names(page)).includes("100X_done.png"));
  await s.upload("never-attached.txt", "text/plain", "draft\n", null, s.max);
  await page.reload();
  const cleanup = page.getByTestId("files-cleanup");
  await cleanup.getByRole("button", { name: /Pending cleanup/ }).click();
  await cleanup.getByText("never-attached.txt").waitFor();
  await shot(page, "cleanup-desktop");
  console.log("files deleting and cleanup: ok");

  // ── Phones, a viewer, a signed-out reader, an empty project ─────────
  for (const width of [390, 320]) {
    const small = await context(browser, f, f.token, width, width === 390 ? 844 : 640);
    const phone = await openFiles(small, f);
    const source = row(phone, "coupon-console.log").getByRole("link");
    await source.scrollIntoViewIfNeeded();
    assert.ok(await source.isVisible());
    assert.equal(await source.getAttribute("href"), `#/${POPULATED}/issues/${f.ids.issues.coupon.identifier}?comment=${s.commentId}`);
    assert.ok(await search(phone).isVisible(), "search needs no extra tap on a phone");
    assert.ok(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll("main, .files-pane")].every((e) => e.scrollWidth <= e.clientWidth)), `no sideways scroll at ${width}`);
    await phone.locator(".files-pane").evaluate((el) => el.scrollTo(0, 0));
    await phone.waitForTimeout(200);
    await shot(phone, `list-${width}`);
    await phone.getByRole("button", { name: "Filter and sort" }).tap();
    await phone.getByTestId("files-filter").getByRole("button", { name: "Images" }).tap();
    await shot(phone, `filter-${width}`);
    await phone.keyboard.press("Escape");
    await until("only images", async () => !(await names(phone)).includes("coupon-console.log"));
    await shot(phone, `filtered-${width}`);
    await phone.getByRole("button", { name: "Clear", exact: true }).tap();
    await row(phone, "coupon-console.log").getByRole("button", { name: /^Open/ }).tap();
    await phone.getByTestId("file-dialog").getByText("coupon: null").first().waitFor();
    await shot(phone, `viewer-${width}`);
    await phone.getByTestId("file-dialog").getByRole("link", { name: /\(comment\)/ }).tap();
    await phone.waitForURL(/comment=/);
    await small.close();
  }

  const project = (await s.call(f.token, "GET", "/projects")).find((p: { identifier: string }) => p.identifier === POPULATED).id;
  const maxId = (await s.call(s.max, "GET", "/auth/me")).id;
  // The same person as a viewer keeps Delete on their own upload only.
  await s.call(f.token, "PATCH", `/projects/${project}/members/${maxId}`, { role: "viewer" });
  const viewer = await context(browser, f, s.max);
  const viewing = await openFiles(viewer, f);
  for (const [name, mine] of [["100%_done.png", false], ["coupon-console.log", true]] as const) {
    await row(viewing, name).getByRole("button", { name: /^Actions/ }).click();
    await viewing.getByRole("menuitem", { name: "Download" }).waitFor();
    assert.equal(await viewing.getByRole("menuitem", { name: "Delete" }).count(), mine ? 1 : 0, `${name} for a viewer`);
    await viewing.keyboard.press("Escape");
  }
  await viewer.close();

  const anon = await context(browser, f, null);
  const reader = await openFiles(anon, f);
  await search(reader).fill("100%");
  await until("the reader's match", async () => (await names(reader)).join() === "100%_done.png");
  await row(reader, "100%_done.png").getByRole("button", { name: /^Actions/ }).click();
  assert.deepEqual((await reader.getByRole("menuitem").allTextContents()).map((t) => t.trim()), ["Open", "Details", "Download"]);
  await reader.keyboard.press("Escape");
  await search(reader).fill("");
  await until("the reader's list", async () => (await names(reader)).length === 7);
  assert.equal(await reader.getByText("Pending cleanup").count(), 0);
  await shot(reader, "signed-out-desktop");
  await anon.close();

  const none = await openFiles(ctx, f, EMPTY);
  await none.getByText("No files here yet").waitFor();
  assert.equal(await search(none).count(), 0);
  await none.close();
  console.log("files phones, readers and empty project: ok");

  // ── Mocked listings: racing answers, paging, uploader choices ───────
  const file = (id: number, filename: string) => ({
    id, filename, mime: "text/plain", mime_class: "text", size_bytes: 1000, width: null, height: null, has_thumbnail: false,
    uploader_id: 1, uploader: ADMIN, uploader_display_name: null, created_at: "2026-12-01 10:00:00", entities: [],
  });
  const many = Array.from({ length: 80 }, (_, i) => file(1000 - i, `replay-${String(i).padStart(3, "0")}.log`));
  const answered: string[] = [];
  await page.route(/\/api\/projects\/\d+\/attachments\?/, async (route) => {
    const q = new URL(route.request().url()).searchParams;
    const text = q.get("search") ?? "", offset = Number(q.get("offset"));
    if (text === "r") await Bun.sleep(900);
    const rows = text ? [file(text.length, `answer for ${text}`)] : offset ? many.slice(offset - 1) : many.slice(0, 50);
    answered.push(text);
    await route.fulfill({ json: { items: rows, has_more: !text && !offset, total_count: text ? 1 : 80, total_bytes: 80_000, uploaders: [ADMIN, "zoe"] } }).catch(() => {});
  });
  await page.reload();
  await until("the first page", async () => (await names(page)).length === 50);
  await page.getByRole("button", { name: "Load more" }).click();
  await until("both pages, one row once", async () => (await names(page)).length === 80);
  await page.getByRole("button", { name: "Filter and sort" }).click();
  await filter.getByRole("button", { name: "zoe" }).waitFor();
  await page.keyboard.press("Escape");
  await search(page).fill("r");
  await page.waitForTimeout(300);
  await search(page).fill("replay");
  await until("the newer answer", async () => (await names(page)).join() === "answer for replay");
  await until("the slow answer to arrive", async () => answered.includes("r"));
  await page.waitForTimeout(150);
  assert.deepEqual(await names(page), ["answer for replay"], "an older answer never replaces a newer one");
  assert.equal(await search(page).inputValue(), "replay");
  console.log("files races and paging: ok");
} finally {
  await browser?.close();
  await fixture?.stop();
  rmSync(scratch, { recursive: true, force: true });
}
console.log("files: all checks passed");
