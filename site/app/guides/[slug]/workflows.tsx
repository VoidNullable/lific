import { Mapping, Section, Snippet, type Article } from "./article";

export const workflows = {
  "prevent-duplicate-agent-work": {
    lead:
      "Two agents can read the same list of ready issues. Have each worker ask Lific to claim its pick before editing. If both choose the same issue, one gets the claim and the other gets a conflict naming the holder.",
    action: { label: "Check worker identities", href: "/docs/parallel-agents#check-that-workers-are-separate" },
    example: (
      <Mapping
        columns={["Two sessions", "Expected response"]}
        rows={[
          ["Both read Todo", "Both see APP-12"],
          ["A claims first", "Claim held until…"],
          ["B tries next", "Conflict with A"],
          ["A claims again", "Claim renewed"],
        ]}
        caption="Either worker can win. This example assumes A reaches Lific first."
      />
    ),
    body: (
      <>
        <Section title="Try a collision without touching code">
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
        </Section>
        <Section title="Keep the claim while you work">
          <p>
            Repeat the claim before it expires. The <a href="/docs/concepts/issues#claims">new duration</a> starts
            now, so omitting <code>claim_minutes</code> can cut a longer claim to 15 minutes.
            If renewal fails, stop and check who holds the issue. After the test, have the winner
            call <code>update_issue(identifier="APP-12", claim=false)</code>. Releasing leaves it Active.
          </p>
          <p>
            A claim only excludes competing claims on that ID. It doesn’t check blockers or prevent
            another agent editing the same file under a different issue. Compare the proposed paths
            before dispatching both jobs. See the <a href="/benchmarks#claims">claim test</a>.
          </p>
        </Section>
      </>
    ),
    related: ["parallel-agents-git-worktrees", "kanban-for-ai-agents"],
  },
  "coding-agent-project-memory": {
    lead:
      "Put the rule every session needs in the project’s conventions. Keep the reasoning on a page and mark the decision on the issue where you made it. A new agent can read the rule without loading the entire debate.",
    action: { label: "Set up conventions", href: "/docs/concepts/pages#conventions-page" },
    example: (
      <Mapping
        columns={["Example: refunds", "Where to save it"]}
        rows={[
          ["Reuse the request ID on retry", "Conventions"],
          ["Why the provider needs it", "Payments page"],
          ["Which retry policy won", "Issue decision"],
          ["What still fails", "Issue comment"],
        ]}
        caption="Only the first row needs to follow an agent into unrelated tasks."
      />
    ),
    body: (
      <>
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
      "Read the project briefing once, then reopen the issue by ID. Check the last handoff against the checkout before resuming. Lific can recover saved decisions, but it can’t recover a command result that only appeared in chat.",
    action: { label: "See the resume test", href: "/benchmarks#resume" },
    example: (
      <Snippet label="Recovery prompt for a new session">{`Read the APP briefing since last, then APP-8.
Stay in the current checkout. Do not edit yet.

Which commit did the last worker test?
What has changed locally since then?
Who holds the claim now?
Name the first check still outstanding.
Flag anything you can't confirm.`}</Snippet>
    ),
    body: (
      <>
        <Section title="Recover the right slice of history">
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
      "Give each worker a separate Git worktree and one claimed issue. Agree on who owns shared files before either worker starts. Worktrees separate uncommitted edits, but two branches can still change the same contract.",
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
      "Keep Beads if you want to branch and sync task data with Dolt. Try Lific if you want agents and reviewers to work against one SQLite database through a shared server. Both can find unblocked tasks and claim work.",
    action: { label: "Try a local Lific project", href: "/docs/quickstart" },
    example: (
      <Mapping
        columns={["Beads CLI", "Lific MCP equivalent"]}
        rows={[
          ["bd ready", "List workable issues"],
          ["bd update <id> --claim", "Claim for a set duration"],
          ["bd show <id>", "Read the issue"],
          ["bd history <id> --events", "Read activity"],
        ]}
        caption="Similar operations. The filters and ownership rules differ."
      />
    ),
    body: (
      <>
        <Section title="Decide where concurrent writes go">
          <p>
            The <a href="https://github.com/gastownhall/beads/blob/main/README.md">Beads README</a> describes
            embedded Dolt for a single writer and server mode for concurrent writers. Beads supports
            Dolt remotes and an atomic claim that sets the assignee and marks work in progress.
            If your agents already use that workflow, claims alone are a poor reason to switch.
          </p>
          <p>
            With <a href="/docs/self-hosting">self-hosted Lific</a>, connect agents to the same
            instance and let reviewers use its web UI. A <a href="/docs/concepts/issues#claims">claim</a> belongs
            to a worker for a limited time. Assignment is separate: it marks work for a person.
            A shared server needs to be reachable when remote workers claim tasks.
          </p>
        </Section>
        <Section title="Try the same dependency in both">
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
            Before moving a backlog, try one handoff with a teammate. Check that they can find the
            decision and resume work using their own account. This exercise creates separate sample
            records and doesn’t transfer history between trackers.
          </p>
        </Section>
      </>
    ),
    related: ["prevent-duplicate-agent-work", "cli-issue-tracker"],
  },
} satisfies Record<string, Article>;
