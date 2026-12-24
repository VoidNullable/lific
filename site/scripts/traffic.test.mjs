import { expect, test } from "bun:test";
import { compact, compare, publishedPaths, summarize, windows } from "./traffic.mjs";

const now = Date.parse("2026-12-24T21:41:26Z");
const paths = publishedPaths(["/", "/docs", "/guides", "/guides/example"]
  .map((path) => `<loc>https://lific.dev${path}</loc>`).join("\n"));
const row = (path, count, status = 200, sampleInterval = 1) => ({
  count,
  dimensions: { clientRequestPath: path, edgeResponseStatus: status },
  avg: { sampleInterval },
});

test("defaults to adjacent closed UTC weeks and supports exact release windows", () => {
  expect(windows({}, now)).toEqual({
    previous: { start: "2026-12-10T00:00:00Z", end: "2026-12-17T00:00:00Z" },
    current: { start: "2026-12-17T00:00:00Z", end: "2026-12-24T00:00:00Z" },
  });
  expect(windows({ hours: "2" }, now).current.end).toBe("2026-12-24T21:00:00Z");
  expect(windows({ hours: "2", end: "2026-12-24T21:40:00Z" }, now).current.start)
    .toBe("2026-12-24T19:40:00Z");
  for (const options of [{ days: "16" }, { hours: "0" }, { hours: "3", days: "1" },
    { end: "2026-02-30T00:00:00Z" }, { end: "2027-01-10T00:00:00Z" }]) {
    expect(() => windows(options, now)).toThrow();
  }
});

test("only published paths and their Markdown or agent files can appear", () => {
  expect(paths).toContain("/docs.md");
  expect(paths).toContain("/llms.txt");
  expect(paths).not.toContain("/.md");
  expect(() => publishedPaths("<loc>https://elsewhere.example/</loc>")).toThrow();
  expect(() => summarize([row("/unlisted", 1)], paths)).toThrow();
  expect(() => summarize(undefined, paths)).toThrow();
  expect(() => summarize(Array(10_000).fill(row("/", 1)), paths)).toThrow();
});

test("preserves estimated counts, separates failures and includes lost traffic", () => {
  const totals = compare([row("/docs", 8)], [
    row("/guides/example", 4, 200, 2), row("/docs.md", 3), row("/", 2, 304),
    row("/docs", 5, 403), row("/docs", 1, 302),
  ], paths);
  expect(totals.current).toEqual({
    requests: 15, ok: 7, sampled: true, notModified: 2, redirects: 1, errors: 5,
  });
  expect(totals.pages.find((p) => p.path === "/docs")).toMatchObject({
    change: -8, ok: 0, otherStatuses: { 403: 5, 302: 1 },
  });
  const report = compact({ ...totals, userAgents: { ClaudeBot: compare([], [], paths) } });
  expect(report.topGuides[0].ok).toBe(4);
  expect(report.topAgentFiles[0].path).toBe("/docs.md");
  expect(report.userAgents.ClaudeBot.topPages).toEqual([]);
});
