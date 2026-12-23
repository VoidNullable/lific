import { mebibytes, trackers } from "@/lib/weight";

type Tracker = (typeof trackers)[keyof typeof trackers];

const all: Tracker[] = Object.values(trackers);
const whole = (n: number) => Math.round(n).toLocaleString("en-US");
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
  const longest = Math.max(...all.map((row) => row.summary.busy_bytes.median));
  return (
    <figure className="rounded-xl border border-border bg-bg-subtle px-4 py-5 sm:px-7 sm:py-6">
      <figcaption className="font-display text-heading font-semibold">
        Memory with 1,000 issues
      </figcaption>
      <p className="mt-1 text-body text-text-muted">
        MiB after 2,000 reads, databases included
      </p>
      <ul className="mt-5 space-y-3.5">
        {all.map((row) => {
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
    // On a phone each label takes its own line, which leaves room for six numbers.
    <table role="table" className="block w-full table-fixed text-right text-body-sm tabular-nums sm:table sm:text-body">
      <caption className="block pb-3 sm:table-caption text-left text-body text-text">
        Medians of {all[0].runs.length} trials
      </caption>
      <thead role="rowgroup" className="block border-y border-border text-text sm:table-header-group">
        <tr role="row" className="grid grid-cols-6 sm:table-row">
          <th role="columnheader" scope="col" className="hidden w-[25%] sm:table-cell">
            <span className="sr-only">Measure</span>
          </th>
          {all.map(({ name }) => (
            <th role="columnheader" key={name} scope="col" className={`py-3 font-semibold ${name === "Lific" ? "text-success" : ""}`}>
              {name}
            </th>
          ))}
        </tr>
      </thead>
      <tbody role="rowgroup" className="block sm:table-row-group">
        {rows.map(([label, unit, value]) => (
          <tr role="row" key={label} className="grid grid-cols-6 border-b border-border/60 py-2.5 sm:table-row">
            <th role="rowheader" scope="row" className="col-span-6 pb-1 text-left font-medium leading-snug text-text sm:py-2.5 sm:pr-1">
              {label}
              <span className="ml-1.5 font-normal text-text-muted sm:ml-0 sm:block">{unit}</span>
            </th>
            {all.map((tracker) => (
              <td role="cell" key={tracker.name} className={tracker.name === "Lific" ? "font-medium text-text" : ""}>
                {value(tracker)}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

