// A throwaway Lific instance for dock-quality.ts: a real binary on a free
// port, a database under a scratch folder, and two projects.
//
//   PAY  Payments: every optional planning record (modules, labels, plans,
//        Features, Milestones with checks, pages in a folder, a conventions
//        page, an attachment, relations, comments, assignees, a wait and an
//        agent claim), with long titles, emoji, a wide table and a code block.
//        Published, so signed-out readers can open it.
//   MAP  A project with nothing in it and a long name, for every empty state.
//
// Nothing here touches a real database; the caller removes the folder.
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { createServer } from "node:net";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { png } from "./png";

export const PASSWORD = "dock-quality-password-123";
export const ADMIN = "ada";
export const POPULATED = "PAY";
export const EMPTY = "MAP";

export interface Fixture {
  base: string;
  /** Session token for the admin, for API calls and the browser cookie. */
  token: string;
  ids: {
    issues: Record<string, { id: number; identifier: string }>;
    plans: Record<string, number>;
    pages: Record<string, number>;
    modules: Record<string, number>;
    features: Record<string, string>;
    milestones: Record<string, string>;
  };
  stop(): Promise<void>;
  log(): string;
}

function freePort(): Promise<number> {
  return new Promise((res, rej) => {
    const srv = createServer();
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      if (addr && typeof addr === "object") srv.close(() => res(addr.port));
      else srv.close(() => rej(new Error("could not allocate a port")));
    });
  });
}

function day(offset: number): string {
  const d = new Date(Date.now() + offset * 86_400_000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

const WIDE_DESCRIPTION = `Reproduce by dropping the first provider reply after it accepts the refund, then retry the same request.

| Store | Request ID | First attempt | Retry | Ledger credits | Provider reference | Notes from the replay run |
| --- | --- | --- | --- | --- | --- | --- |
| Northgate | req_01HZX4A9F3K2M7Q8R1T6V0W5Y | accepted | accepted | 2 | re_3PqLmN0aBcDeFgHiJkLmNoPq | the second credit appears after 41 seconds |
| Riverside | req_01HZX4B2C7D8E9F0G1H2J3K4L | accepted | timeout | 1 | re_3PqLmN0aBcDeFgHiJkLmNoPr | expected |

\`\`\`sh
curl -X POST https://payments.example.test/v1/refunds -H "Idempotency-Key: req_01HZX4A9F3K2M7Q8R1T6V0W5Y" -d amount=1299 -d currency=usd -d reason=requested_by_customer
\`\`\`

Logs: https://logs.example.test/search?query=service%3Arefunds%20AND%20request_id%3Areq_01HZX4A9F3K2M7Q8R1T6V0W5Y&from=now-7d&to=now 👤`;

const ISSUES: [key: string, title: string, fields: Record<string, unknown>][] = [
  ["retry", "Retrying a refund after a timeout can pay twice 👤", { priority: "urgent", module: "Billing", labels: ["bug", "refunds"], description: WIDE_DESCRIPTION, status: "active" }],
  ["reqid", "Save the refund request ID before calling the provider", { priority: "high", module: "Billing", labels: ["refunds"], status: "done" }],
  ["ledger", "Simulate a lost provider reply and check the ledger", { priority: "medium", module: "Billing", labels: ["refunds"], status: "todo" }],
  ["long", "When a customer changes currency halfway through checkout after applying a store credit and a gift card, the order total briefly shows the old currency symbol with the new amount", { priority: "medium", module: "Checkout", labels: ["bug"], status: "todo", description: "Long title on purpose: every list, header and breadcrumb must wrap or truncate it with a way to read it whole." }],
  ["coupon", "Checkout loses the coupon after a 3-D Secure challenge", { priority: "high", module: "Checkout", labels: ["bug"], status: "backlog" }],
  ["sdk", "Upgrade the payment provider SDK to v9", { priority: "medium", module: "Platform", status: "todo" }],
  ["pilot", "Turn on refunds for the ten pilot stores", { priority: "high", module: "Billing", labels: ["refunds"], status: "todo" }],
  ["vat", "Store the customer's VAT ID on each invoice", { priority: "low", module: "Billing", labels: ["tax"], status: "todo" }],
  ["history", "Order history table is unreadable on narrow phones", { priority: "low", module: "Storefront", status: "cancelled" }],
  ["webhook", "Verify provider webhook signatures with the new key format", { priority: "high", module: "Platform", status: "active" }],
  ["receipt", "Redesign the refund receipt 🧾", { priority: "none", module: "Storefront", status: "todo" }],
  ["bounce", "Bounced receipt emails retry forever", { priority: "medium", status: "backlog" }],
];

const PAGE = `## The replay test

Replay every accepted refund 100 times at each pilot store and check that exactly one ledger credit appears. 👤

| Step | Owner | Command | Expected result |
| --- | --- | --- | --- |
| Drop the provider reply | Agent | \`refund-replay --drop-first-reply --store northgate --count 100\` | One refund ID per request and one ledger credit per original refund |
| Read the ledger | Ada | \`ledger audit --since 1h --group-by request_id\` | No request ID with two credits |

## Evidence

Keep the report next to the Milestone check. [Read the plan](#/PAY/plans).

\`\`\`text
replay 63/100 store=7 request=req_01HZX4A9F3K2M7Q8R1T6V0W5Y credits=2 rows=88412,88413
\`\`\`
`;

/** The caller's environment without any LIFIC_* setting (LIFIC_URL,
 *  LIFIC_API_KEY...), with HOME and XDG_CONFIG_HOME inside the scratch
 *  folder, so neither the CLI nor the server can reach a cached login, a
 *  user config or a remote instance. */
function isolatedEnv(scratch: string): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(process.env)) if (!key.startsWith("LIFIC_")) env[key] = value;
  const home = join(scratch, "home");
  mkdirSync(join(home, ".config"), { recursive: true });
  return { ...env, HOME: home, XDG_CONFIG_HOME: join(home, ".config") };
}

export async function startFixture(bin: string, scratch: string): Promise<Fixture> {
  // Both run with cwd = scratch, so a relative LIFIC_BIN must be resolved here.
  bin = resolve(bin);
  scratch = resolve(scratch);
  const env = isolatedEnv(scratch);
  const config = join(scratch, "lific.toml");
  const db = join(scratch, "dock-quality.db");
  const cli = (args: string[]) =>
    execFileSync(bin, ["--config", config, "--db", db, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], cwd: scratch, env });
  cli(["init", "--no-service", "--json", "--name", "Dock quality", "--auth-mode", "passwords", "--password", PASSWORD]);
  cli(["user", "create", "--username", ADMIN, "--email", "ada@example.test", "--password", PASSWORD, "--admin", "--json"]);
  cli(["user", "create", "--username", "max", "--email", "max@example.test", "--password", PASSWORD, "--json"]);
  cli(["project", "create", "--name", "Payments", "--identifier", POPULATED, "--json"]);
  cli(["project", "create", "--name", "An extraordinarily long project name that has to wrap on a narrow phone", "--identifier", EMPTY, "--json"]);
  cli(["member", "add", "--project", POPULATED, "--user", "max", "--role", "maintainer", "--json"]);

  let serverLog = "";
  const port = await freePort();
  const base = `http://127.0.0.1:${port}`;
  const server: ChildProcess = spawn(bin, ["--config", config, "--db", db, "start", "--port", String(port), "--host", "127.0.0.1"], {
    stdio: ["ignore", "pipe", "pipe"],
    cwd: scratch,
    env,
  });
  server.stdout?.on("data", (d: Buffer) => (serverLog += d.toString()));
  server.stderr?.on("data", (d: Buffer) => (serverLog += d.toString()));
  // A script that fails before it calls stop() must not leave its server running.
  process.once("exit", () => server.kill("SIGKILL"));
  const stop = () =>
    new Promise<void>((res) => {
      if (server.exitCode !== null || server.signalCode !== null) return res();
      const kill = setTimeout(() => server.kill("SIGKILL"), 8_000);
      server.once("exit", () => { clearTimeout(kill); res(); });
      server.kill("SIGTERM");
    });

  try {
    const deadline = Date.now() + 30_000;
    for (;;) {
      try { if ((await fetch(`${base}/api/health`)).ok) break; } catch { /* starting */ }
      if (Date.now() > deadline) throw new Error(`server did not start at ${base}`);
      await Bun.sleep(100);
    }

    const login = async (identity: string) => {
      const res = await fetch(`${base}/api/auth/login`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ identity, password: PASSWORD }),
      });
      if (!res.ok) throw new Error(`login ${identity}: ${res.status} ${await res.text()}`);
      for (const cookie of res.headers.getSetCookie()) {
        const token = cookie.match(/^lific_token=([^;]+)/)?.[1];
        if (token) return token;
      }
      throw new Error(`login ${identity}: no session cookie`);
    };
    const token = await login(ADMIN);
    const call = async (auth: string, method: string, path: string, body?: unknown, extra: Record<string, string> = {}) => {
      const res = await fetch(`${base}/api${path}`, {
        method,
        headers: { Authorization: `Bearer ${auth}`, "Content-Type": "application/json", ...extra },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      const text = await res.text();
      if (!res.ok) throw new Error(`seed ${method} ${path}: ${res.status} ${text}`);
      return text ? JSON.parse(text) : null;
    };
    const api = (method: string, path: string, body?: unknown) => call(token, method, path, body);

    const projects = await api("GET", "/projects");
    const pay = projects.find((p: { identifier: string }) => p.identifier === POPULATED).id as number;
    const map = projects.find((p: { identifier: string }) => p.identifier === EMPTY).id as number;
    await api("PUT", `/projects/${pay}`, {
      description: "Checkout, billing and refunds for the storefront. Billing owns invoices, payment methods and refunds.",
      emoji: "💳",
      is_public: true,
    });
    await api("PUT", `/projects/${map}`, { emoji: "🗺️" });

    const ids: Fixture["ids"] = { issues: {}, plans: {}, pages: {}, modules: {}, features: {}, milestones: {} };
    for (const [name, description] of [
      ["Billing", "Invoices, payment methods and refunds."],
      ["Checkout", "Cart to confirmation."],
      ["Platform", "Provider integration, rate limits and infrastructure."],
      ["Storefront", "The customer-facing web app, its receipts and every email a customer reads after paying."],
    ]) ids.modules[name] = (await api("POST", "/modules", { project_id: pay, name, description, status: "active" })).id;
    for (const [name, color] of [["bug", "#F87171"], ["refunds", "#2DD4BF"], ["tax", "#FB923C"]])
      await api("POST", "/labels", { project_id: pay, name, color });

    for (const [key, title, f] of ISSUES) {
      const { module, ...rest } = f as { module?: string };
      const issue = await api("POST", "/issues", {
        project_id: pay,
        title,
        ...rest,
        ...(module ? { module_id: ids.modules[module] } : {}),
      });
      ids.issues[key] = { id: issue.id, identifier: issue.identifier };
    }
    const I = ids.issues;
    await api("PUT", `/issues/${I.retry.id}`, { assignees: [ADMIN, "max"], start_date: day(-6), target_date: day(4) });
    await api("PUT", `/issues/${I.pilot.id}`, { assignees: [ADMIN] });
    await api("POST", "/issues/link", { source: I.sdk.identifier, target: I.pilot.identifier, relation_type: "blocks" });
    await api("POST", "/issues/link", { source: I.reqid.identifier, target: I.retry.identifier, relation_type: "blocks" });
    await api("POST", "/issues/link", { source: I.retry.identifier, target: I.ledger.identifier, relation_type: "blocks" });
    await api("POST", "/issues/link", { source: I.ledger.identifier, target: I.pilot.identifier, relation_type: "blocks" });
    await api("POST", "/issues/link", { source: I.vat.identifier, target: I.receipt.identifier, relation_type: "relates_to" });
    await api("POST", `/issues/${I.pilot.id}/waits`, { user: "max", note: "Pick the ten pilot stores" });
    await api("POST", `/issues/${I.retry.id}/comments`, { content: "Confirmed in staging. @max this is safe to pilot once the SDK upgrade lands." });
    await api("POST", `/issues/${I.retry.id}/comments`, { content: "Replay report: https://ci.example.test/pilot/retry-report/63/artifacts/ledger-replay-store-7-request-req_01HZX4A9F3K2M7Q8R1T6V0W5Y.json" });

    const form = new FormData();
    form.append("file", new File([png(640, 360)], "ledger-replay.png", { type: "image/png" }));
    form.append("entity_type", "issue");
    form.append("entity_id", String(I.retry.id));
    const upload = await fetch(`${base}/api/attachments`, { method: "POST", headers: { Authorization: `Bearer ${token}` }, body: form });
    if (!upload.ok) throw new Error(`seed attachment: ${upload.status} ${await upload.text()}`);

    ids.plans.retries = (await api("POST", "/plans", {
      project_id: pay,
      title: "Make refund retries safe",
      steps: [
        { title: "Save the request ID before sending", issue_id: I.reqid.id, done: true },
        {
          title: "Reuse it after a timeout",
          issue_id: I.retry.id,
          description: "A retry looks up the saved ID and asks the provider for that refund instead of creating a new one.",
          steps: [{ title: "Store the ID with the pending refund", done: true }, { title: "Look up the ID on retry" }],
        },
        { title: "Simulate a lost reply and check the ledger", issue_id: I.ledger.id },
        { title: "Turn the pilot on", issue_id: I.pilot.id },
      ],
    })).id;
    ids.plans.receipts = (await api("POST", "/plans", {
      project_id: pay,
      title: "Refund receipts",
      steps: [{ title: "Redesign the refund receipt", issue_id: I.receipt.id }, { title: "Stop the bounce loop", issue_id: I.bounce.id }],
    })).id;

    const refunds = await api("POST", "/features", {
      project_id: pay,
      title: "Refunds",
      emoji: "💸",
      description: "Customers get their money back once, to the method that paid.",
      module_id: ids.modules.Billing,
      issue_ids: [I.retry.id, I.ledger.id, I.pilot.id],
      plan_ids: [ids.plans.retries],
    });
    ids.features.refunds = refunds.identifier;
    ids.features.receipts = (await api("POST", "/features", {
      project_id: pay,
      title: "Receipts customers can read on a phone without zooming or scrolling sideways",
      module_id: ids.modules.Storefront,
      plan_ids: [ids.plans.receipts],
    })).identifier;

    const pilot = await api("POST", "/milestones", {
      project_id: pay,
      title: "Refunds pilot",
      goal: "Open refunds to ten pilot stores once retries are safe.",
      start_date: day(-10),
      target_date: day(14),
      issue_ids: [I.reqid.id, I.retry.id, I.ledger.id, I.pilot.id],
      feature_ids: [refunds.id],
      checks: [
        { title: "Replay each accepted refund 100 times at every pilot store", description: "One credit per original request." },
        { title: "Retain the replay test report" },
      ],
    });
    await api("POST", `/milestones/${pilot.id}/activate`);
    const checks = (await api("GET", `/milestones/${pilot.id}`)).checks;
    await api("POST", `/milestones/${pilot.id}/checks/${checks[0].id}/results`, {
      result: "failed",
      note: "Store 7 received two credits on replay 63 of 100. Ledger rows 88412 and 88413 share one request ID.",
      url: "https://ci.example.test/pilot/retry-report/63",
    });
    ids.milestones.pilot = pilot.identifier;
    ids.milestones.planned = (await api("POST", "/milestones", {
      project_id: pay,
      title: "Reverse-charge invoices for business customers in the European Union",
      goal: "Business customers in the EU get invoices their accountants accept.",
      target_date: day(60),
      issue_ids: [I.vat.id],
    })).identifier;

    const folder = (await api("POST", "/folders", { project_id: pay, name: "Runbooks" })).id;
    ids.pages.runbook = (await api("POST", "/pages", { project_id: pay, folder_id: folder, title: "How we verify a refund against the ledger", content: PAGE })).id;
    ids.pages.notes = (await api("POST", "/pages", { project_id: pay, title: "Pilot store shortlist 👤", content: "Northgate, Riverside and eight more." })).id;
    // A new project starts with an empty conventions page: fill it in.
    const conventions = (await api("GET", `/pages?project_id=${pay}`)).find((p: { conventions?: boolean }) => p.conventions);
    if (!conventions) throw new Error("seed: the project has no conventions page");
    ids.pages.conventions = conventions.id;
    await api("PUT", `/pages/${conventions.id}`, {
      content: "## Issues\n\nOne issue per change. Name the user-visible effect in the title.\n\n## Evidence\n\nClose with the command you ran and its result.",
    });

    // An agent of the admin claims an issue, so Home and Agent activity have
    // something live to show.
    const bot = await call(token, "POST", "/auth/bots", { tool: "opencode" });
    await call(bot.key, "POST", `/issues/${I.webhook.id}/claim`, { minutes: 60 }, { "X-Lific-Worker": "dock-quality" });
    await call(bot.key, "POST", `/issues/${I.webhook.id}/comments`, { content: "Started on the Ed25519 key format; the old RSA path stays until the provider switches." });

    return { base, token, ids, stop, log: () => serverLog };
  } catch (err) {
    await stop();
    if (serverLog) console.error("--- server log ---\n" + serverLog.slice(-3000));
    throw err;
  }
}
