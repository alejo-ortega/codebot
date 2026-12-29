"""Measure a release binary against a disposable copy of the pinned Vue checkout."""
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

from suite import ensure_repo

binary = Path(sys.argv[1]).resolve()
source = ensure_repo("vue")
samples = {}
counters = {}
sizes = {}


def measure(name, *args, cwd, env):
    start = time.perf_counter()
    data = subprocess.check_output([binary, *args], cwd=cwd, env=env)
    samples.setdefault(name, []).append((time.perf_counter() - start) * 1000)
    sizes[name] = len(data)
    if args[0] == "index":
        counters[name] = {k: v for k, v in json.loads(data)["data"].items() if k != "languages"}


for trial in range(3):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "repo"
        linked = Path(tmp) / "linked"
        env = dict(os.environ, HOME=tmp, USERPROFILE=tmp, XDG_RUNTIME_DIR=tmp,
                   XDG_DATA_HOME=tmp + "/data", XDG_STATE_HOME=tmp + "/state")
        subprocess.run(["git", "clone", "-q", source, root], check=True)
        options = dict(cwd=root, env=env)
        modern = b"--no-refresh" in subprocess.check_output([binary, "ask", "--help"], **options)
        try:
            start = time.perf_counter()
            if not modern:
                measure("start", "start", **options)
            measure("add", "add", ".", "--json", **options)
            samples.setdefault("startup+add", []).append((time.perf_counter() - start) * 1000)
            measure("cold", "index", "--json", **options)
            measure("first ask", "ask", "create renderer", **options)
            for _ in range(10):
                measure("status", "status", "--json", **options)
                measure("warm", "index", "--json", **options)
                for cmd, query in [("ask", "create renderer"), ("search", "createRenderer")]:
                    measure(cmd, cmd, query, **options)
                    if modern:
                        measure(cmd + " snapshot", cmd, query, "--no-refresh", **options)
            with (root / "packages/runtime-core/src/renderer.ts").open("a") as file:
                file.write("\nfunction addedDuringBenchmark() {}\n")
            measure("edit", "index", "--json", **options)
            subprocess.run(["git", "worktree", "add", "-q", "--detach", linked], check=True, **options)
            start = time.perf_counter()
            if not modern:
                measure("sync", "worktree", "sync", **options)
            measure("linked", "index", "--json", cwd=linked, env=env)
            samples.setdefault("discovery+linked", []).append((time.perf_counter() - start) * 1000)
        finally:
            subprocess.run([binary, "stop"], stdout=subprocess.DEVNULL, **options)

print(json.dumps(dict(ms={k: [round(statistics.median(v), 2),
                              round(sorted(v)[math.ceil(len(v) * .95) - 1], 2)]
                          for k, v in samples.items()}, bytes=sizes, counters=counters), indent=2))
