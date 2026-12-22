"""Run on Linux with Python 3.11+ and cached tiktoken o200k_base. See method.md."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import secrets
import select
import shutil
import sqlite3
from statistics import median
import subprocess
import tempfile
from threading import Barrier

import tiktoken


BUILD = "c04b3c29c9204a4c2b195a81d94d867dbd06cdc9"
SHA = "c2bf51459d1296c3983b2381cf074adbad09c89beaf14229232e1db27998417a"
PROTOCOL = "2025-06-18"
VOCAB = "fb374d419588a4632f3f557e76b4b70aebbca790"
VOCAB_SHA = "446a9538cb6c348e3516120d7c08b09f57c36495e2acfffe59a5bf8b0cfb1a2d"
INIT = "init --here --no-service --name owner --auth-mode login-free"
PROJECT = "project create -i LAB -n Checkout"
WORKERS = ["agent1", "agent2", "agent3", "agent4"]
TOPICS = ["expired card", "invalid coupon", "duplicate payment", "missing postcode",
          "rejected refund", "empty cart", "shipping timeout", "stale price",
          "currency mismatch", "invalid tax code", "sold out item", "lost receipt"]
COMMENT = "Reproduced in the sandbox with two browser tabs."
TASKS = {
    "todo": ("issue list -p LAB -s todo", "list_issues", dict(project="LAB", status="todo")),
    "issue": ("issue get LAB-2", "get_issue", dict(identifier="LAB-2", include_comments="none")),
    "page": ("page get LAB-DOC-2", "get_page", dict(identifier="LAB-DOC-2")),
}


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def count(text):
    return {"tokens": len(encoding.encode_ordinary(text)), "bytes": len(text.encode())}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def storage(root):
    return {name: (root / name).stat().st_size for name in
            ["lific.toml", "lific.db", "lific.db-wal", "lific.db-shm"] if (root / name).exists()}


class Client:
    def __init__(self, proc):
        self.proc = proc
        self.seq = 0
        info = self.rpc("initialize", dict(protocolVersion=PROTOCOL, capabilities={},
                        clientInfo=dict(name="fixture", version="1")))
        assert info["protocolVersion"] == PROTOCOL
        self.version = info["serverInfo"]["version"]
        self.surface = info["capabilities"]["experimental"]["dev.lific/toolSurface"]
        self.send(dict(method="notifications/initialized"))

    def send(self, message):
        self.proc.stdin.write((compact({"jsonrpc": "2.0", **message}) + "\n").encode())
        self.proc.stdin.flush()

    def rpc(self, method, params):
        self.seq += 1
        self.send(dict(id=self.seq, method=method, params=params))
        while True:
            if not select.select([self.proc.stdout], [], [], 30)[0]:
                raise TimeoutError(method)
            reply = json.loads(self.proc.stdout.readline())
            if "id" in reply:
                assert reply["id"] == self.seq and "result" in reply, method
                return reply["result"]

    def call(self, name, allow_error=False, **kwargs):
        result = self.rpc("tools/call", dict(name=name, arguments=kwargs))
        text = "".join(part["text"] for part in result["content"])
        if not allow_error:
            assert not result.get("isError") and text and not text.startswith("Error:"), name
        return text

    def rss(self):
        status = Path(f"/proc/{self.proc.pid}/smaps_rollup").read_text()
        return int(re.search(r"^Rss:\s+(\d+) kB", status, re.M)[1])


@contextmanager
def worker(binary, root, env, key):
    with subprocess.Popen([binary, "mcp"], cwd=root, env={**env, "LIFIC_TOKEN": key},
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL) as proc:
        try:
            yield Client(proc)
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
            assert proc.returncode == 0


def race(clients, root, issues):
    rounds = []
    with ThreadPoolExecutor(len(clients)) as pool:
        for issue in issues:
            gate = Barrier(len(clients), timeout=10)

            def attempt(name):
                gate.wait()
                return clients[name].call("update_issue", allow_error=True,
                                          identifier=issue["identifier"], claim=True, worker=name)

            replies = dict(zip(clients, pool.map(attempt, clients)))
            winners = [name for name, text in replies.items() if "Claim held until" in text]
            assert len(winners) == 1, "expected exactly one successful claim"
            winner = winners[0]
            for name, text in replies.items():
                if name != winner:
                    assert f"is claimed by @{winner} (worker {winner})" in text, "unexpected refusal"
            db = sqlite3.connect(f"{(root / 'lific.db').as_uri()}?mode=ro", uri=True)
            try:
                rows = db.execute("""SELECT u.username, c.worker, i.status FROM issue_claims c
                    JOIN users u ON u.id=c.user_id JOIN issues i ON i.id=c.issue_id
                    WHERE c.issue_id=? AND c.expires_at > datetime('now')""", (issue["id"],)).fetchall()
                assert rows == [(winner, winner, "active")]
            finally:
                db.close()
            rounds.append(dict(issue=issue["identifier"], winner=winner,
                               refused=[n for n in clients if n != winner], stored=rows[0][0]))
    return rounds


def trial(root, source):
    binary = root / "lific"
    shutil.copy(source, binary)
    assert digest(binary) == digest(source)
    env = dict(HOME=str(root), TMPDIR=str(root), PATH=os.defpath, LANG="C.UTF-8")

    def cli(*args):
        result = subprocess.run([binary, *args], cwd=root, env=env, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=30)
        if result.returncode:
            raise RuntimeError(f"{args[0]} exited {result.returncode}")
        return result.stdout.decode()

    version = cli("--version").strip()
    cli(*INIT.split())
    initialized = storage(root)
    cli(*PROJECT.split())
    keys = {}
    for name in WORKERS:
        cli("user", "create", "-u", name, "-e", name + "@example.invalid",
            "--bot", "--admin", "-p", secrets.token_hex(20))
        keys[name] = json.loads(cli("key", "create", "-n", name, "-u", name, "--json"))["key"]
    assert len(set(keys.values())) == len(keys)

    def create(topic):
        body = (f"Use the checkout sandbox to trigger this case: {topic}. "
                "Keep the cart intact and show the customer how to retry. "
                "Check that the receipt log contains only one charge.")
        return json.loads(cli("issue", "create", "-p", "LAB", "-s", "todo",
                              "-t", "Handle " + topic, "-d", body))

    issues = [create(topic) for topic in TOPICS[:-1]]
    for title, body in [("Payment tests", "Use sandbox cards only. Compare the receipt and ledger IDs."),
                        ("Refunds", "Check the original order before issuing a partial refund.")]:
        cli("page", "create", "-p", "LAB", "-t", title, "-c", body)
    pages = [json.loads(cli("page", "get", f"LAB-DOC-{i}")) for i in range(1, 4)]
    with worker(binary, root, env, keys[WORKERS[0]]) as first:
        initial = first.call("get_briefing", project="LAB", since="last")
        assert "No earlier briefing" in initial
    issues.append(create(TOPICS[-1]))
    cli("issue", "update", "LAB-1", "-s", "active")
    cli("comment", "add", "LAB-1", "-c", COMMENT)
    seeded = storage(root)
    with ExitStack() as stack:
        def start(name):
            return stack.enter_context(worker(binary, root, env, keys[name]))

        client = start(WORKERS[0])
        assert version == "lific " + client.version
        rss = {"initialized": client.rss()}
        listing = client.rpc("tools/list", {})
        assert not listing.get("nextCursor")
        tools = listing["tools"]
        catalog = {tool["name"]: count(compact(tool)) for tool in tools}
        assert len(catalog) == len(tools)
        resumed = client.call("get_briefing", project="LAB", since="last")
        assert "Since your last briefing" in resumed and "LAB-12" in resumed
        assert "Issues created 1, closed 0, otherwise moved 1. Pages edited 0. Comments 1." in resumed
        full = {}
        for item in issues + pages:
            identifier = item["identifier"]
            if "description" in item:
                text = client.call("get_issue", identifier=identifier, include_comments="all")
                assert item["description"] in text
                if identifier == "LAB-1":
                    assert COMMENT in text and "active" in text
            else:
                text = client.call("get_page", identifier=identifier)
                assert item["content"] in text
            assert item["title"] in text
            full[identifier] = count(text)
        pairs = {}
        for task, (command, tool, args) in TASKS.items():
            output = cli(*command.split(), "--json")
            data = json.loads(output)
            text = client.call(tool, **args)
            if task == "todo":
                expected = {item["identifier"] for item in issues[1:]}
                assert {row["identifier"] for row in data} == set(re.findall(r"LAB-\d+", text)) == expected
                assert all(row["title"] in text and row["status"] == "todo" for row in data)
            else:
                assert data["identifier"] == args["identifier"] and data["title"] in text
                assert data["description" if task == "issue" else "content"] in text
            pairs[task] = dict(cli=count(output), cli_compact=count(compact(data)), mcp=count(text))
        missing = client.call("get_issue", identifier="LAB-999", allow_error=True)
        assert "not found" in missing.lower()
        rss["after_reads"] = client.rss()
        clients = {WORKERS[0]: client, **{name: start(name) for name in WORKERS[1:]}}
        rounds = race(clients, root, issues[1:])
    return dict(version=version, surface=client.surface, tools=catalog, catalog=count(compact(tools)),
                full=full, initial=count(initial), resumed=count(resumed), missing=count(missing),
                pairs=pairs, rss_kib=rss, initialized_bytes=initialized, seeded_bytes=seeded,
                rounds=rounds)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--revision", help="source commit for a different build")
    args = parser.parse_args()
    if not __debug__:
        parser.error("run without -O so checks are enabled")
    sha = digest(args.binary)
    if sha != SHA and not (args.revision and re.fullmatch("[a-f0-9]{40}", args.revision)):
        parser.error("different binary: supply its 40-character source commit with --revision")
    cache = os.environ.get("TIKTOKEN_CACHE_DIR")
    if not cache or not (Path(cache) / VOCAB).is_file() or digest(Path(cache) / VOCAB) != VOCAB_SHA:
        parser.error("prepare TIKTOKEN_CACHE_DIR with o200k_base first (see method.md)")
    global encoding
    encoding = tiktoken.get_encoding("o200k_base")
    runs = []
    for _ in range(3):
        with tempfile.TemporaryDirectory() as directory:
            runs.append(trial(Path(directory), args.binary))
    first = runs[0]
    assert all(run["tools"] == first["tools"] and run["catalog"] == first["catalog"] for run in runs)
    rounds = [row for run in runs for row in run["rounds"]]
    summary = dict(
        tools=len(first["tools"]), catalog=first["catalog"],
        setup=dict(commands=[f"lific {INIT}", f"lific {PROJECT}"],
                   initialized_bytes=median(sum(run["initialized_bytes"].values()) for run in runs),
                   seeded_bytes=median(sum(run["seeded_bytes"].values()) for run in runs)),
        claims=dict(workers=len(WORKERS), rounds=len(rounds), attempts=len(rounds)*len(WORKERS),
                    held=len(rounds), refused=sum(len(row["refused"]) for row in rounds)),
        resume_tokens=median(run["resumed"]["tokens"] for run in runs),
        full_tokens=median(sum(v["tokens"] for v in run["full"].values()) for run in runs),
        missing_tokens=median(run["missing"]["tokens"] for run in runs),
        rss_kib={key: median(run["rss_kib"][key] for run in runs) for key in first["rss_kib"]},
        pairs={task: {key: median(run["pairs"][task][key]["tokens"] for run in runs)
                      for key in pair} for task, pair in first["pairs"].items()})
    meta = dict(date=datetime.now(timezone.utc).date().isoformat(), sha256=sha,
                revision=BUILD if sha == SHA else args.revision, binary_bytes=args.binary.stat().st_size,
                version=first["version"], surface=first["surface"], protocol=PROTOCOL,
                os=platform.freedesktop_os_release()["PRETTY_NAME"], kernel=platform.release(),
                machine=platform.machine(), python=platform.python_version(),
                tiktoken=tiktoken.__version__, encoding=encoding.name, runner_sha256=digest(Path(__file__)))
    print(json.dumps(dict(meta=meta, summary=summary, runs=runs), indent=2))


if __name__ == "__main__":
    main()
