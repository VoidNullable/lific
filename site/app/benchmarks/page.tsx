import results from "@/public/benchmarks/results.json";
import { GuideFrame, guideMetadata } from "../guides/shared";
import { Section } from "../guides/[slug]/article";
import { mcp, mebibytes, number, otherServers, trackers } from "@/lib/weight";
import { ToolTable, variation, WeightChart, WeightTable } from "./weight";

const { meta, summary, runs } = results;
const { claims, pairs } = summary;
const released = meta.version.startsWith("lific 4.");
const rounds = runs.flatMap((run) => run.rounds);
const mib = (bytes: number) => (bytes / 1024 ** 2).toFixed(1);
const { lific, pad, beads } = trackers;
const measured = Object.values(trackers);
const dates = [...new Set(measured.map((tracker) => tracker.date))].sort();
const versions = new Intl.ListFormat("en-US");
const title = "Lific benchmarks: memory, MCP tokens and concurrent claims";
const description =
  `Memory and install sizes for ${measured.length} self-hosted issue trackers, MCP tool costs for six, and the scripts to repeat the tests.`;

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
        distribution: ["weight", "results"].map((name) => ({
          "@type": "DataDownload",
          encodingFormat: "application/json",
          contentUrl: `https://lific.dev/benchmarks/${name}.json`,
        })),
      }}
    >
      <article>
        <header id="weight" className="grid scroll-mt-20 items-center gap-8 py-[clamp(2rem,7vh,4.5rem)] lg:grid-cols-[4fr_5fr] lg:gap-12">
          <div>
            <h1 className="text-[clamp(2.25rem,5vw,3.25rem)] leading-tight">Lific benchmarks</h1>
            <p className="mt-4 max-w-[46ch] text-lead leading-relaxed text-text-muted">
              After 1,000 new issues and 2,000 reads, Lific holds{" "}
              <strong className="text-text">{mebibytes(lific.summary.busy_bytes.median)} MiB of memory</strong>.
              The other servers we ran through that workload hold {otherServers} MiB.
            </p>
            <a className="mt-6 inline-block rounded-md bg-btn-success px-4 py-2.5 text-body-lg font-semibold text-btn-success-text hover:bg-btn-success-hover" href="#numbers">
              Compare all the numbers
            </a>
          </div>
          <WeightChart />
        </header>
        <Section id="numbers" title="What each tracker weighs">
          <p>
            We measured each server 30 seconds after startup, then again after creating 1,000 issues
            and making 2,000 reads. Each had the same eight CPU threads. The totals include databases
            and other services in each install. Across three trials, memory after work stayed within{" "}
            {Math.ceil(variation)}% of each server’s median.
          </p>
          <WeightTable />
          <p>
            <strong>n/a</strong> means we have no comparable result. We measured Huly only at rest
            because we couldn’t run the same issue workload through REST. Other programs were busy
            during the GitLab, Huly, OpenProject, Redmine and Taiga trials, so we left out their
            timings and idle CPU. See the <a href="/benchmarks/method.md">settings and method</a>,
            including Huly’s memory limits and GitLab’s worker counts.
          </p>
          <p>
            The disk column includes the whole data directory or named volumes. Most of Taiga’s
            space is reserved for RabbitMQ logs. OpenProject and Redmine ran in single containers;
            both recommend a separate database for production.
          </p>
          <p>
            Beads has no server, so we loaded the issues with <code>bd import</code> and skipped
            the 2,000 reads. Each <code>bd</code> command opens its database and exits,
            peaking at {mebibytes(beads.summary.cli.list.peak_bytes.median)} MiB to list 50 issues
            in {Math.round(beads.summary.cli.list.ms.median)} ms. <code>lific issue list</code> peaks
            at {mebibytes(lific.summary.cli.list.peak_bytes.median)} MiB and
            takes {Math.round(lific.summary.cli.list.ms.median)} ms.
          </p>
          <p>
            Pad’s commands go through its server and start one if none is running. With the server
            up, <code>pad item list</code> peaks
            at {mebibytes(pad.summary.cli.list.peak_bytes.median)} MiB and
            takes {Math.round(pad.summary.cli.list.ms.median)} ms.
          </p>
          <p>
            Once a client loads an MCP tool, the model reads its name, description and input
            schema. The whole list also has output schemas and annotations, which stay in the client.
          </p>
          <ToolTable />
          <p>
            {dates.map((date) => (
              <span key={date}>
                Tested on <time className="whitespace-nowrap" dateTime={date}>{date}</time>:{" "}
                {versions.format(measured.filter((row) => row.date === date).map(({ name, version }) =>
                  name === "Lific" && lific.provisional ? "a Lific development build" : `${name} ${version}`,
                ))}.{" "}
              </span>
            ))}
          </p>
        </Section>
        <Section id="first-call" title="What an agent reads first">
          <p>
            Both Lific and Pad tell an agent to begin with one call that says how the project works
            and what to do next. With our 1,000 open issues, Lific’s <code>get_briefing</code>{" "}
            answered in <strong>{number(lific.summary.mcp.opening.reply_tokens)} tokens</strong> and
            Pad’s <code>bootstrap</code> in {number(pad.summary.mcp.opening.reply_tokens)}.
          </p>
          <p>
            They don’t contain the same things. Lific’s listed the first issues to pick up. In a
            project with a past it also has your Conventions page, which adds up to 4,000 characters,
            changes since the last session, plans and questions for you. Pad’s had the fields of every
            collection, which an agent needs because you can change them, an index of rules and
            playbooks from its startup template, and a dashboard with recent activity.
          </p>
          <p>
            The servers also send instructions when a client connects:{" "}
            {number(lific.summary.mcp.opening.instructions_tokens)} tokens from Lific
            and {number(pad.summary.mcp.opening.instructions_tokens)} from Pad. A client may
            cut them. Claude Code passes on the first 4,096 characters. Read{" "}
            <a href="/benchmarks/weight-openings.json">both replies in full</a>.
          </p>
        </Section>
        <Section id="not-lightest" title="Where Lific isn’t the lightest">
          <p>
            <strong>Beads uses no memory between commands</strong> because it has no server to keep
            running. Its MCP server describes{" "}
            {mcp.beads.tools} tools to a model in {number(mcp.beads.model_tokens)} tokens.
            Lific’s {mcp.lific.tools} take {number(mcp.lific.model_tokens)}.
          </p>
        </Section>
        <Section id="heavier" title="What the others do that Lific doesn’t">
          <ul className="space-y-4">
            <li><strong>Pad</strong> lets you define your own collections and fields. It has rules that agents load when a trigger comes up, playbooks they run by name, live co-editing, and apps for iOS and Android. <a href="/compare#pad">Compare Pad and Lific</a>.</li>
            <li><strong>Gitea</strong> is a whole code forge. It hosts your Git repositories and runs pull requests and CI beside the issues.</li>
            <li><strong>GitLab</strong> hosts code too, with merge requests, CI/CD pipelines and a package registry.</li>
            <li><strong>Plane</strong> is a full project suite with cycles, estimates and pages that several people can edit at once. Its containers include PostgreSQL, a cache, a message queue and file storage.</li>
            <li><strong>OpenProject</strong> lets you plan a budget and compare it with the time and money spent on a project.</li>
            <li><strong>Huly</strong> includes team chat, a shared calendar and virtual meeting rooms. It can sync issues both ways with GitHub.</li>
            <li><strong>Taiga</strong> lets a Scrum team estimate stories by role, plan sprints and follow a burndown chart.</li>
            <li><strong>Redmine</strong> tracks time and gives each project a wiki, forums and a repository browser.</li>
            <li><strong>Vikunja</strong> plans personal tasks too. It draws Gantt charts, sends reminders and syncs with calendar apps over CalDAV.</li>
            <li><strong>Beads</strong> keeps every version of a task in a Dolt database that you can branch and push to your Git remote.</li>
          </ul>
        </Section>
        <Section id="claims" title="Four workers, one issue">
          <p>
            Four MCP workers tried to claim the same issue at once.
            In all {claims.rounds} rounds, <strong>one worker got the claim</strong>.
            The other three received a conflict naming the holder. We ran this on{" "}
            {released ? "Lific 4.0" : "a Lific 4.0 development build"} on <time dateTime={meta.date}>{meta.date}</time>.
          </p>
          <ClaimResults />
        </Section>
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
            A model reads Lific’s {mcp.lific.tools} definitions
            in <strong>{number(mcp.lific.model_tokens)} tokens</strong>: names, descriptions and
            input schemas. The whole <code>tools/list</code> reply, with output schemas and
            annotations, takes {number(mcp.lific.list_tokens)}. You can{" "}
            <a href="/compare#context-bill">compare the other trackers</a> or{" "}
            <a href="/benchmarks/weight-tools.json">read every list</a>.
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
            For the claim, briefing and reply tests we used revision <code>{meta.revision.slice(0, 8)}</code> on {meta.os} {meta.machine}.
            {!released && <>This development build still printed <code>{meta.version}</code>. The
            published 3.1.1 binary has a different tool catalog.</>}
          </p>
          <p>
            Follow the <a href="/benchmarks/method.md">build and measurement instructions</a>.{" "}
            <a href="/benchmarks/weight.py" download>weight.py</a> installs the {measured.length} trackers,
            measures them and removes them again. Its results are in{" "}
            <a href="/benchmarks/weight.json">weight.json</a>.
          </p>
          <p>
            <a href="/benchmarks/run.py" download>run.py</a> repeats the claim, briefing and reply
            tests with a temporary database for each trial. Compare your output with the{" "}
            <a href="/benchmarks/results.json">raw results and executable digest</a>.
            These run offline once the tokenizer is cached.
          </p>
        </Section>
      </article>
    </GuideFrame>
  );
}
