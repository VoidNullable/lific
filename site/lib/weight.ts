// Every page takes tool counts, tokens, versions and dates from this one measurement.
import weight from "@/public/benchmarks/weight.json";

export const { trackers } = weight;

const measured = ({ summary: { mcp } }: (typeof trackers)[keyof typeof trackers], server = 0) => ({
  ...mcp.servers[server],
  version: mcp.version,
  date: mcp.date,
});

export const mcp = {
  lific: measured(trackers.lific),
  pad: measured(trackers.pad),
  beads: measured(trackers.beads),
  vikunja: measured(trackers.vikunja),
  vikunjaCommunity: measured(trackers.vikunja, 1),
  gitea: measured(trackers.gitea),
  plane: measured(trackers.plane),
};

export const number = (n: number) => n.toLocaleString("en-US");
export const mebibytes = (bytes: number) => number(Math.round(bytes / 1024 ** 2));
/** How much of a 200,000-token context window this many tokens fill. */
export const share = (tokens: number) => `${(tokens / 2000).toFixed(1)}%`;
export const longDate = (iso: string) =>
  new Date(`${iso}T00:00:00Z`).toLocaleDateString("en-US", {
    year: "numeric", month: "long", day: "numeric", timeZone: "UTC",
  });

const dates = [...new Set(Object.values(mcp).map(({ date }) => date))].sort();
export const lastMeasured = dates[dates.length - 1];
/** "December 23, 2026", or each date when trackers were measured on different days. */
export const measuredOn = dates.map(longDate).join(" and ");
