import { Mapping, Section, Snippet, type Article } from "./article";

export const switching = {
  "migrate-from-beads": {
    lead:
      "Lific has no built-in Beads importer. Try a manual migration with two issues where one blocks the other. Keep Beads as the working tracker until you’ve checked the dependency and the people who can see the new project.",
    action: { label: "Try the two-issue transfer", href: "#transfer" },
    example: (
      <Mapping
        columns={["Beads issue", "New Lific ID"]}
        rows={[
          ["demo-wk4 · Define the export format", "TRY-1"],
          ["demo-s93 · Write the export reader", "TRY-2"],
        ]}
        caption="In this example, the reader waits for the format. Only TRY-1 should appear in the ready queue."
      />
    ),
    body: (
      <>
        <Section title="Choose a small part of the backlog">
          <p>
            Run <code>bd ready</code> in the Beads workspace. Pick one task
            and a second task it blocks. Use <code>bd show &lt;id&gt;</code> on
            each to check the direction of the dependency. Record the original
            IDs so you can find the discussion later.
          </p>
          <p>
            For a larger inventory, <a href="https://beads.gascity.com/cli-reference/export"><code>bd export</code></a>{" "}
            writes issue records as JSONL. Keep the file private. Lific’s{" "}
            <a href="/docs/cli#import">import commands</a> don’t read that format.
            To preserve Dolt branches and history, use a{" "}
            <a href="https://beads.gascity.com/cli-reference/backup">Beads database backup</a>.
          </p>
        </Section>
        <Section id="transfer" title="Recreate the dependency in Lific">
          <p>
            Use a <a href="/docs/quickstart">disposable local instance</a> with no
            existing TRY project or connected workers. These commands create
            sample records. When using your own issues, substitute their titles
            and IDs and copy the acceptance criteria into each description.
          </p>
          <Snippet label="Create the trial project and issues">{`lific project create --name Trial --identifier TRY
lific issue create --project TRY --status todo --title "Define the export format" --description "Beads: demo-wk4"
lific issue create --project TRY --status todo --title "Write the export reader" --description "Beads: demo-s93"`}</Snippet>
          <p>
            Check the IDs Lific returned. In a fresh project, the format is
            TRY-1 and the reader is TRY-2. Put the prerequisite first when
            linking them.
          </p>
          <Snippet label="Link and check the ready queue">{`lific issue link TRY-1 TRY-2 --type blocks
lific issue list --project TRY --workable --status todo --assignee none`}</Snippet>
          <p>
            Expect only TRY-1. On the sample project, run{" "}
            <code>lific issue update TRY-1 --status done</code> and repeat just
            the list command. Now only TRY-2 should appear.
          </p>
        </Section>
        <Section title="Switch one queue at a time">
          <p>
            The trial copies two titles and their source IDs. Comments, ownership,
            active leases and change history stay in Beads. Check project access
            before copying any private issue text.
          </p>
          <p>
            For a live move, pause workers on the selected issues and reconcile
            any edits since the trial. Recreate blockers before putting work
            in Todo. Record each new Lific ID on its Beads issue and agree on
            which queue workers will use. A claim in one tracker won’t stop
            another agent taking the same job in the other.
          </p>
        </Section>
      </>
    ),
    related: ["beads-alternative", "track-multiple-ai-coding-projects"],
  },
  "plane-alternative": {
    lead:
      "Lific serves a web board and an MCP endpoint for coding agents from one executable with SQLite. You can try it without running Plane’s Docker Compose stack. There’s no built-in Plane importer.",
    action: { label: "Get the standalone binary", href: "/docs/installation#download-a-release-binary" },
    example: (
      <Mapping
        columns={["Plane with Compose", "Lific"]}
        rows={[
          ["Docker services", "One executable"],
          ["PostgreSQL", "SQLite"],
          ["Redis or Valkey", "No cache service"],
          ["Object storage", "Local attachments folder"],
        ]}
        caption="What you run for a self-hosted install. Plane also offers cloud hosting."
      />
    ),
    body: (
      <>
        <Section title="Run it for one afternoon">
          <p>
            Download the executable for your operating system and put it on your
            path. On a fresh machine, run the following in a terminal.
            Choose login-free mode only for a private test on your own computer.
          </p>
          <Snippet label="local trial">{`lific init --no-service
lific start`}</Snippet>
          <p>
            Open <code>http://127.0.0.1:3456</code> if you kept the default port.
            Create a project with identifier APP. Try writing one change as a{" "}
            <a href="/docs/concepts/plans">plan</a>:
            “Release offline sync” might have an issue for retries and another
            for conflict resolution. Close either issue and the linked plan
            step ticks itself off.
          </p>
          <p>
            In a second terminal on the same machine, use the{" "}
            <a href="/docs/cli#tool">Lific 4 CLI</a> to check the project before
            configuring an editor. Look for APP in the result. This local
            command reads the database directly, so it doesn’t test the
            editor’s connection or permissions.
          </p>
          <Snippet label="local project check">{`lific tool call list_resources resource_type=project`}</Snippet>
          <p>
            Stop the process with Ctrl+C. Your work stays on disk. If you want
            it to start at login, follow the{" "}
            <a href="/docs/self-hosting#as-a-user-service">user service setup</a>.
          </p>
        </Section>
        <Section title="What changes on the server">
          <p>
            Plane’s <a href="https://developers.plane.so/self-hosting/methods/docker-compose">Compose installer</a>{" "}
            brings up a set of services. Its{" "}
            <a href="https://developers.plane.so/self-hosting/plane-architecture">architecture guide</a>{" "}
            explains which parts handle the database, cache and file storage.
            If you already operate those services, you can reuse that setup.
          </p>
          <p>
            With Lific, budget disk space for the SQLite file, attachments
            and backups. Run <code>lific dump</code> while people are working
            to get a consistent archive. Copy it off the machine along with
            the separate configuration file. For team access, use{" "}
            <a href="/docs/self-hosting">passwords and an HTTPS proxy</a>.
          </p>
        </Section>
        <Section title="Try a release before moving the backlog">
          <p>
            Keep Plane if your planning meeting starts with a cycle report or
            depends on time tracking. Lific’s plans answer a narrower question:
            which issues still stand between you and a release?
          </p>
          <p>
            Before moving the backlog, <a href="/docs/agent-setup">connect an agent</a>{" "}
            and have it read the plan with <code>get_plan</code>. Compare its
            list of unfinished steps with the one in your browser.
          </p>
        </Section>
      </>
    ),
    related: ["free-issue-tracker", "linear-alternative"],
  },

  "github-issues-alternative": {
    lead:
      "Keep pull requests on GitHub and give your coding agent access to a private Lific project for investigations. Lific can copy GitHub issues and comments once. It skips pull requests and doesn’t sync later edits.",
    action: { label: "Create a private project", href: "/docs/quickstart#create-a-project-and-an-issue" },
    example: (
      <Mapping
        columns={["On GitHub", "In Lific"]}
        rows={[
          ["Open issue", "Backlog"],
          ["Closed issue", "Done"],
          ["Label", "Project label"],
          ["Comment", "Attributed to the import bot"],
          ["Pull request", "Skipped"],
        ]}
        caption="Default GitHub import. You can choose different statuses or bring over only open issues."
      />
    ),
    body: (
      <>
        <Section title="Separate code access from issue access">
          <p>
            A public bug report might say “Uploads stall at 8 KiB.” Leave the
            public steps there. Open a private issue for the affected account
            and attach a redacted log. Link back to the GitHub report so whoever
            ships the fix knows where to reply.
          </p>
          <p>
            Run Lific in <a href="/docs/self-hosting#authentication">password mode</a>.
            Projects start private. A <a href="/docs/concepts/projects#members-and-roles">viewer</a>{" "}
            can read and comment on the whole project, so use a separate project
            for each audience. Instance administrators can see them all.
            Before <a href="/docs/agent-setup">connecting an AI client</a>,
            check what it sends to its model provider. Project roles won’t
            restrict a shell agent that can read the database file directly.
          </p>
        </Section>
        <Section title="Preview your open issues">
          <p>
            On the machine with the Lific database, replace <code>owner/repo</code>{" "}
            with your repository and <code>APP</code> with an existing project.
            For a private repository, supply a read token through{" "}
            <code>GITHUB_TOKEN</code>. This preview reads GitHub without writing
            issues to Lific.
          </p>
          <Snippet label="GitHub import preview">{`lific import github --repo owner/repo --project APP --state open --dry-run`}</Snippet>
          <p>
            Check the issue and comment counts under <strong>Would create</strong>.
            For a script, use <code>lific --json import github</code> with
            the same options and check <code>issues_created</code> and{" "}
            <code>issues_skipped_existing</code>. Remove <code>--dry-run</code>{" "}
            only when ready to copy. If Lific can’t pick an owner for the
            import bot, add <code>--user ada</code> with your Lific username.
          </p>
          <p>
            The <a href="/docs/cli#import">importer</a> skips issues it already
            copied and leaves the originals public if they were public.
            A run stops above 10,000 issues or 1,000 comments on one issue.
            Open issues land in Backlog by default. Review them before moving
            them into an agent’s Todo queue.
          </p>
        </Section>
        <Section title="Choose where the fix closes">
          <p>
            If contributors expect <code>Fixes #84</code> to close an issue
            when their pull request merges into the default branch, keep using{" "}
            <a href="https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue">GitHub’s linked issues</a>.
            For your private queue, a <a href="/docs/git-hooks">Lific Git hook</a>{" "}
            can read <code>Fixes APP-42</code> after CI passes. You decide
            where that hook runs. Leave sensitive details out of public commits.
          </p>
        </Section>
      </>
    ),
    related: ["kanban-for-ai-agents", "claude-code-codex-handoff"],
  },

  "linear-alternative": {
    lead:
      "Lific is an open source, self-hosted alternative to Linear. An agent can put a question in a reviewer’s Inbox and keep the issue out of the ready queue until someone clears the wait. You can preview a Linear team import before switching.",
    action: { label: "Set up a local tracker", href: "/docs/quickstart" },
    example: (
      <Mapping
        columns={["Linear state type", "Lific status"]}
        rows={[
          ["Triage or backlog", "Backlog"],
          ["Unstarted", "Todo"],
          ["Started", "Active"],
          ["Completed", "Done"],
          ["Canceled", "Cancelled"],
        ]}
        caption="The importer reads the state type behind each custom name. Unknown types go to Backlog."
      />
    ),
    body: (
      <>
        <Section id="waiting-for-approval" title="See which agents need your input">
          <p>
            Open <strong>Inbox → Waiting</strong> to see work waiting on you
            across projects. Record your answer as a decision on the issue, then
            clear the wait. A <a href="/guides/human-approval-for-ai-agents">human approval workflow</a>{" "}
            still needs permission checks in the system that performs the action.
          </p>
        </Section>
        <Section title="Where the agent connects">
          <p>
            If you want a hosted endpoint,{" "}
            <a href="https://linear.app/docs/mcp">Linear’s MCP server</a>{" "}
            takes a URL and a browser sign-in. It also offers a read-only
            endpoint for tools that should never edit your issues.
          </p>
          <p>
            On the machine with the Lific 4 database,{" "}
            <a href="/docs/agent-setup">configure local stdio</a> for Claude Code,
            Codex or OpenCode. These clients can pass <code>LIFIC_TOKEN</code>{" "}
            to identify the agent. Starting <code>lific mcp</code> without a
            token gives it operator access. Use <a href="/docs/connect">HTTP</a>{" "}
            for other clients. A cloud model still needs a connection and can
            receive issue data.
          </p>
        </Section>
        <Section title="Try a team import">
          <p>
            On a separate test instance, create a project with identifier <code>LAB</code>.
            Set <code>LINEAR_API_KEY</code> in your environment and replace{" "}
            <code>ENG</code> with the team key from an issue like <code>ENG-42</code>.
          </p>
          <Snippet label="Linear import preview">{`lific import linear --team ENG --project LAB --dry-run`}</Snippet>
          <p>
            Check the issue, comment and label counts under{" "}
            <strong>Would create</strong> in the terminal. Remove <code>--dry-run</code>{" "}
            to copy the issues. If the import bot needs an owner, add{" "}
            <code>--user ada</code> with your Lific username.
            Open one issue you know well and check the description,
            labels and comments. Assign it to a Lific member yourself: the
            importer doesn’t match Linear accounts to local users.
          </p>
        </Section>
        <Section title="Look for two states that became one">
          <p>
            Say your team uses <strong>In progress</strong> and{" "}
            <strong>In review</strong>. If both are “started” in Linear, both
            land in Active. If the distinction matters, add a review label
            in Lific and save a board view filtered to that label. If you need
            the original workflow intact, keep it in Linear.
          </p>
          <p>
            Pick a cutover time before a final import. Lific skips an issue
            it has already imported anywhere on that instance, even if the
            Linear issue has changed. That’s why the test run belongs on a
            separate instance. See the <a href="/docs/cli#import">CLI import reference</a>.
          </p>
        </Section>
      </>
    ),
    related: ["mcp-issue-tracker", "plane-alternative"],
  },
} satisfies Record<string, Article>;
