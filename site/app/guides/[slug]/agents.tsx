import { Section, Snippet, type Article } from "./article";

// Text returned by get_issue on the sample thread described below.
const reads = [
  { label: "All 100 comments", tokens: 4131 },
  { label: "Latest 3 (default)", tokens: 163 },
  { label: "Comment count only", tokens: 37 },
];

function ReplySizes() {
  return (
    <figure className="rounded-xl border border-border bg-bg-subtle p-6">
      <figcaption className="mb-6 font-display text-heading font-semibold">
        Tokens in one <code className="text-body-lg">get_issue</code> reply
      </figcaption>
      <ul className="space-y-4">
        {reads.map(({ label, tokens }) => (
          <li key={label} className="grid grid-cols-[1fr_auto] items-baseline gap-x-2 gap-y-2 text-body-lg">
            <span className="text-text-muted">{label}</span>
            <span className="font-semibold tabular-nums">{tokens.toLocaleString("en-US")}</span>
            <div className="col-span-2 h-2 overflow-hidden rounded-sm bg-surface" aria-hidden>
              <div
                className={tokens === reads[0].tokens ? "h-full bg-accent" : "h-full bg-success"}
                style={{ width: `${(tokens / reads[0].tokens) * 100}%` }}
              />
            </div>
          </li>
        ))}
      </ul>
      <p className="mt-6 text-body-sm text-text-faint">
        Lific 3.1.1 · o200k_base · <a className="underline underline-offset-4 hover:text-text" href="#method">Test setup</a>
      </p>
    </figure>
  );
}

export const agents = {
  "track-multiple-ai-coding-projects": {
    lead:
      "Bind each Git repository to a project on the same Lific instance. A coding agent can then find its project from the checkout, and you can answer questions from all your projects in one Inbox.",
    action: { label: "Bind your first repository", href: "/docs/repository-bindings" },
    example: (
      <figure>
        <img
          className="w-full rounded-xl border border-border"
          src="/humans-home.webp"
          width={2100}
          height={1906}
          alt="Lific Home with an agent queue, a live claim on APP-43 and three items in Needs you, including a decision about retries."
        />
        <figcaption className="mt-3 text-body-sm text-text-muted">
          Home separates issues agents can take from work that needs a person.
        </figcaption>
      </figure>
    ),
    body: (
      <>
        <Section title="Give each checkout a default project">
          <p>
            On the machine with the <a href="/docs/quickstart">Lific database</a>,
            run these commands in the app’s Git checkout. Repeat in the
            website checkout with <code>WEB</code> in place of <code>APP</code>.
            Leave off <code>--create</code> for a project that already exists.
          </p>
          <Snippet label="repository binding">{`lific bind APP --create
lific bind`}</Snippet>
          <p>
            Check that the second command names APP before starting work.
            The <a href="/docs/repository-bindings">binding follows the repository</a>,
            so another worktree of the same repo also resolves to APP.
            Restart the <a href="/docs/agent-setup">agent’s MCP connection</a>{" "}
            in the checkout to pick up the binding.
          </p>
          <p>
            A direct HTTP connection can’t see your working directory. For
            a shared server, <a href="/docs/repository-bindings#use-a-remote-server">launch the local proxy</a>{" "}
            from the checkout or name the project in your instructions.
          </p>
        </Section>
        <Section title="Link changes across repositories">
          <p>
            With maintainer access to both projects, use{" "}
            <a href="/docs/mcp/tools#link_issues"><code>link_issues</code></a>.
            Say{" "}
            <code>APP-12</code> adds resumable uploads and <code>WEB-8</code>{" "}
            announces them. This keeps WEB-8 out of queries with{" "}
            <code>workable=true</code> until APP-12 reaches Done. Cancelling
            the blocker won’t unblock the announcement.
          </p>
          <Snippet label="MCP call">{`link_issues(source="APP-12", target="WEB-8", relation_type="blocks")`}</Snippet>
          <Snippet label="session prompt">{`Read the Lific briefing for this project since your last session. Check the active issue and its latest comments. If it’s blocked, tell me what would unblock it. Otherwise name the next check you’ll run.`}</Snippet>
          <p>
            Lific keeps a <a href="/docs/mcp/tools#get_briefing">briefing position</a>{" "}
            for each caller and project. A different agent may be reading
            the project for the first time. Leave the last test result on
            the issue so either one can pick it up.
          </p>
        </Section>
        <Section title="Start the day in Inbox">
          <p>
            Open <strong>Waiting</strong> to answer questions. A decision about
            upload limits belongs on APP-12, where you can clear the wait
            after replying. Open <strong>Agent activity</strong> to see which
            connected tools touched each project. The feed tracks calls to
            Lific. A build can still be running when the feed goes quiet.
          </p>
          <p>
            If two agents need to edit the same repository at once, give each
            a <a href="/docs/parallel-agents">separate worktree and issue claim</a>.
          </p>
        </Section>
      </>
    ),
    related: ["mobile-issue-tracker", "coding-agent-project-memory"],
  },

  "mcp-issue-tracker": {
    lead:
      "Lific’s MCP server returns the latest three comments by default. On a Lific 3.1.1 sample issue with 100 comments, that reply took 163 tokens. Reading the full thread took 4,131.",
    action: { label: "Connect an MCP client", href: "/docs/agent-setup" },
    example: <ReplySizes />,
    body: (
      <>
        <Section title="Read just enough to act">
          <p>
            Give your Model Context Protocol (MCP) client read access to the
            project. Replace APP-1 with an issue you can open. These examples
            use the <a href="/docs/mcp/tools#get_issue">Lific 4 tool arguments</a>.
          </p>
          <Snippet label="MCP calls">{`get_issue(identifier="APP-1")
list_comments(identifier="APP-1", kind="decision", limit=2)
get_issue(identifier="APP-1", include_comments="none")`}</Snippet>
          <p>
            Use the first call to resume work. The second gets the two newest
            decisions, even if 50 ordinary replies came later. The last leaves
            out the thread when all you need is the issue. A separate summary
            of recorded decisions still comes through in every mode.
          </p>
          <p>
            Even <code>include_comments="all"</code> stops at the newest 500
            comments and can return fewer if the reply hits its size limit.
            Follow the offset from <a href="/docs/mcp/tools#list_comments"><code>list_comments</code></a>{" "}
            to page back without loading everything at once.
          </p>
        </Section>
        <Section title="Tool definitions cost tokens too">
          <p>
            A client may send the model the definition of every tool before
            the first call. Others load tools on demand. That cost is separate
            from the reply sizes above. See the{" "}
            <a href="/benchmarks#tools">Lific 4 tool measurements</a> or{" "}
            <a href="/compare#context-bill">compare tracker catalogs</a>.
          </p>
          <p>
            A shell agent with access to a local Lific 4 database can call
            the same tool without loading a catalog into the model. The{" "}
            <a href="/docs/cli#tool">CLI</a> prints the reply text. Without
            a local <code>LIFIC_TOKEN</code>, it runs as the operator.
          </p>
          <Snippet label="Lific 4 shell command">{`lific tool call get_issue identifier=APP-1 include_comments=none`}</Snippet>
        </Section>
        <Section id="method" title="How we counted">
          <p>
            On December 22, 2026, we used Lific 3.1.1 over local stdio. In a
            fresh project we created APP-1, “Resume interrupted uploads,” in
            Todo with an empty description. Ada added 100 ordinary comments
            like this, numbered 001 through 100:
          </p>
          <blockquote className="border-l-2 border-accent pl-5 text-text">
            Run 001: dropped the connection after 8 KiB. The client sent the last chunk twice on resume.
          </blockquote>
          <p>
            We called <code>get_issue</code> with <code>include_comments</code>{" "}
            set to <code>all</code>, <code>recent</code> and <code>none</code>.
            We counted each reply’s text with tiktoken’s <code>o200k_base</code>,
            excluding the request and JSON wrapper. Longer comments, recorded
            decisions and a different tokenizer will change the numbers.
          </p>
        </Section>
      </>
    ),
    related: ["cli-issue-tracker", "linear-alternative"],
  },

  "claude-code-codex-handoff": {
    lead:
      "Ask Claude Code to leave the commit and its test results on a Lific issue. Give Codex the issue ID and access to the same code. You can close the first chat before you start the review.",
    action: { label: "Connect both tools", href: "/docs/agent-setup" },
    example: (
      <figure className="rounded-xl border border-border bg-bg-subtle">
        <figcaption className="rounded-t-xl border-b border-border bg-chrome px-5 py-3 text-body font-medium">
          <span className="identifier-link">APP-42</span> · Example review
        </figcaption>
        <div className="space-y-2 p-5 text-body-lg">
          <p className="font-display font-semibold">Claude Code</p>
          <p className="text-text-muted">
            Added resume support in <code className="text-text">b74df21</code>.
            The disconnect test passes. I haven’t tested a timeout after the
            server saves the last chunk.
          </p>
        </div>
        <div className="mx-5 space-y-2 border-t border-border/60 py-5 text-body-lg">
          <p className="font-display font-semibold">Codex</p>
          <p className="text-text-muted">
            Reproduced it. Drop the final acknowledgement and the client appends
            the chunk twice. Check the saved offset before retrying.
          </p>
        </div>
      </figure>
    ),
    body: (
      <>
        <Section title="Give each tool its own name">
          <p>
            Run this on the machine with the Lific 4 database and both clients.
            Replace <code>ada</code> with an active human username in Lific.
            Each client gets its own bot and inherits that person’s project
            access. Choose someone who can edit the issue.
          </p>
          <Snippet label="connection command">{`lific connect --stdio --client claude-code --client codex --user ada --skip-agents --yes`}</Snippet>
          <p>
            Restart both clients. <code>--skip-agents</code> leaves{" "}
            <code>AGENTS.md</code> alone. Both clients pass their own{" "}
            <code>LIFIC_TOKEN</code> to the local process. Reconnecting rotates
            the keys. For clients that can’t pass a token over stdio, use{" "}
            <a href="/docs/connect">HTTP instead</a>.
          </p>
          <p>
            Both tools need a checkout containing the commit. Lific stores
            the review thread. It doesn’t transfer code between machines or
            launch either session.
          </p>
        </Section>
        <Section title="Ask for the missing test">
          <p>
            Replace <code>APP-42</code> with your issue. The useful part of a
            handoff is often the case the first agent didn’t try.
          </p>
          <Snippet label="Claude Code prompt">{`Implement APP-42. Run the relevant tests and commit the change locally. Comment on APP-42 with the commit hash, the exact checks and one case you haven’t tested. Leave the issue open for review.`}</Snippet>
          <p>
            Open Codex in a separate session. Give it a specific failure to
            look for and a place to leave the result.
          </p>
          <Snippet label="Codex prompt">{`Read APP-42 and inspect the commit named in the latest handoff. What happens if the server saves the last chunk but its reply never arrives? Try to reproduce it. Leave your findings and the command you ran on APP-42. Don’t edit the code or close the issue.`}</Snippet>
        </Section>
        <Section title="Close the issue after the retest">
          <p>
            Have Claude Code read the new comment. For the upload bug, ask
            for a test that drops the final acknowledgement and checks the
            resulting file byte for byte. When it passes, have the agent
            close the issue with the test command and result in{" "}
            <a href="/docs/mcp/tools#update_issue"><code>evidence</code></a>.
            That leaves a verification comment for the next reviewer.
          </p>
        </Section>
      </>
    ),
    related: ["resume-after-context-compaction", "audit-ai-coding-agents"],
  },

  "kanban-for-ai-agents": {
    lead:
      "Install the Lific binary for a browser Kanban board and an MCP server backed by the same SQLite database. Move an approved card to Todo. When Claude Code claims it over MCP, you’ll see it move to Active.",
    action: { label: "Set up your first board", href: "/docs/quickstart" },
    example: (
      <figure>
        <img
          className="w-full rounded-xl border border-border"
          src="/everyone-board.webp"
          width={1800}
          height={878}
          alt="Todo, Active and Done on the Lific board. APP-43 is active and APP-42 is done."
        />
        <figcaption className="mt-3 text-body-sm text-text-muted">
          APP-43 is in Active. A worker claiming a Todo card moves it here automatically.
        </figcaption>
      </figure>
    ),
    body: (
      <>
        <Section title="Keep suggestions in Backlog">
          <p>
            <a href="/docs/agent-setup">Connect your coding agent</a> with
            maintainer access and give it a narrow review target.
            This example uses the upload code in
            a project called APP.
          </p>
          <Snippet label="planning prompt">{`Inspect the upload code for duplicated retry logic. Look for existing issues before filing anything. Put each new proposal in APP’s backlog with a file path and a test that would show the change worked. Stop there. Don’t edit the code.`}</Snippet>
          <p>
            In <a href="/docs/web-ui#triage-issues">Board</a>, read the proposed
            checks. Move the ones you want to Todo. If one needs another
            change first, add a <strong>Blocked by</strong> relation. You can
            leave both in Todo.
          </p>
        </Section>
        <Section title="Make approval part of the query">
          <p>
            Backlog issues count as open, so a query for workable issues alone
            can return an idea you haven’t approved. Give workers this rule
            in your <a href="/docs/concepts/pages#conventions-page">project conventions</a>:
          </p>
          <Snippet label="worker instructions">{`Only take work from list_issues(project="APP", status="todo", assignee="none", workable=true). Stop if the list is empty. Pick one result. Call update_issue with its identifier and claim=true before editing files. If another worker holds the claim, refresh the queue.`}</Snippet>
          <p>
            A <a href="/docs/concepts/issues#claims">claim</a> doesn’t repeat
            the queue checks. Claiming a Backlog card directly moves it to
            Active, even without a trip through Todo. For a review-only pass,
            give the agent a <a href="/docs/concepts/projects#members-and-roles">viewer account</a>{" "}
            and have it comment on an existing issue.
          </p>
        </Section>
        <Section title="Keep the board accurate">
          <p>
            A claim moves a Todo card to Active and gives the worker 15 minutes
            by default. Have it renew the claim for longer jobs. If the session
            dies, the claim expires, but the card can still say Active.
            Check the latest comment and branch before handing it to another worker.
            See <a href="/guides/expired-task-claims#find-active-work">how to find interrupted work</a>.
          </p>
          <p>
            When the test passes, have the worker record the result as it
            moves the card to Done. For several changes in flight, follow
            the <a href="/docs/parallel-agents">parallel agents walkthrough</a>.
          </p>
        </Section>
      </>
    ),
    related: ["human-approval-for-ai-agents", "prevent-duplicate-agent-work"],
  },
} satisfies Record<string, Article>;
