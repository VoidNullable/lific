// Run from the operator's shell. Never imported by the site or its build.
import { parseArgs } from "node:util";

const site = "https://lific.dev";
const api = "https://api.cloudflare.com/client/v4";
const hour = 3600_000;
const limit = 10_000;
const crawlers = {
  anthropicSearch: "Claude-SearchBot",
  anthropicUser: "Claude-User",
  anthropicCrawler: "ClaudeBot",
  openaiSearch: "OAI-SearchBot",
  openaiUser: "ChatGPT-User",
  openaiCrawler: "GPTBot",
  perplexitySearch: "PerplexityBot",
  perplexityUser: "Perplexity-User",
  google: "Googlebot",
  bing: "bingbot",
};

export function windows({ days, hours, end }, now = Date.now()) {
  if (days !== undefined && hours !== undefined) throw Error("Choose --days or --hours.");
  const unit = hours === undefined ? 24 * hour : hour;
  const value = hours ?? days ?? "7";
  const length = Number(value);
  if (!/^[1-9]\d*$/.test(value) || length * unit > 15 * 24 * hour) {
    throw Error("Use 1 to 15 days or 1 to 360 hours per period.");
  }
  // Exclude the incomplete UTC day/hour unless an exact end is supplied.
  if (end !== undefined && !/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/.test(end)) {
    throw Error("Use --end YYYY-MM-DDTHH:mm:ssZ.");
  }
  const stop = end === undefined ? Math.floor(now / unit) * unit : Date.parse(end);
  const iso = (ms) => new Date(ms).toISOString().replace(".000Z", "Z");
  if (!Number.isFinite(stop) || stop > now || (end !== undefined && iso(stop) !== end)) {
    throw Error("The end must be a valid UTC timestamp in the past.");
  }
  const start = stop - length * unit;
  return {
    previous: { start: iso(start - length * unit), end: iso(start) },
    current: { start: iso(start), end: iso(stop) },
  };
}

export function publishedPaths(xml) {
  const paths = new Set(["/llms.txt", "/llms-full.txt", "/skills/lific/SKILL.md"]);
  for (const [, location] of xml.matchAll(/<loc>([^<]+)<\/loc>/g)) {
    const { origin, pathname } = new URL(location);
    if (origin !== site || !/^\/(?:[a-zA-Z0-9_-]+(?:\/[a-zA-Z0-9_-]+)*)?$/.test(pathname)) {
      throw Error("Unexpected sitemap location. Check the published inventory.");
    }
    paths.add(pathname);
    if (pathname !== "/") paths.add(`${pathname}.md`);
  }
  if (!paths.has("/") || !paths.has("/docs") || !paths.has("/guides")) {
    throw Error("Published sitemap is missing required pages.");
  }
  return [...paths].sort();
}

async function cloudflare(path, token, query) {
  const response = await fetch(api + path, {
    method: query ? "POST" : "GET",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: query ? JSON.stringify({ query }) : undefined,
    redirect: "error",
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw Error(`Cloudflare HTTP ${response.status}. Check authorization and limits.`);
  const data = await response.json();
  if (data.success === false || data.errors?.length) {
    throw Error("Cloudflare rejected an analytics request. Check zone permissions, retention and query limits.");
  }
  return data;
}

function tokenForReport() {
  if (process.env.CLOUDFLARE_API_TOKEN) return process.env.CLOUDFLARE_API_TOKEN;
  const result = Bun.spawnSync(["./node_modules/.bin/wrangler", "auth", "token", "--json"], {
    cwd: import.meta.dir + "/..", stdout: "pipe", stderr: "pipe",
  });
  if (result.success) {
    let token;
    try {
      ({ token } = JSON.parse(result.stdout.toString()));
    } catch {
      throw Error("Wrangler returned an unreadable authentication response.");
    }
    if (token) return token;
  }
  throw Error("Use an authenticated Wrangler installation or a read-only CLOUDFLARE_API_TOKEN.");
}

async function traffic(zone, token, paths, period) {
  const filter = `requestSource:"eyeball",clientRequestHTTPMethodName:"GET",
    clientRequestHTTPHost_in:["lific.dev","www.lific.dev"],
    clientRequestPath_in:${JSON.stringify(paths)},
    datetime_geq:"${period.start}",datetime_lt:"${period.end}"`;
  const groups = { all: "", ...crawlers };
  const selections = Object.entries(groups).map(([name, agent]) => `
    ${name}:httpRequestsAdaptiveGroups(limit:${limit},filter:{
      ${filter} ${agent ? `userAgent_like:"%${agent}%"` : ""}
    }) { count dimensions { clientRequestPath edgeResponseStatus } avg { sampleInterval } }
  `);
  const response = await cloudflare("/graphql", token, `{
    viewer { zones(filter:{zoneTag:"${zone}"}) { ${selections.join("\n")} } }
  }`);
  return response.data?.viewer?.zones?.[0];
}

export function summarize(rows, paths) {
  if (!Array.isArray(rows) || rows.length >= limit) {
    throw Error("Missing or potentially truncated data. Shorten the reporting period.");
  }
  const totals = { requests: 0, ok: 0, redirects: 0, notModified: 0, errors: 0 };
  const byPath = new Map();
  let sampled = false;
  for (const { count, dimensions, avg } of rows) {
    const { clientRequestPath: path, edgeResponseStatus: status } = dimensions;
    if (!paths.includes(path) || !Number.isFinite(count) || count < 0 ||
        !Number.isInteger(status) || !Number.isFinite(avg?.sampleInterval)) {
      throw Error("Unexpected analytics row.");
    }
    sampled ||= avg.sampleInterval > 1;
    const row = byPath.get(path) ?? { path, ok: 0, otherStatuses: {} };
    totals.requests += count;
    if (status >= 200 && status < 300) {
      totals.ok += count;
      row.ok += count;
    } else {
      row.otherStatuses[status] = (row.otherStatuses[status] ?? 0) + count;
      if (status === 304) totals.notModified += count;
      else if (status >= 300 && status < 400) totals.redirects += count;
      else totals.errors += count;
    }
    byPath.set(path, row);
  }
  return { ...totals, sampled, byPath };
}

export function compare(previous, current, paths) {
  const { byPath: before, ...prior } = summarize(previous, paths);
  const { byPath: after, ...recent } = summarize(current, paths);
  const pages = [...new Set([...before.keys(), ...after.keys()])].map((path) => {
    const old = before.get(path);
    const row = after.get(path);
    const ok = row?.ok ?? 0;
    const previousOk = old?.ok ?? 0;
    return { path, ok, previousOk, change: ok - previousOk,
      otherStatuses: row?.otherStatuses ?? {}, previousOtherStatuses: old?.otherStatuses ?? {} };
  });
  pages.sort((a, b) => b.ok - a.ok || a.path.localeCompare(b.path));
  return { current: recent, previous: prior, pages };
}

export function compact(report) {
  const { pages, userAgents, ...base } = report;
  const leaders = (rows, n) => rows.filter((r) => r.ok > 0).slice(0, n)
    .map(({ path, ok, previousOk }) => ({ path, ok, previousOk }));
  return {
    ...base,
    topPages: leaders(pages, 10),
    topGuides: leaders(pages.filter((p) => p.path.startsWith("/guides/") && !p.path.endsWith(".md")), 5),
    topAgentFiles: leaders(pages.filter((p) => /\.(md|txt)$/.test(p.path)), 5),
    userAgents: Object.fromEntries(Object.entries(userAgents).map(([name, group]) => [
      name, {
        ok: group.current.ok, previousOk: group.previous.ok, errors: group.current.errors,
        topPages: leaders(group.pages, 3),
      },
    ])),
  };
}

async function report(options) {
  const periods = windows(options);
  const token = tokenForReport();
  const [sitemap, zones] = await Promise.all([
    fetch(`${site}/sitemap.xml`, { signal: AbortSignal.timeout(15_000), redirect: "error" }),
    cloudflare("/zones?name=lific.dev", token),
  ]);
  if (!sitemap.ok) throw Error(`Sitemap returned HTTP ${sitemap.status}.`);
  const paths = publishedPaths(await sitemap.text());
  const zone = zones.result?.find((item) => item.name === "lific.dev")?.id;
  if (!/^[0-9a-f]{32}$/.test(zone)) throw Error("No readable lific.dev zone.");
  const [previous, current] = await Promise.all(
    [periods.previous, periods.current].map((period) => traffic(zone, token, paths, period)),
  );
  return {
    generatedAt: new Date().toISOString(),
    periods,
    scope: "Cloudflare estimated GET requests to current sitemap pages, Markdown and agent files on lific.dev and www. UTC, end exclusive. ok = 2xx.",
    limits: "Includes automation and local tests. User-agent matches are unverified subsets of all requests. No unique visitors, referrals, citations or installs inferred.",
    ...compare(previous?.all, current?.all, paths),
    userAgents: Object.fromEntries(Object.entries(crawlers).map(([alias, name]) =>
      [name, compare(previous?.[alias], current?.[alias], paths)])),
  };
}

if (import.meta.main) {
  try {
    const { values } = parseArgs({ args: Bun.argv.slice(2), options: {
      days: { type: "string" }, hours: { type: "string" }, end: { type: "string" },
      full: { type: "boolean" },
    } });
    const data = await report(values);
    console.log(JSON.stringify(values.full ? data : compact(data), null, 2));
  } catch (error) {
    console.error(`Site traffic: ${error.message}`);
    process.exitCode = 1;
  }
}
