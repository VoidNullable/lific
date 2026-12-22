import { Section, Snippet, type Article } from "./article";

export const running = {
  "free-issue-tracker": {
    lead:
      "Give your weekend project its own board. Leave it alone for six months without paying to keep the history. Lific is open source and runs on your machine, with no per-seat fees or project quotas.",
    action: { label: "Install Lific for free", href: "/docs/installation" },
    example: (
      <figure>
        <img
          className="w-full rounded-xl border border-border"
          src="/teams-plan.webp"
          width={1244}
          height={936}
          alt="Ship offline sync plan with five of seven steps checked. APP-43, retry with exponential backoff, is active."
        />
        <figcaption className="mt-3 text-body-sm text-text-muted">
          A plan in Lific. Closing APP-43 checks off the retry step.
        </figcaption>
      </figure>
    ),
    body: (
      <>
        <Section title="What you pay for">
          <p>
            Lific is free, including for commercial work, under the{" "}
            <a href="https://github.com/VoidNullable/lific/blob/master/LICENSE">Apache 2.0 license</a>.
            The download includes private projects and the web app. There’s no
            subscription to start or limit on how many issues you can keep.
          </p>
          <p>
            Running it on your laptop costs you disk space. A team that needs
            access while your laptop sleeps will want an always-on machine.
            If you rent one, you pay the host. Lific doesn’t offer a hosted plan.
          </p>
        </Section>
        <Section title="Make two projects on the same machine">
          <p>
            After <a href="/docs/quickstart">initial setup</a>, run these commands
            once. The first issue in each project gets its own prefix, so a link
            to <code>APP-1</code> can’t be mistaken for <code>WEB-1</code>.
          </p>
          <Snippet label="project setup">{`lific project create --name App --identifier APP
lific project create --name Website --identifier WEB
lific issue create --project APP --title "Resume interrupted uploads"
lific issue create --project WEB --title "Fix the pricing link"`}</Snippet>
          <p>
            Open Home to see both projects. If a friend helps with the website,
            use password sign-in and add them as a maintainer on WEB. An ordinary
            member of WEB gets no access to your private APP board.
          </p>
        </Section>
        <Section title="How much history fits">
          <p>
            Your disk sets the practical limit. Lific does have{" "}
            <a href="/docs/limits">limits on individual operations</a>: one
            attachment can be up to 10 MiB, for example. Completed issues stay
            searchable. Deleting one sends it to the trash for 30 days by default.
          </p>
          <p>
            Before moving to a different computer, take a{" "}
            <a href="/docs/self-hosting#manual-backup-and-restore">backup with <code>lific dump</code></a>{" "}
            and save your <code>lific.toml</code> separately. The archive holds the
            database and attachments for both projects.
          </p>
        </Section>
      </>
    ),
    related: ["github-issues-alternative", "track-multiple-ai-coding-projects"],
  },

  "cli-issue-tracker": {
    lead:
      "Your test just failed and the terminal is already open. File the bug there. Lific writes it straight to SQLite, even with the web server stopped. The same issue will be on the board when you open it.",
    action: { label: "Set up the CLI", href: "/docs/quickstart" },
    example: (
      <Snippet label="terminal example">{`lific project create --name App --identifier APP

lific issue create --project APP --status todo --title "Resume interrupted uploads"

lific issue get APP-1`}</Snippet>
    ),
    body: (
      <>
        <Section title="Give a shell agent a short queue">
          <p>
            Once you’ve <a href="/docs/installation">installed Lific</a> and
            run <code>lific init</code>, try the example above on a fresh
            instance. Then give your coding agent this command. All it needs
            is shell access.
          </p>
          <Snippet label="queue command">{`lific issue list --project APP --status todo --assignee none --workable --limit 5`}</Snippet>
          <p>
            Each flag does a different job. <code>todo</code> keeps ideas in
            Backlog out of the queue. <code>none</code> leaves out work set
            aside for people. <code>--workable</code> skips blockers, waits and
            other workers’ claims. Listing an issue doesn’t reserve it.
          </p>
        </Section>
        <Section title="Keep the output small">
          <p>
            The CLI prints JSON when you pipe a result. If a script only needs
            issue IDs and titles, pick those fields before sending the output
            to a model. This example uses <code>jq</code>.
          </p>
          <Snippet label="issue filter">{`lific issue list --project APP --status todo | jq -r '.[] | "\\(.identifier)  \\(.title)"'`}</Snippet>
          <p>
            For a single bug, <code>lific comment list APP-1 --limit 2</code>{" "}
            reads the two newest replies. If several agents will take work
            from that queue, use <a href="/docs/parallel-agents">MCP claims</a>{" "}
            to catch two workers picking the same issue.
          </p>
        </Section>
        <Section title="Leave the database on the server">
          <p>
            Local commands run with the authority of the person who owns the
            database file. For a shared tracker, sign in to the server and use
            the <a href="/docs/cli#local-and-http-backends">HTTP backend</a>.
            The server checks your account’s project permissions.
          </p>
          <Snippet label="remote commands">{`lific login --url https://tracker.example.com
lific --backend http --url https://tracker.example.com issue list --project APP`}</Snippet>
        </Section>
      </>
    ),
    related: ["mcp-issue-tracker", "plane-alternative"],
  },

  "mobile-issue-tracker": {
    lead:
      "A coding agent needs a launch date before it can finish the release notes. Open Lific’s Inbox on your phone, record the date on the issue and clear the wait. The next session can see your answer.",
    action: { label: "Set up access over HTTPS", href: "/docs/self-hosting#reach-it-over-https" },
    example: (
      <img
        className="mx-auto w-56 max-w-full"
        src="/humans-phone.webp"
        width={696}
        height={1388}
        alt="Lific on a phone. On APP-51, Pick the launch date, Dec 15 is checked and the activity shows who changed it."
      />
    ),
    body: (
      <>
        <Section title="Get to your tracker away from your desk">
          <p>
            On a phone, <code>localhost</code> is the phone. Run Lific on a
            machine that stays awake and give it an HTTPS address your phone
            can reach. For a personal tracker, a private network with an HTTPS
            proxy such as Tailscale Serve is enough.
          </p>
          <p>
            Choose password sign-in, disable browser auto-login and keep the
            Lific port on loopback behind the proxy. Set <code>public_url</code>{" "}
            to the HTTPS address. Check{" "}
            <a href="/docs/self-hosting#authentication">access settings</a>{" "}
            before connecting a second device. Anyone who can reach a
            login-free instance can administer it.
          </p>
          <p>
            Open that address in your phone’s browser and sign in. In browsers
            that support it, choose <strong>Add to Home Screen</strong> to
            launch Lific in its own window. It needs a connection to your server.
          </p>
        </Section>
        <Section title="Answer the question that stopped work">
          <p>
            Ask your agent to put a <a href="/docs/concepts/issues#waiting-on-a-person-or-a-date">wait on you</a>{" "}
            when it needs a decision. A comment by itself can get buried.
            The wait puts the issue in <strong>Inbox → Waiting</strong> across
            your projects and keeps it out of the agent’s ready queue.
          </p>
          <p>
            Open the issue. Write “Use December 15. The store needs a week
            for review.” Check <strong>Record as decision</strong> and post
            the comment. Then clear your entry under <strong>Waiting on</strong>.
            Clearing it is a separate step. Lific won’t restart the agent for you.
          </p>
        </Section>
        <Section title="File the bug while you can still see it">
          <p>
            If a layout breaks on your phone, take a screenshot. On the issue,
            choose <strong>Attach → Files</strong> to add it, or record a voice
            note with the steps to reproduce it. The file is already on the
            issue when you return to your editor. See the{" "}
            <a href="/docs/web-ui#on-a-phone">phone controls</a>.
          </p>
        </Section>
      </>
    ),
    related: ["track-multiple-ai-coding-projects", "kanban-for-ai-agents"],
  },
} satisfies Record<string, Article>;
