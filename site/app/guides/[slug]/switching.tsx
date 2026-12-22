import { Mapping, Section, Snippet, type Article } from "./article";

export const switching = {
  "plane-alternative": {
    lead:
      "If the only service you wanted to run was an issue tracker, Lific fits in one process. The same Rust binary serves the board in your browser and the MCP endpoint for your editor. SQLite comes built in.",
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
            Open <code>http://127.0.0.1:3456</code>. Create a project and pick
            one change you need to ship. Try writing it as a plan:
            “Release offline sync” might have an issue for retries and another
            for conflict resolution. Close either issue and the linked plan
            step ticks itself off.
          </p>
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
            There’s no built-in Plane importer. Run one new piece of work in
            Lific alongside the old project before committing to a move.
            If you use coding agents, <a href="/compare#context-bill">compare the MCP tool catalogs</a> too.
          </p>
        </Section>
      </>
    ),
    related: ["free-issue-tracker", "linear-alternative"],
  },

  "github-issues-alternative": {
    lead:
      "Keep the pull request on GitHub. Put the customer’s reproduction steps and the discussion about a fix on a private Lific issue. You can give a teammate access to the investigation without adding them to the repository.",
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
            If you connect an AI client, check what it sends to its model provider.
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
            Check the counts, then remove <code>--dry-run</code> to import.
            Lific records each issue’s origin and skips existing imports on
            subsequent runs. Later edits stay where you make them. Importing
            a public issue also leaves the original public.
          </p>
          <p>
            A run stops above 10,000 issues or 1,000 comments on one issue.
            See the <a href="/docs/cli#import">import options</a> for status
            mapping and credentials.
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
    related: ["free-issue-tracker", "claude-code-codex-handoff"],
  },

  "linear-alternative": {
    lead:
      "Linear and Lific both let an agent work on issues over MCP. Run Lific on your laptop and you can open the board and query those same issues on a flight without Wi-Fi. Try it with one team’s backlog.",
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
        <Section title="Where the agent connects">
          <p>
            If you want a hosted endpoint,{" "}
            <a href="https://linear.app/docs/mcp">Linear’s MCP server</a>{" "}
            takes a URL and a browser sign-in. It also offers a read-only
            endpoint for tools that should never edit your issues.
          </p>
          <p>
            For a local Lific instance, run <code>lific connect --stdio</code>.
            Your editor starts a Lific process that opens the database directly.
            The issue tracker can work offline; a cloud model still needs
            a connection and can receive data the agent reads.
          </p>
        </Section>
        <Section title="Try a team import">
          <p>
            Use a fresh test instance and create a project called <code>LAB</code>.
            Set <code>LINEAR_API_KEY</code> in your environment and replace{" "}
            <code>ENG</code> with the team key from an issue like <code>ENG-42</code>.
          </p>
          <Snippet label="Linear import preview">{`lific import linear --team ENG --project LAB --dry-run`}</Snippet>
          <p>
            The preview reports counts. Remove <code>--dry-run</code> to
            copy the issues. Open one you know well and check the description,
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
