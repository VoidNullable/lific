import { Mapping, Section, Snippet, type Article } from "./article";

export const workflows = {
  "prevent-duplicate-agent-work": {
    lead:
      "Lific makes an atomic claim on a specific issue. Finding an unblocked task and reserving it are two separate MCP calls. If two workers pick the same issue, one gets the claim and the other gets a conflict naming the holder.",
    action: { label: "See the four-worker test", href: "/benchmarks#claims" },
    example: (
      <Mapping
        columns={["Two sessions", "Expected response"]}
        rows={[
          ["Both list ready work", "Both see APP-12"],
          ["A claims first", "Claim held until…"],
          ["B tries next", "Conflict with A"],
          ["A claims again", "Claim renewed"],
        ]}
        caption="A and B need distinct worker IDs. The default lease expires after 15 minutes unless A renews it."
      />
    ),
    body: (
      <>
        <Section id="claim-an-issue" title="Claim an unblocked issue over MCP">
          <p>
            The ready list filters out blocked work and issues another worker holds.
            A direct claim checks ownership but doesn’t recheck dependencies.
            Read the issue again if its prerequisites could have changed. Only
            start work after a successful claim.
          </p>
          <p>
            Open two <a href="/docs/agent-setup">MCP sessions</a> with maintainer access to the same
            project, each running its own <code>lific mcp</code> process. Create one spare, unassigned
            Todo issue with no blockers. Substitute its project and ID below. Have both sessions run
            the first call before either runs the second.
          </p>
          <Snippet label="MCP calls for each worker">{`list_issues(project="APP", status="todo",
  assignee="none", workable=true)
update_issue(identifier="APP-12", claim=true,
  claim_minutes=30)`}</Snippet>
          <p>
            The winner moves the issue to Active. The other worker should see the holder and expiry
            in a conflict and skip this issue. If the second reply says <code>Claim renewed</code>,
            check for a shared connection. Lific identifies a claimant by account and worker ID.
            Subagents sharing one MCP session can renew or release each other’s claims.
          </p>
          <p>
            If your worker already uses <code>bd ready --claim</code>, account for
            the extra round trip. <a href="/guides/beads-alternative#task-claims">Beads can select
            and claim in one operation</a>. In Lific, handle a conflict by refreshing the list.
          </p>
        </Section>
        <Section id="renew-a-claim" title="Renew or release a task lease">
          <p>
            Repeat the claim before it expires. The <a href="/docs/concepts/issues#claims">new duration</a> starts
            now, so omitting <code>claim_minutes</code> can cut a longer claim to 15 minutes.
            If renewal fails, stop and check who holds the issue. After the test, have the winner
            call <code>update_issue(identifier="APP-12", claim=false)</code>. Releasing leaves it Active.
          </p>
          <p>
            A claim only excludes competing claims on that ID. It doesn’t check blockers or prevent
            another agent editing the same file under a different issue. Compare the proposed paths
            before dispatching both jobs. If the worker disappears,{" "}
            <a href="/guides/expired-task-claims">look for unfinished work in Active</a>.
          </p>
        </Section>
      </>
    ),
    related: ["expired-task-claims", "parallel-agents-git-worktrees"],
  },
  "expired-task-claims": {
    lead:
      "When a coding agent crashes, Lific lets its task lease expire. Another worker can claim the issue at expiry, 15 minutes after the last claim or renewal by default. No cleanup job is required. The issue stays Active, so a Todo-only search will miss it.",
    action: { label: "Find interrupted work", href: "#find-active-work" },
    example: (
      <Mapping
        columns={["One-minute test", "Second worker"]}
        rows={[
          ["12:00 · A claims APP-12", "Hidden from ready work"],
          ["A exits", "Claim still held"],
          ["12:01 · Lease expires", "Visible in Active"],
          ["B claims APP-12", "B holds the lease"],
        ]}
        caption="Example with two independent MCP sessions. The clock starts at the claim, even if A exits later."
      />
    ),
    body: (
      <>
        <Section id="find-active-work" title="Find interrupted work in the shared queue">
          <p>
            From a separate worker, look for unassigned Active issues that are
            unblocked and available to you. Use your project key and substitute
            an ID from the first result.
          </p>
          <Snippet label="MCP recovery checks">{`list_issues(project="APP", status="active",
  assignee="none", workable=true)
get_issue(identifier="APP-12")`}</Snippet>
          <p>
            This list can also include work you hold or that nobody claimed.
            Expiry only tells you the reservation ended. Check the latest handoff,
            the original worktree and any running jobs before taking over.
            Once you’ve confirmed the previous worker stopped,{" "}
            <a href="/guides/prevent-duplicate-agent-work#claim-an-issue">claim the issue</a>.
            If another worker wins, leave the files alone.
          </p>
        </Section>
        <Section id="test-expiry" title="Reproduce a worker crash">
          <p>
            Choose a spare, unblocked Todo issue. Give two{" "}
            <a href="/docs/parallel-agents#check-that-workers-are-separate">distinct workers</a>{" "}
            maintainer access. Run this in session A and close the session without releasing the claim.
          </p>
          <Snippet label="One-minute lease">{`update_issue(identifier="APP-12", claim=true, claim_minutes=1)`}</Snippet>
          <p>
            Before the deadline, B’s attempt to claim the same issue should fail.
            At expiry, repeat the Active query and claim from B. Lific checks the
            timestamp on each read. No heartbeat runs on the worker’s behalf.
            A long-running worker must <a href="/docs/concepts/issues#claims">renew its own claim</a>{" "}
            before the deadline. The allowed duration is 1 to 1,440 minutes.
          </p>
          <p>
            Release the test claim with <code>update_issue(identifier="APP-12", claim=false)</code>.
            Moving an idle issue back to Todo is a{" "}
            <a href="/docs/concepts/issues#idle-active-issues">separate maintenance rule</a>.
          </p>
          <p>
            If you’re used to running <code>bd reclaim</code> in Beads, there’s
            no equivalent job to schedule in Lific. See{" "}
            <a href="/guides/beads-alternative#lease-expiry">how each tracker handles an expired lease</a>.
          </p>
        </Section>
      </>
    ),
    related: ["prevent-duplicate-agent-work", "resume-after-context-compaction"],
  },
  "coding-agent-project-memory": {
    lead:
      "Claude Code and Codex can share project memory through Lific. Save standing rules in conventions, mark decisions on the issue and record test evidence when closing it. A fresh session can retrieve those records without the previous chat.",
    action: { label: "Set up conventions", href: "/docs/concepts/pages#conventions-page" },
    example: (
      <Mapping
        columns={["Example: refunds", "Where to save it"]}
        rows={[
          ["Reuse the request ID on retry", "Conventions"],
          ["Why the provider needs it", "Payments page"],
          ["Which retry policy won", "Issue decision"],
          ["Last test on closure", "Verification comment"],
          ["What still fails", "Handoff comment"],
        ]}
        caption="Only the first row needs to follow an agent into unrelated tasks."
      />
    ),
    body: (
      <>
        <Section id="test-evidence" title="Find the last recorded test result">
          <p>
            On a project you can read, replace APP-8 with your issue ID.
            Ask for the latest verification and the decisions separately.
          </p>
          <Snippet label="MCP reads for a fresh session">{`list_comments(identifier="APP-8", kind="verification", limit=1)
list_comments(identifier="APP-8", kind="decision", limit=3)`}</Snippet>
          <p>
            Lific saves <a href="/docs/mcp/tools#update_issue">closing evidence</a>{" "}
            as a verification comment. Include the tested commit, command and result.
            A test that ran only in a terminal won’t appear here automatically.
            For unfinished work, leave an ordinary handoff comment and keep the issue open.
          </p>
        </Section>
        <Section title="Write one rule you can test">
          <p>
            As a maintainer, open Conventions in a test project and make sure it’s included in
            briefings. Create a Payments page with a heading called Retry policy. Describe what the
            provider does when a response times out after it has accepted a refund. Use the page’s
            identifier in the rule, in place of <code>APP-DOC-3</code>.
          </p>
          <Snippet label="Example conventions entry">{`On a refund timeout, retry with the original
request ID. See APP-DOC-3, Retry policy.
Test a timeout after the first request succeeds.`}</Snippet>
          <p>
            On the issue, post the agreed policy with <a href="/docs/concepts/comments-and-activity#decisions">Record as decision</a> checked.
            Start with the conclusion. Lific uses the first prose line for the decision summary.
          </p>
        </Section>
        <Section title="Test it in an empty session">
          <Snippet label="MCP reads with example IDs">{`get_briefing(project="APP")
get_page(identifier="APP-DOC-3", section="Retry policy")
get_issue(identifier="APP-8", include_comments="none")`}</Snippet>
          <p>
            Ask the agent which ID it would send on the second attempt and why. The briefing should
            supply the rule, the section should explain it, and the issue should still list the
            decision despite the empty comment window.
          </p>
          <p>
            Briefings include up to 4,000 characters of conventions. Move long examples to the page.
            When policy changes, update the rule and its rationale together. A later decision comment
            won’t rewrite either one.
          </p>
        </Section>
      </>
    ),
    related: ["resume-after-context-compaction", "mcp-issue-tracker"],
  },
  "resume-after-context-compaction": {
    lead:
      "After a context reset, ask Lific for a project briefing. Each caller has a separate saved position per project. A new chat using the same bot key can see what changed since its last briefing. A different bot starts with its own history.",
    action: { label: "See the resume test", href: "/benchmarks#resume" },
    example: (
      <Snippet label="Recovery prompt for a new session">{`Call get_briefing(project="APP", since="last")
and get_issue(identifier="APP-8").
Stay in the current checkout. Do not edit yet.

Which commit did the last worker test?
What has changed locally since then?
Who holds the claim now?
Name the first check still outstanding.
Flag anything you can't confirm.`}</Snippet>
    ),
    body: (
      <>
        <Section id="since-last-session" title="See what changed since the last session">
          <p>
            Start with an MCP connection that can read the project and the original worktree.
            Substitute your IDs. If you lost the issue number, look in the briefing’s active work
            or search the project for a distinctive phrase from the task.
          </p>
          <Snippet label="First reads over MCP">{`get_briefing(project="APP", since="last")
get_issue(identifier="APP-8")`}</Snippet>
          <p>
            The <a href="/docs/mcp/tools#get_briefing">briefing</a> has a 6,000-character budget
            plus conventions. The issue adds its decisions and the latest three comments by default.
            Follow a reference to a specific page section if the handoff points there.
          </p>
          <p>
            Every briefing advances the saved position for that caller and project. Another session
            using the same key may have advanced it already. If there’s no previous position or the
            interval looks wrong, replace <code>"last"</code> with an ISO timestamp just before the
            interruption. Use <code>get_activity</code> on the issue for individual changes.
          </p>
        </Section>
        <Section title="Check what survived on disk">
          <Snippet label="Run in the original worktree">{`git status --short --branch
git log -1 --oneline
git diff HEAD --stat`}</Snippet>
          <p>
            Match the branch and commit to the handoff. The diff includes staged and unstaged
            tracked edits; look for untracked files in status too. If the commit differs, inspect
            the intervening changes before trusting an old test report. Leave unfamiliar edits in
            place. If another worker holds the claim, stop and coordinate.
          </p>
          <p>
            Before the next interruption, comment on the issue with the worktree path, commit,
            unfinished edits and the exact check to run next.
          </p>
        </Section>
      </>
    ),
    related: ["coding-agent-project-memory", "claude-code-codex-handoff"],
  },
  "parallel-agents-git-worktrees": {
    lead:
      "Claude Code and Codex can share one Lific task queue across Git worktrees. Bind the repository once. Issues live in SQLite, so there’s no task file to commit. Each agent needs a distinct worker identity to claim work independently.",
    action: { label: "Run the full parallel workflow", href: "/docs/parallel-agents" },
    example: (
      <Mapping
        columns={["Export feature", "Allowed edits"]}
        rows={[
          ["APP-21 · API", "Server and API tests"],
          ["APP-22 · UI", "Download button and UI tests"],
          ["Coordinator", "Shared types and lockfile"],
        ]}
        caption="Example split after the response format is agreed. Only the coordinator merges."
      />
    ),
    body: (
      <>
        <Section id="shared-queue" title="Share a queue across branches">
          <p>
            For a local project named APP, run <code>lific bind APP</code> in the
            main checkout. Start a <a href="/docs/agent-setup">separate stdio MCP process</a>{" "}
            in each worktree. Run <code>lific bind</code> in both to verify they
            resolve to APP. Direct HTTP clients must name the project or use a{" "}
            <a href="/docs/repository-bindings#use-a-remote-server">local proxy</a>.
          </p>
          <p>
            Git keeps the edits separate. A <a href="/guides/prevent-duplicate-agent-work">task claim</a>{" "}
            tells other workers which issue is taken. Neither prevents two different
            issues from changing the same file.
          </p>
        </Section>
        <Section title="Find the dependency before branching">
          <p>
            Start with a Git repository with a commit, a clean base checkout and two unblocked
            Lific issues. Write the export response format on both issues or link one shared page.
            If the UI needs generated types that don’t exist yet, land those first. Otherwise,
            both agents might generate a different version of the same file.
          </p>
          <p>
            From the repository root, choose unused branch names and sibling directories.{" "}
            <a href="https://git-scm.com/docs/git-worktree">Git worktree</a> uses the current commit for
            both checkouts here. Keep the base checkout on that commit.
          </p>
          <Snippet label="Coordinator’s checkout">{`git worktree add -b export-api ../export-api HEAD
git worktree add -b export-ui ../export-ui HEAD
git worktree list`}</Snippet>
          <p>
            Look for two new paths with different branches and the same starting hash. Give each
            agent its own path, allowed files and issue ID. Require a successful claim before edits.
            If either needs a dependency upgrade, send that change back to the coordinator.
          </p>
        </Section>
        <Section title="Review the boundaries before merging">
          <p>
            Have each worker report the tested commit and any files left uncommitted. From the
            unchanged base checkout, compare the committed paths on both branches.
          </p>
          <Snippet label="Compare each branch to its base">{`git diff --name-only HEAD...export-api
git diff --name-only HEAD...export-ui`}</Snippet>
          <p>
            Stop if a path appears twice or either list includes a coordinator file. A clean split
            still needs an integration test: request an export through the UI and check that the
            downloaded file matches the API response. Separate worktrees can share a port or test
            database, so allocate those separately too.
          </p>
        </Section>
      </>
    ),
    related: ["prevent-duplicate-agent-work", "claude-code-codex-handoff"],
  },
  "audit-ai-coding-agents": {
    lead:
      "Use Lific’s Agent activity view to find the connected account, then open the issue history to see who closed it. Check the test results against the reported commit before trusting the fix.",
    action: { label: "See what Lific records", href: "/docs/concepts/comments-and-activity#activity-log" },
    example: (
      <figure>
        <img className="h-auto w-full rounded-xl border border-border" src="/teams-activity.webp"
          width={1404} height={936}
          alt="OpenCode closed APP-42 via MCP. Cursor edited its description and Ada changed its priority on the web." />
        <figcaption className="mt-3 text-body-sm text-text-muted">
          APP-42: the status change is a history entry. The test count below it is a comment from OpenCode.
        </figcaption>
      </figure>
    ),
    body: (
      <>
        <Section title="Trace a closure to its account">
          <p>
            Use a project you can read and an issue a connected agent recently closed. Open{" "}
            <a href="/docs/web-ui">Agent activity</a> at <code>/agents</code> on your instance.
            Pick a time window that includes the closure. Check the owner shown for the connection,
            especially if two teammates use the same tool. Follow the action to its issue.
          </p>
          <Snippet label="Inspect that issue over MCP">{`get_activity(identifier="APP-42", limit=20)
get_issue(identifier="APP-42")`}</Snippet>
          <p>
            Find the status change to Done. Check the actor and channel, such as <code>mcp</code> or{" "}
            <code>web</code>, against the handoff. The person who connected the tool may never have
            opened the issue. If the closure predates these entries, repeat the activity call with{" "}
            <code>offset=20</code>.
          </p>
        </Section>
        <Section title="Verify the agent’s report">
          <p>
            Ask for the commit hash and exact test command in a comment. Open the CI run for that
            hash and check which jobs ran, including skipped jobs. If the agent only ran tests
            locally, repeat the reported command in a clean checkout of that revision.
          </p>
          <p>
            Lific records tracker changes. It can’t show what the agent typed in a terminal, and{" "}
            <a href="/docs/concepts/issues#claims">claims don’t appear in the activity log</a>.
            Sessions sharing credentials can look identical there. Give each setup its own{" "}
            <a href="/docs/agent-setup">agent account</a> before you need to distinguish them.
          </p>
        </Section>
      </>
    ),
    related: ["human-approval-for-ai-agents", "claude-code-codex-handoff"],
  },
  "human-approval-for-ai-agents": {
    lead:
      "Put a wait on a named reviewer to keep an issue out of Lific’s workable queue. Enforce approval in the system that can perform the action. A tracker wait cannot stop an agent with production credentials from deploying.",
    action: { label: "Read the wait rules", href: "/docs/concepts/issues#waiting-on-a-person-or-a-date" },
    example: (
      <Snippet label="Example MCP wait for a release">{`link_issues(target="APP-9", relation_type="blocks",
  user="ada",
  note="Approve the staging build for production? See the commit and CI run in the issue.")`}</Snippet>
    ),
    body: (
      <>
        <Section title="Check that the queue respects the wait">
          <p>
            Try this with a spare unassigned Todo issue that has no other blockers. You need
            maintainer access and an active reviewer account that can read the project.
            Replace <code>ada</code> and the sample IDs. Run these reads before and after adding
            the wait above.
          </p>
          <Snippet label="Compare the issue and the agent queue">{`get_issue(identifier="APP-9")
list_issues(project="APP", status="todo",
  assignee="none", workable=true)`}</Snippet>
          <p>
            The issue should name the reviewer and show the note. It should disappear from the
            workable results. A date wait would let it back in when the date arrives, even if
            nobody replied. A person wait holds until someone clears it.
          </p>
        </Section>
        <Section title="Require a decision on the exact build">
          <p>
            Have the reviewer post a decision naming the commit, environment and approval or
            refusal. A comment alone leaves the wait in place. On approval, a maintainer can call{" "}
            <code>unlink_issues(target="APP-9", user="ada")</code>. Repeat the reads to confirm
            the issue is eligible again. On refusal, leave it blocked while you revise the build.
          </p>
          <p>
            Any <a href="/docs/concepts/issues#who-can-change-an-issue">project maintainer</a> can
            clear the wait, including an agent with that role. Direct claims don’t check waits.
            Keep production credentials outside the agent’s environment and require a human
            reviewer on the deployment job. If the commit changes, require fresh approval.
          </p>
        </Section>
      </>
    ),
    related: ["audit-ai-coding-agents", "mobile-issue-tracker"],
  },
  "beads-alternative": {
    lead:
      "Choose Beads if you want to branch and sync issue history with Dolt. Lific is a self-hosted Beads alternative with a built-in web UI. It keeps multiple projects in one SQLite database, with a Kanban board per project and one Inbox across repositories.",
    action: { label: "Compare task claims", href: "#task-claims" },
    example: (
      <Mapping
        columns={["Beads", "Lific"]}
        rows={[
          ["Versioned Dolt storage", "Shared SQLite database"],
          ["Community web UIs", "Built-in web board"],
          ["Pick and claim in one call", "List work, then claim by ID"],
          ["Reopen with bd reclaim", "Claim again at expiry"],
        ]}
        caption="Beads 1.4.2 and Lific 4. Both support atomic claims on a specific issue."
      />
    ),
    body: (
      <>
        <Section id="web-ui" title="Keep Beads or switch trackers">
          <p>
            If all you need is a browser view of your existing issues, start with
            the <a href="https://github.com/gastownhall/beads/blob/main/docs/community-tools.md">Beads community web UIs</a>.
            Choose one that reads through the current <code>bd</code> CLI so it
            sees changes without waiting for a file export.
          </p>
          <p>
            Lific’s board and MCP server read the same records. When an agent
            claims a Todo issue, the card moves to Active. A reviewer can open it,
            read the last test result and leave a decision for the next session.
            The local CLI and stdio MCP client work with the web server stopped.
          </p>
        </Section>
        <Section id="mobile-review" title="Review multiple repos on a phone">
          <p>
            For one central backlog, bind repositories that share the same
            audience to <a href="/docs/repository-bindings">one Lific project</a>.
            Use modules to distinguish the repos. If they need separate access
            rules, give each a project. The Inbox still collects your assignments
            and pending decisions across those projects.
          </p>
          <p>
            Open Lific in a mobile browser over <a href="/docs/self-hosting#reach-it-over-https">HTTPS</a>{" "}
            or install it on your home screen. You can swipe between board columns
            and <a href="/guides/mobile-issue-tracker">answer an agent from your phone</a>.
            Your server must be reachable.
          </p>
        </Section>
        <Section id="task-claims" title="How workers claim ready tasks">
          <p>
            In Beads, <a href="https://beads.gascity.com/cli-reference/ready"><code>bd ready --claim</code></a>{" "}
            picks and claims the first matching ready issue atomically.
            If you already know the ID, <code>bd update &lt;id&gt; --claim</code>{" "}
            assigns it to you and marks it in progress. The{" "}
            <a href="https://github.com/gastownhall/beads/blob/v1.4.2/README.md">Beads setup guide</a>{" "}
            covers embedded Dolt for a single writer and server mode for concurrent writers.
          </p>
          <p>
            Lific workers ask for unblocked tasks with <code>list_issues</code>,
            then claim one by ID with <code>update_issue</code>. Only the claim is atomic.
            A direct claim doesn’t recheck dependencies. Two workers can see the same
            candidate, so each must wait for a successful claim before editing.
            See <a href="/benchmarks#claims">what happened when four workers raced</a>.
          </p>
        </Section>
        <Section id="lease-expiry" title="What happens when a worker crashes">
          <p>
            Beads workers renew a lease with <a href="https://beads.gascity.com/cli-reference/heartbeat"><code>bd heartbeat</code></a>.
            When a worker stops, <a href="https://beads.gascity.com/cli-reference/reclaim"><code>bd reclaim</code></a>{" "}
            can clear the stale assignment and reopen the issue after a grace period.
            Schedule it on the replica that granted the lease for automatic recovery.
          </p>
          <p>
            Lific checks expiry on each read. By default another worker can
            claim the issue 15 minutes after the last claim or renewal, without a
            cleanup job. The issue stays Active. Check the previous worker’s
            branch before <a href="/guides/expired-task-claims">taking over unfinished work</a>.
          </p>
        </Section>
        <Section id="try-both" title="Try the same dependency in both">
          <p>
            Use an initialized Beads workspace and a disposable Lific project with maintainer
            access over MCP. In each, create two tasks: define an export format and write a reader.
            Make the format task block the reader. In Beads run <code>bd ready</code>. In Lific use
            these calls with your project and issue IDs:
          </p>
          <Snippet label="Lific MCP: APP-1 blocks APP-2">{`link_issues(source="APP-1", target="APP-2",
  relation_type="blocks")
list_issues(project="APP", workable=true)`}</Snippet>
          <p>
            With both tasks open and otherwise eligible, expect the format task but no reader.
            Close the format task as done and repeat the two ready checks. The reader should now
            appear. Try claiming it with <code>bd update &lt;id&gt; --claim</code> in Beads and{" "}
            <code>update_issue(identifier="APP-2", claim=true)</code> in Lific. Compare what a second
            worker sees and how you would recover if the first worker disconnected.
          </p>
          <p>
            To try this with existing work, follow the{" "}
            <a href="/guides/migrate-from-beads">manual Beads migration walkthrough</a>.
            Lific has no native Beads importer.
          </p>
        </Section>
      </>
    ),
    related: ["migrate-from-beads", "prevent-duplicate-agent-work"],
  },
} satisfies Record<string, Article>;
