/* eslint-disable @next/next/no-img-element */
import type { Metadata } from "next";
import { guidePath } from "@/lib/guides";
import { lastMeasured, longDate, mcp, measuredOn, number, share } from "@/lib/weight";
import { SiteHeader } from "../components/SiteHeader";

const GITHUB = "https://github.com/VoidNullable/lific";
const CRATE = "https://crates.io/crates/lific";
const DISCORD = "https://discord.gg/uWvaFC4f7D";
const ISSUES = "https://github.com/VoidNullable/lific/issues";

// The comparison snapshot. Tool counts and tokens have their own date in weight.json.
const STAMP = "July 14, 2026";
const STAMP_ISO = "2026-07-14";
const UPDATED_ISO = lastMeasured;

export const metadata: Metadata = {
  title: "Issue trackers with MCP support, compared · Lific",
  description:
    "Lific, Beads, Vikunja, Gitea, Plane and Linear side by side: MCP tools, token cost, hosting and license.",
  alternates: { canonical: "/compare", types: { "text/markdown": "/compare.md" } },
  openGraph: {
    title: "Issue trackers with MCP support, compared",
    description:
      "Lific, Beads, Vikunja, Gitea, Plane and Linear side by side: MCP tools, token cost, hosting and license.",
    url: "https://lific.dev/compare",
    siteName: "Lific",
    type: "article",
    publishedTime: STAMP_ISO,
    modifiedTime: UPDATED_ISO,
    images: [
      {
        url: "/og.png",
        width: 2400,
        height: 1260,
        alt: "Lific, an issue tracker for you and your coding agents, beside a project's overview",
      },
    ],
  },
  twitter: {
    card: "summary_large_image",
    title: "Issue trackers with MCP support, compared",
    description:
      "Lific, Beads, Vikunja, Gitea, Plane and Linear side by side: MCP tools, token cost, hosting and license.",
    images: ["/og.png"],
  },
};

// Structured data: a dated TechArticle (snapshot comparison with a real
// publication date), breadcrumbs, and an FAQPage whose entries mirror the
// visible FAQ section verbatim.
const FAQS: { q: string; a: string }[] = [
  {
    q: "How is Lific different from Beads?",
    a: "Beads versions task history with Dolt and can select and claim a ready task in one command. Lific stores issues in SQLite and claims a specific issue after a separate search. Beads has community web UIs. Lific includes a board per project and one Inbox across projects, accessible from a phone while connected to your server.",
  },
  {
    q: "Which issue trackers have first-party MCP servers?",
    a: "Lific, Beads, Gitea, Plane and Linear have first-party MCP servers. Vikunja includes MCP from version 2.7.0.",
  },
  {
    q: "How many context tokens does an issue tracker's MCP server cost?",
    a: `Lific's ${mcp.lific.tools} tools take ${number(mcp.lific.model_tokens)} tokens of names, descriptions and input schemas, the part a model reads. Beads takes ${number(mcp.beads.model_tokens)} (${mcp.beads.tools} tools), Gitea ${number(mcp.gitea.model_tokens)} (${mcp.gitea.tools}), Vikunja's built-in server ${number(mcp.vikunja.model_tokens)} (${mcp.vikunja.tools}) and Plane ${number(mcp.plane.model_tokens)} (${mcp.plane.tools}). Whole lists can add output schemas and annotations: ${number(mcp.lific.list_tokens)} for Lific and ${number(mcp.beads.list_tokens)} for Beads. We counted them with tiktoken o200k_base on ${measuredOn}. Clients can load definitions on demand.`,
  },
];

const JSONLD = JSON.stringify([
  {
    "@context": "https://schema.org",
    "@type": "TechArticle",
    headline: "Issue trackers with MCP support, compared",
    description:
      "A comparison of issue trackers usable by coding agents over the Model Context Protocol: Lific, Beads, Vikunja, Gitea, Plane, and Linear.",
    datePublished: STAMP_ISO,
    dateModified: UPDATED_ISO,
    url: "https://lific.dev/compare",
    author: {
      "@type": "Organization",
      name: "Lific",
      url: "https://lific.dev",
    },
  },
  {
    "@context": "https://schema.org",
    "@type": "BreadcrumbList",
    itemListElement: [
      {
        "@type": "ListItem",
        position: 1,
        name: "Lific",
        item: "https://lific.dev/",
      },
      {
        "@type": "ListItem",
        position: 2,
        name: "Compare",
        item: "https://lific.dev/compare",
      },
    ],
  },
  {
    "@context": "https://schema.org",
    "@type": "FAQPage",
    mainEntity: FAQS.map(({ q, a }) => ({
      "@type": "Question",
      name: q,
      acceptedAnswer: { "@type": "Answer", text: a },
    })),
  },
]);

// Inline command chip, same recipe as the homepage.
function Cmd({ children }: { children: React.ReactNode }) {
  return (
    <code className="whitespace-nowrap rounded-[4px] border border-border bg-surface px-[0.4em] py-[0.15em] font-mono text-[0.8125em] text-text">
      {children}
    </code>
  );
}

// External link, understated: readable in a cell, obvious on hover.
function Ext({ href, children }: { href: string; children: React.ReactNode }) {
  return (
    <a
      href={href}
      rel="noopener"
      className="text-text underline decoration-border underline-offset-4 transition-colors hover:text-accent hover:decoration-accent"
    >
      {children}
    </a>
  );
}

/*
 * Real <table> markup on purpose. Extractors, LLMs, and reader modes
 * eat <table>/<thead>/<th scope> structure; they choke on styled-div
 * grids. Do not "upgrade" these to flex layouts.
 */
const th =
  "border-b border-border px-4 py-3 text-left align-bottom font-display text-body font-semibold text-text";
const td =
  "border-b border-border/60 px-4 py-3.5 align-top text-body-sm leading-relaxed text-text-muted";
const tdName =
  "border-b border-border/60 px-4 py-3.5 align-top font-display text-body font-semibold text-text whitespace-nowrap";

function ComparisonTable({
  caption,
  head,
  rows,
}: {
  caption: string;
  head: string[];
  rows: { name: string; lific?: boolean; cells: React.ReactNode[] }[];
}) {
  return (
    <div className="mt-8 w-full min-w-0 max-w-full overflow-x-auto rounded-xl border border-border bg-bg-subtle/40">
      <table className="w-full min-w-[820px] border-collapse">
        <caption className="sr-only">{caption}</caption>
        <thead>
          <tr>
            <th scope="col" className={th}>
              Tracker
            </th>
            {head.map((h) => (
              <th scope="col" key={h} className={th}>
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map(({ name, lific, cells }) => (
            <tr key={name} className={lific ? "bg-accent-subtle/40" : ""}>
              <th scope="row" className={tdName}>
                {name}
              </th>
              {cells.map((cell, i) => (
                <td key={i} className={td}>
                  {cell}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/*
 * The at-a-glance boolean matrix. Same rules as the prose tables: real
 * <table> markup, real scoped headers. Cells are strictly yes/no; the
 * footnotes carry the only nuance. Marks get aria-labels so screen
 * readers hear "Yes"/"No" instead of glyph names.
 */
function Mark({ yes, note }: { yes: boolean; note?: number }) {
  return (
    <span className="whitespace-nowrap">
      <span
        role="img"
        aria-label={yes ? "Yes" : "No"}
        className={
          yes ? "font-semibold text-success" : "text-text-faint/70"
        }
      >
        {yes ? "\u2713" : "\u2717"}
      </span>
      {note !== undefined && (
        <sup>
          <a
            href={`#glance-note-${note}`}
            aria-label={`Footnote ${note}`}
            className="ml-0.5 text-micro text-text-faint hover:text-accent"
          >
            {note}
          </a>
        </sup>
      )}
    </span>
  );
}

const TRACKERS = ["Lific", "Beads", "Vikunja", "Gitea", "Plane", "Linear"];

// Each row: [feature label, then one cell per tracker in TRACKERS order].
// A cell is boolean, or [boolean, footnoteNumber].
type GlanceCell = boolean | [boolean, number];
const GLANCE_ROWS: [string, ...GlanceCell[]][] = [
  ["First-party MCP server", true, true, [true, 1], true, true, true],
  ["Tracker and MCP server are one process", true, false, [true, 1], false, false, false],
  ["Built for coding agents first", true, true, false, false, false, false],
  ["Ready-work query (unblocked issues, one call)", true, true, false, false, false, false],
  ["Web UI included", true, [false, 3], true, true, true, true],
  ["Self-host with a single binary", true, [true, 2], true, true, false, false],
  ["Free and open source", true, true, true, true, true, false],
  ["Repo-local mode (tracker lives in your repo)", false, true, false, false, false, false],
  ["Hosted cloud option", false, false, true, true, true, true],
];

const GLANCE_NOTES = [
  "Vikunja includes MCP from version 2.7.0.",
  "Beads supports embedded Dolt for a single writer and server mode for concurrent writers.",
  "Beads lists community web UIs that you can install separately.",
];

function GlanceTable() {
  return (
    <>
      <div className="mt-8 w-full min-w-0 max-w-full overflow-x-auto rounded-xl border border-border bg-bg-subtle/40">
        <table className="w-full min-w-[720px] border-collapse">
          <caption className="sr-only">
            Feature support across issue trackers with MCP: Lific, Beads,
            Vikunja, Gitea, Plane, and Linear
          </caption>
          <thead>
            <tr>
              <th scope="col" className={`${th} w-[38%]`}>
                <span className="sr-only">Feature</span>
              </th>
              {TRACKERS.map((t) => (
                <th
                  scope="col"
                  key={t}
                  className={`${th} text-center ${
                    t === "Lific" ? "bg-accent-subtle/40" : ""
                  }`}
                >
                  {t}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {GLANCE_ROWS.map(([feature, ...cells]) => (
              <tr key={feature}>
                <th
                  scope="row"
                  className="border-b border-border/60 px-4 py-3 text-left align-middle text-body-sm font-medium leading-snug text-text"
                >
                  {feature}
                </th>
                {cells.map((cell, i) => {
                  const [yes, note] = Array.isArray(cell)
                    ? cell
                    : ([cell, undefined] as const);
                  return (
                    <td
                      key={TRACKERS[i]}
                      className={`border-b border-border/60 px-4 py-3 text-center align-middle text-body ${
                        i === 0 ? "bg-accent-subtle/40" : ""
                      }`}
                    >
                      <Mark yes={yes} note={note} />
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <ol className="mt-3 max-w-[75ch] text-caption leading-relaxed text-text-faint">
        {GLANCE_NOTES.map((note, i) => (
          <li key={i} id={`glance-note-${i + 1}`} className="scroll-mt-24">
            {i + 1}. {note}
          </li>
        ))}
      </ol>
    </>
  );
}

function H2({ id, children }: { id?: string; children: React.ReactNode }) {
  return (
    <h2
      id={id}
      className="scroll-mt-24 font-display text-[clamp(1.75rem,4vw,2.5rem)] font-semibold leading-tight tracking-tight"
    >
      {children}
    </h2>
  );
}

function Body({
  children,
  className = "",
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <p
      className={`mt-4 max-w-[68ch] text-lead leading-relaxed text-text-muted ${className}`}
    >
      {children}
    </p>
  );
}

// A fact list where the lead phrase is the claim and the rest is the
// evidence. Used for both the losses and the wins, same shape; the
// symmetry is the point.
function FactList({
  items,
}: {
  items: { head: React.ReactNode; body: React.ReactNode }[];
}) {
  return (
    <ul className="mt-8 min-w-0 max-w-4xl">
      {items.map(({ head, body }, i) => (
        <li
          key={i}
          className="min-w-0 border-t border-border/60 py-4 text-body leading-relaxed last:border-b"
        >
          <p className="min-w-0 [overflow-wrap:anywhere] font-medium text-text">
            {head}
          </p>
          <p className="mt-0.5 min-w-0 max-w-[75ch] [overflow-wrap:anywhere] text-text-faint [&_code]:max-w-full [&_code]:whitespace-normal [&_code]:[overflow-wrap:anywhere] sm:[&_code]:whitespace-nowrap">
            {body}
          </p>
        </li>
      ))}
    </ul>
  );
}

function AltSection({
  id,
  title,
  children,
}: {
  id: string;
  title: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section
      id={id}
      className="min-w-0 scroll-mt-24 border-t border-border/60 py-6"
    >
      <h3 className="min-w-0 font-display text-title font-semibold tracking-tight [overflow-wrap:anywhere] sm:[overflow-wrap:normal]">
        {title}
      </h3>
      <p className="mt-2 min-w-0 max-w-[75ch] text-body leading-relaxed text-text-muted [overflow-wrap:anywhere] sm:[overflow-wrap:normal]">
        {children}
      </p>
    </section>
  );
}

export default function Compare() {
  return (
    <div className="min-w-0 flex-1">
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSONLD }}
      />

      <SiteHeader page="compare" />

      <main className="mx-auto w-full min-w-0 max-w-5xl px-6 pb-24">
        {/* Title */}
        <section className="pt-[clamp(3.5rem,10vh,6rem)]">
          <p className="text-micro font-semibold uppercase tracking-widest text-text-faint">
            Comparison
          </p>
          <h1 className="mt-5 max-w-[22ch] break-words font-display text-[clamp(2rem,5.5vw,3.75rem)] font-semibold leading-[1.08] tracking-tight">
            Issue trackers with MCP support,{" "}
            <span className="brand-gradient-text">compared.</span>
          </h1>
          {/* Article-style byline. This is the disclosure: the reader sees
              who wrote the comparison before any table cell. */}
          <p className="mt-6 flex flex-col items-start gap-1 text-body-lg text-text-muted sm:flex-row sm:flex-wrap sm:items-center sm:gap-x-3 sm:gap-y-1">
            <span>
              Written by{" "}
              <a
                href="/"
                className="font-medium text-text underline decoration-border underline-offset-4 transition-colors hover:text-accent hover:decoration-accent"
              >
                Lific.dev
              </a>
            </span>
            <span aria-hidden className="hidden text-text-faint sm:inline">
              ·
            </span>
            <span>Updated {longDate(UPDATED_ISO)}</span>
          </p>
          <Body>
            If you want your coding agent to work against an issue tracker
            over the Model Context Protocol, these are the options worth
            knowing about: <Ext href={GITHUB}>Lific</Ext>,{" "}
            <Ext href="https://github.com/gastownhall/beads">Beads</Ext>,{" "}
            <Ext href="https://vikunja.io">Vikunja</Ext>,{" "}
            <Ext href="https://about.gitea.com">Gitea</Ext>,{" "}
            <Ext href="https://plane.so">Plane</Ext>, and{" "}
            <Ext href="https://linear.app">Linear</Ext>.
          </Body>
          <Body>
            The token table covers tool definitions. To measure a reply,{" "}
            <Ext href="/benchmarks#cli">compare CLI and MCP output</Ext> or see{" "}
            <Ext href={guidePath("mcp-issue-tracker")}>
              how many tokens it takes to read a 100-comment issue
            </Ext>.
          </Body>
        </section>


        {/* At a glance: the boolean matrix. This is the row-level truth of
            the prose tables below, compressed to yes/no so the shape of the
            comparison is visible before any reading happens. Keep cells
            strictly boolean; nuance lives in the footnotes and the sections
            underneath. */}
        <section className="mt-[clamp(4rem,9vh,6rem)]">
          <H2 id="at-a-glance">At a glance</H2>
          <Body>
            The details, transports, and sources for every row are in the
            sections below.
          </Body>
          <GlanceTable />
        </section>

        {/* Table 1: the MCP story */}
        <section className="mt-[clamp(4.5rem,10vh,7rem)]">
          <H2 id="mcp">The MCP story</H2>
          <Body>
            Who ships the MCP server, how it connects, and what an agent
            actually gets once it&apos;s wired up.
          </Body>
          <ComparisonTable
            caption="MCP support across issue trackers"
            head={["MCP server", "Transports", "What agents get"]}
            rows={[
              {
                name: "Lific",
                lific: true,
                cells: [
                  <>Built into the tracker binary. Nothing extra to run.</>,
                  <>
                    Streamable HTTP (OAuth 2.1 or API key), or stdio via{" "}
                    <Cmd>lific mcp</Cmd>
                  </>,
                  <>
                    {mcp.lific.tools} tools: issues, nestable plans, features and
                    milestones, pages, comments, attachments, search, audit
                    history. A model reads them in{" "}
                    {number(mcp.lific.model_tokens)} tokens.
                  </>,
                ],
              },
              {
                name: "Beads",
                cells: [
                  <>
                    First-party:{" "}
                    <Ext href="https://pypi.org/project/beads-mcp/">
                      beads-mcp
                    </Ext>{" "}
                    on PyPI, wrapping the <Cmd>bd</Cmd> CLI.
                  </>,
                  <>stdio</>,
                  <>
                    {mcp.beads.tools}{" "}
                    tools: dependency-aware issue graph, ready-work
                    detection, persistent agent memory. Beads&apos; own docs
                    recommend the CLI over MCP when the agent has a shell,
                    since it costs fewer tokens.
                  </>,
                ],
              },
              {
                name: "Vikunja",
                cells: [
                  <>
                    Built in from <Ext href="https://vikunja.io/help/mcp/">Vikunja 2.7.0</Ext>.
                  </>,
                  <>HTTP at <Cmd>/api/v2/mcp</Cmd> with an API token</>,
                  <>
                    Read or edit tasks and projects with the permissions granted to the token.
                    A read-only preset is available.
                  </>,
                ],
              },
              {
                name: "Gitea",
                cells: [
                  <>
                    First-party:{" "}
                    <Ext href="https://gitea.com/gitea/gitea-mcp">
                      gitea-mcp
                    </Ext>
                    , a separate binary you run alongside your instance.
                  </>,
                  <>stdio, HTTP, SSE</>,
                  <>
                    {mcp.gitea.tools} forge-level tools. Issues get CRUD, comments, and
                    edits; most of the surface is repositories, files, and
                    pull requests.
                  </>,
                ],
              },
              {
                name: "Plane",
                cells: [
                  <>
                    First-party. Hosted at{" "}
                    <Ext href="https://developers.plane.so/dev-tools/mcp-server">
                      mcp.plane.so
                    </Ext>
                    , or run it yourself.
                  </>,
                  <>Streamable HTTP (OAuth 2.1 or PAT), stdio, SSE (legacy)</>,
                  <>
                    {mcp.plane.tools} tools: work items, cycles, modules, pages, time
                    tracking. One tool covers every action on a type of record.
                  </>,
                ],
              },
              {
                name: "Linear",
                cells: [
                  <>
                    First-party,{" "}
                    <Ext href="https://linear.app/docs/mcp">
                      hosted by Linear
                    </Ext>
                    . Nothing to install, and nothing to self-host.
                  </>,
                  <>Streamable HTTP (OAuth 2.1)</>,
                  <>
                    A curated set of about two dozen tools over Linear&apos;s
                    API: issues, projects, comments, documents. Requires a
                    Linear account.
                  </>,
                ],
              },
            ]}
          />
        </section>

        {/* The context bill: measured tool counts and schema token costs.
            These are our own measurements (methodology below the table),
            anchored to the MCP project's published budget guidance so the
            numbers have a yardstick, not just vibes. */}
        <section className="mt-[clamp(4.5rem,10vh,7rem)]">
          <H2 id="context-bill">The context bill: tool counts and token costs</H2>
          <Body>
            Some clients load every tool definition before the first request.
            Others fetch definitions as the agent needs them. The MCP project&apos;s{" "}
            <Ext href="https://modelcontextprotocol.io/docs/develop/clients/client-best-practices">
              client guidance
            </Ext>{" "}
            is blunt about it: loading every tool definition up front
            &quot;wastes tokens, increases latency, and degrades model
            performance&quot;, and it suggests budgeting tool definitions to
            roughly 1 to 5 percent of the context window. On a 200k-token
            model, that is 2k to 10k tokens.{" "}
            <Ext href="https://www.anthropic.com/engineering/writing-tools-for-agents">
              Anthropic&apos;s guidance
            </Ext>{" "}
            for tool authors is shorter: &quot;More tools don&apos;t always
            lead to better outcomes.&quot;
          </Body>
          <Body>
            Clients such as Claude Code put each tool&apos;s name, description
            and input schema in front of the model. The whole list can also
            have output schemas and annotations, which the client keeps. The
            last column shows how much of a 200k window the model&apos;s part
            fills when every tool is loaded at once.
          </Body>
          <ComparisonTable
            caption="Measured tool counts and tool-schema token costs of each tracker's MCP server"
            head={[
              "Server measured",
              "Tools",
              "Read by the model",
              "Whole list",
              "Share of a 200k context",
            ]}
            rows={[
              {
                name: "Lific",
                lific: true,
                cells: [
                  <>
                    Built in: <Cmd>{mcp.lific.server}</Cmd>
                  </>,
                  <>{mcp.lific.tools}</>,
                  <>{number(mcp.lific.model_tokens)} tokens</>,
                  <>{number(mcp.lific.list_tokens)} tokens</>,
                  <>{share(mcp.lific.model_tokens)}</>,
                ],
              },
              {
                name: "Beads",
                cells: [
                  <>
                    <Ext href="https://pypi.org/project/beads-mcp/">{mcp.beads.server}</Ext>
                  </>,
                  <>{mcp.beads.tools}</>,
                  <>{number(mcp.beads.model_tokens)} tokens</>,
                  <>{number(mcp.beads.list_tokens)} tokens</>,
                  <>{share(mcp.beads.model_tokens)}</>,
                ],
              },
              {
                name: "Vikunja",
                cells: [
                  <>
                    <Ext href="https://vikunja.io/help/mcp/">Built in</Ext>, Vikunja {mcp.vikunja.version}
                  </>,
                  <>{mcp.vikunja.tools}</>,
                  <>{number(mcp.vikunja.model_tokens)} tokens</>,
                  <>{number(mcp.vikunja.list_tokens)} tokens</>,
                  <>{share(mcp.vikunja.model_tokens)}</>,
                ],
              },
              {
                name: "Vikunja, community",
                cells: [
                  <>
                    <Ext href="https://github.com/aimbitgmbh/vikunja-mcp">{mcp.vikunjaCommunity.server}</Ext>
                  </>,
                  <>{mcp.vikunjaCommunity.tools}</>,
                  <>{number(mcp.vikunjaCommunity.model_tokens)} tokens</>,
                  <>{number(mcp.vikunjaCommunity.list_tokens)} tokens</>,
                  <>{share(mcp.vikunjaCommunity.model_tokens)}</>,
                ],
              },
              {
                name: "Gitea",
                cells: [
                  <>
                    <Ext href="https://gitea.com/gitea/gitea-mcp">{mcp.gitea.server}</Ext>
                  </>,
                  <>{mcp.gitea.tools}</>,
                  <>{number(mcp.gitea.model_tokens)} tokens</>,
                  <>{number(mcp.gitea.list_tokens)} tokens</>,
                  <>{share(mcp.gitea.model_tokens)}</>,
                ],
              },
              {
                name: "Plane",
                cells: [
                  <>
                    <Ext href="https://pypi.org/project/plane-mcp-server/">{mcp.plane.server}</Ext>
                  </>,
                  <>{mcp.plane.tools}</>,
                  <>{number(mcp.plane.model_tokens)} tokens</>,
                  <>{number(mcp.plane.list_tokens)} tokens</>,
                  <>{share(mcp.plane.model_tokens)}</>,
                ],
              },
              {
                name: "Linear",
                cells: [
                  <>Hosted at mcp.linear.app</>,
                  <>
                    23{" "}
                    <Ext href="https://blog.fiberplane.com/blog/mcp-server-analysis-linear/">
                      (published)
                    </Ext>
                  </>,
                  <>Needs a workspace login</>,
                  <>unknown</>,
                  <>unknown</>,
                ],
              },
            ]}
          />
          <Body>
            Beads asks a model to read the least. Output schemas make up
            most of its whole list. An agent that looks up a command with{" "}
            <Cmd>get_tool_info</Cmd> reads more later.
          </Body>
          <Body>
            Lific, Beads, Gitea and the community server for Vikunja stay
            within 10k tokens. Vikunja&apos;s built-in server and Plane go
            over it. Each of Plane&apos;s {mcp.plane.tools}{" "}
            tools covers every
            action on one type of record, so its definitions are long.
            Linear&apos;s hosted server sits behind a workspace login, so we
            cite the published count instead of measuring it ourselves;
            Linear also revises its tool set regularly.
          </Body>
          <p className="mt-4 max-w-[75ch] text-caption leading-relaxed text-text-faint">
            Methodology: on {measuredOn} we connected each server to a fresh
            local install, sent <Cmd>initialize</Cmd> and{" "}
            <Cmd>tools/list</Cmd>, and counted the reply as compact JSON with
            tiktoken&apos;s o200k_base. The servers answered over stdio, except
            Vikunja&apos;s built-in one, which uses HTTP. Its list depends on the API
            token, and ours had every permission. Clients serialize schemas
            differently, so treat small differences as noise.{" "}
            <Ext href="/benchmarks/method.md">Run the script</Ext> or read{" "}
            <Ext href="/benchmarks/weight-tools.json">every list we counted</Ext>.
          </p>
        </section>

        {/* Table 2: running it */}
        <section className="mt-[clamp(4.5rem,10vh,7rem)]">
          <H2 id="running-it">Running it</H2>
          <Body>
            What you deploy, where the data lives, and under what terms.
          </Body>
          <ComparisonTable
            caption="Deployment, storage, hosting, and license across issue trackers"
            head={["Deployment", "Storage", "Hosted option", "License"]}
            rows={[
              {
                name: "Lific",
                lific: true,
                cells: [
                  <>
                    One Rust binary: <Cmd>cargo install lific</Cmd>, Homebrew,
                    winget, or prebuilt binaries for Linux, macOS, and Windows.
                  </>,
                  <>SQLite</>,
                  <>None; self-host only</>,
                  <>Apache-2.0</>,
                ],
              },
              {
                name: "Beads",
                cells: [
                  <>
                    CLI with embedded or server-backed Dolt.{" "}
                    <Ext href={guidePath("beads-alternative")}>Compare the workflows</Ext>.
                  </>,
                  <>Dolt (versioned SQL)</>,
                  <>None; local by design</>,
                  <>MIT</>,
                ],
              },
              {
                name: "Vikunja",
                cells: [
                  <>Single Go binary, or Docker.</>,
                  <>SQLite, MySQL, or PostgreSQL</>,
                  <>Vikunja Cloud</>,
                  <>AGPL-3.0</>,
                ],
              },
              {
                name: "Gitea",
                cells: [
                  <>
                    Single Go binary, or Docker. A whole code forge, not just
                    a tracker.
                  </>,
                  <>SQLite, MySQL, or PostgreSQL</>,
                  <>Gitea Cloud</>,
                  <>MIT</>,
                ],
              },
              {
                name: "Plane",
                cells: [
                  <>
                    Docker or Kubernetes; a multi-service stack (PostgreSQL,
                    Redis, and more).
                  </>,
                  <>PostgreSQL</>,
                  <>Plane Cloud</>,
                  <>AGPL-3.0</>,
                ],
              },
              {
                name: "Linear",
                cells: [
                  <>Nothing to run; it&apos;s SaaS.</>,
                  <>Managed for you</>,
                  <>Hosted only</>,
                  <>Proprietary</>,
                ],
              },
            ]}
          />
        </section>

        {/* Wins, after the losses and the evidence. */}
        <section className="mt-[clamp(4.5rem,10vh,7rem)]">
          <H2 id="wins">Where Lific wins</H2>
          <FactList
            items={[
              {
                head: "The tracker is the MCP server.",
                body: (
                  <>
                    Not a wrapper, bridge, or sidecar. The same binary that
                    stores your issues speaks MCP, so the tools and the data
                    can&apos;t drift apart, and there is no second process to
                    install, version, or babysit.
                  </>
                ),
              },
              {
                head: "Atomic task claims for parallel agents.",
                body: (
                  <>
                    <Cmd>workable=true</Cmd> skips work claimed by another worker.
                    If both agents read the queue at once, each must wait for a
                    successful claim before editing. If a worker stops renewing,
                    its <Ext href="/guides/expired-task-claims">task lease expires</Ext>{" "}
                    without a cleanup job.{" "}
                    <Ext href="/benchmarks#claims">See all 33 rounds of the four-worker test</Ext>.
                  </>
                ),
              },
              {
                head: `${mcp.lific.tools} tools in ${share(mcp.lific.model_tokens)} of a 200k window.`,
                body: (
                  <>
                    A model reads the definitions in {number(mcp.lific.model_tokens)}{" "}
                    tokens. Of the trackers we measured, only Beads asks for less. Clients
                    that fetch individual tools can start with less.
                  </>
                ),
              },
              {
                head: "A shared Inbox on desktop and phone.",
                body: (
                  <>
                    Each project has its own Kanban board. Open Inbox to see
                    questions from all your projects. You can{" "}
                    <Ext href="/guides/mobile-issue-tracker">answer from your phone</Ext>{" "}
                    in the browser or install the web app on your home screen.
                    Both need a connection to your server.
                  </>
                ),
              },
              {
                head: "Issue history identifies the caller.",
                body: (
                  <>
                    A status change shows who made it and whether it came
                    through the web UI, MCP, the REST API or the CLI.{" "}
                    <Ext href={guidePath("audit-ai-coding-agents")}>Check a closed issue against its commit</Ext>.
                  </>
                ),
              },
              {
                head: "Client setup includes a preview.",
                body: (
                  <>
                    For an initialized local instance, preview the configuration
                    with <Cmd>lific connect --dry-run</Cmd>.{" "}
                    <Ext href="/docs/agent-setup">Check the account</Ext> before giving
                    the agent permission to write.
                  </>
                ),
              },
              {
                head: "Apache-2.0, no telemetry, no account.",
                body: (
                  <>
                    Permissive license, nothing phones home, and keys minted
                    from your own shell never require a signup.
                  </>
                ),
              },
            ]}
          />
        </section>

        {/* The flaws, stated plainly, after the case is made. These facts
            get surfaced whether or not we state them; stating them ourselves
            means the framing is ours. */}
        <section id="where-lific-loses" className="mt-[clamp(4.5rem,10vh,7rem)] scroll-mt-24">
          <H2 id="losses">Where Lific loses</H2>
          <FactList
            items={[
              {
                head: "No repo-local mode.",
                body: (
                  <>
                    Lific stores issues in its SQLite database. Switching Git
                    branches leaves those issues alone. For versioned task data,
                    see <Ext href="#beads">Beads</Ext>.
                  </>
                ),
              },
              {
                head: "Remote access needs a running server.",
                body: (
                  <>
                    The web UI and remote clients need the HTTP process to stay
                    up. The local CLI and stdio MCP clients can still open
                    SQLite directly while it’s stopped.
                  </>
                ),
              },
              {
                head: "Single maintainer.",
                body: <>The bus factor is one. That is a real risk and you should price it in.</>,
              },
              {
                head: "Young.",
                body: (
                  <>
                    First release April 2026: a short track record and a
                    small community, next to tools that have shipped for
                    years.
                  </>
                ),
              },
              {
                head: "Sized for solo developers and small teams.",
                body: (
                  <>
                    SQLite on one box, project-scoped roles, and that&apos;s
                    the ceiling. If you need SSO, org hierarchies, or
                    enterprise scale, Plane and Linear are built for that and
                    Lific is not.
                  </>
                ),
              },
              {
                head: "No hosted option.",
                body: <>There is no cloud to sign up for. You run it, or it doesn&apos;t exist.</>,
              },
            ]}
          />
        </section>

        {/* The 'use something else' section. */}
        <section className="band min-w-0 mt-[clamp(4.5rem,10vh,7rem)] py-[clamp(3rem,7vh,4.5rem)]">
          <H2 id="something-else">When to use something else</H2>
          <Body className="mb-8">
            If one of these fits better, use it. An issue tracker you resent
            is one you stop updating.
          </Body>

          <AltSection
            id="beads"
            title={
              <>
                Use <Ext href="https://github.com/gastownhall/beads">Beads</Ext>{" "}
                for versioned task data
              </>
            }
          >
            Keep Beads if you rely on Dolt history or use <Cmd>bd ready --claim</Cmd>{" "}
            to reserve the next task in one step. If you want an integrated web
            UI for several repositories, <Ext href={guidePath("beads-alternative")}>compare
            Beads and Lific</Ext>. The guide covers{" "}
            <Ext href="/guides/beads-alternative#lease-expiry">expired claims</Ext> and{" "}
            <Ext href="/guides/beads-alternative#mobile-review">reviewing work on a phone</Ext>.
          </AltSection>

          <AltSection
            id="gitea"
            title={
              <>
                Use <Ext href="https://about.gitea.com">Gitea</Ext> if issues
                should live next to the code forge
              </>
            }
          >
            If you already run Gitea, or want repos, pull requests, CI, and
            issues in one self-hosted instance, its first-party{" "}
            <Ext href="https://gitea.com/gitea/gitea-mcp">gitea-mcp</Ext>{" "}
            gives agents the whole forge, not just the tracker. The issue
            tools are simpler than a dedicated tracker&apos;s, but they come
            welded to the place your code already lives.
          </AltSection>

          <AltSection
            id="vikunja"
            title={
              <>
                Use <Ext href="https://vikunja.io">Vikunja</Ext> for personal
                task management
              </>
            }
          >
            Vikunja displays tasks in lists, Kanban boards, calendars and Gantt
            charts. Starting with 2.7.0, its{" "}
            <Ext href="https://vikunja.io/help/mcp/">built-in MCP endpoint</Ext>{" "}
            lets you choose which actions an assistant can perform.
          </AltSection>

          <AltSection
            id="plane"
            title={
              <>
                Use <Ext href="https://plane.so">Plane</Ext> for a full
                product-management suite
              </>
            }
          >
            Plane is an open-source Jira alternative: cycles, modules, docs,
            time tracking, triage, and a first-party MCP server you can use
            hosted or self-hosted. If cycles and time tracking are part of
            your weekly planning, keep them in Plane. For a smaller install,{" "}
            <Ext href={guidePath("plane-alternative")}>compare the two server setups</Ext>.
          </AltSection>

          <AltSection
            id="linear"
            title={
              <>
                Use <Ext href="https://linear.app">Linear</Ext> if SaaS is fine
                and polish matters
              </>
            }
          >
            Add Linear’s MCP URL to your client and sign in through the browser.
            Linear runs the server for you. If you want a local copy of your
            backlog, you can{" "}
            <Ext href={guidePath("linear-alternative")}>preview a Linear import into Lific</Ext>.
          </AltSection>
        </section>

        {/* FAQ: rendered from the same FAQS array as the FAQPage JSON-LD,
            so the structured data can never drift from the visible text. */}
        <section className="mt-[clamp(4.5rem,10vh,7rem)] min-w-0">
          <H2 id="faq">Questions people actually ask</H2>
          <div className="mt-8 min-w-0 max-w-4xl">
            {FAQS.map(({ q, a }) => (
              <section
                key={q}
                className="min-w-0 border-t border-border/60 py-5 last:border-b"
              >
                <h3 className="min-w-0 break-words font-display text-title font-semibold tracking-tight md:break-normal">
                  {q}
                </h3>
                <p className="mt-2 min-w-0 max-w-[75ch] break-words text-body leading-relaxed text-text-muted md:break-normal">
                  {a}
                </p>
              </section>
            ))}
          </div>
        </section>

        {/* Corrections */}
        <section className="mt-[clamp(3.5rem,8vh,5rem)] min-w-0">
          <p className="min-w-0 max-w-[68ch] break-words text-body leading-relaxed text-text-faint md:break-normal">
            We checked the comparison on {STAMP} and counted the tools
            on {measuredOn}. If a cell is wrong or has gone stale,{" "}
            <Ext href={ISSUES}>file an issue</Ext>
            {" and we'll fix the cell and the date."}
          </p>
        </section>
      </main>

      <footer>
        <div className="mx-auto flex w-full max-w-5xl flex-col items-start gap-5 px-6 py-8 font-mono text-caption text-text-faint sm:flex-row sm:flex-wrap sm:items-center sm:justify-between sm:gap-4">
          <span className="flex w-full min-w-0 items-center gap-2 sm:w-auto">
            <img
              src="/logo.webp"
              alt=""
              width={16}
              height={16}
              className="shrink-0 rounded"
            />
            © 2026{"\u00a0·\u00a0"}Apache-2.0{"\u00a0·\u00a0"}no telemetry
          </span>
          <div className="flex w-full flex-wrap items-center gap-x-5 gap-y-1 sm:w-auto sm:gap-y-0">
            <a className="-mx-1 px-1 py-3 transition-colors hover:text-text sm:mx-0 sm:px-0 sm:py-0" href={GITHUB}>
              github
            </a>
            <a className="-mx-1 px-1 py-3 transition-colors hover:text-text sm:mx-0 sm:px-0 sm:py-0" href={CRATE}>
              crates.io
            </a>
            <a className="-mx-1 px-1 py-3 transition-colors hover:text-text sm:mx-0 sm:px-0 sm:py-0" href={DISCORD}>
              discord
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
