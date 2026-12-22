// The directory, search previews and static routes use the same titles and URLs.
export const guides = {
  "free-issue-tracker": {
    topic: "Running Lific",
    title: "Free issue tracker with unlimited projects and issues",
    description:
      "Run Lific on your own machine. Give each project a private board, invite teammates and keep your full issue history without paying per seat.",
  },
  "cli-issue-tracker": {
    topic: "Running Lific",
    title: "A CLI issue tracker that works without MCP",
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
      "Try one Linear team in Lific. Check how custom statuses map to the board and compare Linear’s hosted MCP server with a local SQLite setup.",
  },
  "track-multiple-ai-coding-projects": {
    topic: "Working with agents",
    title: "How to keep track of multiple AI coding projects",
    description:
      "Bind each Git repository to a Lific project. See which agent has the next fix and which decisions across your projects are waiting on you.",
  },
  "mcp-issue-tracker": {
    topic: "Working with agents",
    title: "An MCP issue tracker for long threads",
    description:
      "One Lific issue, 100 comments. The full MCP reply took 4,131 tokens and the default took 163. See the test and how to fetch only the latest decisions.",
  },
  "claude-code-codex-handoff": {
    topic: "Working with agents",
    title: "Hand off a Claude Code change to Codex for review",
    description:
      "Use one Lific issue to give Codex a commit to review. Copy the prompts for both sessions and keep the review findings next to the fix.",
  },
  "kanban-for-ai-agents": {
    topic: "Working with agents",
    title: "A Kanban board for AI coding agents",
    description:
      "Have an agent file refactoring ideas in Backlog. Move the ones you approve to Todo and use a claim to keep two workers off the same issue.",
  },
};

export type GuideSlug = keyof typeof guides;
export const guideSlugs = Object.keys(guides) as GuideSlug[];
export const guidePath = (slug: GuideSlug) => `/guides/${slug}`;
