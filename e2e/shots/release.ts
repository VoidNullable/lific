#!/usr/bin/env bun
/**
 * The screens on the 4.0 release images (promo/src/brand/Release4.tsx).
 *
 * Seeds the docs' refund pilot: every issue in the milestone is closed, and
 * the check that replays each refund found a customer credited twice. Three
 * months of ordinary work around it give Insights something to count.
 *
 * Run:  cd e2e && bun shots/release.ts [view ...]
 *   Needs target/debug/lific (or $LIFIC_BIN), web/dist and pngquant.
 *   Views land in promo/public/v4, or in $OUT when it is set.
 *
 * It also prints what the server answers when the agent tries to complete the
 * milestone anyway. The agent card quotes that line word for word.
 */
import type { Browser, Page } from "playwright";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { type Agent, at, base, box, type Clip, D, H, homeViews, isAgent, mcp, type Person, play, reader, ROOT, settle, signIn, span, bottom, right, stamp, tell, TZ, web } from "./stage";

const OUT = process.env.OUT ?? join(ROOT, "promo", "public", "v4");
const ONLY = new Set(process.argv.slice(2));

// ── the story ────────────────────────────────────────────────────────────
type Who = Person | Agent;
/** Days ago, key, who filed it, module, priority, title; then its label or whose it is. */
const ISSUES: [number, string, Who, string, string, string, { label?: string; for?: string }?][] = [
  [40, "retry", "ada", "Billing", "high", "Retrying a refund after a timeout can pay twice", { label: "refunds" }],
  [39, "reqid", "opencode", "Billing", "high", "Save the refund request ID before calling the provider", { label: "refunds" }],
  [38.9, "ledger", "opencode", "Billing", "medium", "Simulate a lost provider reply and check the ledger", { label: "refunds" }],
  [33, "applepay", "ada", "Checkout", "medium", "Apple Pay button flickers on slow connections"],
  [32, "ratelimit", "opencode", "Platform", "medium", "Rate limit the refunds endpoint per store", { label: "refunds" }],
  [30, "partial", "blake", "Billing", "medium", "Allow partial refunds to the original payment method", { label: "refunds" }],
  [28, "receipt", "ada", "Billing", "medium", "Redesign the refund receipt"],
  [26, "email", "ada", "Email", "medium", "Send a receipt email when a refund settles"],
  [25, "sdk", "opencode", "Platform", "medium", "Upgrade the payment provider SDK to v9"],
  [22, "button", "ada", "Web client", "high", "Refund button stays enabled after the first click", { label: "refunds" }],
  [20, "invoicepdf", "blake", "Billing", "high", "Invoice PDF shows the wrong tax line for reverse-charge customers"],
  [19, "vatid", "ada", "Billing", "medium", "Store the customer's VAT ID on each invoice"],
  [9, "bounce", "cursor", "Email", "high", "Bounced receipt emails retry forever"],
  [8, "webhook", "cursor", "Platform", "high", "Verify provider webhook signatures with the new key format"],
  [6, "enable", "blake", "Billing", "high", "Turn on refunds for the ten pilot stores", { label: "refunds" }],
  [3, "stores", "opencode", "Billing", "high", "Pick the ten pilot stores", { label: "refunds", for: "blake" }],
  [2, "addendum", "ada", "Billing", "medium", "Sign the provider's refund addendum", { for: "human" }],
  [1, "threshold", "opencode", "Billing", "medium", "Approve the 100-replay acceptance threshold", { label: "refunds" }],
];

/** What the team did besides refunds, oldest first. */
const HISTORY = `
Platform: Move provider keys into the secret store
Checkout: Remember the last used address
Billing: Round tax per line, not per order
Email: Render order totals in the customer's locale
Web client: Focus the first invalid field on submit
Platform: Retry webhook delivery after a deploy
Billing: Show failed charges on the account page
Checkout: Validate postal codes as they are typed
Email: Stop sending two order confirmations
Web client: Cart badge counts removed items
Platform: Alert when the payout queue stops moving
Billing: Let customers download all invoices
Checkout: Gift cards above the order total fail
Web client: Order page loads every image at once
Platform: Rotate the webhook signing secret
Billing: Credit notes use the wrong number series
Checkout: Keep the cart after a failed payment
Email: Shipping email links to the old tracker
Web client: Payment form ignores autofill
Platform: Log the provider's request ID
Billing: Export payouts as CSV
Checkout: Back button clears the delivery note
Platform: Reject requests with a stale timestamp
Billing: Annual plans renew a day early
Email: Preview emails before they are sent
Web client: Saved cards overlap on small screens
Checkout: Express checkout skips the terms box
Platform: Cache exchange rates for an hour
Billing: Show who changed a price
Checkout: Tax changes after the address step
Web client: Invoice table can't be sorted
Platform: Page on repeated provider timeouts
Billing: Merge duplicate customer records
Email: Unsubscribe link asks for a login
Checkout: Discount applies twice on refresh
Platform: Drop unused provider scopes
Web client: Explain why a card was declined
Billing: Failed renewals retry on weekends
Checkout: Pickup orders ask for shipping
Platform: Split the nightly settlement job
Email: Receipts show the wrong time zone
Billing: Prorate a plan change mid-month
Web client: Undo removing a saved card
Checkout: Allow a company name on the order
Platform: Backfill missing provider IDs
Billing: Warn before voiding an invoice
Checkout: Slow cart with fifty items
Web client: Dark mode hides the total
Platform: Limit exports to one at a time
Email: Group receipts for split shipments
Billing: Chargebacks don't reopen the invoice
Checkout: Show accepted cards before payment
Platform: Record the reason for each refund
Web client: Keep filters when going back
Billing: Send unpaid invoices to accounting
Checkout: Zero-total orders need no card
Platform: Trace a payment across services
Email: Plain text version of every email
Web client: Load older orders on scroll
Billing: Store credit expires silently
Checkout: Address search returns closed streets
Platform: Verify payouts against the bank file
Web client: Copy an order number in one tap
Billing: Reissue an invoice with a new address
Email: Tell customers when a payout is late
Checkout: Confirm before leaving payment
Platform: Test the provider's sandbox nightly
Billing: Separate shipping on the invoice
Web client: Announce errors to screen readers
Checkout: Wrong flag on the currency menu
Platform: Trim logs that hold card data
Billing: Match bank transfers to invoices
Web client: Order history loads twice
Email: Bounce report for support
Checkout: Let guests save the cart
Platform: Queue refunds while the provider is down
Billing: Weekly revenue is off by one day
Web client: Search orders by product
Email: Resend a receipt from the order page
Checkout: Show stock before payment
Platform: Close idle provider connections
Billing: Split one payment across two cards
Web client: Print view cuts off the total
Checkout: Delivery dates ignore holidays
Email: Logo is blurry on some phones
Platform: Measure time from charge to payout
Billing: Explain each fee on the statement
Web client: Keyboard can't reach the menu
Checkout: Payment step times out quietly
Platform: Run settlement in one transaction
`.trim().split("\n");
/** How many of them were opened in each of the last twelve weeks. */
const PER_WEEK = [5, 7, 6, 9, 8, 11, 7, 10, 9, 8, 7, 3];

interface Seeded { button: number }

async function seed(project: number): Promise<Seeded> {
  const ids: Record<string, string> = {};
  const nums: Record<string, number> = {};
  const modules: Record<string, number> = {};
  const events: { t: number; run: () => Promise<unknown> }[] = [];

  at(86 * D);
  await web("blake", "PUT", `/projects/${project}`, { emoji: "💳", description: "Checkout, billing and refunds for the storefront. Billing owns invoices, payment methods and refunds." });
  for (const [name, identifier, emoji] of [["Storefront", "SHOP", "🛍️"], ["Mobile app", "APP", "📱"], ["Infrastructure", "INFRA", "🛠️"], ["Help center", "HELP", "📚"]]) {
    await web("blake", "POST", "/projects", { name, identifier, emoji });
  }
  for (const name of ["Billing", "Email", "Checkout", "Web client", "Platform"]) {
    modules[name] = (await web("blake", "POST", "/modules", { project_id: project, name, description: "", status: "active" })).id;
  }
  await web("blake", "POST", "/labels", { project_id: project, name: "refunds", color: "#2DD4BF" });

  const file = (t: number, key: string, by: Who, fields: { title: string; module: string; priority: string; label?: string; for?: string }) =>
    events.push({ t, run: async () => {
      const { module, label, for: whose, ...rest } = fields;
      const common = { ...rest, status: "todo", description: "", labels: label ? [label] : [], assignees: whose ? [whose] : [] };
      const reply = isAgent(by)
        ? await mcp(by, "create_issue", { project: "PAY", module, ...common })
        : (await web(by, "POST", "/issues", { project_id: project, module_id: modules[module], ...common })).identifier;
      const id = /PAY-(\d+)/.exec(reply)!;
      ids[key] = id[0];
      nums[key] = (reader.query("SELECT id FROM issues WHERE project_id = ? AND sequence = ?").get(project, Number(id[1])) as any).id;
    } });
  const move = (t: number, key: string, by: Who, status: string, evidence?: string) =>
    events.push({ t, run: () => isAgent(by)
      ? mcp(by, "update_issue", { identifier: ids[key], status, ...(evidence ? { evidence } : {}) })
      : web(by, "PUT", `/issues/${nums[key]}`, { status }) });

  for (const [days, key, by, module, priority, title, extra] of ISSUES) file(days * D, key, by, { title, module, priority, ...extra });
  let n = 0;
  for (const [week, count] of PER_WEEK.entries()) {
    for (let i = 0; i < count; i++, n++) {
      const [module, title] = HISTORY[n].split(": ");
      const born = (83 - week * 7) * D - i * 11 * H - 90;
      if (born < 6 * H) continue;
      const by = (["ada", "opencode", "blake", "cursor"] as const)[n % 4];
      file(born, `past${n}`, by === "opencode" ? "blake" : by === "cursor" ? "ada" : by, { title, module, priority: ["medium", "high", "low", "medium"][(n + i) % 4] });
      const start = born - (8 + (n * 7) % 40) * H, end = start - (3 + (n * 13) % 46) * H;
      if (n % 9 === 8 || end < 4 * H) continue;
      const to = n % 17 === 16 ? "cancelled" : "done";
      move(start, `past${n}`, by, "active");
      move(end, `past${n}`, by, to, to === "done" && isAgent(by) ? "Tests pass." : undefined);
    }
  }

  // The refund thread, done by the agents with evidence.
  move(37 * D, "reqid", "opencode", "active");
  move(35 * D, "reqid", "opencode", "done", "cargo test: 214 passed. The pending refund row carries request_id before the provider call.");
  move(34 * D, "retry", "opencode", "active");
  move(30 * D, "retry", "opencode", "done", "Dropped the provider reply 50 times in staging: one refund ID per request, one ledger credit each.");
  move(29 * D, "ledger", "cursor", "active");
  move(27 * D, "ledger", "cursor", "done", "ledger_replay.rs: 3 scenarios, one credit each.");
  move(13 * D, "applepay", "cursor", "active");
  move(12 * D, "applepay", "cursor", "done", "Throttled to Slow 3G: the button renders once.");
  move(21 * D, "button", "ada", "active");
  move(16 * D, "button", "ada", "done");
  for (const [days, key, by] of [[25, "partial", "blake"], [10, "invoicepdf", "ada"], [5, "receipt", "ada"], [4, "webhook", "opencode"]] as const) move(days * D, key, by, "active");
  events.push({ t: 19 * D - 10, run: () => mcp("opencode", "link_issues", { source: ids.sdk, target: ids.vatid, relation_type: "blocks" }) });
  events.push({ t: 6 * D - 10, run: () => mcp("opencode", "link_issues", { source: ids.sdk, target: ids.enable, relation_type: "blocks" }) });
  events.push({ t: 1 * D - 5, run: () => mcp("opencode", "link_issues", { target: ids.threshold, relation_type: "blocks", user: "blake", note: "Only a person can set the bar" }) });

  const plan = (t: number, title: string, steps: () => { title: string; issue_id?: number; done?: boolean }[]) =>
    events.push({ t, run: () => web("blake", "POST", "/plans", { project_id: project, title, steps: steps() }) });
  plan(32 * D, "Checkout speed", () => [
    { title: "Show the total before the address step", done: true },
    { title: "Stop the Apple Pay flicker", issue_id: nums.applepay },
    { title: "Measure time to first paint on the cart" },
  ]);
  plan(25 * D, "Refund receipts", () => [
    { title: "Redesign the refund receipt", issue_id: nums.receipt },
    { title: "Send a receipt email when a refund settles", issue_id: nums.email },
  ]);

  // Two features, and the pilot people agreed on 20 days ago.
  let pilot: any;
  events.push({ t: 20 * D - 30, run: async () => {
    const feature = (title: string, emoji: string, module: string, keys: string[], description: string) =>
      web("blake", "POST", "/features", { project_id: project, title, emoji, description, module_id: modules[module], issue_ids: keys.map((k) => nums[k]) });
    const refunds = await feature("Refunds", "lucide:Undo2", "Billing", ["retry", "email", "reqid", "partial"], "Customers can return all or part of a payment to its original method.");
    await feature("Receipts", "lucide:Receipt", "Billing", ["receipt", "email"], "Customers get a receipt for every payment and refund.");
    const day = (offset: number) => stamp(-offset * D).slice(0, 10);
    pilot = await web("blake", "POST", "/milestones", {
      project_id: project, title: "Refunds pilot", goal: "Open refunds to ten pilot stores once retries are safe.", target_date: day(14),
      issue_ids: ["reqid", "retry", "ledger", "applepay", "ratelimit"].map((k) => nums[k]), feature_ids: [refunds.id],
      checks: [
        { title: "Replay each refund 100 times: one credit", description: "For each pilot store, replay the same accepted refund 100 times after losing its response." },
        { title: "Support can explain every refund state" },
        { title: "A refund reaches the bank within a day" },
      ],
    });
    await web("blake", "POST", `/milestones/${pilot.id}/activate`);
  } });
  events.push({ t: 14 * D, run: async () => {
    await web("blake", "POST", `/milestones/${pilot.id}/issues`, { issue_id: nums.button });
    await web("blake", "DELETE", `/milestones/${pilot.id}/issues/${nums.ratelimit}`);
  } });
  const record = (t: number, by: Agent, check: string, result: string, note: string) =>
    events.push({ t, run: () => mcp(by, "manage_milestone", { action: "record", identifier: pilot.identifier, check, result, note }) });
  record(5 * D, "cursor", "C2", "passed", "Support named all six states from the order page.");
  record(3 * D, "cursor", "C3", "passed", "10 of 10 live refunds in the bank file by 09:00 the next day.");
  record(5 * H, "opencode", "C1", "failed", "Store 7 got two credits on replay 63 of 100. Ledger rows 88412 and 88413 share request ID `rf_7c1e`.");

  await tell(events);
  at(0);
  const refusal = await mcp("opencode", "manage_milestone", { action: "complete", identifier: pilot.identifier }).then(() => { throw new Error("the pilot completed with a failed check"); }, (e) => e.message);
  console.log(refusal);
  return { button: nums.button };
}

// ── the views ────────────────────────────────────────────────────────────
interface View {
  name: string; path: string; theme: "dark" | "light"; width: number; height: number; scale: number; phone?: boolean;
  prepare?: (page: Page) => Promise<void>;
  clip?: (page: Page) => Promise<Clip>;
}
const VIEWS: View[] = [
  // The verdict, and the work bar running into its gate.
  { name: "gate", path: "/PAY/milestones/PAY-MS-1", theme: "dark", width: 600, height: 1400, scale: 4, phone: true,
    clip: async (page) => {
      const verdict = await box(page.getByText("Not ready to complete", { exact: true }));
      const work = await box(page.locator("[data-planning-instrument]"));
      return span(work.x - 20, verdict.y - 22, right(work) + 20, bottom(work) + 18);
    } },
  { name: "gate-phone", path: "/PAY/milestones/PAY-MS-1", theme: "dark", width: 390, height: 1400, scale: 3, phone: true,
    clip: async (page) => {
      const verdict = await box(page.getByText("Not ready to complete", { exact: true }));
      const work = await box(page.locator("[data-planning-instrument]"));
      return span(0, verdict.y - 22, 390, bottom(work) + 18);
    } },
  { name: "chart", path: "/PAY/insights", theme: "dark", width: 960, height: 1100, scale: 4,
    prepare: async (page) => { await page.getByTestId("insights-scope").selectOption("project"); await settle(page, 1200); } },
  { name: "rail", path: "/PAY/overview", theme: "light", width: 1100, height: 680, scale: 4 },
  { name: "projects", path: "/PAY/overview", theme: "light", width: 390, height: 790, scale: 4, phone: true,
    prepare: async (page) => { await page.getByRole("button", { name: "Projects", exact: true }).last().tap(); await settle(page, 1000); } },
  { name: "overview", path: "/PAY/overview", theme: "dark", width: 1360, height: 850, scale: 2 },
];

async function capture(browser: Browser) {
  mkdirSync(OUT, { recursive: true });
  // On lific.dev's home page, beside the views landing.ts takes.
  if (!ONLY.size || ONLY.has("insights")) {
    await homeViews(browser, [{ name: "insights", path: "/PAY/insights", prepare: async (page) => { await page.getByTestId("insights-scope").selectOption("project"); await settle(page, 1200); } }]);
  }
  for (const v of VIEWS) {
    if (ONLY.size && !ONLY.has(v.name)) continue;
    const ctx = await browser.newContext({ viewport: { width: v.width, height: v.height }, deviceScaleFactor: v.scale, colorScheme: v.theme, reducedMotion: "reduce", timezoneId: TZ, ...(v.phone ? { isMobile: true, hasTouch: true } : {}) });
    await ctx.addInitScript((theme) => localStorage.setItem("lific_theme", theme), v.theme);
    const page = await signIn(ctx, "blake");
    page.setDefaultTimeout(10_000);
    await page.goto(`${base}/#${v.path}`);
    await settle(page, 900);
    await v.prepare?.(page);
    await page.mouse.move(1, 1);
    const clip = await v.clip?.(page);
    const file = join(OUT, `${v.name}.png`);
    await page.screenshot({ path: file, ...(clip ? { clip } : {}) });
    execFileSync("pngquant", ["--force", "--quality", "85-99", "--output", file, file]);
    console.log(`${v.name}.png shows ${clip ? `${clip.width} x ${clip.height}` : `${v.width} x ${v.height}`}`);
    await ctx.close();
  }
}

process.exit(await play<Seeded>({
  project: { name: "Payments", identifier: "PAY" },
  seed,
  // An activation time can't change once it's set, and links have no clock of their own.
  amend: (db, { button }) => {
    db.query("UPDATE milestones SET activated_at = created_at").run();
    db.query("UPDATE milestone_issues SET created_at = CASE WHEN issue_id = ? THEN ? ELSE ? END").run(button, stamp(14 * D), stamp(20 * D - 30));
  },
  capture,
}));
