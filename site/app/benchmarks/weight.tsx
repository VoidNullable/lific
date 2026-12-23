import data from "@/public/benchmarks/weight.json";

export const { trackers, work } = data;
type Tracker = (typeof trackers)[keyof typeof trackers];

const all: Tracker[] = Object.values(trackers);
const whole = (n: number) => Math.round(n).toLocaleString("en-US");
export const mebibytes = (bytes: number) => whole(bytes / 1024 ** 2);
export const seconds = (n: number) => (n < 1 ? n.toFixed(2) : n.toFixed(0));

function running({ name, summary }: Tracker) {
  if (name === "Beads") return "no server";
  if (summary.containers) return `${summary.containers} containers`;
  return trackers.lific.provisional && name === "Lific" ? "one process, 4.0 development build" : "one process";
}

/** The largest distance of any trial from its median, in percent. */
export const variation = Math.max(
  ...all.filter((row) => row.summary.busy_bytes.median > 0).map(({ summary: { busy_bytes: m } }) =>
    (Math.max(m.max - m.median, m.median - m.min) / m.median) * 100),
);

/** Bars share one linear scale, so their lengths compare directly. */
export function WeightChart() {
  const rows = all.toSorted((a, b) => a.summary.busy_bytes.median - b.summary.busy_bytes.median);
  const longest = rows[rows.length - 1].summary.busy_bytes.median;
  return (
    <figure className="rounded-xl border border-border bg-bg-subtle px-4 py-5 sm:px-7 sm:py-6">
      <figcaption className="font-display text-heading font-semibold">
        Memory with 1,000 issues
      </figcaption>
      <p className="mt-1 text-body text-text-muted">
        MiB, right after 2,000 reads. Databases included.
      </p>
      <ul className="mt-5 space-y-4">
        {rows.map((row) => {
          const bytes = row.summary.busy_bytes.median;
          const lific = row.name === "Lific";
          return (
            <li key={row.name}>
              <div className="flex items-baseline justify-between gap-3">
                <span>
                  <strong className={`font-display text-body-lg font-semibold ${lific ? "text-success" : ""}`}>
                    {row.name}
                  </strong>{" "}
                  <span className="text-body-sm text-text-muted">{running(row)}</span>
                </span>
                <span className={`text-heading font-semibold tabular-nums ${lific ? "text-success" : ""}`}>
                  {mebibytes(bytes)}
                </span>
              </div>
              <div className="mt-1.5 h-2.5 rounded-xs bg-surface/60" aria-hidden>
                <div
                  className={`h-full rounded-xs ${lific ? "bg-success" : "bg-text-faint"}`}
                  style={{ width: `${(bytes / longest) * 100}%` }}
                />
              </div>
            </li>
          );
        })}
      </ul>
    </figure>
  );
}

export function WeightTable() {
  const rows: [string, string, (tracker: Tracker) => string][] = [
    ["Download", "MiB", ({ summary }) => mebibytes(summary.download_bytes)],
    ["Installed", "MiB", ({ summary }) => mebibytes(summary.installed_bytes)],
    ["1,000 issues on disk", "MiB", ({ summary }) => mebibytes(summary.data_bytes.median)],
    ["Memory at rest", "MiB", ({ summary }) => mebibytes(summary.rest_bytes.median)],
    ["Memory after work", "MiB", ({ summary }) => mebibytes(summary.busy_bytes.median)],
    ["Start", "seconds", ({ summary }) => ("start_seconds" in summary ? seconds(summary.start_seconds!.median) : "none")],
    ["CPU while idle", "ms a minute", ({ summary }) => whole(summary.idle_cpu_ms_per_minute.median)],
    ["MCP tools", "count", ({ summary }) => whole(summary.mcp.servers[0].tools)],
    ["Tools, as a model reads them", "tokens", ({ summary }) => whole(summary.mcp.servers[0].model_tokens)],
    ["Tools, whole list", "tokens", ({ summary }) => whole(summary.mcp.servers[0].list_tokens)],
  ];
  return (
    <table className="w-full table-fixed text-right text-caption tabular-nums sm:text-body-lg">
      <caption className="pb-3 text-left text-body text-text">
        Medians of {all[0].runs.length} trials
      </caption>
      <thead className="border-y border-border text-text">
        <tr>
          <th scope="col" className="w-[27%] py-3 text-left font-semibold">
            <span className="sr-only">Measure</span>
          </th>
          {all.map(({ name }) => (
            <th key={name} scope="col" className={`py-3 font-semibold ${name === "Lific" ? "text-success" : ""}`}>
              {name}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map(([label, unit, value]) => (
          <tr key={label} className="border-b border-border/60">
            <th scope="row" className="py-2.5 pr-1 text-left font-medium leading-snug text-text">
              {label}
              <span className="block font-normal text-text-muted">{unit}</span>
            </th>
            {all.map((tracker) => (
              <td key={tracker.name} className={tracker.name === "Lific" ? "font-medium text-text" : ""}>
                {value(tracker)}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

