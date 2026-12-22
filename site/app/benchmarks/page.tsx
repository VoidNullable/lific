import results from "@/public/benchmarks/results.json";
import { GuideFrame, guideMetadata } from "../guides/shared";
import { Section } from "../guides/[slug]/article";

const { meta, summary, runs } = results;
const { claims, pairs } = summary;
const rounds = runs.flatMap((run) => run.rounds);
const number = (n: number) => n.toLocaleString("en-US");
const mib = (bytes: number) => (bytes / 1024 ** 2).toFixed(1);
const title = "Lific benchmarks: MCP tokens and concurrent claims";
const description = `Four workers tried to claim the same issue in ${claims.rounds} rounds. See each result, token counts for CLI and MCP reads, and the script to repeat the tests.`;

export const metadata = guideMetadata("/benchmarks", title, description);

function ClaimResults() {
  return (
    <figure className="rounded-xl border border-border bg-bg-subtle px-4 py-6 sm:px-7">
      <figcaption className="font-display text-heading font-semibold">
        Which worker got the claim
      </figcaption>
      <p className="mt-1 text-body text-text-muted">
        Each column is one issue. Green marks the worker stored in SQLite.
      </p>
      <div className="mt-6 space-y-2" aria-hidden>
        {Array.from({ length: claims.workers }, (_, i) => (
          <div key={i} className="flex items-center gap-3">
            <span className="w-14 shrink-0 text-body-sm text-text-muted">Agent {i + 1}</span>
            {runs.map((run, trial) => (
              <div key={trial} className="grid flex-1 auto-cols-fr grid-flow-col gap-px sm:gap-1">
                {run.rounds.map((round) => (
                  <span
                    key={round.issue}
                    className={`h-5 rounded-xs ${round.stored === `agent${i + 1}` ? "bg-success" : "bg-border"}`}
                  />
                ))}
              </div>
            ))}
          </div>
        ))}
      </div>
      <p className="sr-only">
        {Array.from({ length: claims.workers }, (_, i) =>
          `Agent ${i + 1} won ${rounds.filter((row) => row.stored === `agent${i + 1}`).length} claims.`,
        ).join(" ")}
      </p>
      <p className="mt-6 border-t border-border pt-4 text-body-lg tabular-nums">
        {claims.attempts} requests · {claims.held} grants · {claims.refused} conflicts
      </p>
    </figure>
  );
}

export default function Benchmarks() {
  return (
    <GuideFrame
      page="benchmarks"
      schema={{
        "@context": "https://schema.org",
        "@type": "Dataset",
        name: title,
        description,
        url: "https://lific.dev/benchmarks",
        creator: { "@type": "Organization", name: "Lific", url: "https://lific.dev" },
        distribution: {
          "@type": "DataDownload",
          encodingFormat: "application/json",
          contentUrl: "https://lific.dev/benchmarks/results.json",
        },
      }}
    >
      <article>
        <header id="claims" className="grid scroll-mt-20 items-center gap-10 py-[clamp(3rem,8vh,5.5rem)] lg:grid-cols-2">
          <div>
            <p className="text-body font-medium text-success">
              Lific 4.0 development build · <time dateTime={meta.date}>{meta.date}</time>
            </p>
            <h1 className="mt-4 text-[clamp(2.25rem,5vw,3.25rem)] leading-tight">Lific benchmarks</h1>
            <p className="mt-5 max-w-[50ch] text-lead leading-relaxed text-text-muted">
              Four MCP workers tried to claim the same issue at once.
              In all {claims.rounds} rounds, <strong className="text-text">one worker got the claim</strong>.
              The other three received a conflict naming the holder.
            </p>
            <a className="mt-6 inline-block rounded-md bg-btn-success px-4 py-2.5 text-body-lg font-semibold text-btn-success-text hover:bg-btn-success-hover" href="#reproduce">
              Repeat the tests
            </a>
          </div>
          <ClaimResults />
        </header>
        <Section title="What the claim protects">
          <p>
            In each trial, four local processes used different bot accounts and worker IDs on
            the same SQLite database. They waited at a barrier before requesting each fresh
            Todo issue. The runner checked that the stored claim matched the winner and the
            issue was Active.
          </p>
          <p>
            An issue claim can’t lock files. Two sessions sharing a worker identity can even
            renew each other’s claims. <a href="/guides/prevent-duplicate-agent-work">Check your workers</a>{" "}
            before relying on a shared queue. This test didn’t measure fairness or recovery after a crash.
          </p>
        </Section>
        <Section id="tools" title="MCP tool definitions">
          <p>
            The {summary.tools} definitions in <code>tools/list</code> took{" "}
            <strong>{number(summary.catalog.tokens)} tokens</strong> as compact JSON, including the
            annotations and input and output schemas. The raw results include a count for each tool.
          </p>
          <p>
            We used <code>{meta.encoding}</code> for every count. A client that loads tools on
            demand may send fewer definitions. The reply measurements below count the text an
            MCP tool returns, excluding its wrapper and any separate structured result.
          </p>
        </Section>
        <Section id="resume" title="Resuming a project">
          <p>
            After a worker disconnected, we added a checkout issue, moved another to Active and
            left a comment. In a fresh process, the same bot called{" "}
            <code>get_briefing(project="LAB", since="last")</code>.
            The reply covered all three changes in <strong>{number(summary.resume_tokens)} tokens</strong>.
          </p>
          <p>
            Reading all 12 issues and three pages individually took {number(summary.full_tokens)} tokens
            with the IDs already known. Those reads include the full text. Use the{" "}
            <a href="/guides/resume-after-context-compaction">briefing to find where to resume</a>,
            then open the record you need.
          </p>
        </Section>
        <Section id="cli" title="CLI and MCP replies">
          <p>
            We asked the same database for the same records in each format. The list command
            includes issue descriptions in JSON. MCP sends short rows. Compacting the JSON
            removes whitespace but keeps those extra fields.
          </p>
          <table className="w-full text-right text-body tabular-nums sm:text-body-lg">
            <caption className="pb-3 text-left text-text">Median tokens per reply, {runs.length} trials</caption>
            <thead className="border-y border-border text-text">
              <tr>
                <th scope="col" className="py-3 text-left">Read</th>
                <th scope="col">CLI JSON</th>
                <th scope="col">Compact JSON</th>
                <th scope="col">MCP text</th>
              </tr>
            </thead>
            <tbody>
              {([
                ["11 Todo issues", pairs.todo],
                ["One issue", pairs.issue],
                ["One page", pairs.page],
              ] as const).map(([label, row]) => (
                <tr key={label} className="border-b border-border/60">
                  <th scope="row" className="py-3 pr-2 text-left font-medium">{label}</th>
                  <td>{number(row.cli)}</td>
                  <td>{number(row.cli_compact)}</td>
                  <td className="text-text">{number(row.mcp)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p>
            A missing issue returned {summary.missing_tokens} tokens over MCP. For the same text
            format at a terminal, use <a href="/docs/cli#tool"><code>lific tool call</code></a>.
          </p>
        </Section>
        <Section id="setup" title="Setup and memory">
          <p>
            We copied one {mib(meta.binary_bytes)} MiB Linux executable into a new directory.
            Two commands initialized the test instance without a service and created its first project.
            That excludes download, compilation and editor configuration. For a working installation,
            <a href="/docs/agent-setup"> choose the agent’s account and verify access</a>.
          </p>
          <p>
            One local stdio process used a median of {mib(summary.rss_kib.initialized * 1024)} MiB
            of resident memory after the MCP handshake and {mib(summary.rss_kib.after_reads * 1024)} MiB
            after reads. The latter ranged from {mib(Math.min(...runs.map((r) => r.rss_kib.after_reads)) * 1024)} to{" "}
            {mib(Math.max(...runs.map((r) => r.rss_kib.after_reads)) * 1024)} MiB. These snapshots
            include shared memory. The web server was off.
          </p>
        </Section>
        <Section id="reproduce" title="Repeat the tests">
          <p>
            We tested revision <code>{meta.revision.slice(0, 8)}</code> on {meta.os} {meta.machine}.
            This development build still printed <code>{meta.version}</code>. The published 3.1.1
            binary has a different tool catalog.
          </p>
          <p>
            Follow the <a href="/benchmarks/method.md">build and measurement instructions</a>.
            The <a href="/benchmarks/run.py" download>Python runner</a> creates a temporary database
            for each trial. Compare your output with the{" "}
            <a href="/benchmarks/results.json">raw results and executable digest</a>.
            You can run the tests offline once the tokenizer is cached.
          </p>
        </Section>
      </article>
    </GuideFrame>
  );
}
