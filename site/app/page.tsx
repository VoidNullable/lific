/* eslint-disable @next/next/no-img-element */
import type { Metadata, Viewport } from "next";
import { preload } from "react-dom";
import results from "@/public/benchmarks/results.json";
import { all, mcp, mebibytes, number, trackers } from "@/lib/weight";
import { Docked } from "./components/home/Docked";
import { Inside, type View } from "./components/home/Inside";
import { Install } from "./components/home/Install";
import { Memory } from "./components/home/Memory";
import { Milestone } from "./components/home/Milestone";
import { Phone } from "./components/home/Phone";
import { Race } from "./components/home/Race";
import { Watcher } from "./components/home/Watcher";
import { refs } from "./components/home/refs";
import { Weave } from "./components/home/Weave";
import { SiteHeader } from "./components/SiteHeader";
import "./components/home/home.css";

const GITHUB = "https://github.com/VoidNullable/lific";
const CRATE = "https://crates.io/crates/lific";
const DISCORD = "https://discord.gg/uWvaFC4f7D";
const DOWNLOAD = `${GITHUB}/releases/latest`;

export const metadata: Metadata = {
  alternates: { canonical: "/" },
};

// A phone's address bar takes the color of the page's top.
export const viewport: Viewport = {
  themeColor: "#0f1d1c",
};

// Structured data: tells crawlers this is a free developer application
// and ties the site to its GitHub/crates.io/Discord identities.
const JSONLD = JSON.stringify([
  {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: "Lific",
    url: "https://lific.dev",
    description:
      "A free, self-hosted issue tracker built for coding agents. Single binary, native MCP.",
    applicationCategory: "DeveloperApplication",
    // Prebuilt release binaries cover Linux and macOS (x86_64 + arm64) and
    // Windows x86_64; `cargo install` works everywhere Rust does.
    operatingSystem: "Linux, macOS, Windows",
    license: "https://www.apache.org/licenses/LICENSE-2.0",
    offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
    sameAs: [GITHUB, CRATE, DISCORD],
  },
  {
    "@context": "https://schema.org",
    "@type": "WebSite",
    name: "Lific",
    url: "https://lific.dev",
  },
]);

const winners = results.runs.flatMap((run) => run.rounds.map(({ winner }) => Number(winner.replace("agent", ""))));

const servers = all
  .map(({ name, summary }) => ({ name, mebibytes: Math.round(summary.rest_bytes.median / 1024 ** 2) }))
  .filter((server) => server.mebibytes > 0)
  .sort((a, b) => a.mebibytes - b.mebibytes);

const views: View[] = [
  {
    name: "Boards",
    text: "Each project has one. A card moves when you drag it, and when an agent claims it.",
    image: "board",
    alt: "The board of an app project with the columns Todo, Active and Done. APP-44 waits on @blake.",
  },
  {
    name: "Plans",
    text: "A step ticks itself off when its issue closes.",
    image: "plan",
    alt: "A plan called Ship offline sync. Five of its seven steps are done, each through an issue.",
  },
  {
    name: "Inbox",
    text: "Whatever needs you, from all your projects.",
    image: "inbox",
    alt: "The Inbox with three issues: one assigned to Blake, one for anyone, and one waiting on him.",
  },
  {
    name: "Insights",
    text: "What opened, what closed, and what nobody has touched for a month.",
    image: "insights",
    alt: "A chart of issues opened and done each week from October to December.",
  },
  {
    name: "History",
    text: "Every change has a name on it, a person’s or an agent’s.",
    image: "history",
    alt: "An issue’s history. OpenCode closed it, Cursor edited the description, and Ada set its priority.",
  },
];

const tools = ["Claude Code", "Claude Desktop", "Codex", "Crush", "Cursor", "Gemini CLI", "Goose", "OpenCode", "VS Code", "Windsurf", "Zed"];

// The headline is the largest thing on the screen, so its font shouldn't wait for the stylesheet.
const HEADLINE = new URL("@fontsource-variable/space-grotesk/files/space-grotesk-latin-wght-normal.woff2", import.meta.url);

export default function Home() {
  preload(HEADLINE.pathname, { as: "font", type: "font/woff2", crossOrigin: "anonymous" });
  return (
    <div className="home" id="top">
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSONLD }} />
      <noscript>
        <style>{".needs-script{display:none!important}.home>header{position:absolute}"}</style>
      </noscript>
      <Docked />
      <SiteHeader page="home" />

      <main>
        <section className="field hero">
          <div className="inner">
            <div className="hero-words">
              <h1>
                An issue tracker for you and your <span>prolific</span> agents
              </h1>
              <p className="lead">
                Your coding agents can work in parallel without picking up the same issue. Their
                questions land in your Inbox. Lific is free, open source and self-hosted.
              </p>
              <Install />
              <p className="note">
                <a href={DOWNLOAD}>Download for Linux, macOS or Windows</a>
                <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
                  <path d="M5 19 19 5M6 5h13v13" />
                </svg>
              </p>
            </div>
            <div className="hero-app">
              <Watcher />
              <picture>
                <source media="(max-width: 40rem)" srcSet="/home/app-phone.webp" width={975} height={1500} />
                <img
                  src="/home/app.webp"
                  width={2400}
                  height={1400}
                  fetchPriority="high"
                  alt="Lific’s Home page. Three issues need Blake: one is assigned to him, one is for anyone, and one waits on his answer. Agents can take three more, and OpenCode holds APP-43 for another hour."
                />
              </picture>
            </div>
          </div>
        </section>

        <section className="field indigo" id="claims">
          <div className="inner">
            <div className="split">
              <h2>Only one agent can hold an issue</h2>
              <p className="lead">
                We had four sessions go for the same issue at once, {winners.length} times over. One
                got it every time, and the other three were told who has it.
              </p>
            </div>
            <Race winners={winners} />
            <p className="note">
              The winners are the ones we recorded. The running is made up.{" "}
              <a href="/benchmarks#claims">See all {winners.length} rounds</a> or read{" "}
              <a href="/guides/expired-task-claims">what happens when the winner crashes</a>.
            </p>
          </div>
        </section>

        <section className="field night" id="briefing">
          <div className="inner columns">
            <div>
              <h2>A new chat knows what the last one did</h2>
              <p className="lead">
                One call tells it what changed, which step comes next and what’s waiting for you. In
                our test, that took {number(results.summary.resume_tokens)} tokens.
              </p>
              <p className="links">
                <a href="/guides/coding-agent-project-memory">Give your agents a memory</a>
                <a href="/benchmarks#resume">See the test</a>
              </p>
            </div>
            <div className="reading">
              <img src="/home/lizzy-reading.svg" alt="" width={508} height={656} loading="lazy" />
              <div className="terminal">
                <p className="you">Carry on with offline sync.</p>
                <p className="call">
                  <i>⚙</i> lific_get_briefing [project=APP, since=last]
                </p>
                <div className="result">
                  <p>
                    <b>Since 2026-12-23</b>
                    {refs("closed APP-42 | Conflict resolution")}
                    <br />
                    {refs("comment on APP-42: cargo test: 412 passed, 0 failed.")}
                  </p>
                  <p>
                    <b>Active plans</b>
                    {refs("Ship offline sync (5/7 done), next: #8 Retry with exponential backoff [APP-43]")}
                  </p>
                  <p>
                    <b>Blocked</b>
                    {refs("APP-44 | Approve retry limits; waiting on @blake")}
                  </p>
                </div>
                <p>
                  {refs(
                    "Conflict resolution is closed, with all 412 tests passing. I’m starting APP-43, the retry backoff. APP-44 needs two numbers from you.",
                  )}
                </p>
              </div>
            </div>
          </div>
        </section>

        <section className="field sage" id="phone">
          <div className="inner columns answer">
            <div>
              <h2>Answer your agents from your phone</h2>
              <p className="lead">
                An agent that needs a decision leaves its issue waiting on you and takes another one.
                Answer it, clear the wait, and it’s back in the queue for whichever agent looks next.
              </p>
            </div>
            <Phone>
              <p className="note">
                Lific doesn’t wake an agent up. If your answer can’t wait, have a{" "}
                <a href="/docs/rest-api/sync#webhooks">webhook</a> start one.
              </p>
              <p className="links">
                <a href="/guides/mobile-issue-tracker">Open Lific on your phone</a>
              </p>
            </Phone>
          </div>
        </section>

        <section className="field green" id="milestones">
          <div className="inner">
            <div className="gate-words">
              <h2>Milestones stay open until their checks pass</h2>
              <p className="lead">
                All five issues in this one are closed. But when an agent replayed each refund 100
                times, one was paid out twice, so it recorded that check as failed. Try to complete
                the milestone anyway.
              </p>
            </div>
            <Milestone>
              <a href="/docs/concepts/features-and-milestones">How milestones work</a>
            </Milestone>
          </div>
        </section>

        <section className="field night" id="memory">
          <div className="inner">
            <div className="split">
              <h2>
                It idles at {mebibytes(trackers.lific.summary.rest_bytes.median)}&nbsp;MiB of&nbsp;memory
              </h2>
              <p className="lead">
                Each snake is as long as its server’s memory at rest, all measured on the same
                computer. Beads has no server, so it has no snake.
              </p>
            </div>
            <Memory servers={servers} />
            <p className="note">
              We counted the whole install, including databases. Some servers do more than track
              issues. GitLab and Gitea host your code, and Huly includes team chat and meeting rooms.
            </p>
            <p className="links">
              <a href="/benchmarks#numbers">Every measurement, and the script</a>
              <a href="/compare#where-lific-loses">Where Lific loses</a>
            </p>
          </div>
        </section>

        <section className="field indigo" id="inside">
          <div className="inner">
            <div className="split">
              <h2>All of this in one {mebibytes(trackers.lific.summary.download_bytes)}&nbsp;MB file</h2>
              <p className="lead">
                It’s the server, the web app and the command line in one, with SQLite for a database.
                There’s no Docker or Postgres to run.
              </p>
            </div>
            <Inside views={views} />
            <p className="lead also">
              Also in there: <a href="/docs/concepts/pages">pages</a>,{" "}
              <a href="/docs/concepts/attachments">attachments</a>, search,{" "}
              <a href="/docs/self-hosting#backups">hourly backups</a>,{" "}
              <a href="/docs/concepts/projects">roles for a team</a>, a <a href="/docs/cli">CLI</a>, a{" "}
              <a href="/docs/rest-api">REST API</a>, <a href="/docs/mcp/tools">{mcp.lific.tools} MCP tools</a>{" "}
              in {number(mcp.lific.model_tokens)} tokens, and importers for GitHub, Linear, Jira and{" "}
              <a href="/guides/migrate-from-beads">Beads</a>.
            </p>
          </div>
        </section>

        <section className="field green last" id="tools">
          <div className="inner">
            <div className="split">
              <h2>Works with the coding tools you have</h2>
              <p className="lead">
                <a href="/docs/agent-setup">
                  <code>lific connect</code>
                </a>{" "}
                finds them and gives each its own key, so you can tell who did what. They reach Lific
                over MCP.
              </p>
            </div>
            <ul className="tools">
              {tools.map((tool) => (
                <li key={tool}>{tool}</li>
              ))}
            </ul>
            <p className="actions">
              <a className="button" href="#install">
                Install Lific
              </a>
              <a className="button plain" href="/docs/quickstart">
                Read the quickstart
              </a>
            </p>
            <Weave />
          </div>
        </section>
      </main>

      <footer className="field green">
        <div className="inner">
          <p>© 2026 · Apache-2.0 · no telemetry</p>
          <nav aria-label="Footer">
            <a href="/docs">Docs</a>
            <a href="/compare">Compare</a>
            <a href="/benchmarks">Benchmarks</a>
            <a href="/llms.txt">llms.txt</a>
            <a href={GITHUB}>GitHub</a>
            <a href={CRATE}>crates.io</a>
            <a href={DISCORD}>Discord</a>
          </nav>
        </div>
      </footer>
    </div>
  );
}
