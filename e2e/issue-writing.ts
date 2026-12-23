/** Writing an issue and replying to one: the New issue property controls, the
 *  comment box in a long thread, and an issue that can't be opened.
 *  Run after building web/dist: `LIFIC_BIN=... bun issue-writing.ts`.
 *  ISSUE_WRITING_SHOTS=<folder> also saves the open and focused states. */
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, type Browser, type Locator, type Page } from "playwright";
import { PASSWORD, startFixture, type Fixture } from "./dock-fixture";

const shots = process.env.ISSUE_WRITING_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });

async function exercise(browser: Browser, f: Fixture) {
  const errors: string[] = [];
  const api = async (path: string, data?: object, method = data ? "POST" : "GET", token = f.token) => {
    const res = await fetch(`${f.base}/api${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: data && JSON.stringify(data),
    });
    assert.ok(res.ok, `${method} ${path}: ${res.status}`);
    return res.json();
  };
  const login = await fetch(`${f.base}/api/auth/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ identity: "max", password: PASSWORD }),
  });
  const max = login.headers.getSetCookie().map((c) => c.match(/^lific_token=([^;]+)/)?.[1]).find(Boolean)!;

  async function open(token: string | null, width: number, touch = width < 1000): Promise<Page> {
    const page = await browser.newPage({
      viewport: { width, height: width < 768 ? 752 : 850 }, hasTouch: touch, isMobile: touch,
      reducedMotion: "reduce", colorScheme: width < 768 ? "dark" : "light",
    });
    if (token) await page.context().addCookies([{ name: "lific_token", value: token, url: f.base, httpOnly: true }]);
    await page.route("https://fonts.googleapis.com/**", (r) => r.fulfill({ contentType: "text/css", body: "" }));
    page.on("pageerror", (e) => errors.push(e.message));
    page.setDefaultTimeout(8000);
    return page;
  }
  const shot = async (page: Page, name: string) => {
    if (shots) await page.screenshot({ path: join(shots, `${name}.png`) });
  };
  const top = (el: Locator) => el.evaluate((node) => node.getBoundingClientRect().top);
  const inView = (el: Locator, bottom?: number) => el.evaluate((node, limit) => {
    const r = node.getBoundingClientRect();
    return r.top >= 0 && r.bottom <= (limit ?? innerHeight);
  }, bottom);
  const focused = (el: Locator) => el.evaluate((node) => node === document.activeElement);

  // ── New issue ──────────────────────────────────────────
  for (const width of [390, 320, 1400]) {
    const p = await open(f.token, width);
    await p.goto(`${f.base}/#/PAY/issues/new`);
    const title = p.getByLabel("Issue title");
    await title.waitFor();
    assert.ok(await focused(title), "the title has focus on arrival");
    const controls = [
      p.getByRole("button", { name: "Status: Backlog", exact: true }),
      p.getByRole("button", { name: "Priority: No priority", exact: true }),
      p.getByRole("button", { name: "Module: No module", exact: true }),
      p.getByRole("button", { name: "Add label", exact: true }),
    ];
    const edges: number[] = [];
    for (const control of controls) {
      const { height, left, label, icons } = await control.evaluate((el) => {
        const range = document.createRange();
        range.selectNodeContents(el);
        const field = el.closest(".issue-meta-field")!.querySelector(".issue-meta-field-label")!;
        return {
          height: el.getBoundingClientRect().height,
          // The first thing drawn, icon or text.
          left: Math.min(...[...range.getClientRects()].filter((r) => r.width).map((r) => r.left)),
          label: field.getBoundingClientRect().left,
          icons: el.querySelectorAll("svg").length,
        };
      });
      if (width < 768) assert.ok(height >= 44, `a ${height}px control at ${width}px`);
      assert.ok(icons > 0, "the control shows that it opens");
      assert.ok(Math.abs(left - label) <= 1, `value at ${left}, label at ${label}`);
      edges.push(left);
    }
    assert.ok(Math.max(...edges) - Math.min(...edges) <= 1, `values share an edge: ${edges}`);

    const [status, priority] = controls;
    await priority.focus();
    await p.keyboard.press("Enter");
    const menu = p.getByRole("menu");
    await menu.waitFor();
    await p.waitForFunction(() => document.activeElement?.getAttribute("role") === "menuitemradio");
    await shot(p, `new-priority-open-${width}`);
    await p.keyboard.press("Escape");
    await menu.waitFor({ state: "hidden" });
    assert.ok(await focused(priority), "Escape returns to the control");
    assert.equal(await priority.evaluate((el) => getComputedStyle(el).outlineStyle), "solid", "keyboard focus shows");
    await shot(p, `new-priority-focus-${width}`);
    if (width < 768) await status.tap();
    else await status.click();
    await menu.waitFor();
    await p.waitForFunction(() => document.activeElement?.getAttribute("role") === "menuitemradio");
    if (width < 768) {
      for (const item of await menu.getByRole("menuitemradio").all()) { const b = await item.boundingBox(); assert.ok(b!.height >= 43.9, JSON.stringify(b)); }
    }
    await shot(p, `new-status-open-${width}`);
    await p.keyboard.press("ArrowDown");
    await p.keyboard.press("Enter");
    assert.ok(await focused(p.getByRole("button", { name: "Status: Todo", exact: true })), "a pick returns to the control");
    for (const [field, pick] of [["Priority", "Urgent"], ["Module", "Billing"], ["Module", "None"]]) {
      const control = p.getByRole("button", { name: new RegExp(`^${field}:`) });
      if (width < 768) await control.tap();
      else await control.click();
      const option = menu.getByRole("menuitemradio", { name: pick, exact: true });
      if (width < 768) await option.tap();
      else await option.click();
      await menu.waitFor({ state: "hidden" });
      assert.ok(await focused(control), `${field} keeps focus after ${pick}`);
    }
    await controls[3].click();
    await p.getByRole("button", { name: "refunds", exact: true }).click();
    await p.keyboard.press("Escape");
    const beside = p.getByRole("button", { name: "Add label", exact: true });
    assert.ok(await focused(beside), "the label picker returns to its button");
    if (width < 768) assert.ok(await beside.evaluate((el) => {
      const { left, top, width, height } = el.getBoundingClientRect();
      const x = left + width / 2, y = top + height / 2;
      return [[0, -21.5], [0, 21.5], [21.5, 0]].every(([dx, dy]) => document.elementFromPoint(x + dx, y + dy) === el);
    }), "adding a second label keeps a 44px target");
    await shot(p, `new-label-${width}`);
    assert.equal(await p.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0);
    await p.close();
  }
  console.log("ok   New issue properties share an edge, show that they open and answer touch and keyboard");

  const w = await open(f.token, 1400);
  await w.goto(`${f.base}/#/PAY/issues/new?module=${f.ids.modules.Billing}&status=todo`);
  await w.getByRole("button", { name: "Module: Billing", exact: true }).waitFor();
  await w.getByRole("button", { name: "Status: Todo", exact: true }).waitFor();
  await w.getByLabel("Issue title").fill("Refund twice");
  await w.getByRole("button", { name: /^Priority:/ }).click();
  await w.getByRole("menuitemradio", { name: "High" }).click();
  await w.getByRole("button", { name: "Add label", exact: true }).click();
  await w.getByRole("button", { name: "refunds", exact: true }).click();
  await w.keyboard.press("Escape");
  await w.getByTitle("Remove label").waitFor();
  await shot(w, "new-filled");
  await w.getByRole("button", { name: "Discard", exact: true }).click();
  await w.getByRole("button", { name: "Undo", exact: true }).click();
  assert.equal(await w.getByLabel("Issue title").inputValue(), "Refund twice");
  await w.getByRole("button", { name: "Priority: High", exact: true }).waitFor();
  await w.getByLabel("Issue title").press("Control+Enter");
  await w.waitForURL(/issues\/PAY-\d+$/);
  const made = await api(`/issues/resolve/${w.url().match(/PAY-\d+$/)![0]}`);
  assert.deepEqual(
    [made.title, made.status, made.priority, made.module_id, made.labels],
    ["Refund twice", "todo", "high", f.ids.modules.Billing, ["refunds"]],
  );
  await w.close();
  console.log("ok   prefilled fields, Discard with Undo and Ctrl+Enter create the same issue");

  // ── A long thread ──────────────────────────────────────
  const { id, identifier } = f.ids.issues.ledger;
  for (let i = 1; i <= 60; i++) await api(`/issues/${id}/comments`, { content: `Replay ${i} finished.` });
  const url = `${f.base}/#/PAY/issues/${identifier}`;
  const parts = (p: Page) => {
    const thread = p.getByRole("region", { name: "Discussion" });
    return { thread, box: thread.locator(".cmt__composer"), reply: thread.getByPlaceholder("Write a comment…"), items: thread.locator(".cmt__item") };
  };

  const p = await open(f.token, 390);
  await p.goto(url);
  const { thread, box, reply, items } = parts(p);
  await items.first().getByText("Replay 60 finished.").waitFor();
  assert.equal(await items.count(), 50);
  await p.getByRole("button", { name: /go to them$/ }).tap();
  await p.waitForFunction(() => document.querySelector(".cmt")!.getBoundingClientRect().top < 200);
  assert.ok(await inView(box), "the comment box is on screen at the top of the thread");
  assert.ok(await top(box) < await top(items.first()), "above the newest comment");
  await shot(p, "thread-top-390");

  // A software keyboard shrinks the visual viewport, not the window.
  const keyboard = (height: number | null) => p.evaluate((h) => {
    if (h) Object.defineProperty(visualViewport!, "height", { configurable: true, get: () => h });
    else delete (visualViewport as unknown as Record<string, unknown>).height;
    visualViewport!.dispatchEvent(new Event("resize"));
  }, height);
  await reply.tap();
  await keyboard(420);
  await p.locator("[data-dock-shell][data-keyboard]").waitFor();
  assert.ok(await inView(box, 420), "the whole box fits above the keyboard");
  await reply.fill("Checked the ledger.\n\nOne credit per request.\n\nStores 7 and 9 next.\n\nThen the report.");
  assert.ok(await inView(thread.getByRole("button", { name: "Comment", exact: true }), 420), "so does its button with a draft");
  await shot(p, "thread-keyboard-390");

  // Someone else's comment lands under the box, not under the caret.
  const at = await top(reply);
  await api(`/issues/${id}/comments`, { content: "Store 9 is ready." }, "POST", max);
  await items.first().getByText("Store 9 is ready.").waitFor();
  assert.ok(Math.abs(await top(reply) - at) <= 1, "a new comment leaves the box in place");
  assert.ok(await focused(reply));
  await keyboard(null);

  const draft = await reply.inputValue();
  const tall = (await reply.boundingBox())!.height;
  await thread.getByLabel("Show comments").selectOption("oldest");
  assert.ok(await top(box) > await top(items.last()), "oldest first keeps the box under the thread");
  assert.equal(await reply.inputValue(), draft);
  assert.equal((await reply.boundingBox())!.height, tall, "the draft is shown whole after the move");
  await thread.getByLabel("Show comments").selectOption("latest");
  assert.ok(await top(box) < await top(items.first()));
  assert.equal(await reply.inputValue(), draft);

  const chooser = p.waitForEvent("filechooser");
  await thread.getByRole("button", { name: "Attach files" }).tap();
  await p.getByRole("menuitem", { name: /file/i }).tap();
  await (await chooser).setFiles({ name: "ledger.txt", mimeType: "text/plain", buffer: Buffer.from("ok\n") });
  await p.waitForFunction(() => /ledger\.txt/.test(document.querySelector<HTMLTextAreaElement>(".cmt__input")!.value));

  const more = thread.getByRole("button", { name: "Load older comments" });
  await more.scrollIntoViewIfNeeded();
  const last = p.locator(`#${await items.last().getAttribute("id")}`);
  const before = await top(last);
  await more.tap();
  await thread.getByText("Replay 1 finished.", { exact: true }).waitFor();
  assert.ok(Math.abs(await top(last) - before) <= 1, "older comments don't move the one being read");

  await box.scrollIntoViewIfNeeded();
  await thread.getByRole("button", { name: "Comment", exact: true }).tap();
  await items.first().getByText("Checked the ledger.").waitFor();
  assert.equal(await reply.inputValue(), "");
  assert.ok(await inView(items.first()), "the posted reply is on screen");
  await p.close();

  const desk = await open(f.token, 1400);
  await desk.goto(url);
  const wide = parts(desk);
  await wide.items.first().waitFor();
  assert.ok(await top(wide.box) > await top(wide.items.last()), "a pointer and keyboard keep the box below, with C to reach it");
  await desk.close();
  console.log("ok   60 comments: reply from the top by touch, through a keyboard, sort changes, files and older pages");

  // ── Writing while a comment posts, and deleting ────────
  const vat = f.ids.issues.vat;
  for (const width of [390, 1400]) {
    const p = await open(f.token, width);
    await p.goto(`${f.base}/#/PAY/issues/${vat.identifier}`);
    const { thread, reply, items } = parts(p);
    await reply.waitFor();
    // An empty description takes focus on arrival once its editor loads.
    if (width === 1400) await p.locator(".cm-content:focus").waitFor();
    const send = thread.getByRole("button", { name: "Comment", exact: true });
    const comments = "**/api/issues/*/comments";
    let posting = Promise.withResolvers<void>();
    let refuse = false;
    await p.route(comments, async (route) => {
      if (route.request().method() !== "POST") return route.continue();
      await posting.promise;
      return refuse
        ? route.fulfill({ status: 500, contentType: "application/json", body: '{"error":"disk full"}' })
        : route.continue();
    });
    await reply.fill(`First from ${width}`);
    await send.click();
    await thread.getByRole("button", { name: "Posting…" }).waitFor();
    assert.equal(await reply.inputValue(), "", "the posted text leaves the box");
    await reply.focus();
    await p.keyboard.type("A second thought");
    await p.locator('.cmt input[type="file"]').first().setInputFiles({ name: "later.txt", mimeType: "text/plain", buffer: Buffer.from("ok\n") });
    await p.waitForFunction(() => /later\.txt/.test(document.querySelector<HTMLTextAreaElement>(".cmt__input")!.value));
    const next = await reply.inputValue();
    posting.resolve();
    await items.getByText(`First from ${width}`, { exact: true }).waitFor();
    await send.waitFor();
    assert.equal(await reply.inputValue(), next, "what was written while it posted stays");
    assert.match(next, /^A second thought/);
    assert.ok(await focused(reply));
    const stored = await api(`/issues/${vat.id}/comments`);
    const latest = (Array.isArray(stored) ? stored : stored.items).at(-1).content;
    assert.equal(latest, `First from ${width}`, "only the posted text was posted");

    posting = Promise.withResolvers<void>();
    refuse = true;
    await reply.fill("Not saved yet");
    await send.click();
    await reply.focus();
    await p.keyboard.type("Then this");
    posting.resolve();
    await p.waitForFunction(() => document.querySelector<HTMLTextAreaElement>(".cmt__input")!.value === "Not saved yet\n\nThen this");
    await p.keyboard.type(" too");
    assert.equal(await reply.inputValue(), "Not saved yet\n\nThen this too", "a refused comment comes back and the caret stays put");
    await p.unroute(comments);
    await reply.fill("");

    // An edit keeps what is typed during its save, too.
    const saving = Promise.withResolvers<void>();
    await p.route("**/api/comments/*", async (route) => { await saving.promise; await route.continue(); });
    await items.first().getByRole("button", { name: /actions$/ }).click();
    await items.first().getByRole("menuitem", { name: "Edit" }).click();
    const editor = items.first().locator("textarea");
    await editor.fill("Edited");
    await items.first().getByRole("button", { name: "Save", exact: true }).click();
    await editor.focus();
    await p.keyboard.type(" again");
    const put = p.waitForResponse((r) => r.request().method() === "PUT");
    saving.resolve();
    await put;
    await items.first().getByRole("button", { name: "Save", exact: true }).click();
    await editor.waitFor({ state: "hidden" });
    await items.first().getByText("Edited again", { exact: true }).waitFor();
    await p.unroute("**/api/comments/*");

    // Delete by keyboard: focus stays in the menu, then moves on.
    await reply.fill("Doomed");
    await send.click();
    await items.first().getByText("Doomed", { exact: true }).waitFor();
    const remove = async () => {
      const actions = items.first().getByRole("button", { name: /actions$/ });
      await actions.focus();
      await p.keyboard.press("Enter");
      await items.first().getByRole("menuitem", { name: "Delete" }).focus();
      await p.keyboard.press("Enter");
      const cancel = items.first().getByRole("button", { name: "Cancel", exact: true });
      await cancel.waitFor();
      await p.waitForFunction(() => document.activeElement?.textContent === "Cancel");
      return actions;
    };
    const actions = await remove();
    await p.keyboard.press("Escape");
    assert.ok(await focused(actions), "Escape returns to the comment's menu");
    let left = await items.count();
    while (left > 0) {
      const after = left > 1 ? await items.nth(1).getAttribute("id") : null;
      await remove();
      await p.keyboard.press("Tab");
      await p.keyboard.press("Enter");
      await p.waitForFunction((n) => document.querySelectorAll(".cmt__item").length === n, --left);
      await p.waitForFunction(() => document.activeElement !== document.body);
      assert.ok(await focused(after ? p.locator(`#${after} .cmt__menu-button`) : reply), "focus moves to the next comment, then the box");
    }
    await p.close();
  }
  console.log("ok   writing during a post or save is kept, refused comments come back, deletion keeps focus");

  // ── The order control ──────────────────────────────────
  for (const [width, path] of [[390, `issues/${identifier}`], [320, `issues/${identifier}`], [820, `issues/${identifier}`], [390, `pages/${f.ids.pages.runbook}`]] as const) {
    const p = await open(f.token, width);
    if (width === 320) await p.addInitScript(() => localStorage.setItem("lific_font_scale", "lg"));
    if (path.startsWith("pages")) await api(`/pages/${f.ids.pages.runbook}/comments`, { content: "Checked." });
    await p.goto(`${f.base}/#/PAY/${path}`);
    if (path.startsWith("pages")) await p.getByRole("button", { name: /^Comments,/ }).tap();
    const select = p.getByLabel("Show comments");
    await select.waitFor();
    const sizes = await select.evaluate((el) => {
      const order = el.closest(".cmt__order")!, r = order.getBoundingClientRect();
      const text = order.querySelector("span");
      return {
        field: parseFloat(getComputedStyle(el).fontSize), hidden: getComputedStyle(el).opacity,
        shown: text && parseFloat(getComputedStyle(text).fontSize),
        tab: parseFloat(getComputedStyle(document.querySelector(".cmt__tab")!).fontSize),
        height: r.height,
        row: [...document.querySelectorAll(".cmt__tab")].every((tab) => {
          const t = tab.getBoundingClientRect(), head = tab.parentElement!.getBoundingClientRect();
          return t.top < r.bottom && t.bottom > r.top && Math.abs(t.bottom - head.bottom) <= 1;
        }),
        hit: document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === el,
      };
    });
    assert.ok(sizes.field >= 16, "iOS doesn't zoom in on the field");
    assert.equal(sizes.hidden, "0");
    if (sizes.shown) assert.ok(sizes.shown <= sizes.tab && sizes.height >= 44, JSON.stringify(sizes));
    if (sizes.shown) assert.ok(sizes.row, "one row, with the tab's underline on the rule");
    assert.ok(sizes.hit, "the whole control opens it");
    if (sizes.shown) {
      await select.selectOption("oldest");
      assert.equal(await p.locator(".cmt__order span").innerText(), "Oldest first");
    }
    await shot(p, `order-${width}-${path.split("/")[0]}`);
    await p.close();
  }
  console.log("ok   the order control matches its tabs and stays a 16px field");

  // ── Long names and notes in Details ────────────────────
  const project = (await api("/projects")).find((x: { identifier: string }) => x.identifier === "PAY").id;
  const names = ["maximiliane-von-hohenstein", "bartholomew_featherstonehaugh_the_3rd"];
  for (const username of names) {
    const user = await api("/users", { username, password: PASSWORD });
    await api(`/projects/${project}/members`, { user_id: user.id, role: "maintainer" });
  }
  const { receipt } = f.ids.issues;
  await api(`/issues/${receipt.id}`, { assignees: names }, "PUT");
  await api(`/issues/${receipt.id}/waits`, { user: names[1], note: `https://ci.example.test/${"a1b2c3d4".repeat(14)}` });
  await fetch(`${f.base}/api/issues/${receipt.id}/claim`, {
    method: "POST",
    headers: { Authorization: `Bearer ${f.token}`, "Content-Type": "application/json", "X-Lific-Worker": "worker-" + "0123456789".repeat(5) },
    body: JSON.stringify({ minutes: 60 }),
  });
  for (const width of [1400, 320]) {
    const p = await open(f.token, width);
    if (width === 320) await p.addInitScript(() => localStorage.setItem("lific_font_scale", "lg"));
    await p.goto(`${f.base}/#/PAY/issues/${receipt.identifier}`);
    await p.getByRole("button", { name: "Show details" }).click();
    const panel = p.locator("#document-details");
    await panel.getByRole("button", { name: /^Clear blocker/ }).waitFor();
    const problems = await panel.evaluate((el, names) => {
      const out: string[] = [];
      const edge = el.getBoundingClientRect().left + el.clientWidth;
      if (el.scrollWidth > el.clientWidth) out.push(`the panel scrolls sideways by ${el.scrollWidth - el.clientWidth}`);
      for (const id of ["issue-assignee", "issue-claim", "issue-waits"]) {
        const field = el.querySelector(`[data-testid=${id}]`);
        if (!field) { out.push(`no ${id}`); continue; }
        for (const node of field.querySelectorAll("span, p, button")) {
          const r = node.getBoundingClientRect();
          if (r.right > edge + 0.5) out.push(`${id} "${node.textContent!.trim().slice(0, 20)}" ends at ${r.right} of ${edge}`);
        }
        if (id === "issue-waits") continue;
        const label = document.createRange();
        label.selectNodeContents(field.querySelector(".issue-meta-field-label")!);
        for (const node of field.querySelectorAll(":scope > :not(.issue-meta-field-label) > span"))
          if (node.getBoundingClientRect().left < label.getBoundingClientRect().right) out.push(`${id} covers its label`);
      }
      for (const span of el.querySelectorAll<HTMLElement>("[data-testid=issue-assignee] button > span > span"))
        if (names.includes(span.innerText) && span.scrollWidth > span.clientWidth) out.push(`${span.innerText} is cut`);
      return out;
    }, names);
    assert.deepEqual(problems, []);
    for (const name of names) await panel.getByTestId("issue-assignee").getByText(name, { exact: true }).waitFor();
    await shot(p, `details-${width}`);
    const clear = panel.getByRole("button", { name: /^Clear blocker/ });
    await clear.scrollIntoViewIfNeeded();
    await shot(p, `details-wait-${width}`);
    if (width === 320) {
      await clear.tap();
      await clear.waitFor({ state: "detached" });
    }
    await p.close();
  }
  console.log("ok   long assignees, holders and wait notes wrap inside Details");

  // ── Viewers and signed-out readers ─────────────────────
  const pay = (await api("/projects")).find((x: { identifier: string }) => x.identifier === "PAY").id;
  const member = (await api(`/projects/${pay}/members`)).find((m: { username: string }) => m.username === "max");
  await api(`/projects/${pay}/members/${member.user_id}`, { role: "viewer" }, "PATCH");
  const viewer = await open(max, 390);
  await viewer.goto(url);
  const v = parts(viewer);
  await v.items.first().waitFor();
  assert.ok(await top(v.box) < await top(v.items.first()), "a viewer can still comment, from the same place");
  assert.equal(await viewer.locator(".cm-content").count(), 0);
  const reader = await open(null, 390);
  await reader.goto(url);
  const r = parts(reader);
  await r.items.first().waitFor();
  assert.equal(await r.box.count(), 0);
  assert.equal(await r.thread.getByRole("link", { name: "Sign in to comment" }).count(), 1);
  console.log("ok   viewers reply from the top, signed-out readers get no comment box");

  // ── An issue that can't be opened ──────────────────────
  const map = (await api("/projects")).find((x: { identifier: string }) => x.identifier === "MAP").id;
  const secret = await api("/issues", { project_id: map, title: "Private" });
  const answer = async (page: Page, issue: string) => {
    await page.goto(`${f.base}/#/${issue.split("-")[0]}/issues/${issue}`);
    await page.getByText(`Couldn't find ${issue}`).waitFor();
    const main = page.getByRole("main");
    assert.equal(await main.getByRole("button", { name: "Try again" }).count(), 0);
    assert.equal(await main.getByRole("button", { name: "Back to issues" }).count(), 1);
    return (await main.innerText()).replaceAll(issue, "ID").trim();
  };
  assert.equal(await answer(viewer, secret.identifier), await answer(viewer, "MAP-9999"), "private reads like missing");
  await answer(reader, "PAY-9999");
  // Signed out, a project that isn't published asks for a sign-in either way.
  for (const issue of [secret.identifier, "MAP-9999"]) {
    await reader.goto("about:blank");
    await reader.goto(`${f.base}/#/MAP/issues/${issue}`);
    await reader.locator("#login-identity").waitFor();
    assert.ok(!(await reader.locator("body").innerText()).includes("MAP"));
  }
  await answer(viewer, "PAY-9999");
  await viewer.getByRole("button", { name: "Back to issues" }).tap();
  await viewer.waitForURL(/PAY\/issues$/);
  await viewer.close();
  await reader.close();

  const q = await open(f.token, 390);
  const lookup = `**/api/issues/resolve/${identifier}`;
  for (const fail of ["server", "network"]) {
    await q.route(lookup, (route) => fail === "network"
      ? route.abort()
      : route.fulfill({ status: 500, contentType: "application/json", body: '{"error":"database is busy"}' }));
    await q.goto("about:blank");
    await q.goto(url);
    await q.getByText("Couldn't load this issue").waitFor();
    await q.unroute(lookup);
    await q.getByRole("button", { name: "Try again" }).tap();
    await parts(q).items.first().waitFor();
  }
  await q.close();
  console.log("ok   missing and private issues lead back to the list, failures can be retried");

  // An empty description takes focus once its editor has loaded, but not from
  // someone who is already writing a comment.
  const late = await open(f.token, 1200);
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  const main = /\/assets\/index-[\w-]+\.js$/;
  await late.route("**/assets/*.js", async (route) => {
    if (!main.test(route.request().url())) await held;
    await route.continue();
  });
  await late.goto(`${f.base}/#/PAY/issues/PAY-7`);
  await late.reload({ waitUntil: "commit" });
  const field = late.locator(".cmt__input");
  await field.click();
  await late.keyboard.type("Before ");
  release();
  await late.locator(".cm-content").waitFor();
  await late.waitForTimeout(300);
  await late.keyboard.type("and after");
  assert.equal(await field.inputValue(), "Before and after", "typing stays in the comment box");
  await late.close();
  assert.deepEqual(errors, []);
  console.log("ok   an editor that loads late leaves focus where the reader put it");
}

const scratch = mkdtempSync(join(tmpdir(), "lific-writing-"));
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
