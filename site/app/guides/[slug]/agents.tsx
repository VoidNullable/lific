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
      "Yesterday you had an agent fixing uploads and another working on the website. Today you need to know which one is stuck. Give each repository a Lific project and check one Inbox for decisions across both.",
    action: { label: "Bind your first repository", href: "/docs/repository-bindings" },
    example: (
      <figure>
        <img
          className="w-full rounded-xl border border-border"
          src="/humans-home.webp"
          width={2100}
          height={1906}
          alt="Lific Home with an agent queue, a live claim on APP-43 and three items in Only you, including a decision about retries."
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
            Start with <a href="/docs/quickstart">one Lific instance</a>.
            In the app’s Git checkout, run the commands below. Repeat in the
            website checkout with <code>WEB</code> in place of <code>APP</code>.
            Leave off <code>--create</code> for a project that already exists.
          </p>
          <Snippet label="repository binding">{`lific bind APP --create
lific bind`}</Snippet>
          <p>
            The second command prints the project this checkout resolves to.
            Restart the editor’s MCP connection after binding. When the editor
            starts <code>lific mcp</code> inside this directory, the agent
            gets APP as its default project.
          </p>
          <p>
            A direct HTTP connection can’t see your working directory. For
            a shared server, <a href="/docs/repository-bindings#use-a-remote-server">launch the local proxy</a>{" "}
            from the checkout or name the project in your instructions.
          </p>
        </Section>
        <Section title="Link changes across repositories">
          <p>
            For a change that spans both repos, link the two issues. Say{" "}
            <code>APP-12</code> adds resumable uploads and <code>WEB-8</code>{" "}
            announces them. Set APP-12 to block WEB-8. The website agent can
            pick up another task until APP-12 closes.
          </p>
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
    related: ["mobile-issue-tracker", "claude-code-codex-handoff"],
  },

  "mcp-issue-tracker": {
    lead:
      "An agent checking for a reply rarely needs the previous 99 comments. On a sample Lific issue, the whole thread took 4,131 tokens. The default read returned the issue and its latest three comments in 163.",
    action: { label: "Connect an MCP client", href: "/docs/connect" },
    example: <ReplySizes />,
    body: (
      <>
        <Section title="Read just enough to act">
          <p>
            Lific includes a Model Context Protocol (MCP) server. Your agent
            can ask it for the open issue while you read the same thread in
            the browser. These are tool calls, written with named arguments.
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
            If you’re investigating why a fix failed, read the older comments.
            Follow the offset from <a href="/docs/mcp/tools#list_comments"><code>list_comments</code></a>{" "}
            to page back without loading everything at once.
          </p>
        </Section>
        <Section title="Tool definitions cost tokens too">
          <p>
            A client may send the model the definition of every tool before
            the first call. Others load tools on demand. That cost is separate
            from the reply sizes above. Our{" "}
            <a href="/compare#context-bill">MCP comparison</a> measures the
            catalogs of several trackers.
          </p>
          <p>
            Watch what your own client puts into context. If it already has a
            shell and you only need a list of titles, a filtered{" "}
            <a href="/docs/cli#issue">CLI query</a> might be enough.
          </p>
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
    action: { label: "Connect both tools", href: "/docs/connect" },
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
            On the machine holding your <a href="/docs/quickstart">local Lific instance</a>,
            run this once and restart both clients. Lific creates separate
            credentials so you can see who left each comment.
          </p>
          <Snippet label="connection command">{`lific connect --stdio --client claude-code --client codex --yes`}</Snippet>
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
    related: ["kanban-for-ai-agents", "mcp-issue-tracker"],
  },

  "kanban-for-ai-agents": {
    lead:
      "Let an agent propose a week’s worth of refactors. Drag the two you want into Todo. Lific gives you a board in the browser and gives the agent a query for the cards it can start.",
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
            <a href="/docs/connect">Connect your coding agent</a> and give
            it a narrow review target. This example uses the upload code in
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
          <Snippet label="worker instructions">{`Only take work from list_issues(project="APP", status="todo", assignee="none", workable=true). Pick one result and claim it with update_issue before editing files. If the claim fails, pick another issue. Stop if the list is empty.`}</Snippet>
          <p>
            This is a team convention. An agent with write access can still
            change a card’s status. For a review-only pass, use a viewer
            account and have the agent comment on an existing issue.
          </p>
        </Section>
        <Section title="Keep the board accurate">
          <p>
            A claim moves a Todo card to Active and gives the worker 15 minutes
            by default. Have it renew the claim for longer jobs. If the session
            dies, the claim expires, but the card can still say Active.
            Check the latest comment and branch before handing it to another worker.
          </p>
          <p>
            When the test passes, have the worker record the result as it
            moves the card to Done. For several changes in flight, follow
            the <a href="/docs/parallel-agents">parallel agents walkthrough</a>.
          </p>
        </Section>
      </>
    ),
    related: ["claude-code-codex-handoff", "track-multiple-ai-coding-projects"],
  },
} satisfies Record<string, Article>;
