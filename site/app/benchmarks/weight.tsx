import { all, mebibytes, number, trackers, worked, type Tracker } from "@/lib/weight";

const whole = (n: number) => number(Math.round(n));
export const seconds = (n: number) => (n < 1 ? n.toFixed(2) : n.toFixed(0));

const byRest = [...all].sort((a, b) => a.summary.rest_bytes.median - b.summary.rest_bytes.median);

function running({ name, summary }: Pick<Tracker, "name" | "summary">) {
  if (name === "Beads") return "no server";
  if (summary.containers) return summary.containers === 1 ? "one container" : `${summary.containers} containers`;
  return trackers.lific.provisional && name === "Lific" ? "one process, 4.0 development build" : "one process";
}

/** The largest distance of any trial from its median, in percent. */
export const variation = Math.max(
  ...worked.filter(({ busy }) => busy.median > 0).map(({ busy: m }) =>
    (Math.max(m.max - m.median, m.median - m.min) / m.median) * 100),
);

/** Bars share one linear scale, so their lengths compare directly. */
export function WeightChart() {
  const longest = worked[worked.length - 1].busy.median;
  return (
    <figure className="rounded-xl border border-border bg-bg-subtle px-4 py-5 sm:px-7 sm:py-6">
      <figcaption className="font-display text-heading font-semibold">
        Memory with 1,000 issues
      </figcaption>
      <p className="mt-1 text-body text-text-muted">
        MiB after 2,000 reads, databases included
      </p>
      <ul className="mt-5 space-y-2.5">
        {worked.map(({ name, summary, busy }) => {
          const lific = name === "Lific";
          return (
            <li key={name}>
              <div className="flex items-baseline justify-between gap-3">
                <span>
                  <strong className={`font-display text-body-lg font-semibold ${lific ? "text-success" : ""}`}>
                    {name}
                  </strong>{" "}
                  <span className="text-body-sm text-text-muted">{running({ name, summary })}</span>
                </span>
                <span className={`text-body-lg font-semibold tabular-nums ${lific ? "text-success" : ""}`}>
                  {mebibytes(busy.median)}
                </span>
              </div>
              <div className="mt-1 h-2 rounded-xs bg-surface/60" aria-hidden>
                <div
                  className={`h-full rounded-xs ${lific ? "bg-success" : "bg-text-faint"}`}
                  style={{ width: `${(busy.median / longest) * 100}%` }}
                />
              </div>
            </li>
          );
        })}
      </ul>
    </figure>
  );
}

type Column = [label: string, unit: string, value: (tracker: Tracker) => string | undefined];

/** One row per tracker. On a phone it scrolls sideways and the names stay put. */
function Numbers({ caption, more, rows, columns }: { caption: string; more?: string; rows: Tracker[]; columns: Column[] }) {
  return (
    <div role="region" aria-label={caption} tabIndex={0} className="overflow-x-auto">
      <table className="w-full border-separate border-spacing-0 text-right text-body-sm tabular-nums [overflow-wrap:normal] sm:text-body">
        <caption className="pb-3 text-left text-body text-text">
          {caption}
          {more && <span className="sm:hidden">. {more}</span>}
        </caption>
        <thead className="align-bottom text-text">
          <tr>
            <th scope="col" className="sticky left-0 border-y border-border bg-bg text-left">
              <span className="sr-only">Tracker</span>
            </th>
            {columns.map(([label, unit]) => (
              <th key={label} scope="col" className="border-y border-border py-2.5 pl-3.5 font-semibold leading-snug">
                {label} <span className="block font-normal text-text-muted">{unit}</span>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((tracker) => {
            const lific = tracker.name === "Lific";
            return (
              <tr key={tracker.name} className={lific ? "font-medium text-text" : ""}>
                <th
                  scope="row"
                  className={`sticky left-0 border-b border-border/60 bg-bg py-2.5 pr-3 text-left font-semibold ${lific ? "text-success" : "text-text"}`}
                >
                  {tracker.name}
                </th>
                {columns.map(([label, , value]) => (
                  <td key={label} className="border-b border-border/60 py-2.5 pl-3.5">
                    {value(tracker) ?? "n/a"}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export function WeightTable() {
  return (
    <Numbers
      caption={`Lightest first, medians of ${trackers.lific.runs.length} trials`}
      more="Swipe for the rest"
      rows={byRest}
      columns={[
        ["At rest", "MiB", ({ summary }) => mebibytes(summary.rest_bytes.median)],
        ["After work", "MiB", ({ summary }) => summary.busy_bytes && mebibytes(summary.busy_bytes.median)],
        ["Download", "MiB", ({ summary }) => mebibytes(summary.download_bytes)],
        ["Installed", "MiB", ({ summary }) => mebibytes(summary.installed_bytes)],
        ["1,000 issues", "MiB on disk", ({ summary }) => summary.data_bytes && mebibytes(summary.data_bytes.median)],
        ["Start", "seconds", ({ name, summary }) => (name === "Beads" ? "none" : summary.start_seconds && seconds(summary.start_seconds.median))],
        ["Idle CPU", "ms a minute", ({ summary }) => summary.idle_cpu_ms_per_minute && whole(summary.idle_cpu_ms_per_minute.median)],
      ]}
    />
  );
}

export function ToolTable() {
  return (
    <Numbers
      caption="MCP tools, fewest tokens first"
      rows={all
        .filter(({ summary }) => summary.mcp)
        .sort((a, b) => a.summary.mcp!.servers[0].model_tokens - b.summary.mcp!.servers[0].model_tokens)}
      columns={[
        ["Tools", "count", ({ summary }) => whole(summary.mcp!.servers[0].tools)],
        ["As a model reads them", "tokens", ({ summary }) => whole(summary.mcp!.servers[0].model_tokens)],
        ["Whole list", "tokens", ({ summary }) => whole(summary.mcp!.servers[0].list_tokens)],
      ]}
    />
  );
}
