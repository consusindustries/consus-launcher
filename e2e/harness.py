"""End-to-end check of a Launcher tool against a fake gateway. See README.md.

    python3 e2e/harness.py opencode|cline|opencode-desktop [--capture] [--net-sample] [--keep]

run.sh and run.ps1 call this. Standard library only; macOS and Windows.
"""

import argparse
import json
import os
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
FAKE = HERE / "fake_gateway.py"
WINDOWS = os.name == "nt"
MAC = sys.platform == "darwin"

# Never a real key: the gateway is fake and listens on loopback only.
FAKE_KEY = "sk-fake-consus-TESTONLY-12345"
MARKER = "CONSUS-E2E-REPLY-7f3a9c"
PROMPT = "Reply with one short line."

# Which credential header each tool must send (VM runs, 2026-12-11), and the
# one it must not.
AUTH = {
    "opencode": ("x-api-key", "authorization"),
    "cline": ("authorization", "x-api-key"),
}

# Files a tool writes in the home folder outside its profile that the VM
# runs already found and documented (README, SECURITY.md). Relative to the
# temp home, with "/" separators. Anything else outside the profile fails.
KNOWN_OUTSIDE = [
    (".local/share/opentui/", "tree-sitter grammars of the TUI library (OpenCode 2.x, Cline): shared, downloaded on first highlight"),
    (".cache/opencode/", "OpenCode's cache: ripgrep when `rg` is missing, and an empty bin folder (2.x)"),
    (".config/opencode/", "OpenCode 1.x reads the person's own config folder too and may npm-install its plugin there; 2.x makes it empty"),
    (".npm/", "npm's cache, from that same OpenCode 1.x plugin install (seen on a fresh home, 2026-12-12)"),
    ("Consus/", "the working folder the Launcher starts terminal tools in"),
]

# Hosts a tool may reach besides the gateway (VM runs): GitHub release
# assets (ripgrep, grammars), the models.dev catalog and api.cline.bot
# (interactive Cline only), npm (OpenCode 1.x's plugin, once).
HOST_ALLOW = [
    "github.com", "raw.githubusercontent.com", "release-assets.githubusercontent.com",
    "objects.githubusercontent.com", "models.dev", "api.cline.bot", "registry.npmjs.org",
]

# The person's own folders for these tools. The run must leave them as
# they were (it runs in a temp home, so a change means a tool ignored HOME).
HOST_WATCH = [
    ".config/opencode", ".local/share/opencode", ".local/state/opencode", ".cache/opencode",
    ".local/share/opentui", ".cline", ".opencode-consus-gateway", ".cline-consus-gateway",
    ".opencode-desktop-consus-gateway", "Consus", "Library/Application Support/ai.opencode.desktop",
    "AppData/Roaming/opencode", "AppData/Local/opencode", "AppData/Roaming/cline",
]


class Result:
    def __init__(self):
        self.rows = []

    def add(self, check, ok, detail):
        self.rows.append((check, "PASS" if ok is True else ("SKIP" if ok is None else "FAIL"), detail))

    def failed(self):
        return any(s == "FAIL" for _, s, _ in self.rows)

    def table(self, title):
        w = max(len(c) for c, _, _ in self.rows)
        lines = [title, "-" * len(title)]
        for c, s, d in self.rows:
            lines.append(f"{c.ljust(w)}  {s:4}  {d}")
        return "\n".join(lines)


def real(p):
    return Path(os.path.realpath(p))


def rel(p, base):
    return Path(p).relative_to(base).as_posix()


# --- processes --------------------------------------------------------------

def processes():
    """{pid: (ppid, command)} for every process the user can see."""
    out = {}
    if WINDOWS:
        ps = ("Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId)`t$($_.ParentProcessId)`t$($_.Name) $($_.CommandLine)\" }")
        text = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, errors="replace").stdout
        for line in text.splitlines():
            parts = line.split("\t", 2)
            if len(parts) == 3 and parts[0].isdigit():
                out[int(parts[0])] = (int(parts[1] or 0), parts[2])
    else:
        text = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,command="], capture_output=True, text=True, errors="replace").stdout
        for line in text.splitlines():
            parts = line.split(None, 2)
            if len(parts) >= 2 and parts[0].isdigit():
                out[int(parts[0])] = (int(parts[1]), parts[2] if len(parts) > 2 else "")
    return out


def descendants(table, root):
    kids = {}
    for pid, (ppid, _) in table.items():
        kids.setdefault(ppid, []).append(pid)
    seen, todo = set(), [root]
    while todo:
        p = todo.pop()
        for c in kids.get(p, []):
            if c not in seen:
                seen.add(c)
                todo.append(c)
    return seen


def kill(pid):
    try:
        if WINDOWS:
            subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
        else:
            os.kill(pid, signal.SIGKILL)
    except OSError:
        pass


def connections(pids):
    """Remote (address, port) pairs the given processes hold now."""
    if not pids:
        return set()
    found = set()
    if WINDOWS:
        ids = ",".join(str(p) for p in pids)
        ps = f"Get-NetTCPConnection -OwningProcess {ids} -ErrorAction SilentlyContinue | ForEach-Object {{ \"$($_.RemoteAddress) $($_.RemotePort)\" }}"
        text = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, errors="replace").stdout
        for line in text.split("\n"):
            a = line.split()
            if len(a) == 2 and a[0] not in ("0.0.0.0", "::"):
                found.add((a[0], a[1]))
    else:
        text = subprocess.run(["lsof", "-nP", "-a", "-iTCP", "-p", ",".join(str(p) for p in pids)],
                              capture_output=True, text=True, errors="replace").stdout
        for m in re.finditer(r"->(?:\[([0-9a-fA-F:]+)\]|([0-9.]+)):(\d+)", text):
            found.add((m.group(1) or m.group(2), m.group(3)))
    return found


class Watcher(threading.Thread):
    """Samples the tool's process tree (and, if asked, its connections)
    while it runs, so children that outlive it can be found and ended."""

    def __init__(self, root_pid, net):
        super().__init__(daemon=True)
        self.root_pid, self.net = root_pid, net
        self.seen = {}  # pid -> command
        self.conns = set()
        self.stop = threading.Event()

    def sample(self):
        table = processes()
        pids = descendants(table, self.root_pid) | ({self.root_pid} if self.root_pid in table else set())
        for p in pids:
            self.seen.setdefault(p, table[p][1])
        if self.net:
            self.conns |= connections(pids)

    def run(self):
        while not self.stop.is_set():
            self.sample()
            self.stop.wait(1.0 if WINDOWS else 0.3)


# --- packet capture (CI only) -----------------------------------------------

class Capture:
    """tcpdump on macOS runners (passwordless sudo there): DNS answers and
    TCP SYNs, tagged with the process (-k NP). Never on a person's Mac: the
    harness refuses --capture unless CI=true. On Windows: the DNS client
    cache before and after, with the connection sampler."""

    def __init__(self, out):
        self.out, self.proc, self.dns_before = out, None, set()

    def start(self):
        if MAC:
            f, err = open(self.out / "capture.txt", "w"), open(self.out / "capture-stderr.txt", "w")
            filt = "(udp port 53) or (tcp[tcpflags] & tcp-syn != 0 and tcp[tcpflags] & tcp-ack == 0)"
            # lo0 so the gateway connection shows: the positive control.
            self.proc = subprocess.Popen(["sudo", "-n", "tcpdump", "-n", "-l", "-k", "NP", "-i", "pktap,lo0,en0", filt],
                                         stdout=f, stderr=err)
            time.sleep(2)
        elif WINDOWS:
            self.dns_before = self.dns_cache()

    def dns_cache(self):
        ps = "Get-DnsClientCache | ForEach-Object { \"$($_.Entry) $($_.Data)\" }"
        text = subprocess.run(["powershell", "-NoProfile", "-Command", ps], capture_output=True, text=True, errors="replace").stdout
        return {tuple(l.split()[:2]) for l in text.splitlines() if len(l.split()) >= 2}

    def stop(self):
        """Returns ({ip: name}, {(pid, ip, port)} SYNs, {(pid, name)} lookups)."""
        if MAC and self.proc:
            time.sleep(2)
            subprocess.run(["sudo", "-n", "kill", str(self.proc.pid)], capture_output=True)
            self.proc.wait(timeout=10)
            with open(self.out / "capture.txt", errors="replace") as f:
                return parse_capture(f)
        if WINDOWS:
            after = self.dns_cache()
            new = after - self.dns_before
            # The cache has no process: every name the machine looked up.
            return {d: e for e, d in new}, set(), {(None, e) for e, _ in new}
        return {}, set(), set()


def parse_capture(lines):
    """tcpdump -n -k NP text: ({ip: name}, {(pid, ip, port)} SYNs,
    {(pid, name)} lookups). An answer carries no name in this format, so it
    is paired with its query by DNS id; the asking process is the eproc
    (proc is mDNSResponder). Checked on the VM runs' captures."""
    qname, ip2name, syns, names = {}, {}, set(), set()
    for line in lines:
        tag = re.search(r"\(proc [^:]*:(\d+)(?:, eproc [^:]*:(\d+))?", line)
        if not tag:
            continue
        proc, eproc = int(tag.group(1)), int(tag.group(2)) if tag.group(2) else None
        q = re.search(r"\.53: (\d+)\+?(?: \[[^\]]*\])* \S+\? (\S+?)\.? \(", line)
        if q:
            qname[q.group(1)] = q.group(2)
            names.add((eproc or proc, q.group(2)))
            continue
        a = re.search(r"\.53 > \S+: (\d+)\S* \d+/\d+/\d+ (.*)$", line)
        if a:
            name = qname.get(a.group(1))
            if name:
                for ip in re.findall(r"\bA (\d+\.\d+\.\d+\.\d+)", a.group(2)) + re.findall(r"\bAAAA ([0-9a-f:]+)", a.group(2)):
                    ip2name[ip] = name
            continue
        sy = re.search(r" > ([0-9a-f.:]+)\.(\d+): Flags \[S", line)
        if sy:
            syns.add((proc, sy.group(1), sy.group(2)))
    return ip2name, syns, names


def allow_ips():
    """The allowlisted hosts' addresses now, to name what the connection
    sampler sees (it has no DNS names; --capture on macOS has)."""
    import socket
    out = {}
    for h in HOST_ALLOW:
        try:
            for info in socket.getaddrinfo(h, 443, proto=socket.IPPROTO_TCP):
                out[info[4][0]] = h
        except OSError:
            pass
    return out


def host_allowed(name):
    return any(name == h or name.endswith("." + h) for h in HOST_ALLOW)


def is_loopback(ip):
    return ip.startswith("127.") or ip in ("::1", "localhost")


# --- files ------------------------------------------------------------------

def walk(base):
    out = {}
    if not base.exists():
        return out
    for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
        for n in dirnames + filenames:
            p = Path(dirpath) / n
            try:
                st = p.lstat()
                out[p] = (st.st_mtime_ns, st.st_size)
            except OSError:
                pass
    return out


def key_hits(base):
    needles = [FAKE_KEY.encode(), FAKE_KEY.encode("utf-16-le")]
    hits = []
    for dirpath, _, filenames in os.walk(base):
        for n in filenames:
            p = Path(dirpath) / n
            try:
                if p.is_symlink() or not p.is_file():
                    continue
                data = p.read_bytes()
            except OSError:
                continue
            if any(k in data for k in needles):
                hits.append(p)
    return hits


def host_snapshot():
    home = Path.home()
    snap = {}
    for d in HOST_WATCH:
        p = home / d
        snap[d] = walk(p) if p.exists() else None
        if p.exists():
            st = p.lstat()
            snap[d][p] = (st.st_mtime_ns, st.st_size)
    return snap


# --- the run ----------------------------------------------------------------

def find_bin(tool):
    name = {"opencode": "opencode", "cline": "cline"}[tool]
    override = os.environ.get(f"CONSUS_E2E_{tool.upper()}_BIN")
    found = override or shutil.which(name)
    if not found:
        sys.exit(f"{name} is not on PATH (or set CONSUS_E2E_{tool.upper()}_BIN)")
    return Path(found)


def tool_env(launch, root, tool_bin):
    home, tmp = Path(launch["home"]), root / "tmp"
    if WINDOWS:
        sysroot = os.environ.get("SystemRoot", r"C:\Windows")
        env = {
            "USERPROFILE": str(home), "HOME": str(home),
            "HOMEDRIVE": home.drive, "HOMEPATH": str(home)[len(home.drive):],
            "APPDATA": str(home / "AppData" / "Roaming"), "LOCALAPPDATA": str(home / "AppData" / "Local"),
            "TEMP": str(tmp), "TMP": str(tmp), "SystemRoot": sysroot, "windir": sysroot,
            "ComSpec": os.environ.get("ComSpec", rf"{sysroot}\System32\cmd.exe"),
            "PATHEXT": os.environ.get("PATHEXT", ".COM;.EXE;.BAT;.CMD"),
            "USERNAME": os.environ.get("USERNAME", "e2e"),
        }
        for k in ("NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "OS", "SystemDrive", "ProgramData", "ProgramFiles"):
            if k in os.environ:
                env[k] = os.environ[k]
        Path(env["APPDATA"]).mkdir(parents=True, exist_ok=True)
        Path(env["LOCALAPPDATA"]).mkdir(parents=True, exist_ok=True)
        system = [rf"{sysroot}\System32", sysroot, rf"{sysroot}\System32\WindowsPowerShell\v1.0"]
    else:
        env = {"HOME": str(home), "TMPDIR": str(tmp) + "/", "LANG": "en_US.UTF-8", "TERM": "dumb",
               "USER": os.environ.get("USER", "e2e"), "LOGNAME": os.environ.get("USER", "e2e"), "SHELL": "/bin/zsh"}
        system = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    node = shutil.which("node")
    dirs = [str(tool_bin.parent)] + ([str(Path(node).parent)] if node else []) + system
    env["PATH"] = os.pathsep.join(dict.fromkeys(dirs))
    for name, value in launch["env"]:
        env[name] = value
    env[launch["key_var"]] = FAKE_KEY
    return env


def command(tool, tool_bin, args):
    cmd = [str(tool_bin)] + args
    if WINDOWS and tool_bin.suffix.lower() in (".cmd", ".bat"):
        cmd = ["cmd.exe", "/d", "/c"] + cmd
    return cmd


def run_tool(tool, tool_bin, env, cwd, out, timeout, net):
    args = ["run", PROMPT] if tool == "opencode" else [PROMPT]
    kw = {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP} if WINDOWS else {"start_new_session": True}
    with open(out / "stdout.txt", "wb") as so, open(out / "stderr.txt", "wb") as se:
        p = subprocess.Popen(command(tool, tool_bin, args), cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=so, stderr=se, **kw)
        w = Watcher(p.pid, net)
        w.start()
        timed_out = False
        try:
            code = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out, code = True, None
            for pid in [p.pid] + list(w.seen):
                kill(pid)
            p.wait(timeout=10)
        w.sample()
        w.stop.set()
        w.join()
    time.sleep(3)
    table = processes()
    left = {pid: cmd for pid, cmd in w.seen.items() if pid != p.pid and pid in table and table[pid][1] == cmd}
    for pid in left:
        kill(pid)
    return code, timed_out, left, w


def check_config(launch, res):
    """What the files say, for every tool (and all a GUI tool gets)."""
    tool, profile = launch["tool"], Path(launch["profile"])
    endpoint = os.environ["CONSUS_E2E_ENDPOINT"]
    model_ids = [m["id"] for m in json.loads(subprocess.run([sys.executable, "-I", str(FAKE), "--print-models"],
                                                             capture_output=True, text=True).stdout)["data"]]
    env = dict(launch["env"])
    problems = []
    if tool in ("opencode", "opencode-desktop"):
        doc = json.loads((profile / "opencode.json").read_text())
        p = doc.get("provider", {}).get("consus", {})
        want = {
            "provider.consus.options.baseURL": (p.get("options", {}).get("baseURL"), endpoint + "/v1"),
            "provider.consus.options.headers.x-api-key": (p.get("options", {}).get("headers", {}).get("x-api-key"), "{env:CONSUS_API_KEY}"),
            "enabled_providers": (doc.get("enabled_providers"), ["consus"]),
            "share": (doc.get("share"), "disabled"),
            "autoupdate": (doc.get("autoupdate"), False),
            "permission.webfetch": (doc.get("permission", {}).get("webfetch"), "deny"),
            "permission.websearch": (doc.get("permission", {}).get("websearch"), "deny"),
        }
        problems += [f"{k}={g!r}" for k, (g, w) in want.items() if g != w]
        for k in ("model", "small_model"):
            v = str(doc.get(k, ""))
            if not (v.startswith("consus/") and v[len("consus/"):] in model_ids):
                problems.append(f"{k}={v!r}")
        if "apiKey" in json.dumps(p):
            problems.append("provider has an apiKey")
        svc = json.loads((profile / "service.json").read_text())
        if tool == "opencode":
            if svc.get("disabled") is not True:
                problems.append("service.json disabled is not true")
            want_env = {"OPENCODE_CONFIG_DIR": str(profile), "OPENCODE_DB": str(profile / "opencode.db"),
                        "OPENCODE_DISABLE_AUTOUPDATE": "1", "OPENCODE_DISABLE_MODELS_FETCH": "1", "OPENCODE_DISABLE_FREE_MODELS": "1"}
        else:
            if svc.get("port") != launch["engine_port"]:
                problems.append(f"service.json port={svc.get('port')!r}")
            st = json.loads((profile / "desktop" / "opencode.settings").read_text())
            if st.get("keepServiceRunning") is not False or st.get("backgroundNoticeShown") is not True:
                problems.append("desktop/opencode.settings does not stop the engine with the app")
            if "--disable-http-cache" not in launch.get("app_args", []):
                problems.append("app is started without --disable-http-cache")
            for n in ("XDG_STATE_HOME", "CONSUS_API_KEY"):
                if n not in launch["scrub"]["exact"]:
                    problems.append(f"scrub misses {n}")
            want_env = {"OPENCODE_CONFIG_DIR": str(profile), "OPENCODE_DB": str(profile / "opencode.db"),
                        "XDG_STATE_HOME": str(profile / "state"), "OPENCODE_DISABLE_FREE_MODELS": "1", "OPENCODE_DISABLE_MODELS_FETCH": "1"}
    else:
        doc = json.loads((profile / "data" / "settings" / "providers.json").read_text())
        e = doc.get("providers", {}).get("openai-compatible", {})
        s = e.get("settings", {})
        if s.get("baseUrl") != endpoint + "/v1":
            problems.append(f"baseUrl={s.get('baseUrl')!r}")
        if s.get("model") not in model_ids:
            problems.append(f"model={s.get('model')!r}")
        if "apiKey" in s:
            problems.append("providers.json has an apiKey")
        if doc.get("lastUsedProvider") != "openai-compatible":
            problems.append("lastUsedProvider is not openai-compatible")
        g = json.loads((profile / "data" / "settings" / "global-settings.json").read_text())
        if "fetch_web_content" not in g.get("disabledTools", []) or g.get("telemetryOptOut") is not True:
            problems.append("global-settings.json does not turn web fetch and telemetry off")
        want_env = {"CLINE_DIR": str(profile), "CLINE_SANDBOX": "1", "CLINE_SANDBOX_DATA_DIR": str(profile / "data"),
                    "CLINE_TELEMETRY_DISABLED": "1", "CLINE_NO_AUTO_UPDATE": "1", "CLINE_SESSION_BACKEND_MODE": "local"}
    problems += [f"env {k}={env.get(k)!r}" for k, v in want_env.items() if env.get(k) != v]
    if not launch.get("wrote_config"):
        problems.append("the machine has OpenCode's managed config, so the Launcher writes none")
    res.add("config", not problems, "files and environment as the Launcher writes them" if not problems else "; ".join(problems))


def expected_model(launch):
    profile = Path(launch["profile"])
    if launch["tool"] == "cline":
        doc = json.loads((profile / "data" / "settings" / "providers.json").read_text())
        return doc["providers"]["openai-compatible"]["settings"]["model"], set()
    doc = json.loads((profile / "opencode.json").read_text())
    return doc["model"].split("/", 1)[1], {doc["small_model"].split("/", 1)[1]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("tool", choices=["opencode", "cline", "opencode-desktop"])
    ap.add_argument("--capture", action="store_true", help="packet capture with sudo tcpdump; CI runners only")
    ap.add_argument("--net-sample", action="store_true", help="sample the tool's connections (no sudo)")
    ap.add_argument("--keep", action="store_true", help="keep the temp folder")
    ap.add_argument("--timeout", type=int, default=180)
    a = ap.parse_args()
    if a.capture and os.environ.get("CI") != "true":
        sys.exit("--capture runs sudo tcpdump and is for CI runners only (CI=true). Use --net-sample locally.")
    if a.tool == "opencode-desktop" and not MAC:
        print("OpenCode Desktop is macOS only in the Launcher; nothing to check here.")
        return 0

    # CONSUS_E2E_TMP: where the temp folder goes (CI keeps it as evidence).
    root = real(tempfile.mkdtemp(prefix="consus-e2e-", dir=os.environ.get("CONSUS_E2E_TMP") or None))
    home, out = root / "home", root / "out"
    for d in (home, root / "tmp", out):
        d.mkdir()
    res = Result()
    host_before = host_snapshot()
    state = {"gw": None, "title": f"{a.tool} e2e ({platform.system()} {platform.machine()})"}

    def steps():
            # 1. the fake gateway
            port_file, gw_log = out / "port", out / "gateway.jsonl"
            gw_log.touch()
            gw = state["gw"] = subprocess.Popen([sys.executable, "-I", str(FAKE), "--port-file", str(port_file), "--log", str(gw_log)],
                                  env=dict(os.environ, CONSUS_E2E_EXPECT_KEY=FAKE_KEY))
            for _ in range(100):
                if port_file.exists():
                    break
                time.sleep(0.1)
            endpoint = f"http://127.0.0.1:{port_file.read_text().strip()}"
            os.environ["CONSUS_E2E_ENDPOINT"] = endpoint
            models = out / "models.json"
            models.write_text(subprocess.run([sys.executable, "-I", str(FAKE), "--print-models"], capture_output=True, text=True, check=True).stdout)

            # 2. the Launcher's own config and environment (src-tauri/src/tools/e2e_profile.rs)
            launch_file = out / "launch.json"
            entry_env = dict(os.environ, CONSUS_E2E_HOME=str(home), CONSUS_E2E_TOOL=a.tool,
                             CONSUS_E2E_MODELS=str(models), CONSUS_E2E_OUT=str(launch_file))
            r = subprocess.run(["cargo", "test", "--locked", "--lib", "--quiet", "e2e_profile::e2e_profile", "--", "--ignored", "--exact",
                                "tools::terminal::e2e_profile::e2e_profile"], cwd=REPO / "src-tauri", env=entry_env, capture_output=True, text=True)
            if r.returncode != 0 or not launch_file.exists():
                (out / "entry.txt").write_text(r.stdout + r.stderr)
                res.add("entry point", False, f"cargo test e2e_profile failed (see {out / 'entry.txt'})")
                return
            launch = json.loads(launch_file.read_text())
            if not launch.get("wrote_config"):
                res.add("config", False, "this machine has OpenCode's managed config, so the Launcher writes no opencode.json and the tool would follow that file; not run")
                return
            check_config(launch, res)
            profile, work = Path(launch["profile"]), Path(launch["workdir"])

            if a.tool == "opencode-desktop":
                # A GUI app: no run. The checks above are what the Launcher hands it.
                res.add("key on disk (c)", not key_hits(root), "fake key in no file" if not key_hits(root) else
                        "fake key in: " + ", ".join(rel(p, root) for p in key_hits(root)))
                outside = [rel(p, home) for p in walk(home) if not str(p).startswith(str(profile)) and p != work and not str(p).startswith(str(work))]
                res.add("files in profile (e)", not outside, "all under " + profile.name if not outside else "outside: " + ", ".join(outside))
                res.add("run", None, "check-only: OpenCode Desktop is a GUI app; the real-gateway VM run covers it")
                return

            # 3. the tool, non-interactive, from the Launcher's environment only
            tool_bin = find_bin(a.tool)
            env = tool_env(launch, root, tool_bin)
            before = walk(home)
            ver = subprocess.run(command(a.tool, tool_bin, ["--version"]), cwd=work, env=env, stdin=subprocess.DEVNULL,
                                 capture_output=True, text=True, errors="replace", timeout=60)
            version = (ver.stdout.strip() or ver.stderr.strip()).splitlines()[-1:] or ["?"]
            state["title"] += f", {tool_bin.name} {version[0]}"
            cap = Capture(out) if a.capture else None
            if cap:
                cap.start()
            code, timed_out, left, w = run_tool(a.tool, tool_bin, env, work, out, a.timeout, a.net_sample or a.capture)
            net = cap.stop() if cap else None
            text = (out / "stdout.txt").read_text(errors="replace") + (out / "stderr.txt").read_text(errors="replace")
            res.add("exit", code == 0 and not timed_out, "timed out" if timed_out else f"exit code {code}")

            # (a) the reply came back
            res.add("reply (a)", MARKER in text, "reply marker in the tool's output" if MARKER in text else "reply marker missing from the output")

            # (b) what the gateway saw
            reqs = [json.loads(l) for l in gw_log.read_text().splitlines() if l.strip()]
            chats = [q for q in reqs if q["method"] == "POST" and (q["path"].endswith("/chat/completions") or q["path"].endswith("/messages"))]
            want_h, not_h = AUTH[a.tool]
            main_model, extra = expected_model(launch)
            bad = []
            if not chats:
                bad.append("no chat request")
            for q in chats:
                h = q["auth"].get(want_h)
                if not h or not h.get("matches") or (want_h == "authorization" and h.get("scheme") != "Bearer"):
                    bad.append(f"#{q['n']} without the API key in {want_h}")
                if not_h in q["auth"]:
                    bad.append(f"#{q['n']} also sent {not_h}")
                if q.get("model") not in {main_model} | extra:
                    bad.append(f"#{q['n']} model {q.get('model')!r}")
                if q.get("capped"):
                    bad.append("request cap reached (a loop)")
            if chats and main_model not in {q.get("model") for q in chats}:
                bad.append(f"never asked {main_model}")
            how = "API key in x-api-key" if want_h == "x-api-key" else "API key as Authorization: Bearer"
            res.add("gateway (b)", not bad, f"{len(chats)} chat request(s), {how}, models {sorted({q.get('model') for q in chats})}" if not bad else "; ".join(sorted(set(bad))))

            # (c) the fake key in no file
            hits = key_hits(root)
            res.add("key on disk (c)", not hits, "fake key in no file under the temp root" if not hits else "fake key in: " + ", ".join(rel(p, root) for p in hits))

            # (d) nothing left running
            # Also anything still naming the temp folder (a detached daemon),
            # and a Cline hub record, which means a hub was started.
            for pid, (_, c) in processes().items():
                if str(root) in c and pid != os.getpid() and "fake_gateway" not in c and pid not in left:
                    left[pid] = c
                    kill(pid)
            if (profile / "data" / "locks" / "hub" / "production.json").exists():
                left[-1] = "a Cline hub record in the profile"
            res.add("processes (d)", not left, "no tool process left" if not left else
                    f"{len(left)} left and ended: " + "; ".join(c[:80] for c in left.values()))

            # (e) new files stayed in the profile
            after = walk(home)
            new = [p for p in after if p not in before]
            unknown, known = [], {}
            for p in new:
                r_ = rel(p, home)
                if str(p) == str(profile) or str(p).startswith(str(profile) + os.sep):
                    continue
                hit = next((k for k, _ in KNOWN_OUTSIDE if (r_ + "/").startswith(k)), None)
                if not hit and any(k.startswith(r_ + "/") for k, _ in KNOWN_OUTSIDE):
                    continue  # a parent folder of a known exception
                if hit:
                    known.setdefault(hit, 0)
                    known[hit] += 1
                else:
                    unknown.append(r_)
            top = sorted({u.split("/")[0] + ("/" + u.split("/")[1] if u.count("/") else "") for u in unknown})
            note = ", ".join(f"{k} ({n}, known)" for k, n in sorted(known.items()))
            res.add("files in profile (e)", not unknown, ("only in the profile" + (f"; also {note}" if note else "")) if not unknown else
                    "outside the profile: " + ", ".join(top[:8]) + (f"; known: {note}" if note else ""))
            tmp_new = sum(1 for _ in walk(root / "tmp"))
            if tmp_new:
                res.add("temp files", True, f"{tmp_new} entries in the run's TMPDIR (info)")

            # network, if asked
            if net is not None or a.net_sample:
                ip2name, syns, names = net or ({}, set(), set())
                ip2name = {**allow_ips(), **ip2name}
                remote = {(ip, port) for ip, port in w.conns if not is_loopback(ip)}
                remote |= {(ip, port) for pid, ip, port in syns if pid in w.seen and not is_loopback(ip)}
                named = sorted({ip2name.get(ip, ip) for ip, _ in remote} | {n for pid, n in names if n and pid in w.seen})
                outside = [n for n in named if not host_allowed(n) and not is_loopback(n)]
                machine = sorted({n for pid, n in names if pid is None} - set(named))
                extra = f"; looked up on the machine meanwhile (any process): {', '.join(machine[:10])}" if machine else ""
                if a.capture and MAC:
                    port = port_file.read_text().strip()
                    seen_gw = any(pid in w.seen and is_loopback(ip) and p_ == port for pid, ip, p_ in syns)
                    res.add("capture works", seen_gw, "the capture saw the tool connect to the gateway" if seen_gw else
                            "the capture did not see the gateway connection, so it proves nothing (see out/capture-stderr.txt)")
                res.add("network", not outside, ("only the gateway on loopback" if not named else "reached: " + ", ".join(named)) + extra if not outside else
                        "not on the allowlist: " + ", ".join(outside))

    try:
        steps()
    except Exception as e:  # report, never hide
        res.add("harness", False, f"{type(e).__name__}: {e}")
    finally:
        gw = state["gw"]
        if gw:
            gw.terminate()
            try:
                gw.wait(timeout=5)
            except subprocess.TimeoutExpired:
                gw.kill()
        host_after = host_snapshot()
        changed = [d for d in HOST_WATCH if host_before[d] != host_after[d]]
        res.add("own folders (f)", not changed, "the person's own tool folders unchanged" if not changed else "changed: " + ", ".join(changed))
    return finish(res, state["title"], root, a.keep)


def finish(res, title, root, keep):
    print(res.table(title))
    (root / "out" / "result.json").write_text(json.dumps({"title": title, "rows": res.rows}, indent=2))
    if keep or res.failed():
        print(f"\nEvidence kept in {root} (fake key only; delete when done)")
    else:
        shutil.rmtree(root, ignore_errors=True)
    return 1 if res.failed() else 0


if __name__ == "__main__":
    sys.exit(main())
