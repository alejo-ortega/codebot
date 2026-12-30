"""Collect native CLI responses for manual review. See benchmarks/README.md."""
import argparse
import json
import os
import platform
import random
import shutil
import subprocess
import tempfile
import time
from pathlib import Path
from statistics import median

from run import BIN, REPOS, ROOT, TARGETS, TOOLS, output

CASES = {
    "requests": (*REPOS["requests"][:3], "HTTPAdapter", TARGETS["requests"]["HTTPAdapter"]),
    "ripgrep": (*REPOS["ripgrep"][:3], "Searcher", TARGETS["ripgrep"]["Searcher"]),
    "gin": ("gin-gonic/gin", "v1.10.0", "75ccf94d605a05fe24817fc2f166f6f2959d5cea",
            "ServeHTTP", "gin.go:583"),
    "vue": ("vuejs/core", "v3.5.13", "6eb29d345aa73746207f80c89ee8b37ff7b949c9",
            "reactive", "packages/reactivity/src/reactive.ts:92"),
    "django": ("django/django", "5.1", "373cb3037fe4e67adbac9ac43340391e859aa957",
               "QuerySet", "django/db/models/query.py:293"),
    "commons-lang": ("apache/commons-lang", "rel/commons-lang-3.22.0", "562de6e40e0742f471adefcf05bd4b273d995028",
                     "StringUtils", "src/main/java/org/apache/commons/lang3/StringUtils.java:142"),
    "newtonsoft": ("JamesNK/Newtonsoft.Json", "13.0.4", "4e13299d4b0ec96bd4df9954ef646bd2d1b5bf2a",
                   "JsonSerializer", "Src/Newtonsoft.Json/JsonSerializer.cs:49"),
    "fmt": ("fmtlib/fmt", "12.2.1", "208219daff58f2a7438f6931cc2ddc358acf33ef",
            "format_error", "include/fmt/format.h:954"),
    "composer": ("composer/composer", "2.11.4", "d55fa03e49a8196d671e0a2ad8358b642ae85f2e",
                 "Installer", "src/Composer/Installer.php:84"),
    "jekyll": ("jekyll/jekyll", "v4.4.1", "1f319fb273b6cdf876bc6edd38d7477935cdda8c",
               "Site", "lib/jekyll/site.rb:4"),
}
NODE = TOOLS / "graph/node_modules/.bin"
COMMANDS = {
    "codebot": (BIN, ["index", "--json"], ["search", "{}", "--limit", "10", "--format", "locations", "--json"]),
    "trail": (NODE / "trail", ["build"], ["grep", "{}", "--fixed", "--json"]),
    "codegraph": (NODE / "codegraph", ["init"], ["query", "{}", "--limit", "10", "--json"]),
    "graphify": (TOOLS / "graphify/bin/graphify", ["extract", ".", "--code-only"],
                 ["query", "{}", "--budget", "1500"]),
    "rg": ("rg", None, ["--no-config", "-nHFw", "--sort", "path", "{}", "."]),
}


def collect(source, folder, tool, query, repeats):
    exe, build, lookup = COMMANDS[tool]
    folder.mkdir()
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp) / "repo"
        output("git", "clone", "-q", "--no-local", "--depth=1", source, work)
        env = dict(PATH=os.environ["PATH"], HOME=tmp, XDG_RUNTIME_DIR=tmp,
                   XDG_DATA_HOME=tmp + "/data", XDG_STATE_HOME=tmp + "/state",
                   LANG="C.UTF-8", NO_COLOR="1", CI="1", GIT_CONFIG_NOSYSTEM="1")

        def call(label, args):
            cmd = [str(exe), *args]
            start = time.perf_counter_ns()
            p = subprocess.run(cmd, cwd=work, env=env, capture_output=True,
                               stdin=subprocess.DEVNULL)
            ms = (time.perf_counter_ns() - start) / 1e6
            (folder / f"{label}.out").write_bytes(p.stdout)
            (folder / f"{label}.err").write_bytes(p.stderr)
            row = dict(phase=label, command=cmd, ms=ms, exit=p.returncode, bytes=len(p.stdout))
            with (folder / "events.jsonl").open("a") as log:
                print(json.dumps(row), file=log)
            print(folder.name, label, f"{ms:.2f} ms", "exit", p.returncode, flush=True)
            return p.returncode == 0

        if tool == "codebot" and not call("start", ["start"]):
            return False
        try:
            if tool == "codebot" and not call("add", ["add", "."]):
                return False
            if build and not call("build", build):
                return False
            return all(call(f"lookup-{i}", [a.format(query) for a in lookup])
                       for i in range(repeats))
        finally:
            if tool == "codebot":
                call("stop", ["stop"])


def report(dest):
    meta = json.loads((dest / "run.json").read_text())
    print(f"{meta['repo']} {meta['commit']} · {meta['query']} → {meta['target']}")
    print("| Tool | Builds | Median build ms | Lookups | Median lookup ms | Median bytes |")
    print("|---|---:|---:|---:|---:|---:|")
    for tool in meta["tools"]:
        rows = [json.loads(line) for log in dest.glob(f"*-{tool}/events.jsonl")
                for line in log.read_text().splitlines()]
        builds = [r["ms"] for r in rows if r["phase"] == "build" and not r["exit"]]
        queries = [r for r in rows if r["phase"].startswith("lookup-") and not r["exit"]]
        trials = meta["trials"]
        total = trials * meta["lookups"]
        count = "—" if tool == "rg" else f"{len(builds)}/{trials}"
        build_ms = f"{median(builds):.2f}" if builds else "—"
        ms = f"{median(r['ms'] for r in queries):.2f}" if queries else "—"
        size = median(r["bytes"] for r in queries) if queries else "—"
        print(f"| {tool} | {count} | {build_ms} | {len(queries)}/{total} | {ms} | {size} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, help="Summarize an existing comparison directory")
    parser.add_argument("--repo", choices=CASES, default="requests")
    parser.add_argument("--tools", choices=COMMANDS, nargs="+", default=["codebot", "rg"])
    parser.add_argument("--trials", type=int, default=1)
    parser.add_argument("--lookups", type=int, default=3)
    args = parser.parse_args()
    if args.report:
        report(args.report)
        return
    if min(args.trials, args.lookups) < 1 or len(set(args.tools)) != len(args.tools):
        parser.error("Use positive counts and distinct tools")
    if "codebot" in args.tools:
        cargo = shutil.which("cargo") or Path.home() / ".cargo/bin/cargo"
        subprocess.run([cargo, "build", "--locked", "--release"], cwd=ROOT, check=True)
    versions = {}
    for tool in args.tools:
        exe = COMMANDS[tool][0]
        if not shutil.which(exe):
            parser.error(f"Missing {exe}; see benchmarks/README.md")
        if tool in ("trail", "codegraph"):
            pkg = "@trailhq/trail-code" if tool == "trail" else "@colbymchenry/codegraph"
            versions[tool] = json.loads((NODE.parent / pkg / "package.json").read_text())["version"]
        elif tool == "graphify":
            versions[tool] = output(exe.parent / "python", "-c",
                                    "import importlib.metadata as m; print(m.version('graphifyy'))")
        else:
            versions[tool] = output(exe, "--version").splitlines()[0]
    slug, tag, sha, query, target = CASES[args.repo]
    dest = ROOT / "target/comparisons" / f"{args.repo}-{time.time_ns()}"
    dest.mkdir(parents=True)
    print(dest, flush=True)
    meta = dict(vars(args), versions=versions, host=platform.platform(), slug=slug, tag=tag,
                commit=sha, query=query, target=target, codebot_revision=output("git", "rev-parse", "HEAD"))
    (dest / "run.json").write_text(json.dumps(meta, indent=2) + "\n")
    rng = random.Random(42)
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "source"
        output("git", "clone", "-q", "--depth=1", "-b", tag, f"https://github.com/{slug}.git", source)
        if output("git", "rev-parse", "HEAD", cwd=source) != sha:
            raise ValueError("Unexpected revision")
        for i in range(args.trials):
            for tool in rng.sample(args.tools, len(args.tools)):
                folder = dest / f"{i+1}-{tool}"
                if not collect(source, folder, tool, query, args.lookups):
                    failures.append(folder.name)
    report(dest)
    if failures:
        raise SystemExit(f"Check .err and .out files in {dest}: {failures}")


if __name__ == "__main__":
    main()
