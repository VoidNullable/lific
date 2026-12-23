<p align="center">
  <a href="https://lific.dev">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-logo-dark.png">
      <img src="docs/assets/readme-logo-light.png" width="188" alt="Lific">
    </picture>
  </a>
</p>

<p align="center">
  <strong>A local-first issue tracker for you and your coding agents.</strong><br>
  A worker can claim an issue before editing. A fresh session can read what changed in one MCP call.
</p>

<p align="center">
  <a href="#run-it-locally">Install</a> &nbsp;·&nbsp;
  <a href="#try-it-with-two-agents">Demo</a> &nbsp;·&nbsp;
  <a href="https://lific.dev/docs">Docs</a> &nbsp;·&nbsp;
  <a href="https://github.com/VoidNullable/lific/releases">Releases</a> &nbsp;·&nbsp;
  <a href="https://discord.gg/uWvaFC4f7D">Discord</a>
</p>

<a href="docs/assets/readme-board.webp">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/assets/readme-cards-mobile.webp">
    <img src="docs/assets/readme-cards.webp" alt="Three cards from the Lific board: APP-44 waits for approval, APP-43 is active and APP-42 is done. Open the full board screenshot.">
  </picture>
</a>

`APP-44` is in **Todo**, but the retry limits still need approval. The reviewer can [answer from a phone](https://lific.dev/guides/mobile-issue-tracker) in the browser or add Lific to the home screen. One Inbox covers all their projects. Each project has its own Kanban board.

## Coordinate parallel coding agents

Claude Code and Codex can [share one task queue across Git worktrees](https://lific.dev/guides/parallel-agents-git-worktrees). Lific stores issues in SQLite outside the checkout. There are no task files to commit.

| When | What to do |
| --- | --- |
| Two workers pick the same unblocked ticket | [Claim it by ID](https://lific.dev/guides/prevent-duplicate-agent-work). The claim is atomic. One worker gets it and the other gets a conflict. |
| A worker crashes | [Find the unfinished issue in Active](https://lific.dev/guides/expired-task-claims). The lease expires after 15 minutes by default, without a cleanup job. |
| A new session needs the last test result | [Read the issue’s verification comments](https://lific.dev/guides/coding-agent-project-memory#test-evidence). They hold the evidence the previous agent recorded on closure. |
| A release needs human approval | [Put a wait on the reviewer](https://lific.dev/guides/human-approval-for-ai-agents). That removes the issue from the ready queue. Enforce permission to deploy separately. |

### Coming from Beads

Beads can pick and reserve the next ready task in one command, `bd ready --claim`. Lific lists ready work first, then claims a specific issue by ID. Its built-in web UI lets you review work across repositories from one Inbox.

[Compare Beads and Lific](https://lific.dev/guides/beads-alternative) or [try moving two linked issues by hand](https://lific.dev/guides/migrate-from-beads) before switching a project.

## Run it locally

The web app, CLI, REST API and [Model Context Protocol (MCP) server](https://lific.dev/docs/mcp) ship in one binary. SQLite runs inside it. Docker is optional.

[Download Lific](https://github.com/VoidNullable/lific/releases/latest) for Linux, macOS or Windows, or use one of these commands:

| Install with | Command |
| --- | --- |
| Homebrew | `brew install voidnullable/tap/lific` |
| WinGet | `winget install VoidNullable.lific` |
| [Cargo](https://crates.io/crates/lific) | `cargo install lific` |

For a new instance, run `lific init`. It creates your administrator account and normally installs a background service that starts the web app at [127.0.0.1:3456](http://127.0.0.1:3456). Choose passwords if anyone else can reach that port. Joining a team that already runs Lific? Skip initialization and [connect to its server](https://lific.dev/docs/agent-setup#shared-server).

For a local demo, check your username with `lific user list`. Replace `ada` with that name and `codex` with your client. Preview the change first:

```sh
lific connect --stdio --client codex --user ada --skip-agents --dry-run
```

Check the target database and client file. Remove `--dry-run` to write the entry and create or rotate the tool's key. Restart that client and [verify its account](https://lific.dev/docs/agent-setup#check-the-account-and-project). `--skip-agents` leaves repository instructions alone.

**Local stdio in v4:** choose Claude Code, Codex or OpenCode on a trusted machine. Use authenticated HTTP for the other clients. Existing 3.1.1 configurations may still run with operator privileges. [Check them before upgrading](https://lific.dev/docs/agent-setup#upgrading-from-311).

<details>
<summary>Supported clients and connection options</summary>

`lific connect` supports Claude Code, Claude Desktop, Codex, Crush, Cursor, Gemini CLI, Goose, OpenCode, VS Code, Windsurf and Zed.

Local stdio runs `lific mcp` directly, even when the web server is stopped. The three supported adapters pass a per-client key in `LIFIC_TOKEN`. A bare `lific mcp` with no key still runs as the local operator. Keep the database file out of reach of agents that need restricted access.

For a shared server, use [HTTP with an API key or OAuth](https://lific.dev/docs/connect). A [local proxy](https://lific.dev/docs/repository-bindings#use-a-remote-server) can also tell a remote server which project your Git checkout belongs to.

</details>

<details>
<summary>Background service, Linux Homebrew upgrades and troubleshooting</summary>

`lific service status` checks the background service. Without a service manager, use `lific init --no-service` and keep `lific start` running in a terminal.

On Linux, if you use the service with Homebrew, run `lific service install` after `brew upgrade lific` (with the same `--config` if you used one). This points the service at the new binary.

`lific doctor` checks your configuration and database and can probe the HTTP endpoint. It cannot verify the local client's identity. See the [quickstart](https://lific.dev/docs/quickstart) and [installation guide](https://lific.dev/docs/installation).

</details>

## Try it with two agents

Create a project with two issues:

```sh
lific project create --name "Offline sync" --identifier SYNC
lific issue create --project SYNC --title "Retry failed uploads"
lific issue create --project SYNC --title "Show sync status"
```

Ask the first agent:

> Claim SYNC-1 in Lific for 15 minutes. Leave it open and tell me when the claim expires.

Once it has the claim, open a second agent in another terminal. Give it a [separate worker identity](https://lific.dev/docs/parallel-agents#check-that-workers-are-separate). Two tabs sharing one connection can renew the same claim.

> Call Lific’s `list_issues` with `project="SYNC"` and `workable=true`. What can I start?

**Only `SYNC-2` comes back.** Both issues are still on the board. If the first agent disappears, `SYNC-1` becomes available again when its [claim](https://lific.dev/docs/concepts/issues#claims) expires.

If both agents read the queue before either claims, both can see the same issue. Have each one claim it and wait for success before editing. See [the four-worker test and raw results](https://lific.dev/benchmarks#claims).

## Agent skill

The [Lific skill](skills/lific/SKILL.md) gives an agent instructions for choosing unblocked work, recording decisions and handing off a change with its test results. It uses your existing connection. Review the file, then install it in a client that supports [Agent Skills](https://agentskills.io/) or use the [skills CLI](https://skills.sh/docs/cli):

```sh
npx skills add VoidNullable/lific --skill lific
```

Try asking: “Use the Lific skill to find one unblocked issue in SYNC. Check for duplicate work and claim it before starting.”

An agent can also read just the [setup instructions in Markdown](https://lific.dev/docs/agent-setup.md) or choose a task from the [documentation index](https://lific.dev/llms.txt).

## Pick up in a fresh chat

Ask your agent to call `get_briefing(project="SYNC", since="last")`. The briefing shows which issues need a person and the next step in each active plan. Repeat the call in a new chat with the same agent to see what changed since its last briefing.

When OpenCode closed `APP-42` on the board above, Lific checked off the linked [plan step](https://lific.dev/docs/concepts/plans). OpenCode included its test results as `evidence`, so Lific saved them in a verification comment on the issue.

<p align="center">
  <img src="docs/assets/readme-activity.webp" width="650" alt="APP-42 activity: OpenCode moved the issue to Done over MCP, completing a plan step. Its verification comment reports 412 tests passed and none failed.">
</p>

Put project rules on the [Conventions page](https://lific.dev/docs/concepts/pages#conventions-page) to include them at the top of each briefing. Run [`lific bind SYNC`](https://lific.dev/docs/repository-bindings) in a Git checkout so agents that start `lific mcp` there can infer the project.

<details>
<summary>All 34 MCP tools</summary>

| Task | Tools |
| --- | --- |
| Catch up | `get_briefing` · `get_activity` · `search` |
| Work on issues | `list_issues` · `get_issue` · `get_board` · `create_issue` · `update_issue` · `move_issue` · `bulk_update` |
| Set dependencies and waits | `link_issues` · `unlink_issues` |
| Follow a plan | `create_plan` · `get_plan` · `edit_plan_step` · `update_plan_step` |
| Track features and milestones (optional) | `get_feature` · `manage_feature` · `get_milestone` · `manage_milestone` |
| Write pages | `get_page` · `create_page` · `update_page` |
| Discuss work | `add_comment` · `list_comments` · `edit_comment` · `delete_comment` |
| Attach files | `upload_attachment` · `get_attachment` · `list_attachments` |
| Manage the project | `list_resources` · `manage_resource` · `delete` · `export` |

Use `old_string` and `new_string` on `update_issue`, `update_page` or `edit_comment` to change just the matching text. Replacing the whole body requires `overwrite=true` and the record's current `expected_seq`.

The 34 `tools/list` definitions take 7,673 tokens as compact JSON with tiktoken’s `o200k_base` encoding. Clients that load tools on demand can start with less.

[Parameters and examples](https://lific.dev/docs/mcp/tools) · [Agent guide](https://lific.dev/docs/mcp/agents)

</details>

## Hosting and backups

You can [run Lific on a shared server](https://lific.dev/docs/self-hosting) or [build the Docker image](https://lific.dev/docs/self-hosting#containers). Each instance owns its database. Instances don’t sync with one another.

Projects start private. [Publishing a project](https://lific.dev/docs/public-projects) lets anyone read it, including its plans and edit history. Changes still require a project role.

By default Lific keeps 24 hourly backups. Run [`lific dump`](https://lific.dev/docs/self-hosting#manual-backup-and-restore) for a snapshot of the database, attachments and archived projects while the server runs. Keep a separate copy of `lific.toml`.

[Configuration](https://lific.dev/docs/configuration) · [Upgrading](https://lific.dev/docs/upgrading) · [CLI](https://lific.dev/docs/cli) · [REST API](https://lific.dev/docs/rest-api)

## Contributing

Ask a question in [Discord](https://discord.gg/uWvaFC4f7D) or [report a bug](https://github.com/VoidNullable/lific/issues). For larger changes, open an issue first. [CONTRIBUTING.md](CONTRIBUTING.md) covers building from source and running the tests.

[Apache-2.0](LICENSE) · [Changelog](CHANGELOG.md) · [Browse Lific’s MCP tools on Glama](https://glama.ai/mcp/servers/VoidNullable/lific) · [MCP Registry](https://registry.modelcontextprotocol.io): `mcp-name: io.github.VoidNullable/lific`
