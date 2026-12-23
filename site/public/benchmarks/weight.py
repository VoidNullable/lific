"""Weigh self-hosted issue trackers the same way. Linux, systemd, Docker. See method.md."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from datetime import datetime, timezone
import fcntl
import hashlib
import http.client
import json
import lzma
import os
from pathlib import Path
import platform
import random
import re
import secrets
import shutil
import signal
import socket
from statistics import median
import subprocess
import sys
import tarfile
import tempfile
from threading import local
import time
from urllib.parse import quote
from urllib.request import Request, urlopen
import zipfile
import zlib

import tiktoken


ISSUES, READS, PAGE, CLIENTS = 1000, 2000, 50, 4
SETTLE, IDLE, QUIET = 30, 60, 60
OWNER, EMAIL, PASSWORD = "owner", "owner@example.invalid", "correct-horse-9"
TOPICS = ["expired card", "invalid coupon", "duplicate payment", "missing postcode",
          "rejected refund", "empty cart", "shipping timeout", "stale price",
          "currency mismatch", "invalid tax code", "sold out item", "lost receipt"]
CGROUPS = Path("/sys/fs/cgroup")
MIB = 1024 ** 2


def title(i):
    return f"Handle {TOPICS[i % len(TOPICS)]} {i}"


def body(i):
    return (f"Use the checkout sandbox to trigger this case: {TOPICS[i % len(TOPICS)]}. "
            "Keep the cart intact and show the customer how to retry. "
            "Check that the receipt log contains only one charge. "
            f"Compare order {i} in the ledger before closing this issue.")


def today():
    return datetime.now(timezone.utc).date().isoformat()


def run(*command, **options):
    result = subprocess.run([str(part) for part in command], capture_output=True, text=True,
                            stdin=None if "input" in options else subprocess.DEVNULL, **options)
    if result.returncode:
        raise RuntimeError(f"{command[0]} {command[1]} exited {result.returncode}: {result.stderr[-800:]}")
    return result.stdout


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def disk(root):
    """Space the files take, in bytes."""
    return sum(p.lstat().st_blocks * 512 for p in Path(root).rglob("*") if p.is_file())


def spread(values):
    return dict(median=median(values), min=min(values), max=max(values))


def download(url, sha256, folder):
    path = folder / url.rsplit("/", 1)[1]
    with urlopen(Request(url, headers={"User-Agent": "lific-weight"})) as reply, open(path, "wb") as out:
        shutil.copyfileobj(reply, out)
    actual = hashlib.sha256(path.read_bytes()).hexdigest()
    assert actual == sha256, f"{url} has digest {actual}"
    return path


def cgroup_usage(groups):
    """Memory and CPU the kernel charges to these control groups."""
    total = dict(anon=0, shmem=0, file=0, swap=0, cpu_us=0, processes=0)
    for group in groups:
        stat = dict(line.split() for line in (group / "memory.stat").read_text().splitlines())
        for key in ("anon", "shmem", "file"):
            total[key] += int(stat[key])
        total["swap"] += int((group / "memory.swap.current").read_text())
        total["cpu_us"] += int(re.search(r"usage_usec (\d+)", (group / "cpu.stat").read_text())[1])
        total["processes"] += len((group / "cgroup.procs").read_text().split())
    return total


def pss(rollup):
    """Proportional memory in KiB, with whatever the kernel moved to swap."""
    return sum(int(n) for n in re.findall(r"^(?:Pss|SwapPss):\s+(\d+)", rollup, re.M))


class Tracker:
    containers = 0
    needs = []
    restarts = 5
    server = True
    commands_need_server = False
    opening = None
    extra = {}

    def __init__(self, work):
        self.work = work
        self.local = local()

    def request(self, method, path, data=None):
        """One API call on a connection each client thread keeps open."""
        payload = None if data is None else json.dumps(data)
        headers = {"Content-Type": "application/json", **self.auth}
        for attempt in range(3):
            conn = getattr(self.local, "conn", None)
            if conn is None or self.local.port != self.port:
                conn = self.local.conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
                self.local.port = self.port
            try:
                conn.request(method, path, payload, headers)
                reply = conn.getresponse()
                text = reply.read()
            except (http.client.RemoteDisconnected, ConnectionResetError, BrokenPipeError):
                self.local.conn = None
                if method != "GET" or attempt == 2:
                    raise
                continue
            if reply.status >= 300:
                raise RuntimeError(f"{self.name}: {method} {path} answered {reply.status}: {text[:300]}")
            return json.loads(text)

    def wait(self, started, pause):
        """Seconds until an authenticated issue list works."""
        while True:
            try:
                self.page(0)
                return time.perf_counter() - started
            except (OSError, RuntimeError, http.client.HTTPException):
                self.local.conn = None
                self.check_alive()
                if time.perf_counter() - started > 900:
                    raise TimeoutError(self.name)
                time.sleep(pause)

    def use(self):
        """The same work for every tracker: 1,000 issues, then 2,000 reads."""
        started = time.perf_counter()
        ids = [self.create(i) for i in range(ISSUES)]
        created = time.perf_counter() - started

        def read(n):
            pick = random.Random(n)
            kind = pick.random()
            if kind < .5:
                i = pick.randrange(ISSUES)
                assert self.get(ids[i])[self.title_key] == title(i)
            elif kind < .8:
                rows = self.page(pick.randrange(ISSUES // PAGE))
                assert len(rows) == PAGE, f"{self.name} listed {len(rows)}"
            else:
                return len(self.search(pick.choice(TOPICS)))

        time.sleep(3)
        started = time.perf_counter()
        with ThreadPoolExecutor(CLIENTS) as pool:
            hits = [n for n in pool.map(read, range(READS)) if n is not None]
        assert min(hits) > 0, f"{self.name} search found nothing"
        return created, time.perf_counter() - started


class Local(Tracker):
    """One executable, run directly in its own control group."""

    def environment(self):
        return {"HOME": str(self.root), "PATH": f"{self.bin.parent}:/usr/bin:/bin",
                "LANG": "C.UTF-8", "USER": os.environ["USER"], "TMPDIR": str(self.root)}

    def cli(self, *args, **options):
        return run(self.bin, *args, cwd=self.root, env=self.environment(), **options)

    def fresh(self, root):
        self.root = root
        self.port = free_port()
        self.setup()

    def launch(self, own_group=False):
        """Start the server. Timed starts skip systemd-run, which adds its own."""
        prefix = []
        if own_group:
            self.unit = f"lific-weight-{secrets.token_hex(4)}.scope"
            prefix = ["systemd-run", "--user", "--scope", "--quiet", f"--unit={self.unit}", "--"]
        self.log = open(self.root / "server.log", "a")
        env = self.environment()
        if own_group:
            env |= {k: os.environ[k] for k in ("XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        started = time.perf_counter()
        self.proc = subprocess.Popen([*prefix, str(self.bin), *self.serve], cwd=self.root, env=env,
                                     stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT)
        seconds = self.wait(started, .002)
        if own_group:
            path = Path(f"/proc/{self.proc.pid}/cgroup").read_text().strip().split("::", 1)[1]
            assert path.endswith(self.unit), path
            self.groups = [CGROUPS / path.lstrip("/")]
        return seconds

    def check_alive(self):
        if self.proc.poll() is not None:
            raise SystemExit(f"{self.name} stopped: {(self.root / 'server.log').read_text()[-1500:]}")

    def stop(self):
        self.proc.terminate()
        self.proc.wait(60)
        self.log.close()

    def usage(self):
        usage = cgroup_usage(self.groups)
        usage["pss"] = 1024 * sum(pss(Path(f"/proc/{pid}/smaps_rollup").read_text())
                                  for pid in (self.groups[0] / "cgroup.procs").read_text().split())
        return usage

    def data_bytes(self):
        return disk(self.root)

    def remove(self):
        shutil.rmtree(self.root)

    def close(self):
        pass


class Lific(Local):
    name = "Lific"
    title_key = "title"
    serve = ["start"]
    commands = {"list": ["issue", "list", "-p", "LAB", "--limit", str(PAGE)], "show": ["issue", "get", "LAB-500"]}
    create_command = ["issue", "create", "-p", "LAB", "-t", "Measured", "-d", body(0)]

    def prepare(self):
        self.bin = self.work / "lific"
        shutil.copy(options.binary, self.bin)
        self.version = run(self.bin, "--version").split()[1]
        archive = options.download or options.binary
        self.download_bytes = archive.stat().st_size
        self.installed_bytes = self.bin.stat().st_size
        self.extra = dict(sha256=hashlib.sha256(self.bin.read_bytes()).hexdigest(),
                          revision=options.revision, provisional=options.provisional)

    def setup(self):
        self.cli("init", "--here", "--no-service", "--name", OWNER, "--auth-mode", "login-free")
        config = self.root / "lific.toml"
        text, changed = re.subn(r"(?m)^port = \d+$", f"port = {self.port}", config.read_text())
        assert changed == 1
        config.write_text(text)
        self.project = json.loads(self.cli("project", "create", "-i", "LAB", "-n", "Lab", "--json"))["id"]
        self.key = json.loads(self.cli("key", "create", "-n", "weight", "-u", OWNER, "--json"))["key"]
        self.auth = {"Authorization": f"Bearer {self.key}"}

    def create(self, i):
        return self.request("POST", "/api/issues", dict(project_id=self.project, title=title(i),
                                                         description=body(i), status="todo"))["id"]

    def get(self, issue):
        return self.request("GET", f"/api/issues/{issue}")

    def page(self, n):
        return self.request("GET", f"/api/issues?project_id={self.project}&limit={PAGE}&offset={n * PAGE}")

    def search(self, text):
        return self.request("GET", f"/api/search?query={quote(text)}&project_id={self.project}&limit={PAGE}")

    def tools(self):
        return {"lific mcp": stdio_tools([self.bin, "mcp"], self.root, self.mcp_environment())}

    def opening(self):
        """What the server's instructions tell an agent to call first."""
        return stdio_tools([self.bin, "mcp"], self.root, self.mcp_environment(),
                           ("get_briefing", dict(project="LAB", since="last")))

    def mcp_environment(self):
        return {**self.environment(), "LIFIC_TOKEN": self.key}


class Pad(Local):
    name = "Pad"
    version = "0.29.0"
    title_key = "title"
    serve = ["server", "start"]
    url = f"https://github.com/PerpetualSoftware/pad/releases/download/v{version}/pad_{version}_linux_amd64.tar.gz"
    sha256 = "2d418700192536ffcaba2417c015207d3d409338f1c82b56f1cc9883b28b1213"
    commands = {"list": ["item", "list", "tasks", "--limit", str(PAGE)], "show": ["item", "show", "TASK-500"]}
    create_command = ["item", "create", "task", "Measured", "--content", body(0)]
    # Its commands talk to the server, and start one if none is running.
    commands_need_server = True

    def prepare(self):
        archive = download(self.url, self.sha256, self.work)
        self.download_bytes = archive.stat().st_size
        with tarfile.open(archive) as tar:
            tar.extract("pad", self.work, filter="data")
        self.bin = self.work / "pad"
        self.installed_bytes = self.bin.stat().st_size

    def environment(self):
        # The limits are 600 requests and 30 searches a minute. Pad's own browser tests use this switch.
        return {**super().environment(), "PAD_DISABLE_RATE_LIMITS": "1"}

    def setup(self):
        home = self.root / ".pad"
        home.mkdir(mode=0o700)
        (home / "config.toml").write_text(f'mode = "local"\nhost = "127.0.0.1"\nport = {self.port}\n')
        # `pad init` leaves a server running. Its own control group makes sure that it stops.
        unit = f"lific-weight-{secrets.token_hex(4)}.scope"
        session = {k: os.environ[k] for k in ("XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS") if k in os.environ}
        try:
            run("systemd-run", "--user", "--scope", "--quiet", f"--unit={unit}", "--", self.bin, "init", "Lab",
                "--name", OWNER, "--email", EMAIL, "--password", PASSWORD, "--template", "startup",
                cwd=self.root, env=self.environment() | session)
        finally:
            subprocess.run(["systemctl", "--user", "stop", unit], capture_output=True)
        saved = json.loads((home / "credentials.json").read_text())["credentials"]
        self.auth = {"Authorization": f"Bearer {next(iter(saved.values()))['token']}"}
        self.space = "/api/v1/workspaces/lab"

    def create(self, i):
        return self.request("POST", f"{self.space}/collections/tasks/items", dict(title=title(i), content=body(i)))["ref"]

    def get(self, issue):
        return self.request("GET", f"{self.space}/items/{issue}")

    def page(self, n):
        return self.request("GET", f"{self.space}/collections/tasks/items?limit={PAGE}&offset={n * PAGE}")

    def search(self, text):
        return self.request("GET", f"/api/v1/search?q={quote(text)}&workspace=lab&limit={PAGE}")["results"]

    def tools(self):
        return {"pad mcp serve": stdio_tools([self.bin, "mcp", "serve"], self.root, self.environment())}

    def opening(self):
        """What the server's instructions tell an agent to call first."""
        return stdio_tools([self.bin, "mcp", "serve"], self.root, self.environment(),
                           ("pad_meta", dict(action="bootstrap", workspace="lab")))


class Beads(Local):
    """No server: every command opens the embedded database and exits."""
    name = "Beads"
    version = "1.4.2"
    server = False
    url = f"https://github.com/gastownhall/beads/releases/download/v{version}/beads_{version}_linux_amd64.tar.gz"
    sha256 = "14b7d8edd3c45a1799f45bdfdfcf1a57dd85a83ec05432d9bcc8f4eb434d676b"
    commands = {"list": ["list", "-n", str(PAGE)], "show": ["show", "lab-500"]}
    create_command = ["create", "Measured", "-d", body(0)]

    def prepare(self):
        archive = download(self.url, self.sha256, self.work)
        self.download_bytes = archive.stat().st_size
        with tarfile.open(archive) as tar:
            tar.extract("bd", self.work, filter="data")
        self.bin = self.work / "bd"
        self.installed_bytes = self.bin.stat().st_size
        self.python = virtualenv(self.work, f"beads-mcp=={self.version}")

    def setup(self):
        self.cli("metrics", "off")
        self.cli("init", "--prefix", "lab", "--stealth", "--non-interactive")

    def use(self):
        rows = "\n".join(json.dumps(dict(id=f"lab-{i}", title=title(i), description=body(i), status="open",
                                         priority=2, issue_type="task")) for i in range(ISSUES))
        self.cli("import", "-", input=rows)
        assert len(json.loads(self.cli("list", "-n", "0", "--json"))) == ISSUES
        # Anything a command left running would still be in its control group.
        unit = f"lific-weight-{secrets.token_hex(4)}.scope"
        env = {**self.environment(), "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"]}
        run("systemd-run", "--user", "--scope", "--quiet", f"--unit={unit}", "--", self.bin,
            *self.commands["list"], cwd=self.root, env=env)
        time.sleep(1)
        assert not list(CGROUPS.glob(f"user.slice/**/{unit}/cgroup.procs")), "bd left a process running"

    def tools(self):
        env = {**self.environment(), "BEADS_PATH": str(self.bin), "BEADS_WORKING_DIR": str(self.root)}
        return {f"beads-mcp {self.version}": stdio_tools([self.python.parent / "beads-mcp"], self.root, env)}


class Vikunja(Local):
    name = "Vikunja"
    version = "2.9.1"
    community = "@aimbitgmbh/vikunja-mcp@1.1.0"
    title_key = "title"
    serve = ["web"]
    url = f"https://dl.vikunja.io/vikunja/v{version}/vikunja-v{version}-linux-amd64-full.zip"
    sha256 = "9c937b7dc63fcf2edecd1ca5ef95cfa70655580e98228205e16c17f9f4019186"

    def prepare(self):
        archive = download(self.url, self.sha256, self.work)
        self.download_bytes = archive.stat().st_size
        with zipfile.ZipFile(archive) as files:
            files.extractall(self.work)
        self.bin = self.work / f"vikunja-v{self.version}-linux-amd64"
        self.bin.chmod(0o755)
        self.installed_bytes = self.bin.stat().st_size

    def environment(self):
        settings = dict(SERVICE_INTERFACE=f"127.0.0.1:{self.port}",
                        SERVICE_PUBLICURL=f"http://127.0.0.1:{self.port}/", SERVICE_ROOTPATH=self.root,
                        DATABASE_PATH=self.root / "vikunja.db", FILES_BASEPATH=self.root / "files")
        return {**super().environment(), **{f"VIKUNJA_{k}": str(v) for k, v in settings.items()}}

    def setup(self):
        self.auth = {}
        self.project = None
        self.cli("user", "create", "-u", OWNER, "-e", EMAIL, "-p", PASSWORD)
        # Creating an API token takes a running server. It is restarted before measuring.
        self.log = open(self.root / "server.log", "a")
        self.proc = subprocess.Popen([str(self.bin), *self.serve], cwd=self.root, env=self.environment(),
                                     stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT)
        try:
            for _ in range(600):
                try:
                    self.request("GET", "/api/v1/info")
                    break
                except OSError:
                    self.local.conn = None
                    time.sleep(.05)
            login = self.request("POST", "/api/v1/login", dict(username=OWNER, password=PASSWORD))
            self.auth = {"Authorization": f"Bearer {login['token']}"}
            everything = {group: list(names) for group, names in self.request("GET", "/api/v1/routes").items()}
            token = self.request("PUT", "/api/v1/tokens", dict(title="weight", permissions=everything,
                                                                expires_at="2099-01-01T00:00:00Z"))["token"]
            self.auth = {"Authorization": f"Bearer {token}"}
            self.project = self.request("PUT", "/api/v1/projects", dict(title="Lab"))["id"]
        finally:
            self.stop()
            self.local.conn = None

    def create(self, i):
        return self.request("PUT", f"/api/v1/projects/{self.project}/tasks",
                            dict(title=title(i), description=body(i)))["id"]

    def get(self, issue):
        return self.request("GET", f"/api/v1/tasks/{issue}")

    def page(self, n):
        return self.request("GET", f"/api/v1/projects/{self.project}/tasks?per_page={PAGE}&page={n + 1}")

    def search(self, text):
        return self.request("GET", f"/api/v1/tasks?s={quote(text)}&per_page={PAGE}")

    def tools(self):
        """The server speaks MCP itself, over HTTP. A community package does it over stdio."""
        def ask(message):
            request = Request(f"http://127.0.0.1:{self.port}/api/v2/mcp", json.dumps(message).encode(),
                              {"Content-Type": "application/json",
                               "Accept": "application/json, text/event-stream", **self.auth})
            with urlopen(request, timeout=30) as reply:
                text = reply.read().decode()
            data = re.search(r"(?m)^data: (.+)$", text)
            return json.loads(data[1] if data else text)["result"]

        ask(HELLO)
        listing = ask(dict(jsonrpc="2.0", id=2, method="tools/list", params={}))
        assert not listing.get("nextCursor")
        npx = shutil.which("npx")
        assert npx, "install Node.js to count the community MCP server"
        env = {**self.environment(), "PATH": f"{Path(npx).parent}:/usr/bin:/bin",
               "VIKUNJA_URL": f"http://127.0.0.1:{self.port}",
               "VIKUNJA_API_TOKEN": self.auth["Authorization"].split()[1]}
        return {"built in": listing["tools"],
                self.community: stdio_tools([npx, "-y", self.community], self.root, env)}


class Gitea(Local):
    name = "Gitea"
    version = "28.5.0"
    needs = ["Git"]
    title_key = "title"
    url = f"https://dl.gitea.com/gitea/{version}/gitea-{version}-linux-amd64.xz"
    sha256 = "8acbab92d1a01ddb256898d361377423d5a2da6b937845f5d5b192a28eead023"
    mcp_url = "https://gitea.com/gitea/gitea-mcp/releases/download/v1.14.0/gitea-mcp_Linux_x86_64.tar.gz"
    mcp_sha256 = "38936d2c533e956caa70e986c3698f4923c57bde4c12c5b1aff59e30d3943656"
    serve = ["web", "-c", "app.ini"]

    def prepare(self):
        archive = download(self.url, self.sha256, self.work)
        self.download_bytes = archive.stat().st_size
        self.bin = self.work / "gitea"
        with lzma.open(archive) as packed, open(self.bin, "wb") as out:
            shutil.copyfileobj(packed, out)
        self.bin.chmod(0o755)
        self.installed_bytes = self.bin.stat().st_size
        with tarfile.open(download(self.mcp_url, self.mcp_sha256, self.work)) as tar:
            tar.extract("gitea-mcp", self.work, filter="data")

    def environment(self):
        return {**super().environment(), "GITEA_WORK_DIR": str(self.root)}

    def setup(self):
        config = self.root / "app.ini"
        config.write_text("\n".join([
            f"RUN_USER = {os.environ['USER']}", f"WORK_PATH = {self.root}",
            "[server]", "HTTP_ADDR = 127.0.0.1", f"HTTP_PORT = {self.port}",
            f"ROOT_URL = http://127.0.0.1:{self.port}/",
            "[database]", "DB_TYPE = sqlite3",
            "[security]", "INSTALL_LOCK = true",
            f"SECRET_KEY = {self.cli('generate', 'secret', 'SECRET_KEY').strip()}",
            f"INTERNAL_TOKEN = {self.cli('generate', 'secret', 'INTERNAL_TOKEN').strip()}", ""]))
        self.cli("migrate", "-c", config)
        made = self.cli("admin", "user", "create", "--admin", "--username", OWNER, "--password", PASSWORD,
                        "--email", EMAIL, "--access-token", "-c", config)
        self.key = re.search(r"\b[0-9a-f]{40}\b", made)[0]
        self.auth = {"Authorization": f"token {self.key}"}
        self.repo = None

    def launch(self, own_group=False):
        if self.repo:
            return super().launch(own_group)
        # The first start has no repository to list yet, so create one as soon as the API answers.
        self.page = lambda n: self.request("GET", "/api/v1/user")
        seconds = super().launch(own_group)
        del self.page
        self.repo = "/api/v1/repos/" + self.request("POST", "/api/v1/user/repos", dict(name="lab"))["full_name"]
        return seconds

    def create(self, i):
        return self.request("POST", f"{self.repo}/issues", dict(title=title(i), body=body(i)))["number"]

    def get(self, issue):
        return self.request("GET", f"{self.repo}/issues/{issue}")

    def page(self, n):
        return self.request("GET", f"{self.repo}/issues?type=issues&limit={PAGE}&page={n + 1}")

    def search(self, text):
        return self.request("GET", f"{self.repo}/issues?type=issues&limit={PAGE}&q={quote(text)}")

    def tools(self):
        env = {**self.environment(), "GITEA_HOST": f"http://127.0.0.1:{self.port}", "GITEA_ACCESS_TOKEN": self.key}
        return {"gitea-mcp 1.14.0": stdio_tools([self.work / "gitea-mcp", "-t", "stdio"], self.root, env)}


class Plane(Tracker):
    """The Community release's own compose file, unchanged apart from ports, secrets and rate limit."""
    name = "Plane"
    version = "1.5.3"
    needs = ["PostgreSQL", "Valkey", "RabbitMQ", "S3 storage", "Docker"]
    title_key = "name"
    restarts = 2
    base = f"https://github.com/makeplane/plane/releases/download/v{version}"
    compose_sha256 = "866ac92af108b258d18566b544078ea1bf4a2a4a1e1444e5e9e51f5401b6d024"
    env_sha256 = "03936d14d0955629b1e6d45f44f5b7e67a06e489d212d567ba48998ba726c91f"
    account = f"""
from plane.db.models import APIToken, Profile, User, Workspace, WorkspaceMember
user = User.objects.create(email="{EMAIL}", username="{OWNER}", display_name="{OWNER}")
user.set_password("{PASSWORD}")
user.save()
Profile.objects.get_or_create(user=user)
space = Workspace.objects.create(name="Lab", slug="lab", owner=user)
WorkspaceMember.objects.create(workspace=space, member=user, role=20)
print("KEY=" + APIToken.objects.create(user=user, workspace=space, label="weight").token)
"""

    def compose(self, *args, **options):
        return run("docker", "compose", "-p", self.project_name, "--env-file", self.work / "plane.env",
                   "-f", self.work / "docker-compose.yml", "-f", self.work / "cores.json", *args, **options)

    def prepare(self):
        download(f"{self.base}/docker-compose.yml", self.compose_sha256, self.work)
        self.template = download(f"{self.base}/variables.env", self.env_sha256, self.work).read_text()
        self.project_name = f"lific-weight-{secrets.token_hex(4)}"
        (self.work / "cores.json").write_text("{}")
        self.configure()
        services = json.loads(self.compose("config", "--format", "json"))["services"]
        (self.work / "cores.json").write_text(json.dumps(
            dict(services={name: dict(cpuset=options.cores) for name in services})))
        self.images = sorted({service["image"] for service in services.values()})
        self.pulled = [image for image in self.images if subprocess.run(
            ["docker", "image", "inspect", image], capture_output=True).returncode]
        for image in self.pulled:
            run("docker", "pull", "--quiet", image)
        self.download_bytes, self.installed_bytes = image_sizes(self.images)
        self.extra = dict(images={image: json.loads(run("docker", "image", "inspect", image))[0]["Id"]
                                  for image in self.images})
        self.python = virtualenv(self.work, "plane-mcp-server==0.3.7")

    def configure(self):
        self.port = free_port()
        origin = f"http://localhost:{self.port}"
        values = dict(APP_RELEASE=f"v{self.version}", LISTEN_HTTP_PORT=self.port, LISTEN_HTTPS_PORT=free_port(),
                      WEB_URL=origin, CORS_ALLOWED_ORIGINS=origin, SECRET_KEY=secrets.token_hex(32),
                      LIVE_SERVER_SECRET_KEY=secrets.token_hex(32), AWS_ACCESS_KEY_ID=secrets.token_hex(10),
                      AWS_SECRET_ACCESS_KEY=secrets.token_hex(20), API_KEY_RATE_LIMIT="1000000/minute")
        text = self.template
        for key, value in values.items():
            text, changed = re.subn(rf"(?m)^{key}=.*$", f"{key}={value}", text)
            assert changed == 1, key
        (self.work / "plane.env").write_text(text)

    def fresh(self, root):
        self.configure()
        self.auth = {}
        self.page = lambda n: self.request("GET", "/api/instances/")
        self.launch()
        del self.page
        made = run("docker", "exec", "-i", self.compose("ps", "-q", "api").strip(),
                   "python", "manage.py", "shell", input=self.account)
        self.key = re.search(r"KEY=(\S+)", made)[1]
        self.auth = {"X-Api-Key": self.key}
        self.space = "/api/v1/workspaces/lab"
        made = self.request("POST", f"{self.space}/projects/", dict(name="Lab", identifier="LAB"))
        self.items = f"{self.space}/projects/{made['id']}/work-items/"
        self.stop()

    def launch(self, own_group=False):
        started = time.perf_counter()
        self.compose("up", "-d")
        seconds = self.wait(started, .02)
        # The migrator is meant to finish. The other containers stay up.
        for _ in range(600):
            ids = self.compose("ps", "-q").split()
            states = json.loads(run("docker", "inspect", *ids))
            if not any(s["Config"]["Labels"]["com.docker.compose.service"] == "migrator" for s in states):
                break
            time.sleep(.5)
        self.ids = ids
        self.containers = len(ids)
        self.groups = [CGROUPS / Path(f"/proc/{s['State']['Pid']}/cgroup").read_text().strip()
                       .split("::/", 1)[1] for s in states]
        return seconds

    def check_alive(self):
        pass

    def stop(self):
        self.compose("stop")

    def usage(self):
        usage = cgroup_usage(self.groups)
        # Reading another user's smaps takes privileges, so ask inside each container.
        script = ('for f in /proc/[0-9]*/smaps_rollup; do p=${f#/proc/}; [ "${p%%/*}" = $$ ] || '
                  'while read -r line; do echo "$line"; done < $f; done 2>/dev/null; true')
        usage["pss"] = 1024 * sum(pss(run("docker", "exec", "--privileged", "-u", "0", container, "sh", "-c", script))
                                  for container in self.ids)
        return usage

    def data_bytes(self):
        """What the named volumes hold, read from a container that can see them."""
        total = 0
        for container in json.loads(run("docker", "inspect", *self.compose("ps", "-aq").split())):
            for mount in container["Mounts"]:
                if mount.get("Name", "").startswith(self.project_name):
                    used = run("docker", "run", "--rm", "--network", "none", "-u", "0", "--entrypoint", "du",
                               "-v", f"{mount['Name']}:/data:ro", "postgres:15.7-alpine", "-sk", "/data")
                    total += int(used.split()[0]) * 1024
        return total

    def create(self, i):
        return self.request("POST", self.items, dict(name=title(i), description_html=f"<p>{body(i)}</p>"))["id"]

    def get(self, issue):
        return self.request("GET", f"{self.items}{issue}/")

    def page(self, n):
        return self.request("GET", f"{self.items}?per_page={PAGE}&cursor={PAGE}:{n}:0")["results"]

    def search(self, text):
        return self.request("GET", f"{self.space}/work-items/search/?search={quote(text)}&limit={PAGE}")["issues"]

    def tools(self):
        env = dict(HOME=str(self.work), PATH="/usr/bin:/bin", LANG="C.UTF-8", PLANE_API_KEY=self.key,
                   PLANE_WORKSPACE_SLUG="lab", PLANE_BASE_URL=f"http://127.0.0.1:{self.port}")
        return {"plane-mcp-server 0.3.7": stdio_tools([self.python.parent / "plane-mcp-server", "stdio"],
                                                      self.work, env)}

    def remove(self):
        self.compose("down", "--volumes", "--remove-orphans")

    def close(self):
        if hasattr(self, "images"):
            self.remove()
            if self.pulled:
                run("docker", "image", "rm", "--force", *self.pulled)


def image_sizes(images):
    """Compressed and unpacked bytes of every layer, counting shared layers once."""
    packed = unpacked = 0
    seen = set()
    with subprocess.Popen(["docker", "save", *images], stdout=subprocess.PIPE) as save:
        with tarfile.open(fileobj=save.stdout, mode="r|") as archive:
            for entry in archive:
                if not entry.isfile() or not entry.name.startswith("blobs/") or entry.name in seen:
                    continue
                seen.add(entry.name)
                blob = archive.extractfile(entry)
                chunk = blob.read(1 << 20)
                if chunk[:2] == b"\x1f\x8b":
                    inflate = zlib.decompressobj(wbits=31)
                    while chunk:
                        unpacked += len(inflate.decompress(chunk))
                        chunk = blob.read(1 << 20)
                    assert inflate.eof, entry.name
                    packed += entry.size
                else:
                    assert chunk[:1] in b"{[", f"unknown layer format in {entry.name}"
    assert save.returncode == 0 and packed, "docker save failed or exports unpacked layers"
    return packed, unpacked


HELLO = dict(jsonrpc="2.0", id=1, method="initialize", params=dict(
    protocolVersion="2025-06-18", capabilities={}, clientInfo=dict(name="weight", version="1")))


def virtualenv(work, package):
    run(sys.executable, "-m", "venv", work / "venv")
    python = work / "venv/bin/python"
    run(python, "-m", "pip", "install", "--quiet", "--disable-pip-version-check", package)
    return python


def stdio_tools(command, cwd, env, first=None):
    """The server's tool list. `first` is a call to make as well: (tool, arguments)."""
    with subprocess.Popen([str(part) for part in command], cwd=cwd, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True) as proc:
        def ask(message):
            proc.stdin.write(json.dumps(message) + "\n")
            proc.stdin.flush()
            while "id" in message:
                reply = json.loads(proc.stdout.readline())
                if reply.get("id") == message["id"]:
                    return reply["result"]

        try:
            hello = ask(HELLO)
            ask(dict(jsonrpc="2.0", method="notifications/initialized"))
            if first:
                name, arguments = first
                reply = ask(dict(jsonrpc="2.0", id=2, method="tools/call", params=dict(name=name, arguments=arguments)))
                assert not reply.get("isError"), reply
                return dict(tool=name, arguments=arguments, instructions=hello.get("instructions", ""),
                            reply="".join(part["text"] for part in reply["content"] if part["type"] == "text"))
            tools, cursor, n = [], None, 2
            while True:
                listing = ask(dict(jsonrpc="2.0", id=n, method="tools/list",
                                   params=dict(cursor=cursor) if cursor else {}))
                tools += listing["tools"]
                cursor, n = listing.get("nextCursor"), n + 1
                if not cursor:
                    return tools
        finally:
            proc.stdin.close()
            try:
                proc.wait(10)
            except subprocess.TimeoutExpired:
                proc.terminate()


def measure_command(tracker, args):
    """Wall time of whole commands, then the peak memory of one."""
    env, times = tracker.environment(), []
    for n in range(33):
        started = time.perf_counter()
        done = subprocess.run([tracker.bin, *args], cwd=tracker.root, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        times.append((time.perf_counter() - started) * 1000)
        assert done.returncode == 0, done.stderr.decode()[-400:]
    # A child inherits its parent's peak, so a bare interpreter starts it instead of this process.
    peak = run(sys.executable, "-I", "-S", "-c",
               "import os,sys; null=os.open(os.devnull,os.O_RDWR); "
               "pid=os.posix_spawn(sys.argv[1],sys.argv[1:],os.environ,"
               "file_actions=[(os.POSIX_SPAWN_DUP2,null,1),(os.POSIX_SPAWN_DUP2,null,2)]); "
               "_,status,used=os.wait4(pid,0); assert status==0; print(used.ru_maxrss)",
               tracker.bin, *args, cwd=tracker.root, env=env)
    return dict(ms=median(times[3:]), peak_bytes=int(peak) * 1024)


def measure_commands(tracker):
    commands = tracker.commands | {"create": tracker.create_command}
    return {name: measure_command(tracker, args) for name, args in commands.items()}


@contextmanager
def measuring():
    """Move to the measuring cores, one trial at a time if others measure here too."""
    usual = os.sched_getaffinity(0)
    with open(options.lock or os.devnull, "w") as handle:
        if options.lock:
            fcntl.flock(handle, fcntl.LOCK_EX)
        os.sched_setaffinity(0, options.cpus)
        try:
            yield
        finally:
            os.sched_setaffinity(0, usual)


def trial(tracker, root, with_tools):
    result = dict(load=os.getloadavg()[0])
    tracker.fresh(root)
    if tracker.server:
        tracker.launch(own_group=True)
        time.sleep(SETTLE)
        result["rest"] = tracker.usage()
        idle, started = cgroup_usage(tracker.groups)["cpu_us"], time.perf_counter()
        time.sleep(IDLE)
        cpu = cgroup_usage(tracker.groups)["cpu_us"] - idle
        result["idle_cpu_ms_per_minute"] = cpu / 1000 * 60 / (time.perf_counter() - started)
        result["create_seconds"], result["read_seconds"] = tracker.use()
        result["busy"] = tracker.usage()
        time.sleep(QUIET)
        result["after"] = tracker.usage()
        if with_tools:
            read_tools(tracker)
        if tracker.commands_need_server:
            result["cli"] = measure_commands(tracker)
        tracker.stop()
        result["start_seconds"] = []
        for _ in range(tracker.restarts):
            result["start_seconds"].append(tracker.launch())
            tracker.stop()
    else:
        nothing = dict(anon=0, shmem=0, file=0, swap=0, cpu_us=0, processes=0, pss=0)
        result.update(rest=nothing, busy=nothing, after=nothing, idle_cpu_ms_per_minute=0)
        tracker.use()
        if with_tools:
            read_tools(tracker)
    if hasattr(tracker, "commands") and "cli" not in result:
        result["cli"] = measure_commands(tracker)
    result["data_bytes"] = tracker.data_bytes()
    result["containers"] = tracker.containers
    tracker.remove()
    return result


def read_tools(tracker):
    tracker.catalog = tracker.tools()
    tracker.opened = tracker.opening() if tracker.opening else None


def fetch_tools(tracker, root):
    tracker.fresh(root)
    if tracker.server:
        tracker.launch()
    if tracker.opening:
        tracker.use()
    read_tools(tracker)
    if tracker.server:
        tracker.stop()
    tracker.remove()


def count_tools(tracker):
    count = lambda text: len(tiktoken.get_encoding("o200k_base").encode_ordinary(text))
    tokens = lambda tools: count(json.dumps(tools, ensure_ascii=False, separators=(",", ":")))

    servers = []
    for server, tools in tracker.catalog.items():
        # Clients such as Claude Code put only these three fields in front of the model.
        model = [{key: value for key, value in tool.items() if key in ("name", "description", "inputSchema")}
                 for tool in tools]
        servers.append(dict(server=server, tools=len(tools), list_tokens=tokens(tools), model_tokens=tokens(model)))
    result = dict(version=tracker.version, revision=tracker.extra.get("revision"), date=today(), servers=servers)
    if tracker.opened:
        result["opening"] = dict(call=tracker.opened["tool"], reply_tokens=count(tracker.opened["reply"]),
                                 instructions_tokens=count(tracker.opened["instructions"]))
    return result


def summarize(tracker, runs):
    def memory(when, *keys):
        return spread([sum(run[when][key] for key in keys) for run in runs])

    private = ("anon", "shmem", "swap")
    summary = dict(
        download_bytes=tracker.download_bytes, installed_bytes=tracker.installed_bytes,
        containers=max(run["containers"] for run in runs), processes=spread([run["rest"]["processes"] for run in runs]),
        needs=tracker.needs,
        rest_bytes=memory("rest", "pss"), rest_private_bytes=memory("rest", *private),
        busy_bytes=memory("busy", "pss"), busy_private_bytes=memory("busy", *private),
        after_bytes=memory("after", "pss"), after_private_bytes=memory("after", *private),
        idle_cpu_ms_per_minute=spread([run["idle_cpu_ms_per_minute"] for run in runs]),
        data_bytes=spread([run["data_bytes"] for run in runs]))
    if tracker.server:
        summary["start_seconds"] = spread([s for run in runs for s in run["start_seconds"]])
        summary["create_seconds"] = spread([run["create_seconds"] for run in runs])
        summary["read_seconds"] = spread([run["read_seconds"] for run in runs])
    if "cli" in runs[0]:
        summary["cli"] = {name: {key: spread([run["cli"][name][key] for run in runs]) for key in ("ms", "peak_bytes")}
                          for name in runs[0]["cli"]}
    summary["mcp"] = count_tools(tracker)
    return summary


def show(name, s):
    cell = lambda v, unit: f"{v['median'] / unit:,.1f} ({v['min'] / unit:,.1f} to {v['max'] / unit:,.1f})"
    print(f"\n{name}\n  download {s['download_bytes'] / 1e6:,.1f} MB, installed {s['installed_bytes'] / 1e6:,.1f} MB, "
          f"data {cell(s['data_bytes'], 1e6)} MB\n"
          f"  {s['containers']} containers, {s['processes']['median']} processes\n"
          f"  memory at rest {cell(s['rest_bytes'], MIB)} MiB, private {cell(s['rest_private_bytes'], MIB)}\n"
          f"  right after work {cell(s['busy_bytes'], MIB)} MiB, private {cell(s['busy_private_bytes'], MIB)}\n"
          f"  a minute later {cell(s['after_bytes'], MIB)} MiB, private {cell(s['after_private_bytes'], MIB)}\n"
          f"  idle CPU {cell(s['idle_cpu_ms_per_minute'], 1)} ms per minute")
    if "start_seconds" in s:
        print(f"  start {cell(s['start_seconds'], .001)} ms, 1,000 creates {cell(s['create_seconds'], 1)} s, "
              f"2,000 reads {cell(s['read_seconds'], 1)} s")
    for command, v in s.get("cli", {}).items():
        print(f"  {command} {cell(v['ms'], 1)} ms, peak {cell(v['peak_bytes'], MIB)} MiB")
    for m in s["mcp"]["servers"]:
        print(f"  {m['server']}: {m['tools']} MCP tools, {m['list_tokens']:,} tokens, "
              f"{m['model_tokens']:,} for the model", flush=True)
    if start := s["mcp"].get("opening"):
        print(f"  {start['call']} replies in {start['reply_tokens']:,} tokens, after "
              f"{start['instructions_tokens']:,} of instructions", flush=True)


def keep(path, name, value):
    """Save what a server sent, next to the results."""
    saved = json.loads(path.read_text()) if path.exists() else {}
    saved[name] = value
    path.write_text(json.dumps({key: saved[key] for key in TRACKERS if key in saved},
                               ensure_ascii=False, separators=(",", ":")) + "\n")


TRACKERS = dict(lific=Lific, pad=Pad, beads=Beads, vikunja=Vikunja, gitea=Gitea, plane=Plane)


def main():
    global options
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--only", help="comma-separated: " + ",".join(TRACKERS))
    parser.add_argument("--binary", type=Path, help="Lific executable")
    parser.add_argument("--download", type=Path, help="the file a release offers, if it isn't the bare executable")
    parser.add_argument("--revision", help="source commit of the Lific executable")
    parser.add_argument("--provisional", action="store_true", help="mark Lific as a build that will change")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--tools-only", action="store_true", help="only fetch and count the MCP tool lists again")
    parser.add_argument("--cores", help="CPUs for trackers and client alike, such as 12-15,28-31")
    parser.add_argument("--lock", type=Path, help="hold this lock file during each trial")
    parser.add_argument("--output", type=Path, default=Path(__file__).with_name("weight.json"),
                        help="results file; trackers you didn't measure stay as they are")
    options = parser.parse_args()
    if not __debug__:
        parser.error("run without -O so checks are enabled")
    names = options.only.split(",") if options.only else list(TRACKERS)
    if unknown := set(names) - set(TRACKERS):
        parser.error(f"unknown tracker: {', '.join(unknown)}")
    if "lific" in names and not (options.binary and options.binary.is_file()):
        parser.error("supply the Lific executable with --binary")
    if options.cores:
        options.cpus = set()
        for part in options.cores.split(","):
            first, _, last = part.partition("-")
            options.cpus |= set(range(int(first), int(last or first) + 1))
    else:
        options.cpus = os.sched_getaffinity(0)
        options.cores = ",".join(map(str, sorted(options.cpus)))
    tiktoken.get_encoding("o200k_base")
    # Clean up when stopped, even from a background job that ignores Ctrl+C.
    for stop in (signal.SIGINT, signal.SIGTERM):
        signal.signal(stop, lambda number, _: sys.exit(128 + number))

    for name in names:
        with tempfile.TemporaryDirectory(prefix="weight-") as folder:
            work = Path(folder).resolve()
            tracker = TRACKERS[name](work)
            try:
                print(f"{tracker.name}: fetching", flush=True)
                tracker.prepare()
                runs = []
                if options.tools_only:
                    (work / "tools").mkdir()
                    fetch_tools(tracker, work / "tools")
                for n in range(0 if options.tools_only else options.runs):
                    root = work / f"trial-{n}"
                    root.mkdir()
                    with measuring():
                        print(f"{tracker.name} {tracker.version}: trial {n + 1} of {options.runs}", flush=True)
                        runs.append(trial(tracker, root, with_tools=n == 0))
            finally:
                if getattr(tracker, "proc", None) and tracker.proc.poll() is None:
                    tracker.stop()
                tracker.close()
        keep(options.output.with_name(options.output.stem + "-tools.json"), name, tracker.catalog)
        if tracker.opened:
            keep(options.output.with_name(options.output.stem + "-openings.json"), name, tracker.opened)
        results = json.loads(options.output.read_text()) if options.output.exists() else dict(trackers={})
        if options.tools_only:
            counted = results["trackers"][name]["summary"]["mcp"] = count_tools(tracker)
            print(tracker.name, json.dumps(counted), flush=True)
            options.output.write_text(json.dumps(results, indent=1) + "\n")
            continue
        summary = summarize(tracker, runs)
        show(tracker.name, summary)
        results["work"] = dict(issues=ISSUES, reads=READS, clients=CLIENTS, page=PAGE,
                               settle_seconds=SETTLE, idle_seconds=IDLE, quiet_seconds=QUIET)
        cpu = re.search(r"model name\s*: (.+)", Path("/proc/cpuinfo").read_text())[1]
        results["trackers"][name] = dict(
            name=tracker.name, version=tracker.version, date=today(),
            source=getattr(tracker, "url", getattr(tracker, "base", None)), **tracker.extra,
            machine=dict(cpu=cpu, cores=options.cores, kernel=platform.release(),
                         os=platform.freedesktop_os_release()["PRETTY_NAME"],
                         docker=run("docker", "version", "-f", "{{.Server.Version}}").strip()
                         if tracker.containers else None),
            summary=summary, runs=runs)
        results["trackers"] = {key: results["trackers"][key] for key in TRACKERS if key in results["trackers"]}
        options.output.write_text(json.dumps(results, indent=1) + "\n")


if __name__ == "__main__":
    main()
