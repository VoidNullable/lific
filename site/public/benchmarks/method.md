# Rerun the Lific benchmarks

Download [run.py](run.py) and [results.json](results.json). Use Linux with
`/proc` mounted, Python 3.11 or newer, and a trusted local Lific executable.
The recorded build is an unreleased 4.0 snapshot at
`c04b3c29c9204a4c2b195a81d94d867dbd06cdc9`. It identifies itself as 3.1.1.
Installing the published 3.1.1 package won't reproduce this build. Check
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

Use `target/release/lific` from that worktree for the test. Local builds can
have a different digest even on the same commit. In that case pass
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

## What the numbers cover

`runs` contains three independent trials. `summary` reports medians for
token counts and resource snapshots, and totals across all claim rounds.
The catalog must match across trials. Dates in replies, process memory,
SQLite journal sizes and claim winners can vary.

### Setup and memory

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

### Tokens and output formats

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

### Resuming a session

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

### Claim contention

Four independent stdio processes use different bot accounts, API keys
and worker names against the same SQLite database. For each remaining
todo issue, four client threads meet at a barrier before sending
`update_issue(identifier=…, claim=true, worker=…)`. Scheduling can
stagger arrival. Each round requires one grant, three refusals naming
the winner and a matching unexpired database claim on an active issue.
`rounds` records each outcome. This tests contention on fresh issues,
not fairness, throughput, lease expiry or recovery after a crash.
