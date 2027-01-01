<p align="center">
  <a href="https://lific.dev">
    <picture>
      <source media="(max-width: 600px)" srcset="docs/assets/readme-hero-phone.png">
      <img src="docs/assets/readme-hero.png" alt="Lific, an issue tracker for you and your prolific agents. The Home page lists three issues that need you, three that agents can take, and one that OpenCode holds for another hour.">
    </picture>
  </a>
</p>

<p align="center">
  <a href="#install">Install</a> &nbsp;·&nbsp;
  <a href="#try-it-with-two-agents">Try it</a> &nbsp;·&nbsp;
  <a href="https://lific.dev/docs">Docs</a> &nbsp;·&nbsp;
  <a href="https://github.com/VoidNullable/lific/releases">Releases</a> &nbsp;·&nbsp;
  <a href="https://discord.gg/uWvaFC4f7D">Discord</a>
</p>

Lific is a local-first issue tracker that your coding agents use over [MCP](https://lific.dev/docs/mcp) and you use in the browser. An agent claims an issue before it starts, and only one can hold it. If that agent crashes, the claim runs out and another can take over. A fresh chat reads one briefing and carries on from there.

You get a Kanban board for each project and one Inbox for everything that needs you, on your phone too. It's one binary of about 25 MB with SQLite inside, and its server [idles at under 20 MB of memory](https://lific.dev/benchmarks). You don't need Docker or a database server.

## Install

| Install with | Command |
| --- | --- |
| Homebrew | `brew install voidnullable/tap/lific` |
| WinGet | `winget install VoidNullable.lific` |
| [Cargo](https://crates.io/crates/lific) | `cargo install lific` |

Or [download it](https://github.com/VoidNullable/lific/releases/latest) for Linux, macOS or Windows. Then set it up and connect your coding tools:

```sh
lific init
lific connect
```

`lific init` creates your account and starts the web app at [127.0.0.1:3456](http://127.0.0.1:3456). Choose **Passwords** if anyone else can reach that port.

`lific connect` finds your coding tools and gives each its own key. Accept the defaults, then restart the tools. If it leaves one out, it prints the command that connects it.

Does your team already run Lific? Skip `init` and [connect to its server](https://lific.dev/docs/agent-setup#shared-server).

<details>
<summary>Supported tools and what a connection can do</summary>

`lific connect` sets up Claude Code, Claude Desktop, Codex, Crush, Cursor, Gemini CLI, Goose, OpenCode, VS Code, Windsurf and Zed. Add `--dry-run` to see what it would write.

With **Local stdio**, the tool starts `lific mcp` itself, so the web app doesn't have to run. Lific sets this up for Claude Code, Codex and OpenCode, where it can pass along the key that says which agent is calling. The others connect to the running server over HTTP with [a key or OAuth](https://lific.dev/docs/connect).

An agent that can open the database file can act as you. Keep the file out of reach of agents you want to limit, and [check what their accounts can do](https://lific.dev/docs/agent-setup#check-the-account-and-project).

</details>

<details>
<summary>Background service, upgrades and troubleshooting</summary>

`lific service status` checks the background service. Without a service manager, use `lific init --no-service` and keep `lific start` running in a terminal.

After `brew upgrade lific` on Linux, run `lific service install` (with the same `--config` if you used one) so the service uses the new binary.

Upgrading from 3.1.1? [Check for agents that were connected without a key](https://lific.dev/docs/agent-setup#upgrading-from-311).

`lific doctor` checks your configuration, database and server. See also the [quickstart](https://lific.dev/docs/quickstart) and [installation guide](https://lific.dev/docs/installation).

</details>

## Try it with two agents

Ask an agent:

> In Lific, create a project called Offline sync (SYNC) with two issues ready to start: "Retry failed uploads" and "Show sync status". Then claim SYNC-1 for 15 minutes.

Once it has the claim, ask another one in a second terminal:

> What can I start in SYNC? Check Lific.

**It should offer only `SYNC-2`.** Lific's list of ready work leaves out anything that's claimed, blocked or waiting for a person. If the agent tries to claim `SYNC-1` anyway, it gets this:

```text
Conflict: SYNC-1 is claimed by
@claude-code-ada (worker p-f87e9d11)
until 2026-12-23 18:49 UTC. Pick another
issue, or wait for the claim to end.
```

[Claims are atomic](https://lific.dev/guides/prevent-duplicate-agent-work). We had four sessions go for the same issue at once, 33 times over, and [one got it every time](https://lific.dev/benchmarks#claims).

Close the first terminal, and `SYNC-1` is free again when its 15 minutes are up. That's also the default, and no cleanup job has to run. Here's [how to pick up after a crash](https://lific.dev/guides/expired-task-claims).

Issues live outside your checkout, so Claude Code in one [Git worktree](https://lific.dev/guides/parallel-agents-git-worktrees) and Codex in another share the same queue.

## Pick up in a fresh chat

A new chat doesn't know what the last one did. `get_briefing(project="SYNC", since="last")` tells it [what changed since then](https://lific.dev/guides/coding-agent-project-memory), the next step in each plan and what's waiting for a person.

When an agent closes an issue, it can leave [its test results](https://lific.dev/guides/coding-agent-project-memory#test-evidence) in a comment for whoever comes next. When it needs your approval, the issue [waits in your Inbox](https://lific.dev/guides/human-approval-for-ai-agents) and stays out of the agents' queue until you answer. You can do that [from your phone](https://lific.dev/guides/mobile-issue-tracker).

To make your agents work this way without being told:

- Add the [Lific skill](skills/lific/SKILL.md): `npx skills add VoidNullable/lific --skill lific`
- Run [`lific bind SYNC`](https://lific.dev/docs/repository-bindings) in a checkout, so agents there know which project it belongs to.
- Write your rules on the project's [Conventions page](https://lific.dev/docs/concepts/pages#conventions-page). Every briefing starts with them.

<details>
<summary>All 35 MCP tools</summary>

| Task | Tools |
| --- | --- |
| Catch up | `get_briefing` · `get_activity` · `search` |
| Work on issues | `list_issues` · `get_issue` · `get_board` · `create_issue` · `update_issue` · `move_issue` · `bulk_update` |
| Set dependencies and waits | `link_issues` · `unlink_issues` |
| Follow a plan | `create_plan` · `get_plan` · `edit_plan_step` · `update_plan_step` |
| Track features and milestones (optional) | `get_feature` · `manage_feature` · `get_milestone` · `manage_milestone` |
| Write pages | `get_page` · `create_page` · `update_page` |
| Discuss work | `add_comment` · `list_comments` · `edit_comment` · `delete_comment` |
| Attach files | `upload_attachment` · `get_attachment` · `list_attachments` · `upload_icon` |
| Manage the project | `list_resources` · `manage_resource` · `delete` · `export` |

A model reads their names, descriptions and input schemas in about 5,700 tokens, counted with tiktoken's `o200k_base` encoding. Clients that load tools on demand start with less.

[Parameters and examples](https://lific.dev/docs/mcp/tools) · [Agent guide](https://lific.dev/docs/mcp/agents) · [Setup instructions for agents](https://lific.dev/docs/agent-setup.md) · [Documentation index](https://lific.dev/llms.txt)

</details>

## Agree on what done means

Give a milestone the checks it has to pass, such as "replay each refund 100 times and find one credit". Closing every issue isn't enough to complete it.

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/assets/readme-milestone-phone.png">
    <img src="docs/assets/readme-milestone.png" alt="Milestones stay open until their checks pass. This one says Not ready to complete: all 5 issues are closed, but check C1 failed.">
  </picture>
</p>

An agent that tries gets the same answer: `PAY-MS-1 stays open until every required check passes`. [Features and milestones](https://lific.dev/docs/concepts/features-and-milestones) are optional, and a project works the same without them.

## Bring your issues

`lific import` reads GitHub, Linear, Jira and [Beads](https://lific.dev/guides/migrate-from-beads). Run it again later to add new issues. The ones you already have stay as they are.

Coming from Beads? `bd ready --claim` finds and claims the next task in one step, where Lific takes two. In return you get a web app with one Inbox for all your projects. [Here's more on the two](https://lific.dev/guides/beads-alternative), and [a comparison with Vikunja, Gitea, Plane and Linear](https://lific.dev/compare).

## Hosting and backups

Run Lific on your own machine, on [a shared server](https://lific.dev/docs/self-hosting) or [in Docker](https://lific.dev/docs/self-hosting#containers). Projects are private until you [publish one](https://lific.dev/docs/public-projects), which lets anyone read it, including its plans and edit history. Separate instances don't sync with each other.

By default, Lific backs up every hour and keeps the last 24. [`lific dump`](https://lific.dev/docs/self-hosting#manual-backup-and-restore) saves the database, attachments and archived projects while the server runs. Keep a copy of `lific.toml` with it.

[Configuration](https://lific.dev/docs/configuration) · [Upgrading](https://lific.dev/docs/upgrading) · [CLI](https://lific.dev/docs/cli) · [REST API](https://lific.dev/docs/rest-api)

## Contributing

Ask a question in [Discord](https://discord.gg/uWvaFC4f7D) or [report a bug](https://github.com/VoidNullable/lific/issues). For larger changes, open an issue first. [CONTRIBUTING.md](CONTRIBUTING.md) covers building from source and running the tests.

[Apache-2.0](LICENSE) · [Changelog](CHANGELOG.md) · [Browse Lific's MCP tools on Glama](https://glama.ai/mcp/servers/VoidNullable/lific) · [MCP Registry](https://registry.modelcontextprotocol.io): `mcp-name: io.github.VoidNullable/lific`
