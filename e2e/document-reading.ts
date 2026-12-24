/** Run with `bun run document-reading` after building web/dist and the server.
 *  These checks exercise the actual issue and page routes, including files
 *  which aren't in the window of comments the browser has loaded. */
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Browser, type Page } from "playwright";
import { startFixture, type Fixture } from "./dock-fixture";
import { png } from "./png";

async function seed({ base, token, ids }: Fixture) {
  const headers = { Authorization: `Bearer ${token}` };
  async function request(path: string, data?: object, method = data ? "POST" : "GET") {
    const response = await fetch(`${base}/api${path}`, {
      method, headers: { ...headers, "Content-Type": "application/json" },
      body: data && JSON.stringify(data),
    });
    assert.ok(response.ok, `${method} ${path}: ${response.status}`);
    return response.json();
  }
  async function upload(file: File, issueId?: number) {
    const form = new FormData();
    form.append("file", file);
    if (issueId) {
      form.append("entity_type", "issue");
      form.append("entity_id", String(issueId));
    }
    const res = await fetch(`${base}/api/attachments`, { method: "POST", headers, body: form });
    assert.ok(res.ok, `upload ${file.name}: ${res.status}`);
    return (await res.json()).id as number;
  }

  const { retry, history } = ids.issues;
  // retry has one completed prerequisite and one direct, unreferenced PNG.
  await request("/issues/link", { source: history.identifier, target: retry.identifier, relation_type: "blocks" });
  const log = await upload(new File(["one\ntwo\nthree\n"], "replay.txt", { type: "text/plain" }), retry.id);
  const photos: number[] = [];
  for (let i = 0; i < 4; i++) {
    const file = new File([png(100 + i, 50)], `step-${i}.png`, { type: "image/png" });
    photos.push(await upload(file, i === 0 ? retry.id : undefined));
  }
  const gallery = photos.map((id, i) => `![Step ${i}](/api/attachments/${id})`).join("\n\n");
  const comments = `/issues/${retry.id}/comments`;
  const old = await request(comments, { content: "First run:\n\n" + gallery });
  for (let i = 0; i < 55; i++) await request(comments, { content: `Replay ${i}` });
  await request(comments, { kind: "decision", content: "Keep the first run." });

  const page = await request(`/pages/${ids.pages.runbook}`);
  const content = page.content + "\n\n## Repeat\n\n" + "Check the ledger.\n\n".repeat(38);
  await request(`/pages/${page.id}`, { content }, "PUT");
  const note = await request(`/pages/${page.id}/comments`, { content: "Screenshots:\n\n" + gallery });
  // An entire newer window keeps the photo outside the loaded discussion.
  for (let i = 0; i < 50; i++) await request(`/pages/${page.id}/comments`, { content: `Store ${i} finished.` });
  return { log, old, page, content, note, request };
}

async function exercise(browser: Browser, f: Fixture) {
  const { log, old, page: book, content, note, request } = await seed(f);
  const errors: string[] = [];
  const issueUrl = `${f.base}/PAY/issues/${f.ids.issues.retry.identifier}`;
  const pageUrl = `${f.base}/PAY/pages/${book.id}`;
  async function open(signedIn: boolean, width: number): Promise<Page> {
    const mobile = width < 768;
    const page = await browser.newPage({
      viewport: { width, height: mobile ? 752 : 850 }, hasTouch: mobile, isMobile: mobile,
      reducedMotion: "reduce",
    });
    if (signedIn) await page.context().addCookies([{ name: "lific_token", value: f.token, url: f.base, httpOnly: true }]);
    await page.route("https://fonts.googleapis.com/**", (route) => route.fulfill({ contentType: "text/css", body: "" }));
    page.on("pageerror", (e) => errors.push(e.message));
    page.setDefaultTimeout(8000);
    return page;
  }

  const p = await open(true, 1400);
  await p.goto(issueUrl);
  const details = p.locator("#document-details");
  const thread = p.getByRole("region", { name: "Discussion" });
  const files = p.getByRole("dialog", { name: "Files", exact: true });
  const count = p.locator("[data-document-files]");
  await p.getByRole("button", { name: "6 files", exact: true }).waitFor();
  assert.ok(await details.isHidden());
  assert.equal(await p.getByTestId("issue-hold-blocker").count(), 1);
  await p.getByTestId("issue-hold-blocker").getByText(f.ids.issues.history.identifier).waitFor();
  for (const [key, selector] of [["s", ".summary-line .prop-menu"], ["p", ".prop-menu"], ["m", ".prop-menu"],
    ["l", 'input[placeholder="Filter or create…"]'], ["d", 'input[type="date"]']]) {
    await p.keyboard.press(key);
    const picker = p.locator(selector);
    await picker.waitFor();
    assert.ok(await picker.evaluate((el) => el.contains(document.activeElement)), key);
    await p.keyboard.press("Escape");
    await picker.waitFor({ state: "hidden" });
    assert.equal(await details.isVisible(), key !== "s");
  }
  await p.keyboard.press("Escape");
  await details.waitFor({ state: "hidden" });
  assert.match(await p.locator(".files-other").innerText(), /replay\.txt/);
  console.log("ok   cancelled prerequisites, field shortcuts and layered Escape");

  await thread.getByLabel("Show comments").selectOption("decisions");
  await thread.getByText("Keep the first run.").waitFor();
  const draft = thread.locator("textarea");
  await draft.fill("Keep this draft");
  await thread.getByRole("button", { name: /^Activity/ }).click();
  await thread.getByRole("region", { name: "Activity" }).waitFor();
  assert.equal(await p.locator(`#comment-${old.id}`).count(), 0);
  await count.click();
  assert.equal(await files.locator(".files__tile").count(), 6);
  await files.getByRole("button", { name: `Go to comment #${old.id}` }).click();
  const target = p.locator(`#comment-${old.id}`);
  await p.locator(`#comment-${old.id}:focus`).waitFor();
  await p.waitForURL(new RegExp(`comment=${old.id}$`));
  assert.equal(await thread.getByLabel("Show comments").inputValue(), "latest");
  assert.equal(await draft.inputValue(), "Keep this draft");
  const group = target.locator(".comment-pictures");
  assert.equal(await group.locator("img:visible").count(), 3);
  const picture = group.getByRole("button", { name: "Open image: Step 0" });
  await picture.press("Enter");
  const preview = p.getByRole("dialog", { name: "Image preview" });
  await preview.waitFor();
  await p.keyboard.press("ArrowLeft");
  await preview.locator('img[alt="Step 3"]').waitFor();
  await p.keyboard.press("Escape");
  await preview.waitFor({ state: "hidden" });
  assert.ok(await picture.evaluate((el) => document.activeElement === el));
  await group.getByText("Show all 4 images").click();
  assert.equal(await group.locator("img:visible").count(), 4);
  await group.getByText("Show fewer images").click();
  // Simulate short responses, as with large comments. A deep link stops
  // after five automatic requests and offers a way to continue by hand.
  let olderRequests = 0;
  const pages = /\/api\/issues\/\d+\/comments\?.*before_id=/;
  await p.route(pages, (route) => {
    const url = new URL(route.request().url());
    if (++olderRequests <= 5) url.searchParams.set("limit", "1");
    return route.continue({ url: url.href });
  });
  await p.reload();
  const more = thread.getByRole("button", { name: "Load older comments" });
  await thread.getByText(`Comment #${old.id} is outside the loaded discussion.`).waitFor();
  assert.equal(olderRequests, 5);
  assert.ok(await more.evaluate((el) => document.activeElement === el));
  await more.click();
  await p.locator(`#comment-${old.id}:focus`).waitFor();
  await p.unroute(pages);
  console.log("ok   Files reaches an older comment through a filter and Activity, keeps the draft and reloads the link");

  await p.goto(`${issueUrl}#att${log}-L2`);
  await files.locator('.tv__row--sel[data-line="2"]').getByText("two").waitFor();
  await files.getByRole("button", { name: "Delete replay.txt" }).click();
  await files.getByText(/Removes the file and its 1 reference/).waitFor();
  await files.getByRole("button", { name: "Delete", exact: true }).click();
  await files.getByRole("heading", { name: "5 files" }).waitFor();
  await p.keyboard.press("Escape");
  await p.getByRole("button", { name: "5 files", exact: true }).click();
  await files.getByRole("button", { name: `Go to comment #${old.id}` }).click();
  await p.locator(`#comment-${old.id}:focus`).waitFor();
  await target.getByRole("button", { name: /actions/ }).click();
  await target.getByRole("menuitem", { name: "Edit" }).click();
  assert.equal(await target.locator("textarea").inputValue(), old.content);
  await target.locator("textarea").fill("First run reviewed.");
  await target.getByRole("button", { name: "Save", exact: true }).click();
  await p.getByRole("button", { name: "2 files", exact: true }).waitFor();
  console.log("ok   line links, deletion, original comment Markdown and live file counts after edits");

  // Keep the editor chunk in flight until the first outline click.
  const editor = Promise.withResolvers<void>();
  await p.route("**/assets/cm-*.js", async (route) => {
    await editor.promise;
    await route.continue();
  });
  await p.goto(pageUrl, { waitUntil: "domcontentloaded" });
  await p.locator(".md-editor--loading").waitFor();
  const outline = p.getByRole("button", { name: "On this page" });
  await outline.click();
  await p.getByRole("navigation", { name: "On this page" }).getByText("Repeat").click();
  editor.resolve();
  await p.locator(".cm-content").waitFor();
  await p.waitForFunction(() => document.querySelector("[data-document=page] > div")!.scrollTop > 100);
  assert.equal(await p.locator("#page-discussion .cmt__item").count(), 0,
    "unopened discussion does not render the image gallery");
  const pageDetails = p.getByRole("dialog", { name: "Page details" });
  await p.getByRole("button", { name: "More actions" }).click();
  await outline.waitFor();
  await pageDetails.getByRole("button", { name: "Pin page" }).click();
  await pageDetails.getByRole("button", { name: "Unpin page" }).waitFor();
  await pageDetails.getByRole("button", { name: "Add label" }).click();
  await pageDetails.getByRole("button", { name: "refunds", exact: true }).click();
  await pageDetails.getByTitle("Remove label").waitFor();
  await p.keyboard.press("Escape");
  await pageDetails.getByRole("link", { name: "Runbooks" }).click();
  await p.getByRole("button", { name: "Folders: Runbooks" }).click();
  await p.locator(`[data-folder-id="${book.folder_id}"] [aria-current="true"]`).waitFor();
  assert.equal((await request(`/pages/${book.id}`)).content, content);
  console.log("ok   page outline, pin, labels and folder link preserve the body");

  // A direct link must open an unvisited discussion and page back to
  // the attachment, even when the first response has only newer replies.
  await p.goto(`${pageUrl}#comment-${note.id}`);
  const linked = p.locator(`#page-discussion #comment-${note.id}:focus`);
  await linked.locator(".comment-pictures").waitFor();
  await p.waitForURL(new RegExp(`comment=${note.id}$`));
  await p.reload();
  await linked.waitFor();
  assert.ok(await linked.evaluate((el) => {
    const bounds = el.getBoundingClientRect();
    return bounds.top < innerHeight && bounds.bottom > 0;
  }), "reloading the page link brings the older reply into view");
  console.log("ok   desktop links open an older page comment and survive reload");

  const blank = await request("/pages", { title: "Notes from the pilot", project_id: book.project_id });
  const blankUrl = `${f.base}/PAY/pages/${blank.id}`;
  await p.goto(blankUrl);
  const text = p.locator(".page-canvas .cm-content");
  await text.waitFor();
  const editableTitle = p.getByRole("button", { name: blank.title, exact: true });
  await editableTitle.click();
  await p.getByLabel("Title", { exact: true }).press("Enter");
  await p.locator(".page-canvas .cm-content:focus").waitFor();
  assert.equal(await p.locator("#page-discussion").isVisible(), false);
  const footer = p.locator(".page-canvas .md-editor__footer");
  assert.ok(await footer.evaluate((el) => el.getBoundingClientRect().bottom <= el.closest(".page-scroll")!.getBoundingClientRect().bottom),
    "save and attachment controls fit on a blank page");
  const bounds = await text.boundingBox();
  assert.ok(bounds && bounds.height >= 590, "the blank document fills the available writing area");
  await p.keyboard.press("Escape");
  await p.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height - 20);
  assert.ok(await text.evaluate((el) => el === document.activeElement));
  const first = "## Before\n\nKeep the request ID.\n\n## After\n\nCheck the ledger.";
  const third = "\n\n## Next store";
  const store = async (insert: string) => {
    const saved = p.waitForResponse((r) => r.request().method() === "PUT" && r.url().endsWith(`/api/pages/${blank.id}`));
    await p.keyboard.insertText(insert);
    await p.keyboard.press("Control+s");
    assert.ok((await saved).ok());
  };
  await store(first);
  await outline.waitFor();
  const position = () => text.locator(".cm-line").first().evaluate((el) => el.getBoundingClientRect().left);
  const left = await position();
  await store(third);
  await outline.click();
  await p.getByRole("button", { name: "Next store" }).waitFor();
  assert.equal(await position(), left, "adding a heading and opening Contents leave the text in place");
  await p.keyboard.press("Escape");
  assert.equal((await request(`/pages/${blank.id}`)).content, first + third);
  await text.getByText("Keep the request ID.").click();
  await p.keyboard.press("Home");
  await p.keyboard.press("Shift+End");
  await p.getByTitle("Quote in a comment").click();
  const discussion = p.locator("#page-discussion");
  const reply = discussion.locator("textarea");
  await reply.waitFor();
  assert.match(await reply.inputValue(), /^> Keep the request ID\./);
  await discussion.getByRole("button", { name: "Activity" }).first().click();
  await discussion.getByRole("region", { name: "Activity" }).waitFor();
  await discussion.getByRole("button", { name: "Close discussion" }).click();
  // Closing a quote returns the caret to the editing surface. C is a
  // shortcut only outside text input, never while the author is typing.
  await p.locator(".cm-content:focus").waitFor();
  await p.keyboard.press("Escape");
  await p.keyboard.press("c");
  await discussion.locator("textarea:focus").waitFor();
  assert.match(await reply.inputValue(), /^> Keep the request ID\./);
  await p.keyboard.press("Escape");
  await discussion.waitFor({ state: "hidden" });
  assert.equal((await request(`/pages/${blank.id}`)).content, first + third);
  console.log("ok   blank space, Enter, Markdown saves, stable headings, quotes, Activity and C");

  const phone = await open(true, 384);
  await phone.goto(blankUrl);
  await phone.locator(".cm-content").waitFor();
  assert.equal(await phone.locator("[data-mobile-header]:visible").count(), 0, "pages have one phone header");
  await phone.touchscreen.tap(192, 600);
  await phone.locator(".cm-content:focus").waitFor();
  const autosaved = phone.waitForResponse((r) => r.request().method() === "PUT" && r.url().endsWith(`/api/pages/${blank.id}`));
  await phone.keyboard.insertText(" from Riverside");
  assert.ok((await autosaved).ok());
  assert.equal((await request(`/pages/${blank.id}`)).content, first + third + " from Riverside");
  await phone.goto(pageUrl);
  await phone.getByRole("button", { name: /^Page status:/ }).tap();
  await phone.getByRole("button", { name: "Active", exact: true }).tap();
  await phone.getByRole("button", { name: /^Page status:/ }).waitFor({ state: "hidden" });
  await phone.getByRole("button", { name: "More actions" }).tap();
  const menu = phone.getByRole("dialog", { name: "Page details" });
  assert.equal(await menu.getByLabel("Status", { exact: true }).inputValue(), "active");
  await menu.getByText("Runbooks").waitFor();
  await phone.getByRole("button", { name: "More actions" }).tap();
  await phone.getByRole("button", { name: "On this page" }).tap();
  await phone.getByRole("button", { name: "Repeat", exact: true }).tap();
  await phone.waitForFunction(() => document.querySelector("[data-document=page] > div")!.scrollTop > 100);
  await phone.getByRole("button", { name: "Comments, 50+", exact: true }).waitFor();
  await phone.locator("[data-document-files]").tap();
  await phone.getByRole("button", { name: `Go to comment #${note.id}` }).tap();
  const sheet = phone.getByRole("dialog", { name: "Page discussion" });
  await sheet.waitFor();
  await phone.locator(`#comment-${note.id}:focus`).waitFor();
  assert.equal(await phone.locator(".comment-pictures").count(), 1);
  await sheet.locator("textarea").fill("My draft");
  await sheet.getByRole("button", { name: "Attach files" }).tap();
  await sheet.getByRole("menu", { name: "Attach" }).waitFor();
  await phone.keyboard.press("Escape");
  await sheet.getByRole("menu", { name: "Attach" }).waitFor({ state: "hidden" });
  await sheet.getByRole("button", { name: "Close discussion" }).tap();
  await sheet.waitFor({ state: "hidden" });
  await phone.getByRole("button", { name: /^Comments,/ }).tap();
  assert.equal(await sheet.locator("textarea").inputValue(), "My draft");
  await phone.getByLabel("Show comments").selectOption("decisions");
  await phone.getByText("No decisions to show").waitFor();
  await phone.locator(".cmt textarea").fill("An ordinary reply");
  await phone.getByRole("button", { name: "Comment", exact: true }).tap();
  await phone.getByText("An ordinary reply", { exact: true }).waitFor();
  assert.equal(await phone.getByLabel("Show comments").inputValue(), "latest");
  console.log("ok   phone status, outline, file jump and discussion draft");

  const reader = await open(false, 320);
  await reader.goto(pageUrl);
  await reader.getByRole("button", { name: "4 files" }).tap();
  await reader.getByRole("button", { name: "Details for step-0.png" }).tap();
  const dialog = reader.getByRole("dialog", { name: "Files", exact: true });
  await dialog.getByRole("button", { name: "Download", exact: true }).waitFor();
  assert.equal(await dialog.locator("input, [aria-label^='Delete '], [aria-label^='Insert ']").count(), 0);
  await dialog.getByRole("button", { name: "Close files" }).tap();
  await reader.getByRole("button", { name: "More actions" }).tap();
  const viewer = reader.getByRole("dialog", { name: "Page details" });
  await viewer.getByText("Runbooks").waitFor();
  assert.equal(await viewer.locator('select, [title="Remove label"], [title="Add label"]').count(), 0);
  assert.equal(await viewer.getByRole("button", { name: /pin page/i }).count(), 0);
  await reader.getByRole("button", { name: /^Comments,/ }).tap();
  await reader.getByRole("link", { name: "Sign in to comment" }).waitFor();
  assert.equal(await reader.locator(".cm-content, .cmt__composer").count(), 0);
  await reader.goto(`${f.base}/PAY/pages`);
  const pageList = reader.getByTestId("pages-list");
  await pageList.getByTestId("page-row").first().waitFor();
  await reader.getByTestId("pages-scope").tap();
  const folders = reader.getByTestId("folder-tree");
  await folders.waitFor();
  assert.equal(await folders.getByRole("button", { name: /actions|New folder/ }).count(), 0);
  await folders.getByTestId("all-entry").tap();
  assert.equal(await pageList.getByRole("checkbox").count(), 0);
  await pageList.getByRole("button", { name: /^Actions for/ }).first().tap();
  const actions = reader.locator("[data-context-menu]");
  await actions.getByRole("menuitem", { name: "Preview" }).waitFor();
  assert.equal(await actions.getByRole("menuitem", { name: /Pin|Select|Move|Archive|Mark/ }).count(), 0);
  await actions.getByRole("menuitem", { name: "Preview" }).tap();
  await reader.getByTestId("page-preview").waitFor();
  assert.equal(await reader.getByTestId("page-preview").getByRole("button", { name: /Pin|Draft|Active|Restore/ }).count(), 0);
  assert.deepEqual(errors, []);
  console.log("ok   public readers can view the shared files without edit or delete controls");
}

const scratch = mkdtempSync(join(tmpdir(), "lific-reading-"));
try {
  const fixture = await startFixture(process.env.LIFIC_BIN ?? join(import.meta.dir, "../target/debug/lific"), scratch);
  try {
    const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_EXECUTABLE_PATH });
    try {
      await exercise(browser, fixture);
    } finally {
      await browser.close();
    }
  } finally {
    await fixture.stop();
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
