# Rerun the Lific benchmarks

There are two scripts. [weight.py](weight.py) compares Lific with other
trackers and writes [weight.json](weight.json). [run.py](run.py) tests
Lific's claims, briefings and replies and writes [results.json](results.json).

- [Compare the weight of trackers](#compare-the-weight-of-trackers)
- [Test claims and replies](#test-claims-and-replies)

## Compare the weight of trackers

You need Linux with systemd and cgroup v2, Python 3.12 or newer, Git,
Node.js, a Docker engine that you can use without sudo and about 12 GB of
free disk. Huly needs most of that.
Don't run it as root. Set up the tokenizer
[as below](#test-claims-and-replies), then:

```sh
python weight.py --binary ./lific --revision <commit>
```

To measure one tracker and keep the other results, add `--only lific`
(or `pad`, `beads`, `vikunja`, `gitea`, `plane`, `gitlab`, `openproject`,
`redmine`, `taiga`, `huly`). `--cores 8-11,24-27` keeps
the trackers and the client on those CPU threads. We used those eight on
a 16-core desktop. The first six take about 80 minutes and the other five
about 105. The script removes every process, container, volume, network, image
and file it added, also when you stop it, and leaves images you already had.

The one-minute load average at the start of each trial was 0.3 to 2.3 for
the first six and 7.0 to 9.1 for GitLab, OpenProject, Redmine, Taiga and Huly.
Other work can affect startup and memory use. We report memory snapshots
for all of them and ran the last five with `--untimed`, which leaves
speed and idle CPU out of the summary. The times are still in `runs`, next to
the load at the start of each trial. Don't compare them with the first six.

### What we install

| Tracker | Install | Database |
| --- | --- | --- |
| Lific | the release executable, `lific init` | SQLite |
| Pad | the release archive, `pad init` with its default `startup` template | SQLite |
| Beads | the release archive, `bd init` | embedded Dolt |
| Vikunja | the release archive with the web app | SQLite |
| Gitea | the `.xz` release, which is smaller than the plain one | SQLite |
| Plane | the Community release's `docker-compose.yml` and `variables.env` | PostgreSQL |
| GitLab | the Community Edition image, with the compose file from its [Docker guide](https://docs.gitlab.com/install/docker/installation/) | PostgreSQL, inside |
| OpenProject | the [all-in-one container](https://www.openproject.org/docs/installation-and-operations/installation/docker/), with its quick start settings | PostgreSQL, inside |
| Redmine | Docker's [official image](https://hub.docker.com/_/redmine), the smaller Alpine one, and its default trackers and statuses | SQLite |
| Taiga | [taiga-docker](https://github.com/taigaio/taiga-docker/tree/stable), `stable` branch | PostgreSQL |
| Huly | [huly-selfhost](https://github.com/hcengineering/huly-selfhost), what `setup.sh --quick` sets up | CockroachDB |

We chose documented small installations. OpenProject and
Redmine recommend a separate database server for production, and that would
add containers. Versions, commits and SHA-256 digests are in the script, and
image digests are in the results. Taiga's compose file asks for the `latest`
images, and Huly's follows a moving tag for its database and its file storage,
so the script names the versions those pointed to in December 2026. Settings
stay at their defaults except ports, URLs, secrets and these:

- Plane allows 60 API requests a minute. We raise that limit to finish the
  work.
- Pad allows 600 API requests and 30 searches a minute. We turn its limits off
  with `PAD_DISABLE_RATE_LIMITS`, a switch it has for its own browser tests.
- Beads reports which commands run. We turn that off so that the test doesn't
  count as usage. A self-hosted Pad reports nothing. We turn off the reports of
  GitLab ([Service Ping](https://docs.gitlab.com/administration/settings/usage_statistics/)
  and product usage data), Taiga (`ENABLE_TELEMETRY`), and Huly's CockroachDB and
  Redpanda too.
- GitLab limits how many issues and searches one user makes in a minute. We set
  [`issues_create_limit` and `search_rate_limit`](https://docs.gitlab.com/api/settings/)
  to 0, which is off.
- Redmine's REST API is off until an administrator turns it on, so we do.

Some servers measure the computer and take more on a larger one. This one has
32 CPU threads and 93 GB of memory, which nobody needs for a small team. So
that this doesn't count against them, they get the values for a small server:

- GitLab gets what it picks on 2 CPUs with 8 GB of memory, the least its
  [requirements](https://docs.gitlab.com/install/requirements/) allow: two Puma
  workers, [the minimum](https://docs.gitlab.com/administration/operations/puma/#worker-and-thread-sizing),
  two nginx workers, and for PostgreSQL a quarter of the memory as
  `shared_buffers` (2 GB) and half as `effective_cache_size` (4 GB). Everything
  it turns on by default stays on, including its monitoring. GitLab also
  documents a [setup for less memory](https://docs.gitlab.com/omnibus/settings/memory_constrained_envs/)
  that turns some of that off. We don't use it.
- Huly asks for [8 GB of memory](https://github.com/hcengineering/huly-selfhost#system-requirements)
  or more. Its containers get the memory limits from its own
  [Kubernetes files](https://github.com/hcengineering/huly-selfhost/tree/main/kube),
  which its compose file doesn't have, and 8 GB each where there is none. This
  matters for Redpanda, which takes about 230 MB at rest with the 512 MB limit,
  1.1 GB if it sees 8 GB, and 7 GB if it sees this whole computer.
- nginx starts a worker for every CPU. In Taiga and Huly it gets two, with the
  [switch its image has for that](https://github.com/nginx/docker-nginx/blob/master/entrypoint/30-tune-worker-processes.sh).

OpenProject runs two web workers and one background worker by default, which is
[what it recommends](https://www.openproject.org/docs/installation-and-operations/system-requirements/)
for up to 200 users. Redmine is one process. Taiga's worker counts are fixed in
its images.

Nothing signs up for a hosted service. `pad init` creates an administrator in
its own database and leaves a server running, which we stop before the
measurement and start again like the others.

### What we do

Each of the three trials starts from an empty data directory. We create an
account, a project and an API key, start the server and wait 30 seconds.

1. Read the memory. This is `rest`.
2. Leave it alone for 60 seconds and read the CPU time it used.
3. Create 1,000 issues one after another through the REST API. Then make
   2,000 reads over four connections: half open an issue, 30% list a page of
   50 and 20% search. The order is random but the same for every tracker.
   The script checks titles, page sizes and that searches find something.
4. Read the memory at once (`busy`) and after 60 quiet seconds (`after`).
5. Stop it and time new starts on the same data, from the command until an
   API request with a key lists issues. Five per trial, two for those in
   containers, whose time covers `docker compose up -d` with images already on
   disk.

The 30 seconds start when an API request with a key lists issues. Plane's
migrator has to have finished by then, and so does the configuration that
GitLab applies again at every start. In a side test, none of the last five
trackers in the table changed by more than 8% between 30 and 180 seconds.

Huly has no REST API for issues, so it stops after step 2. We make an account
and a workspace. It counts as started when its web front end answers and
its account service lists that workspace. What we didn't measure isn't in its
summary.

Beads has no server and starts a process for every command, so we import
the 1,000 issues with `bd import`, check that no process stays behind and
record zero for a server. For Lific, Pad and Beads we also run the list, show
and create commands 33 times each, drop the first three, and record the peak
memory of one more. Lific and Beads open their database directly. Pad's
commands ask its server, so they run while it is up, and its memory isn't part
of theirs.

### What the numbers mean

`download_bytes` is the file a user fetches. Lific's releases offer the bare
executable, uncompressed. For a tracker in containers it is the compressed size
of all image layers, counting a shared layer once. `installed_bytes` is the
unpacked size. Gitea also needs Git, and Plane and the five after it need
Docker. We count neither. Huly's Elasticsearch downloads a plugin at its first
start, which isn't in its size.

The page shows proportional set size: the `Pss` and `SwapPss` lines of
`/proc/PID/smaps_rollup`, added up over every process of the tracker.
It includes program code and mapped database files, and splits memory that
processes share so that nothing counts twice. PostgreSQL, RabbitMQ and the
rest of a tracker's containers are in its total. The Docker daemon isn't.
The home page uses `rest`. The bar chart on the benchmarks page uses `busy`,
immediately after the workload. On a machine short of memory the kernel can
drop file pages from a quiet process, so the later reading can vary more.

`private` is what the kernel charges to the tracker's control groups as
`anon`, `shmem` and swap in `memory.stat`. It leaves out file pages. It can
be higher than the proportional size, because the kernel still charges for
some pages a process no longer maps. `file` in each run is page cache,
which the kernel can take back. The proportional size has only the part that
a process maps.

`idle_cpu_ms_per_minute` comes from `cpu.stat` of the same control groups.

`data_bytes` is the disk space of the data directory or the named volumes after
the last stop. Most of Taiga's is space that its two RabbitMQ servers reserve
for their logs. GitLab's includes its log files.

`mcp.servers` counts each server's reply to `tools/list` with `o200k_base`,
as compact JSON. `list_tokens` is the whole list. `model_tokens` keeps only
the name, description and input schema of each tool, in the order the server
sent them. That is what a model reads once its client loads the tool. Claude
Code loads tools when it needs them, and cuts a description after 4,096
characters if it loads all of them at the start. Only `pad_item` is longer
than that. We count it in full.
Vikunja's built-in server sends nothing else, so its counts are the same.

Lific, Pad and Vikunja serve MCP themselves. For the others we use the project's
own server: beads-mcp 1.4.2, gitea-mcp 1.14.0 and plane-mcp-server 0.3.7.
We didn't count tools for GitLab, OpenProject, Redmine, Taiga or Huly.
We also count the community server for Vikunja, `@aimbitgmbh/vikunja-mcp`
1.1.0, which the [comparison page](https://lific.dev/compare) measured
before Vikunja had its own. The page shows the built-in one. Its list depends
on the API token, and ours had every permission. Linear's server needs an
account, so it isn't here. The replies are in
[weight-tools.json](weight-tools.json). `--tools-only` fetches and counts
them again without touching the other results.

`mcp.opening` is for Lific and Pad: the call each one's instructions tell an
agent to make first in a project, `get_briefing` and `pad_meta` with
`bootstrap`. We make it after step 4, for the first time in that project, and
count the text of the reply and the instructions the server sends when a client
connects. Both are in [weight-openings.json](weight-openings.json).

`create_seconds` and `read_seconds` are how long step 3 took. They depend on
the client too, so treat them as a check and not as a speed test. Every
summary has a median, minimum and maximum, and `runs` has each trial.

## Test claims and replies

Download [run.py](run.py) and [results.json](results.json). Use Linux with
`/proc` mounted, Python 3.11 or newer, and a trusted local Lific executable.
The recorded build is Lific 4.0 at
`29784fbad028e66f390947cb8e2fca1f636b8db6`. Check
`meta` for the executable digest, MCP surface fingerprint and environment.

To test the same source once the revision is available in your clone, use a
fresh worktree with Bun and Rust installed. Run this from the repository root:

```sh
git worktree add --detach ../lific-measure 29784fbad028e66f390947cb8e2fca1f636b8db6
cd ../lific-measure/web
bun install --frozen-lockfile
bun run build
cd ..
cargo build --release --locked
```

Use `target/release/lific` from that worktree for the test. Ours was built
the way releases are, with
`devenv --profile release-linux tasks run lific:release:x86_64-unknown-linux-gnu`.
Local builds can have a different digest even on the same commit. In that case pass
`--revision 29784fbad028e66f390947cb8e2fca1f636b8db6` to the runner.

Prepare the tokenizer once in a virtual environment. This step downloads
the package and vocabulary. Keep the cache directory for offline runs.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install tiktoken==0.13.0
export TIKTOKEN_CACHE_DIR="$PWD/token-cache"
python -c 'import tiktoken; tiktoken.get_encoding("o200k_base")'
```

Run on a filesystem that allows execution. The runner copies your binary
into a fresh directory under `TMPDIR` for each trial. It creates its own
home, config, SQLite database and four bot accounts there, then removes
the directory. It opens no HTTP listener and needs no model or service.

```sh
mkdir -p scratch
export TMPDIR="$PWD/scratch"
python run.py ./lific > local.json
```

For a different build, add `--revision` followed by its full 40-character
source commit before the redirection. The runner records that label and
computes the binary digest. It requires compatible commands, MCP replies
and database schema. A failed check stops the run. Use results only after
a zero exit.

### What the results cover

`runs` contains three independent trials. `summary` reports medians for
token counts and resource snapshots, and totals across all claim rounds.
The catalog must match across trials. Dates in replies, process memory,
SQLite journal sizes and claim winners can vary.

#### Setup and memory

The install step copies one existing executable. `binary_bytes` is its
uncompressed file length. Downloading, compiling and configuring an editor
are outside the test. `summary.setup.commands` lists the two commands that
initialize a login-free local instance without a service and create its
first project. Creating accounts and populating the fixture are separate.

`initialized_bytes` and `seeded_bytes` cover the config, database, WAL
and shared-memory files just after initialization and after preparing the
resume case. These are file lengths, excluding backups and filesystem
overhead. `rss_kib` reads `Rss` in `/proc/PID/smaps_rollup` for one stdio
process after the MCP handshake and again after reads, before launching
the other contenders. Resident memory includes shared mappings. Neither
snapshot measures peak usage or the cost of running a web server.

#### Tokens and output formats

The runner encodes UTF-8 text with `o200k_base`. It serializes the complete
`tools/list` tools array as compact JSON in returned key order, including
annotations and schemas. Each tool also has its own standalone count;
adding these counts misses array punctuation and token boundaries.

MCP reply counts cover `content` text only. They exclude `structuredContent`,
protocol envelopes, initialization instructions and input arguments.
Clients may send a model different fields or load only some definitions.
These counts do not predict billing or elapsed time.

`pairs` compares CLI `--json` stdout including whitespace, the same parsed
JSON serialized compactly, and MCP text for the same reads:

| Key | CLI | MCP |
| --- | --- | --- |
| todo | `issue list -p LAB -s todo` | `list_issues(project="LAB", status="todo")` |
| issue | `issue get LAB-2` | `get_issue(identifier="LAB-2", include_comments="none")` |
| page | `page get LAB-DOC-2` | `get_page(identifier="LAB-DOC-2")` |

The runner checks the 11 issue IDs and titles, plus the requested issue
and page bodies. Fields differ: the CLI includes descriptions in list
rows where MCP gives a summary. `missing` counts a separate failed
`get_issue` lookup for LAB-999.

#### Resuming a session

One bot opens a briefing on 11 checkout issues and three pages, including
an empty conventions page. After it disconnects, the CLI creates a
twelfth issue, moves LAB-1 to active and comments on it. The same bot
opens a new process and calls `get_briefing(project="LAB", since="last")`.
The runner checks the change counts. `initial` records the earlier call
separately.

`full_tokens` sums 12 individual `get_issue` replies with all comments
and three `get_page` replies using known IDs. It excludes discovery.
The briefing summarizes changes and current work. It cannot replace the
full text when a task depends on a specific detail.

#### Claim contention

Four independent stdio processes use different bot accounts, API keys
and worker names against the same SQLite database. For each remaining
todo issue, four client threads meet at a barrier before sending
`update_issue(identifier=…, claim=true, worker=…)`. Scheduling can
stagger arrival. Each round requires one grant, three refusals naming
the winner and a matching unexpired database claim on an active issue.
`rounds` records each outcome. This tests contention on fresh issues,
not fairness, throughput, lease expiry or recovery after a crash.
