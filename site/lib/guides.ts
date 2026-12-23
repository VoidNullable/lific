// Keep task discovery in the same order in HTML, structured data and Markdown.
export const guideTopics = [
  "Parallel coding agents",
  "Session handoffs",
  "Running Lific",
  "Switching trackers",
] as const;

export const guides = {
  "free-issue-tracker": {
    topic: "Running Lific",
    title: "Free issue tracker with unlimited projects and issues",
    description:
      "Run a free, open source issue tracker without Docker. Lific includes a web UI, CLI and MCP server in a single binary with SQLite.",
  },
  "cli-issue-tracker": {
    topic: "Running Lific",
    title: "A local issue tracker with a CLI and web UI",
    description:
      "File a bug from the terminal and query the next unblocked task. Lific reads SQLite locally or talks to your server over HTTPS.",
  },
  "mobile-issue-tracker": {
    topic: "Running Lific",
    title: "A self-hosted issue tracker on your phone",
    description:
      "Add Lific to your home screen. Use the Waiting tab to answer a coding agent’s question, or attach a photo to a bug report while you have it open.",
  },
  "plane-alternative": {
    topic: "Switching trackers",
    title: "A lightweight Plane alternative without Docker or Postgres",
    description:
      "Compare Plane’s self-hosted stack with Lific’s single executable. See what runs on your server, what to back up and which workflows suit Plane.",
  },
  "github-issues-alternative": {
    topic: "Switching trackers",
    title: "A private, self-hosted alternative to GitHub Issues",
    description:
      "Keep pull requests on GitHub and move private planning to Lific. Preview an import of open issues and see what happens to labels and comments.",
  },
  "linear-alternative": {
    topic: "Switching trackers",
    title: "A self-hosted Linear alternative for coding agents",
    description:
      "Try a self-hosted Linear alternative with MCP. Preview a team import and use Lific’s Inbox to see when an agent needs human approval.",
  },
  "beads-alternative": {
    topic: "Switching trackers",
    title: "Beads vs Lific for parallel coding agents",
    description:
      "Compare atomic claims, lease expiry and crash recovery. See when a Beads web UI is enough and when to share a Lific backlog across repositories.",
  },
  "migrate-from-beads": {
    topic: "Switching trackers",
    title: "Moving issues from Beads to Lific",
    description:
      "Try a manual migration with two linked Beads issues. Keep the original IDs as references, recreate the dependency and check which task an agent can start.",
  },
  "track-multiple-ai-coding-projects": {
    topic: "Running Lific",
    title: "How to keep track of multiple AI coding projects",
    description:
      "Bind each Git repository to a Lific project. See which agent has the next fix and which decisions across your projects are waiting on you.",
  },
  "mcp-issue-tracker": {
    topic: "Session handoffs",
    title: "An MCP issue tracker for long threads",
    description:
      "One Lific issue, 100 comments. The full MCP reply took 4,131 tokens and the default took 163. See the test and how to fetch only the latest decisions.",
  },
  "claude-code-codex-handoff": {
    topic: "Session handoffs",
    title: "Hand off a Claude Code change to Codex for review",
    description:
      "Use one Lific issue to give Codex a commit to review. Copy the prompts for both sessions and keep the review findings next to the fix.",
  },
  "kanban-for-ai-agents": {
    topic: "Running Lific",
    title: "A self-hosted Kanban board with a built-in MCP server",
    description:
      "Lific ships a browser board and MCP server in one binary with SQLite. Give Claude Code a queue of approved tasks and watch the cards move.",
  },
  "prevent-duplicate-agent-work": {
    topic: "Parallel coding agents",
    title: "Atomic task claims for parallel coding agents",
    description:
      "Prevent duplicate work when two agents pick the same ticket. List unblocked issues, claim one by ID and check the result of a four-worker race.",
  },
  "expired-task-claims": {
    topic: "Parallel coding agents",
    title: "Task lease expiry after a coding agent crashes",
    description:
      "A Lific claim expires after 15 minutes by default. Find unfinished tasks in Active and reclaim one without a cleanup job or manual release.",
  },
  "coding-agent-project-memory": {
    topic: "Session handoffs",
    title: "Persistent project memory for Claude Code and Codex",
    description:
      "Keep decisions and test evidence with the issue. Give a fresh Claude Code or Codex session access to the rules and results from earlier work.",
  },
  "resume-after-context-compaction": {
    topic: "Session handoffs",
    title: "Resume a coding session after context compaction",
    description:
      "See what changed since the last session with one MCP briefing. Check the agent’s handoff against your worktree before editing again.",
  },
  "parallel-agents-git-worktrees": {
    topic: "Parallel coding agents",
    title: "Share a task queue across Git worktrees",
    description:
      "Use Claude Code and Codex in separate worktrees with a shared Lific backlog. Keep dependencies and task ownership visible across branches.",
  },
  "audit-ai-coding-agents": {
    topic: "Session handoffs",
    title: "How to audit a coding agent’s work",
    description:
      "Trace a closed issue to the agent account that changed it. Check the owner and compare the agent’s test report with CI for the same commit.",
  },
  "human-approval-for-ai-agents": {
    topic: "Parallel coding agents",
    title: "Human approval for AI coding agents",
    description:
      "Keep a release out of the agent queue until a reviewer answers. Record the decision in Lific and enforce deployment permissions separately.",
  },
} satisfies Record<string, {
  topic: (typeof guideTopics)[number];
  title: string;
  description: string;
}>;

export type GuideSlug = keyof typeof guides;
export const guideSlugs = (Object.keys(guides) as GuideSlug[]).sort(
  (a, b) => guideTopics.indexOf(guides[a].topic) - guideTopics.indexOf(guides[b].topic),
);
export const guidePath = (slug: GuideSlug) => `/guides/${slug}`;
export const topicId = (topic: (typeof guideTopics)[number]) => topic.toLowerCase().replaceAll(" ", "-");
