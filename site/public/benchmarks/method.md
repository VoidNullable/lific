# Rerun the Lific benchmarks

There are two scripts. [weight.py](weight.py) compares Lific with other
trackers and writes [weight.json](weight.json). [run.py](run.py) tests
Lific's claims, briefings and replies and writes [results.json](results.json).

- [Compare the weight of trackers](#compare-the-weight-of-trackers)
- [Test claims and replies](#test-claims-and-replies)

## Compare the weight of trackers

You need Linux with systemd and cgroup v2, Python 3.12 or newer, Git,
Node.js, a Docker engine that you can use without sudo and about 6 GB of
free disk.
Don't run it as root. Set up the tokenizer
[as below](#test-claims-and-replies), then:

```sh
python weight.py --binary ./lific --revision <commit>
```

To measure one tracker and keep the other results, add `--only lific`
(or `pad`, `beads`, `vikunja`, `gitea`, `plane`). `--cores 8-11,24-27` keeps
the trackers and the client on those CPU threads. We used those eight on
a 16-core desktop that was doing nothing else of weight. All six
take about 80 minutes. The script removes every process, container, volume,
network, image and file it added, also when you stop it, and leaves images
you already had.

### What we install

| Tracker | Install | Database |
| --- | --- | --- |
| Lific | the release executable, `lific init` | SQLite |
| Pad | the release archive, `pad init` with its default `startup` template | SQLite |
| Beads | the release archive, `bd init` | embedded Dolt |
| Vikunja | the release archive with the web app | SQLite |
| Gitea | the `.xz` release, which is smaller than the plain one | SQLite |
| Plane | the Community release's `docker-compose.yml` and `variables.env` | PostgreSQL |

These are the smallest installs each project documents. Versions and
SHA-256 digests are in the script, and Plane's image digests are in the
results. Settings stay at their defaults except ports, URLs, secrets and
these:

- Plane allows 60 API requests a minute. We raise that limit to finish the
  work.
- Pad allows 600 API requests and 30 searches a minute. We turn its limits off
  with `PAD_DISABLE_RATE_LIMITS`, a switch it has for its own browser tests.
- Beads reports which commands run. We turn that off so that the test doesn't
  count as usage. A self-hosted Pad reports nothing.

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
   API request with a key lists issues. Five per trial, two for Plane, whose
   time covers `docker compose up -d` with images already on disk.

Beads has no server and starts a process for every command, so we import
the 1,000 issues with `bd import`, check that no process stays behind and
record zero for a server. For Lific, Pad and Beads we also run the list, show
and create commands 33 times each, drop the first three, and record the peak
memory of one more. Lific and Beads open their database directly. Pad's
commands ask its server, so they run while it is up, and its memory isn't part
of theirs.

### What the numbers mean

`download_bytes` is the file a user fetches. Lific's releases offer the bare
executable, uncompressed. For Plane it is the compressed size of all image
layers, counting a shared layer once. `installed_bytes` is the unpacked
size. Gitea also needs Git, and Plane needs Docker. We count neither.

The page shows proportional set size: the `Pss` and `SwapPss` lines of
`/proc/PID/smaps_rollup`, added up over every process of the tracker.
It includes program code and mapped database files, and splits memory that
processes share so that nothing counts twice. PostgreSQL, RabbitMQ and the
rest of Plane's containers are in its total. The Docker daemon isn't. The
chart uses `busy`, because on a machine short of memory the kernel drops
file pages from a quiet process and the later reading varies more.

`private` is what the kernel charges to the tracker's control groups as
`anon`, `shmem` and swap in `memory.stat`. It leaves out file pages. It can
be higher than the proportional size, because the kernel still charges for
some pages a process no longer maps. `file` in each run is page cache,
which the kernel can take back. The proportional size has only the part that
a process maps.

`idle_cpu_ms_per_minute` comes from `cpu.stat` of the same control groups.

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
`c04b3c29c9204a4c2b195a81d94d867dbd06cdc9`. Check
`meta` for the executable digest, MCP surface fingerprint and environment.

To test the same source once the revision is available in your clone, use a
fresh worktree with Bun and Rust installed. Run this from the repository root:

```sh
git worktree add --detach ../lific-measure c04b3c29c9204a4c2b195a81d94d867dbd06cdc9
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
`--revision c04b3c29c9204a4c2b195a81d94d867dbd06cdc9` to the runner.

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
