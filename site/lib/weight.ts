// Every page takes tool counts, tokens, versions and dates from this one measurement.
import weight from "@/public/benchmarks/weight.json";

export const { trackers } = weight;

interface Spread {
  median: number;
  min: number;
  max: number;
}
/** What every tracker has. The rest wasn't measured for all of them. */
export interface Tracker {
  name: string;
  summary: {
    containers: number;
    download_bytes: number;
    installed_bytes: number;
    rest_bytes: Spread;
    busy_bytes?: Spread;
    data_bytes?: Spread;
    start_seconds?: Spread;
    idle_cpu_ms_per_minute?: Spread;
    mcp?: { servers: { tools: number; model_tokens: number; list_tokens: number }[] };
  };
}
export const all: Tracker[] = Object.values(trackers);
/** The ones that could create and read 1,000 issues, by the memory that left them with. */
export const worked = all
  .flatMap(({ name, summary }) => (summary.busy_bytes ? [{ name, summary, busy: summary.busy_bytes }] : []))
  .sort((a, b) => a.busy.median - b.busy.median);

type Served = (typeof trackers)["lific" | "pad" | "beads" | "vikunja" | "gitea" | "plane"];
const measured = ({ summary: { mcp } }: Served, server = 0) => ({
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
const others = worked.filter(({ name, busy }) => name !== "Lific" && busy.median > 0);
/** "144 to 1,846": the memory of every server but Lific's after that work, in MiB. */
export const otherServers = `${mebibytes(others[0].busy.median)} to ${mebibytes(others[others.length - 1].busy.median)}`;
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
