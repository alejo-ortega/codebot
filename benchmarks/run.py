"""Linux pilot. Run from anywhere with python3 benchmarks/run.py."""
import hashlib
import json
import math
import os
import platform
import random
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/release/codebot"
TOOLS = ROOT / "target/bench-tools"
CTAGS = TOOLS / "ctags-6.1.0"
REPOS = {
    "requests": ("psf/requests", "v2.32.3", "0e322af87745eff34caffe4df68456ebc20d9068", "py"),
    "ripgrep": ("BurntSushi/ripgrep", "14.1.1", "4649aa9700619f94cf9c66876e9549d83420e16c", "rs"),
}
# One intended definition per task, including ambiguous names.
TARGETS = {
    "requests": {
        "Session": "src/requests/sessions.py:356",
        "send": "src/requests/sessions.py:673",
        "request": "src/requests/api.py:14",
        "prepare_request": "src/requests/sessions.py:457",
        "resolve_redirects": "src/requests/sessions.py:159",
        "HTTPAdapter": "src/requests/adapters.py:167",
        "Response": "src/requests/models.py:640",
        "RequestException": "src/requests/exceptions.py:12",
        "guess_json_utf": "src/requests/utils.py:957",
        "CaseInsensitiveDict": "src/requests/structures.py:13",
    },
    "ripgrep": {
        "Searcher": "crates/searcher/src/searcher/mod.rs:577",
        "SearcherBuilder": "crates/searcher/src/searcher/mod.rs:295",
        "Sink": "crates/searcher/src/sink.rs:102",
        "WalkBuilder": "crates/ignore/src/walk.rs:483",
        "GlobSet": "crates/globset/src/lib.rs:301",
        "RegexMatcher": "crates/regex/src/matcher.rs:367",
        "StandardBuilder": "crates/printer/src/standard.rs:102",
        "DirEntry": "crates/ignore/src/walk.rs:30",
        "main": "crates/core/main.rs:43",
        "build": "crates/globset/src/lib.rs:506",
    },
}
ROUNDS = 5


def output(*cmd, cwd=ROOT):
    return subprocess.check_output(cmd, cwd=cwd, text=True).strip()


def build():
    cargo = shutil.which("cargo") or Path.home() / ".cargo/bin/cargo"
    subprocess.run([cargo, "build", "--release", "--locked"], cwd=ROOT, check=True)
    if not (CTAGS / "readtags").exists() or not (CTAGS / "ctags").exists():
        TOOLS.mkdir(parents=True, exist_ok=True)
        archive = TOOLS / "ctags.tar.gz"
        url = "https://codeload.github.com/universal-ctags/ctags/tar.gz/refs/tags/v6.1.0"
        subprocess.run(["curl", "-fsSL", url, "-o", archive], check=True)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        if digest != "1eb6d46d4c4cace62d230e7700033b8db9ad3d654f2d4564e87f517d4b652a53":
            raise ValueError("Unexpected Ctags archive")
        subprocess.run(["tar", "-xf", archive], cwd=TOOLS, check=True)
        for cmd in ("./autogen.sh", "./configure --disable-external-sort", "make -j4 ctags readtags"):
            subprocess.run(cmd.split(), cwd=CTAGS, check=True)


def trial(repo, linked, name, ext, iteration, rows, rng):
    with tempfile.TemporaryDirectory() as home:
        env = dict(os.environ, HOME=home, XDG_DATA_HOME=home + "/data",
                   XDG_RUNTIME_DIR=home, XDG_STATE_HOME=home + "/state",
                   GIT_CONFIG_NOSYSTEM="1")
        tags = Path(home) / "tags"

        def run(*args, cwd=repo, tool=None, phase=None, query=None):
            start = time.perf_counter_ns()
            p = subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.PIPE)
            elapsed = time.perf_counter_ns() - start
            if p.returncode and not (args[0] == "rg" and p.returncode == 1):
                raise RuntimeError((args, p.returncode, p.stdout[:500]))
            if phase:
                rows.append(dict(repo=name, trial=iteration, tool=tool, phase=phase,
                                 ns=elapsed, bytes=len(p.stdout), query=query))
            return p.stdout.decode()

        def cb(*args, **kw):
            return json.loads(run(BIN, *args, "--json", tool="codebot", **kw))["data"]

        def index(phase, cwd=repo):
            stats = cb("index", "--lang", lang, phase=phase, cwd=cwd)
            rows[-1].update(parsed=stats["parsed"], hits=stats["cache_hits"])

        def lookup(tool, q):
            opts = dict(phase="lookup", query=q)
            if tool == "codebot":
                results = cb("search", q, "--limit", "10", **opts)["results"]
                return [f"{r['path']}:{r['start_line']}" for r in results]
            if tool == "ctags":
                text = run(CTAGS / "readtags", "-t", tags, "-", q, tool=tool, **opts)
                fields = [s.split("\t") for s in text.splitlines()]
                return [f"{Path(f[1])}:{f[2].split(';')[0]}" for f in fields]
            pattern = rf"^\s*(?:(?:pub(?:\([^)]*\))?|async|unsafe|const)\s+)*(?:fn|struct|enum|trait|class|def)\s+{q}\b"
            text = run("rg", "--no-config", "--sort", "path", "-nH", "-g", "*." + ext,
                       pattern, ".", tool=tool, **opts)
            return [":".join(line.split(":", 2)[:2]).removeprefix("./")
                    for line in text.splitlines()]

        lang = "python" if ext == "py" else "rust"
        cb("start")
        try:
            cb("add", ".")
            index("cold")
            run(CTAGS / "ctags", "--options=NONE", "-n", "--languages=" + lang.title(),
                "-f", tags, "-R", ".", phase="cold", tool="ctags")
            jobs = [(tool, q) for tool in ("codebot", "ctags", "rg")
                    for q in TARGETS[name] for _ in range(2)]
            rng.shuffle(jobs)
            for tool, q in jobs:
                locations = lookup(tool, q)
                target = TARGETS[name][q]
                rank = locations.index(target) + 1 if target in locations else None
                rows[-1].update(rank=rank, count=len(locations))
            index("unchanged")
            index("linked", linked)
            path = repo / next(iter(TARGETS[name].values())).split(":")[0]
            original = path.read_bytes()
            marker = "pilot_benchmark_marker"
            definition = f"def {marker}(): pass" if ext == "py" else f"fn {marker}() {{}}"
            try:
                path.write_bytes(original + f"\n{definition}\n".encode())
                index("edit")
                matches = cb("search", marker)["results"]
                if len(matches) != 1 or cb("search", marker, cwd=linked)["results"]:
                    raise ValueError("Failed refresh or worktree isolation")
            finally:
                path.write_bytes(original)
        finally:
            cb("stop")


def report(data):
    print("| Repo | Tool | Operation | n | Median ms | P95 ms | Hit@1 / Hit@5 | Mean bytes |")
    print("|---|---|---|---:|---:|---:|---:|---:|")
    for name in REPOS:
        for phase in ("cold", "unchanged", "linked", "edit", "lookup"):
            for tool in ("codebot", "ctags", "rg"):
                sample = [r for r in data["rows"] if (r["repo"], r["phase"], r["tool"])
                          == (name, phase, tool)]
                if not sample:
                    continue
                times = sorted(r["ns"] / 1e6 for r in sample)
                n = len(times)
                p95 = score = size = "—"
                if phase == "lookup":
                    p95 = f"{times[math.ceil(.95*n)-1]:.2f}"
                    score = " / ".join(f"{sum((r['rank'] or 999) <= k for r in sample)/n:.0%}"
                                       for k in (1, 5))
                    size = round(sum(r["bytes"] for r in sample) / n)
                print(f"| {name} | {tool} | {phase} | {n} | {median(times):.2f} | {p95} | {score} | {size} |")


def main():
    build()
    cpu = next((s.split(":")[-1].strip() for s in Path("/proc/cpuinfo").read_text().splitlines()
                if s.startswith("model name")), platform.machine())
    data = dict(cpu=cpu, kernel=platform.release(), python=platform.python_version(),
                revision=output("git", "rev-parse", "HEAD"), codebot=output(BIN, "--version"),
                rg=output("rg", "--version").splitlines()[0],
                ctags=output(CTAGS / "ctags", "--version").splitlines()[0],
                repos=REPOS, targets=TARGETS, rows=[])
    rng = random.Random(42)
    with tempfile.TemporaryDirectory() as tmp:
        for name, (slug, tag, sha, ext) in REPOS.items():
            repo = Path(tmp) / name
            linked = Path(tmp) / (name + "-linked")
            output("git", "clone", "-q", "--depth=1", "-b", tag, f"https://github.com/{slug}.git", repo)
            if output("git", "rev-parse", "HEAD", cwd=repo) != sha:
                raise ValueError("Unexpected revision")
            output("git", "worktree", "add", "-q", "--detach", linked, cwd=repo)
            for i in range(ROUNDS):
                trial(repo, linked, name, ext, i, data["rows"], rng)
    path = ROOT / "target/pilot.json"
    path.write_text(json.dumps(data) + "\n")
    print(path)
    report(data)


if __name__ == "__main__":
    if len(sys.argv) == 1:
        main()
    elif len(sys.argv) == 3 and sys.argv[1] == "--report":
        report(json.loads(Path(sys.argv[2]).read_text()))
    else:
        sys.exit("Usage: run.py [--report results.json]")
