"""Comprehensive multi-repo benchmark comparing codebot against ctags, rg, trail, codegraph, and graphify.

Measures:
  1. Cold index build latency, peak RSS memory (including codebot server VmHWM), disk footprint, and time to first answer.
  2. Multi-query bare definition lookups (8 verified targets per repo): Hit@1, Hit@5, File@5, median/P95 ms, median stdout bytes.
  3. Qualified name lookups (2 verified Type.method targets per repo): Hit@1, Hit@5, median ms, median stdout bytes.
  4. Negative / missing symbol lookups (2 nonexistent names per repo): zero false positives and median ms.
  5. Incremental developer workflow: unchanged re-index, 1-file edit refresh (+ verification), and linked Git worktree indexing.
  6. Natural-language task queries (8 verified questions per repo): exact/file rank of acceptable
     answers, latency and stdout bytes. Only tools with a native natural-language interface run it
     (codebot ask, trail ask, codegraph context, graphify query); ctags and rg are unsupported.

Scoring for task queries: each tool's native output is parsed into an ordered path:line list.
exact_rank is the 1-based position of the first line matching any manually verified acceptable
target; file_rank is the first position hitting any target's file. Both feed Hit@1/Hit@5/File@5.

Run:
  python3 benchmarks/suite.py --repos requests gin ripgrep vue django commons-lang newtonsoft fmt composer jekyll --trials 3
  python3 benchmarks/suite.py --report benchmarks/suite-results.json
"""
import argparse
import fcntl
import json
import math
import os
import platform
import random
import re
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
NODE = TOOLS / "graph/node_modules/.bin"
GRAPHIFY = TOOLS / "graphify/bin/graphify"
REPO_CACHE = ROOT / "target/bench-repos"

ALL_TOOLS = ("codebot", "ctags", "rg", "trail", "codegraph", "graphify")

# Pinned OSS repositories spanning nine languages and ~120 to ~6,815 tracked files.
REPOS = {
    "requests": {
        "slug": "psf/requests",
        "tag": "v2.32.3",
        "sha": "0e322af87745eff34caffe4df68456ebc20d9068",
        "lang": "python",
        "edit_file": "src/requests/utils.py",
        "edit_snippet": "\ndef bench_edit_marker_fn():\n    return 1\n",
        "bare": {
            "Session": ["src/requests/sessions.py:356"],
            "send": ["src/requests/sessions.py:673"],
            "request": ["src/requests/api.py:14"],
            "prepare_request": ["src/requests/sessions.py:457"],
            "resolve_redirects": ["src/requests/sessions.py:159"],
            "HTTPAdapter": ["src/requests/adapters.py:167"],
            "Response": ["src/requests/models.py:640"],
            "CaseInsensitiveDict": ["src/requests/structures.py:13"],
        },
        "qualified": {
            "Session.send": ["src/requests/sessions.py:673"],
            "HTTPAdapter.send": ["src/requests/adapters.py:613"],
        },
    },
    "gin": {
        "slug": "gin-gonic/gin",
        "tag": "v1.10.0",
        "sha": "75ccf94d605a05fe24817fc2f166f6f2959d5cea",
        "lang": "go",
        "edit_file": "utils.go",
        "edit_snippet": "\nfunc bench_edit_marker_fn() int { return 1 }\n",
        "bare": {
            "Engine": ["gin.go:89"],
            "Context": ["context.go:55"],
            "RouterGroup": ["routergroup.go:55"],
            "ServeHTTP": ["gin.go:583"],
            "Run": ["gin.go:389"],
            "Default": ["gin.go:221"],
            "Recovery": ["recovery.go:33"],
            "Logger": ["logger.go:191"],
        },
        "qualified": {
            "Engine.ServeHTTP": ["gin.go:583"],
            "Context.Next": ["context.go:182"],
        },
    },
    "ripgrep": {
        "slug": "BurntSushi/ripgrep",
        "tag": "14.1.1",
        "sha": "4649aa9700619f94cf9c66876e9549d83420e16c",
        "lang": "rust",
        "edit_file": "crates/globset/src/lib.rs",
        "edit_snippet": "\npub fn bench_edit_marker_fn() -> i32 { 1 }\n",
        "bare": {
            "Searcher": ["crates/searcher/src/searcher/mod.rs:577"],
            "SearcherBuilder": ["crates/searcher/src/searcher/mod.rs:295"],
            "Sink": ["crates/searcher/src/sink.rs:102"],
            "WalkBuilder": ["crates/ignore/src/walk.rs:483"],
            "GlobSet": ["crates/globset/src/lib.rs:301"],
            "RegexMatcher": ["crates/regex/src/matcher.rs:367"],
            "StandardBuilder": ["crates/printer/src/standard.rs:102"],
            "DirEntry": ["crates/ignore/src/walk.rs:30"],
        },
        "qualified": {
            "Searcher.search_path": ["crates/searcher/src/searcher/mod.rs:623"],
            "WalkBuilder.new": ["crates/ignore/src/walk.rs:526"],
        },
    },
    "vue": {
        "slug": "vuejs/core",
        "tag": "v3.5.13",
        "sha": "6eb29d345aa73746207f80c89ee8b37ff7b949c9",
        "lang": "typescript",
        "edit_file": "packages/reactivity/src/reactive.ts",
        "edit_snippet": "\nexport function bench_edit_marker_fn(): number { return 1 }\n",
        "bare": {
            "reactive": [
                "packages/reactivity/src/reactive.ts:91",
                "packages/reactivity/src/reactive.ts:92",
            ],
            "ref": [
                "packages/reactivity/src/ref.ts:55",
                "packages/reactivity/src/ref.ts:58",
                "packages/reactivity/src/ref.ts:59",
            ],
            "computed": [
                "packages/reactivity/src/computed.ts:189",
                "packages/reactivity/src/computed.ts:193",
                "packages/reactivity/src/computed.ts:197",
            ],
            "watch": ["packages/reactivity/src/watch.ts:120"],
            "ReactiveEffect": ["packages/reactivity/src/effect.ts:86"],
            "effect": ["packages/reactivity/src/effect.ts:476"],
            "ComputedRefImpl": ["packages/reactivity/src/computed.ts:47"],
            "createRenderer": ["packages/runtime-core/src/renderer.ts:312"],
        },
        "qualified": {
            "ReactiveEffect.run": ["packages/reactivity/src/effect.ts:150"],
            "ReactiveEffect.stop": ["packages/reactivity/src/effect.ts:182"],
        },
    },
    "commons-lang": {
        "slug": "apache/commons-lang",
        "tag": "rel/commons-lang-3.22.0",
        "sha": "562de6e40e0742f471adefcf05bd4b273d995028",
        "lang": "java",
        "edit_file": "src/main/java/org/apache/commons/lang3/BooleanUtils.java",
        "edit_snippet": "\nclass BenchEditMarkerType { void bench_edit_marker_fn() { } }\n",
        "bare": {
            "StringUtils": ["src/main/java/org/apache/commons/lang3/StringUtils.java:142"],
            "ObjectUtils": ["src/main/java/org/apache/commons/lang3/ObjectUtils.java:64"],
            "ArrayUtils": ["src/main/java/org/apache/commons/lang3/ArrayUtils.java:61"],
            "Validate": ["src/main/java/org/apache/commons/lang3/Validate.java:52"],
            "RandomStringUtils": ["src/main/java/org/apache/commons/lang3/RandomStringUtils.java:81"],
            "ClassUtils": ["src/main/java/org/apache/commons/lang3/ClassUtils.java:52"],
            "BooleanUtils": ["src/main/java/org/apache/commons/lang3/BooleanUtils.java:41"],
            "StringEscapeUtils": ["src/main/java/org/apache/commons/lang3/StringEscapeUtils.java:47"],
        },
        "qualified": {
            "StringUtils.isBlank": ["src/main/java/org/apache/commons/lang3/StringUtils.java:3607"],
            "ObjectUtils.defaultIfNull": ["src/main/java/org/apache/commons/lang3/ObjectUtils.java:540"],
        },
    },
    "newtonsoft": {
        "slug": "JamesNK/Newtonsoft.Json",
        "tag": "13.0.4",
        "sha": "4e13299d4b0ec96bd4df9954ef646bd2d1b5bf2a",
        "lang": "csharp",
        "edit_file": "Src/Newtonsoft.Json/JsonSerializerSettings.cs",
        "edit_snippet": "\ninternal class BenchEditMarkerType { public void bench_edit_marker_fn() { } }\n",
        "bare": {
            "JsonSerializer": ["Src/Newtonsoft.Json/JsonSerializer.cs:49"],
            "JsonConvert": ["Src/Newtonsoft.Json/JsonConvert.cs:53"],
            "JsonReader": ["Src/Newtonsoft.Json/JsonReader.cs:41"],
            "JsonWriter": ["Src/Newtonsoft.Json/JsonWriter.cs:46"],
            "JObject": ["Src/Newtonsoft.Json/Linq/JObject.cs:56"],
            "JToken": ["Src/Newtonsoft.Json/Linq/JToken.cs:55"],
            "JsonTextReader": ["Src/Newtonsoft.Json/JsonTextReader.cs:57"],
            "JsonSerializerSettings": ["Src/Newtonsoft.Json/JsonSerializerSettings.cs:46"],
        },
        "qualified": {
            "JsonTextReader.Read": ["Src/Newtonsoft.Json/JsonTextReader.cs:414"],
            "JObject.Parse": [
                "Src/Newtonsoft.Json/Linq/JObject.cs:450",
                "Src/Newtonsoft.Json/Linq/JObject.cs:468",
            ],
        },
    },
    "fmt": {
        "slug": "fmtlib/fmt",
        "tag": "12.2.1",
        "sha": "208219daff58f2a7438f6931cc2ddc358acf33ef",
        "lang": "cpp",
        "edit_file": "src/format.cc",
        "edit_snippet": "\nvoid bench_edit_marker_fn() { }\n",
        "bare": {
            "format_error": ["include/fmt/format.h:954"],
            "basic_memory_buffer": ["include/fmt/format.h:779"],
            "writer": ["include/fmt/format.h:912"],
            "string_buffer": ["include/fmt/format.h:934"],
            "buffer": ["include/fmt/base.h:1746"],
            "parse_context": ["include/fmt/base.h:833"],
            "runtime_format_string": ["include/fmt/base.h:2667"],
            "format_system_error": ["include/fmt/format-inl.h:1440"],
        },
        "qualified": {
            "basic_memory_buffer.resize": ["include/fmt/format.h:889"],
            "writer.print": ["include/fmt/format.h:926"],
        },
    },
    "composer": {
        "slug": "composer/composer",
        "tag": "2.11.4",
        "sha": "d55fa03e49a8196d671e0a2ad8358b642ae85f2e",
        "lang": "php",
        "edit_file": "src/Composer/Config.php",
        "edit_snippet": "\nfunction bench_edit_marker_fn() { }\n",
        "bare": {
            "Application": ["src/Composer/Console/Application.php:57"],
            "Installer": ["src/Composer/Installer.php:84"],
            "ComposerRepository": ["src/Composer/Repository/ComposerRepository.php:53"],
            "Locker": ["src/Composer/Package/Locker.php:38"],
            "AutoloadGenerator": ["src/Composer/Autoload/AutoloadGenerator.php:43"],
            "Solver": ["src/Composer/DependencyResolver/Solver.php:24"],
            "Config": ["src/Composer/Config.php:29"],
            "Factory": ["src/Composer/Factory.php:53"],
        },
        "qualified": {
            "Installer.run": ["src/Composer/Installer.php:264"],
            "Factory.createComposer": ["src/Composer/Factory.php:283"],
        },
    },
    "jekyll": {
        "slug": "jekyll/jekyll",
        "tag": "v4.4.1",
        "sha": "1f319fb273b6cdf876bc6edd38d7477935cdda8c",
        "lang": "ruby",
        "edit_file": "lib/jekyll/utils.rb",
        "edit_snippet": "\ndef bench_edit_marker_fn\nend\n",
        "bare": {
            "Site": ["lib/jekyll/site.rb:4"],
            "Page": ["lib/jekyll/page.rb:4"],
            "Document": ["lib/jekyll/document.rb:4"],
            "Renderer": ["lib/jekyll/renderer.rb:4"],
            "Converter": ["lib/jekyll/converter.rb:4"],
            "Configuration": ["lib/jekyll/configuration.rb:4"],
            "Collection": ["lib/jekyll/collection.rb:4"],
            "Plugin": ["lib/jekyll/plugin.rb:4"],
        },
        "qualified": {
            "Site.process": ["lib/jekyll/site.rb:74"],
            "Renderer.run": ["lib/jekyll/renderer.rb:52"],
        },
    },
    "django": {
        "slug": "django/django",
        "tag": "5.1",
        "sha": "373cb3037fe4e67adbac9ac43340391e859aa957",
        "lang": "python",
        "edit_file": "django/db/models/query.py",
        "edit_snippet": "\ndef bench_edit_marker_fn():\n    return 1\n",
        "bare": {
            "QuerySet": ["django/db/models/query.py:293"],
            "Model": ["django/db/models/base.py:459"],
            "HttpRequest": ["django/http/request.py:52"],
            "HttpResponse": ["django/http/response.py:364"],
            "BaseHandler": ["django/core/handlers/base.py:20"],
            "MigrationExecutor": ["django/db/migrations/executor.py:10"],
            "URLResolver": ["django/urls/resolvers.py:493"],
            "Template": ["django/template/base.py:138"],
        },
        "qualified": {
            "QuerySet.filter": ["django/db/models/query.py:1470"],
            "URLResolver.resolve": ["django/urls/resolvers.py:660"],
        },
    },
}

MISSING_QUERIES = ["NonExistentBenchSymbolAlpha", "MissingBenchTargetBeta99"]
MARKER = "bench_edit_marker_fn"

def load_task_corpus():
    data = json.loads((ROOT / "benchmarks/tasks.json").read_text())
    return data["repos"]


# Realistic task-style questions with manually verified acceptable answers. Every
# target is a definition span a reviewer agrees answers the question. A returned
# line inside the span is an exact hit; the span bounds the source an agent would
# otherwise need to read.
TASKS = load_task_corpus()

# Tools with a native natural-language query interface. ctags and rg only match
# literal symbols or text, so they are measured as unsupported rather than faked.
TASK_QUERY_TOOLS = ("codebot", "trail", "codegraph", "graphify")


def output(*cmd, cwd=ROOT):
    return subprocess.check_output(cmd, cwd=cwd, text=True).strip()


def dir_size_bytes(path: Path) -> int:
    if not path.exists():
        return 0
    if path.is_file():
        return path.stat().st_size
    total = 0
    for f in path.rglob("*"):
        try:
            if f.is_file() and not f.is_symlink():
                total += f.stat().st_size
        except OSError:
            pass
    return total


def read_vmhwm_kb(pid: int) -> int:
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1])
    except OSError:
        pass
    return 0


def run_measured(cmd, cwd, env, timeout=300):
    """Run subprocess and measure wall-clock ms, stdout/stderr bytes, exit code, and child peak RSS KiB."""
    start = time.perf_counter_ns()
    p = subprocess.Popen(
        [str(c) for c in cmd],
        cwd=cwd,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        stdin=subprocess.DEVNULL,
    )
    timed_out = False
    rss_kb = 0
    try:
        # Read pipes while process runs; wait4 collects per-child rusage on Linux.
        out, err = p.communicate(timeout=timeout)
        rc = p.returncode
        # Note: communicate() already reaped the child, so we fall back to /usr/bin/time if needed.
    except subprocess.TimeoutExpired:
        timed_out = True
        p.kill()
        out, err = p.communicate()
        rc = -9
    ms = (time.perf_counter_ns() - start) / 1e6
    return dict(
        ms=ms,
        exit=rc,
        timed_out=timed_out,
        bytes=len(out),
        stderr_bytes=len(err),
        stdout=out.decode(errors="replace"),
        stderr=err.decode(errors="replace"),
        rss_kb=rss_kb,
    )


def run_with_rss(cmd, cwd, env, timeout=300):
    """Run command via python os.wait4 wrapper (or /proc polling) to capture exact peak RSS KiB without extra deps."""
    start = time.perf_counter_ns()
    with tempfile.TemporaryFile() as out_f, tempfile.TemporaryFile() as err_f:
        p = subprocess.Popen(
            [str(c) for c in cmd],
            cwd=cwd,
            env=env,
            stdout=out_f,
            stderr=err_f,
            stdin=subprocess.DEVNULL,
        )
        timed_out = False
        rss_kb = 0
        deadline = time.monotonic() + timeout
        while True:
            pid, status, rusage = os.wait4(p.pid, os.WNOHANG)
            if pid != 0:
                rss_kb = rusage.ru_maxrss
                if os.WIFEXITED(status):
                    rc = os.WEXITSTATUS(status)
                elif os.WIFSIGNALED(status):
                    rc = -os.WTERMSIG(status)
                else:
                    rc = 1
                break
            if time.monotonic() > deadline:
                timed_out = True
                p.kill()
                _, _, rusage = os.wait4(p.pid, 0)
                rss_kb = rusage.ru_maxrss
                rc = -9
                break
            time.sleep(0.005)
        ms = (time.perf_counter_ns() - start) / 1e6
        out_f.seek(0)
        err_f.seek(0)
        out = out_f.read()
        err = err_f.read()
    return dict(
        ms=ms,
        exit=rc,
        timed_out=timed_out,
        bytes=len(out),
        stderr_bytes=len(err),
        stdout=out.decode(errors="replace"),
        stderr=err.decode(errors="replace"),
        rss_kb=rss_kb,
    )


def parse_candidates(tool: str, stdout: str):
    """Return ordered list of 'relpath:line' strings parsed from each tool's native output."""
    out = []
    seen = set()

    def add(path, line):
        if not path or line is None:
            return
        norm = path.replace("\\", "/").lstrip("./")
        loc = f"{norm}:{int(line)}"
        if loc not in seen:
            seen.add(loc)
            out.append(loc)

    if tool == "codebot":
        try:
            data = json.loads(stdout)
            for r in data.get("data", {}).get("results", []):
                add(r.get("path"), r.get("start_line"))
        except json.JSONDecodeError:
            for line in stdout.splitlines():
                m = re.match(r"^\s*(?:\d+\s+)?(\S+):(\d+)-\d+\b", line)
                if m:
                    add(m.group(1), m.group(2))
    elif tool == "ctags":
        for line in stdout.splitlines():
            parts = line.split("\t")
            if len(parts) >= 3:
                m = re.match(r"(\d+)", parts[2])
                if m:
                    add(parts[1], m.group(1))
    elif tool == "rg":
        for line in stdout.splitlines():
            parts = line.split(":", 2)
            if len(parts) >= 2 and parts[1].isdigit():
                add(parts[0], parts[1])
    elif tool == "codegraph":
        try:
            items = json.loads(stdout)
            if isinstance(items, list):
                for item in items:
                    node = item.get("node", {})
                    add(node.get("filePath"), node.get("startLine"))
        except json.JSONDecodeError:
            pass
    elif tool == "trail":
        try:
            data = json.loads(stdout)
            for g in data.get("groups", []):
                path = g.get("path")
                sym = g.get("symbol") or {}
                span = sym.get("span", "")
                m = re.match(r"L(\d+)", span)
                if m:
                    add(path, m.group(1))
                for h in g.get("hits", []):
                    add(path, h.get("line"))
        except json.JSONDecodeError:
            pass
    elif tool == "graphify":
        for line in stdout.splitlines():
            m = re.match(r"^\s*([^\s:]+):(\d+)\b", line)
            if m:
                add(m.group(1), m.group(2))
    return out


def target_parts(target):
    if isinstance(target, str):
        path, line = target.rsplit(":", 1)
        line = int(line)
        return path, line, line
    return target["path"], int(target["start_line"]), int(target["end_line"])


def score_locations(locations, targets):
    """Return exact target-span rank (1-based or None) and file_rank (1-based or None)."""
    target_files = {target_parts(t)[0] for t in targets}
    exact_rank = None
    file_rank = None
    for idx, loc in enumerate(locations, 1):
        path, line = loc.rsplit(":", 1)
        line = int(line)
        if exact_rank is None:
            for target in targets:
                target_path, start, end = target_parts(target)
                if path == target_path and start <= line <= end:
                    exact_rank = idx
                    break
        if file_rank is None and path in target_files:
            file_rank = idx
        if exact_rank is not None and file_rank is not None:
            break
    return exact_rank, file_rank


def target_for_location(loc, targets):
    path, line = loc.rsplit(":", 1)
    line = int(line)
    best = None
    best_lines = None
    for target in targets:
        target_path, start, end = target_parts(target)
        span_lines = end - start + 1
        if path == target_path and start <= line <= end and (best_lines is None or span_lines < best_lines):
            best = target
            best_lines = span_lines
    return best


def flatten_output_text(stdout: str) -> str:
    try:
        value = json.loads(stdout)
    except json.JSONDecodeError:
        return stdout
    parts = []

    def walk(node):
        if isinstance(node, str):
            parts.append(node)
        elif isinstance(node, list):
            for item in node:
                walk(item)
        elif isinstance(node, dict):
            for item in node.values():
                walk(item)

    walk(value)
    return "\n".join(parts)


def whitespace_normalized(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip()


EVIDENCE_WINDOW_LINES = 80


def target_source_window(work: Path, target):
    path, start, end = target_parts(target)
    end = min(end, start + EVIDENCE_WINDOW_LINES - 1)
    try:
        lines = (work / path).read_text(errors="replace").splitlines()
    except OSError:
        return []
    if start < 1 or start > len(lines):
        return []
    return lines[start - 1:min(end, len(lines))]


def target_read_bytes(lines) -> int:
    return sum(len((line + "\n").encode()) for line in lines)


def source_coverage(stdout: str, work: Path, target) -> float:
    lines = target_source_window(work, target)
    evidence = whitespace_normalized(flatten_output_text(stdout))
    total = 0
    covered = 0
    for line in lines:
        normalized = whitespace_normalized(line)
        # Braces and one-word fragments are too weak to prove that source was returned.
        if len(normalized) < 8 or not any(ch.isalnum() for ch in normalized):
            continue
        weight = max(1, len((line + "\n").encode()))
        total += weight
        if normalized in evidence:
            covered += weight
    return covered / total if total else 0.0


def evidence_cost(stdout: str, work: Path, target, response_bytes: int):
    """Approximate bytes an agent must ingest for the first correct answer.

    The response always costs its own bytes. If the response does not contain the
    complete target source window, add the bytes of that window as the follow-up
    file read the agent still needs. Tokens use the same rough 4 bytes/token
    estimate Graphify publishes; this is a comparative estimate, not billing data.
    """
    if target is None:
        evidence_bytes = response_bytes
        return dict(
            response_tokens=math.ceil(response_bytes / 4),
            evidence_bytes=evidence_bytes,
            evidence_tokens=math.ceil(evidence_bytes / 4),
            source_coverage=None,
            source_complete=False,
            followup_read_bytes=0,
        )
    lines = target_source_window(work, target)
    read_bytes = target_read_bytes(lines)
    coverage = source_coverage(stdout, work, target)
    complete = coverage >= 0.98
    followup = 0 if complete else read_bytes
    evidence_bytes = response_bytes + followup
    return dict(
        response_tokens=math.ceil(response_bytes / 4),
        evidence_bytes=evidence_bytes,
        evidence_tokens=math.ceil(evidence_bytes / 4),
        source_coverage=round(coverage, 4),
        source_complete=complete,
        followup_read_bytes=followup,
    )


def index_disk_bytes(tool: str, work: Path, tmp: Path) -> int:
    if tool == "codebot":
        return dir_size_bytes(tmp / "data/codebot") + dir_size_bytes(tmp / "state/codebot")
    if tool == "ctags":
        return dir_size_bytes(tmp / "tags")
    if tool == "trail":
        return dir_size_bytes(work / "graft") + dir_size_bytes(work / ".trail")
    if tool == "codegraph":
        return dir_size_bytes(work / ".codegraph")
    if tool == "graphify":
        return dir_size_bytes(work / "graphify-out")
    return 0


def ensure_repo(name: str) -> Path:
    spec = REPOS[name]
    REPO_CACHE.mkdir(parents=True, exist_ok=True)
    dest = REPO_CACHE / name
    if not dest.exists():
        output("git", "clone", "-q", "--depth=1", "-b", spec["tag"],
               f"https://github.com/{spec['slug']}.git", dest)
    got = output("git", "rev-parse", "HEAD", cwd=dest)
    if got != spec["sha"]:
        raise ValueError(f"{name}: expected {spec['sha']}, got {got}")
    return dest


def lookup_cmd(tool: str, query: str, tags_path: Path):
    if tool == "codebot":
        return [BIN, "search", query, "--limit", "10", "--format", "locations"]
    if tool == "ctags":
        return [CTAGS / "readtags", "-t", tags_path, "-", query]
    if tool == "rg":
        return ["rg", "--no-config", "-nHFw", "--sort", "path", query, "."]
    if tool == "trail":
        return [NODE / "trail", "grep", query, "--fixed", "--json"]
    if tool == "codegraph":
        return [NODE / "codegraph", "query", query, "--limit", "10", "--json"]
    if tool == "graphify":
        return [GRAPHIFY, "def", query]
    raise ValueError(tool)


def is_lookup_ok(tool: str, rc: int) -> bool:
    if rc == 0:
        return True
    if tool == "rg" and rc == 1:
        return True
    if tool == "graphify" and rc in (3, 4):
        return True
    return False


def task_cmd(tool: str, question: str, source: bool = False):
    """Native natural-language query command per tool, or None when unsupported."""
    if tool == "codebot":
        cmd = [BIN, "ask", question, "--limit", "10"]
        if source:
            cmd += ["--source", "--budget", "1500"]
        return cmd
    if tool == "trail":
        cmd = [NODE / "trail", "ask", question, "--json"]
        if source:
            cmd.append("--source")
        return cmd
    if tool == "codegraph":
        if source:
            # explore is the same source-bearing interface exposed to MCP agents.
            return [NODE / "codegraph", "explore", question]
        return [NODE / "codegraph", "context", question, "--format", "json"]
    if tool == "graphify":
        return [GRAPHIFY, "query", question, "--budget", "1500"]
    return None


def parse_task_candidates(tool: str, stdout: str):
    """Ordered 'relpath:line' hits parsed from each tool's native task-query output."""
    out = []
    seen = set()

    def add(path, line):
        if not path or line is None:
            return
        norm = str(path).replace("\\", "/").lstrip("./")
        try:
            loc = f"{norm}:{int(line)}"
        except (TypeError, ValueError):
            return
        if loc not in seen:
            seen.add(loc)
            out.append(loc)

    if tool == "codebot":
        try:
            data = json.loads(stdout)
            for r in data.get("data", {}).get("results", []):
                add(r.get("path"), r.get("start_line"))
        except json.JSONDecodeError:
            for line in stdout.splitlines():
                m = re.match(r"^\d+\s+(\S+):(\d+)-\d+\b", line)
                if m:
                    add(m.group(1), m.group(2))
    elif tool == "trail":
        try:
            data = json.loads(stdout)
            for hit in data.get("hits", []):
                m = re.match(r"(.+?):L(\d+)", hit.get("pointer", ""))
                if m:
                    add(m.group(1), m.group(2))
        except json.JSONDecodeError:
            pass
    elif tool == "codegraph":
        try:
            data = json.loads(stdout)
            # Entry points lead the ranking; the remaining nodes follow in order.
            for key in ("entryPoints", "nodes"):
                for node in data.get(key, []):
                    add(node.get("filePath"), node.get("startLine"))
        except json.JSONDecodeError:
            # The source-bearing explore interface is markdown, not a ranked
            # location list. Blast-radius entries are explicit symbol pointers.
            # File headings name symbols and are followed by line-numbered
            # evidence; infer at most one definition location per named symbol,
            # using the heading's kind to distinguish methods from same-named
            # functions. Kindless focused headings require visible declaration
            # syntax. Relationship rows such as calls or imports do not fall
            # back to arbitrary identifier mentions, and individual evidence
            # lines are not ranked results.
            def heading_symbols(description):
                # Focused headings omit kinds and put rendering instructions
                # after the middle dot; those instructions are not symbols.
                description = re.split(r"\s+·\s+focused\b", description, maxsplit=1)[0]
                symbols = []
                for part in description.split(","):
                    part = part.strip()
                    if not part or part.startswith("+"):
                        continue
                    kinded = re.match(r"^(.+?)\s*\(([^()]*)\)$", part)
                    if kinded:
                        symbols.append((kinded.group(1).strip(), kinded.group(2).strip()))
                    else:
                        symbols.append((part, None))
                return symbols

            blocks = []
            current_block = None
            for line in stdout.splitlines():
                blast = re.match(r"^- `[^`]+` \(([^()]+):(\d+)\)", line)
                if blast:
                    add(blast.group(1), blast.group(2))
                    continue
                heading = re.match(r"^\*\*`([^`]+)`\*\*\s*—\s*(.+)$", line)
                if heading:
                    symbols = [
                        (symbol, kind)
                        for symbol, kind in heading_symbols(heading.group(2))
                        if symbol and kind != "file"
                    ]
                    current_block = [heading.group(1), symbols, []]
                    blocks.append(current_block)
                    continue
                numbered = re.match(r"^(\d+)\t(.*)$", line)
                if numbered and current_block is not None:
                    current_block[2].append((int(numbered.group(1)), numbered.group(2)))

            def sanitize_c_style(lines):
                """Blank comments, strings and regex literals without moving lines."""
                sanitized = []
                in_block_comment = False
                in_template = False
                template_escape = False
                previous_line_number = None

                for line_number, raw in lines:
                    if previous_line_number is not None and line_number != previous_line_number + 1:
                        in_block_comment = False
                        in_template = False
                        template_escape = False
                    previous_line_number = line_number
                    chars = list(raw)
                    index = 0
                    previous = None

                    def blank(position):
                        if chars[position] != "\t":
                            chars[position] = " "

                    while index < len(raw):
                        char = raw[index]
                        if in_block_comment:
                            blank(index)
                            if char == "*" and raw[index + 1:index + 2] == "/":
                                blank(index + 1)
                                index += 2
                                in_block_comment = False
                            else:
                                index += 1
                            continue
                        if in_template:
                            if template_escape:
                                blank(index)
                                template_escape = False
                            elif char == "\\":
                                blank(index)
                                template_escape = True
                            elif char == "`":
                                in_template = False
                            else:
                                blank(index)
                            index += 1
                            continue
                        if char == "`":
                            in_template = True
                            template_escape = False
                            index += 1
                            continue
                        if char in {"'", '"'}:
                            quote = char
                            index += 1
                            escaped = False
                            while index < len(raw):
                                current = raw[index]
                                if escaped:
                                    blank(index)
                                    escaped = False
                                elif current == "\\":
                                    blank(index)
                                    escaped = True
                                elif current == quote:
                                    index += 1
                                    break
                                else:
                                    blank(index)
                                index += 1
                            continue
                        if char == "/" and raw[index + 1:index + 2] == "/":
                            for position in range(index, len(raw)):
                                blank(position)
                            break
                        if char == "/" and raw[index + 1:index + 2] == "*":
                            blank(index)
                            blank(index + 1)
                            index += 2
                            in_block_comment = True
                            continue
                        regex_context = (
                            previous is None
                            or previous in "([{=,:;!&|?+-*%~^<>"
                            or re.search(r"\b(?:return|case|throw|typeof|delete|void|yield|await)$", raw[:index].rstrip())
                        )
                        if char == "/" and regex_context:
                            # JavaScript/TypeScript regex literals cannot
                            # contain an unescaped newline. Mask their contents
                            # so literal parentheses and comment markers are
                            # never treated as source structure.
                            index += 1
                            in_class = False
                            escaped = False
                            while index < len(raw):
                                current = raw[index]
                                if escaped:
                                    blank(index)
                                    escaped = False
                                elif current == "\\":
                                    blank(index)
                                    escaped = True
                                elif current == "[":
                                    blank(index)
                                    in_class = True
                                elif current == "]":
                                    blank(index)
                                    in_class = False
                                elif current == "/" and not in_class:
                                    index += 1
                                    break
                                else:
                                    blank(index)
                                index += 1
                            previous = "x"
                            continue
                        if not char.isspace():
                            previous = char
                        index += 1
                    sanitized.append((line_number, "".join(chars)))
                return sanitized

            def leaf_name(symbol):
                return symbol.rsplit(".", 1)[-1].rsplit("::", 1)[-1]

            def owner_name(symbol):
                separators = [symbol.rfind("."), symbol.rfind("::")]
                pos = max(separators)
                if pos <= 0:
                    return None
                owner = symbol[:pos].rsplit(".", 1)[-1].rsplit("::", 1)[-1]
                return owner or None

            def comment_line(text):
                stripped = text.lstrip()
                return stripped.startswith(("//", "/*", "*", "#"))

            def declaration_matches(name, lines, kind=None):
                escaped = re.escape(name)

                def matching(patterns):
                    return [
                        line_number
                        for line_number, text in lines
                        if not comment_line(text) and any(re.search(pattern, text) for pattern in patterns)
                    ]

                function_patterns = [
                    rf"^\s*(?:async\s+)?def\s+{escaped}\b",
                    rf"^\s*func\s+{escaped}\b",
                    rf"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|unsafe|async)\s+)*fn\s+{escaped}\b",
                    rf"^\s*(?:export\s+)?(?:declare\s+)?(?:default\s+)?(?:async\s+)?function\s+{escaped}\b",
                    # PHP functions and methods always use an explicit keyword.
                    rf"^\s*(?:(?:public|private|protected|static|abstract|final)\s+)*function\s+{escaped}\b",
                    # Ruby methods, including singleton methods such as self.make.
                    rf"^\s*def\s+(?:self\.)?{escaped}\b",
                    # Java/C#-style methods with a return type and modifiers.
                    rf"^\s*(?:(?:public|private|protected|internal|static|final|abstract|virtual|override|sealed|async|synchronized|extern)\s+)*(?:<[^;{{}}]+>\s*)?(?!(?:return|new|throw|if|for|while|switch|catch)\b)[A-Za-z_$][\w$<>\[\],.?]*\s+{escaped}\s*\(",
                    # C++ functions commonly carry templates, inline/export macros,
                    # references and trailing return types on the declaration line.
                    rf"^\s*(?:template\s*<[^;{{}}]+>\s*)?(?!(?:return|new|throw|if|for|while|switch|catch)\b)(?:[A-Za-z_][\w:<>~*&]*\s+)+{escaped}\s*\(",
                ]
                type_patterns = [
                    rf"^\s*(?:export\s+)?(?:declare\s+)?(?:default\s+)?(?:abstract\s+)?class\s+{escaped}\b",
                    rf"^\s*(?:export\s+)?type\s+{escaped}\b",
                    rf"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:struct|enum|trait|mod|const|static)\s+{escaped}\b",
                    rf"^\s*(?:export\s+)?(?:interface|const|let|var)\s+{escaped}\b",
                    # JVM, CLR, PHP, Ruby and C++ type declarations. The C++
                    # pattern permits visibility/export macros between the
                    # declaration keyword and the type name.
                    rf"^\s*(?:(?:public|private|protected|internal|abstract|final|sealed|static|partial)\s+)*(?:class|interface|enum|struct|trait)\s+{escaped}\b",
                    rf"^\s*(?:class|struct)\s+(?:[A-Z][A-Z0-9_]*(?:\([^)]*\))?\s+)*{escaped}\b",
                    rf"^\s*(?:using\s+{escaped}\s*=|typedef\s+.+\s+{escaped}\s*;)",
                    rf"^\s*(?:class|module)\s+{escaped}\b",
                ]
                # Class/object methods often omit a declaration keyword in
                # TypeScript and JavaScript. Require method-definition syntax
                # so an ordinary call such as `helper()` is not mistaken for
                # the implementation.
                modifiers = r"(?:(?:public|private|protected|static|abstract|async|get|set)\s+)*"
                bare_method = (
                    rf"^\s*(?:export\s+)?{modifiers}{escaped}\s*"
                    rf"\([^;]*\)\s*(?::\s*[^;{{]+)?\{{"
                )
                method_patterns = [
                    # Go methods name their receiver before the method name.
                    rf"\bfunc\s+\([^)]*\)\s*{escaped}\b",
                    # Python and Rust methods are indented inside their owner.
                    rf"^\s+(?:async\s+)?def\s+{escaped}\b",
                    rf"^\s+(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+{escaped}\b",
                    # Ruby methods, including singleton methods.
                    rf"^\s+def\s+(?:self\.)?{escaped}\b",
                    # PHP methods use an explicit function keyword.
                    rf"^\s+(?:(?:public|private|protected|static|abstract|final)\s+)*function\s+{escaped}\b",
                    # Java/C# methods carry a return type between modifiers and name.
                    rf"^\s+(?:(?:public|private|protected|internal|static|final|abstract|virtual|override|sealed|async|synchronized|extern)\s+)*(?:<[^;{{}}]+>\s*)?(?!(?:return|new|throw|if|for|while|switch|catch)\b)[A-Za-z_$][\w$<>\[\],.?]*\s+{escaped}\s*\(",
                    # C++ methods can carry constexpr/export macros and references.
                    rf"^\s+(?:template\s*<[^;{{}}]+>\s*)?(?!(?:return|new|throw|if|for|while|switch|catch)\b)(?:[A-Za-z_][\w:<>~*&]*\s+)+{escaped}\s*\(",
                    bare_method,
                ]

                def matching_close(text, start, opening, closing):
                    depth = 0
                    quote = None
                    escaped_char = False
                    for position in range(start, len(text)):
                        char = text[position]
                        if quote is not None:
                            if escaped_char:
                                escaped_char = False
                            elif char == "\\":
                                escaped_char = True
                            elif char == quote:
                                quote = None
                            continue
                        if char in {'"', "'", "`"}:
                            quote = char
                        elif char == opening:
                            depth += 1
                        elif char == closing:
                            depth -= 1
                            if depth == 0:
                                return position
                    return None

                def callable_initializer(text):
                    rest = text.lstrip()
                    if re.match(r"^async\b", rest) and not re.match(r"^async\s*=>", rest):
                        rest = re.sub(r"^async\b", "", rest, count=1).lstrip()
                    if re.match(r"^function\b", rest):
                        return True
                    if rest.startswith("<"):
                        close = matching_close(rest, 0, "<", ">")
                        if close is None:
                            return False
                        rest = rest[close + 1:].lstrip()
                    if rest.startswith("("):
                        close = matching_close(rest, 0, "(", ")")
                        if close is None:
                            return False
                        rest = rest[close + 1:].lstrip()
                        if rest.startswith("=>"):
                            return True
                        # TypeScript arrow functions can annotate their return
                        # type between the parameter list and the arrow.
                        return rest.startswith(":") and "=>" in rest
                    return re.match(r"^[A-Za-z_$][A-Za-z0-9_$]*\s*=>", rest) is not None

                variable_name = re.compile(rf"\b(?:const|let|var)\s+{escaped}\b")

                def assignment_end(text):
                    name = variable_name.search(text)
                    if not name:
                        return None
                    for position in range(name.end(), len(text)):
                        # Type annotations can themselves contain function
                        # types. Do not mistake the equals sign in `=>` for
                        # the variable's assignment operator.
                        if text[position] == "=" and not text[position + 1:].startswith(">"):
                            return position + 1
                    return None

                def callable_variable_matches():
                    matches = []
                    for index, (line_number, text) in enumerate(lines):
                        end_of_assignment = assignment_end(text)
                        if end_of_assignment is None:
                            continue
                        snippet = text[end_of_assignment:]
                        if callable_initializer(snippet):
                            matches.append(line_number)
                            continue
                        # Arrow parameters and return types can span several
                        # source lines. Only join physically consecutive lines
                        # so elided CodeGraph gaps cannot create false syntax.
                        for end in range(index + 1, min(index + 8, len(lines))):
                            if lines[end][0] != lines[end - 1][0] + 1:
                                break
                            snippet += "\n" + lines[end][1].strip()
                            if callable_initializer(snippet):
                                matches.append(line_number)
                                break
                    return matches

                line_order = {line_number: index for index, (line_number, _) in enumerate(lines)}

                def ordered(line_numbers):
                    return sorted(set(line_numbers), key=line_order.__getitem__)

                if kind == "method":
                    return matching(method_patterns)
                if kind == "function":
                    explicit = ordered(matching(function_patterns) + callable_variable_matches())
                    return explicit or matching([bare_method])
                if kind in {"class", "interface", "struct", "enum", "type_alias", "constant", "variable", "property"}:
                    return matching(type_patterns)
                return ordered(matching(function_patterns + type_patterns + method_patterns) + callable_variable_matches())

            def receiver_matches(owner, name, lines):
                escaped_owner = re.escape(owner)
                escaped_name = re.escape(name)
                patterns = [
                    # Go methods name their receiver type explicitly.
                    rf"\bfunc\s+\([^)]*\b\*?{escaped_owner}\b[^)]*\)\s*{escaped_name}\b",
                    # C++/C#-style out-of-line definitions can name their owner.
                    rf"\b{escaped_owner}\s*::\s*{escaped_name}\s*\(",
                ]
                return [
                    line_number
                    for line_number, text in lines
                    if not comment_line(text) and any(re.search(pattern, text) for pattern in patterns)
                ]

            def owner_scope(owner, lines):
                escaped = re.escape(owner)
                scope_patterns = [
                    rf"^\s*impl\s+{escaped}\b",
                    rf"^\s*(?:export\s+)?class\s+{escaped}\b",
                    rf"^\s*(?:export\s+)?(?:struct|interface|trait|type)\s+{escaped}\b",
                    rf"^\s*(?:(?:public|private|protected|internal|abstract|final|sealed|static|partial)\s+)*(?:class|interface|enum|struct|module)\s+{escaped}\b",
                    rf"^\s*(?:class|struct)\s+(?:[A-Z][A-Z0-9_]*(?:\([^)]*\))?\s+)*{escaped}\b",
                ]
                start_index = None
                for pattern in scope_patterns:
                    for index, (_, text) in enumerate(lines):
                        if re.search(pattern, text):
                            start_index = index
                            break
                    if start_index is not None:
                        break
                if start_index is None:
                    return []
                start_indent = len(lines[start_index][1]) - len(lines[start_index][1].lstrip())
                end_index = len(lines)
                container = re.compile(r"^(\s*)(?:export\s+)?(?:impl|class|struct|interface|trait|type)\s+[A-Za-z_]")
                for index in range(start_index + 1, len(lines)):
                    text = lines[index][1]
                    if not text.strip():
                        continue
                    indent = len(text) - len(text.lstrip())
                    match = container.match(text)
                    if indent <= start_indent or (match and len(match.group(1)) <= start_indent):
                        end_index = index
                        break
                return lines[start_index:end_index]

            def symbol_line(symbol, kind, lines, used_lines, ambiguous):
                owner = owner_name(symbol)
                leaf = leaf_name(symbol)
                scoped = owner_scope(owner, lines) if owner else []
                if owner:
                    declarations = declaration_matches(leaf, scoped, kind) if scoped else []
                    if not declarations:
                        # Receiver syntax ties out-of-line methods to their
                        # owner when class/impl evidence is absent or incomplete.
                        declarations = receiver_matches(owner, leaf, lines)
                    matches = [line_number for line_number in declarations if line_number not in used_lines]
                    return matches[0] if matches else None
                if ambiguous:
                    return None
                matches = [
                    line_number
                    for line_number in declaration_matches(leaf, lines, kind)
                    if line_number not in used_lines
                ]
                if matches:
                    return matches[0]
                # Focused headings do not provide kinds, so a bare mention is
                # not enough evidence that the line is a definition.
                # Relationship labels describe use rather than definition.
                # Calls, imports and type references should not fall back to
                # whichever identifier mention happens to appear first.
                if kind not in {"constant", "variable", "property"}:
                    return None
                # Unique object properties and local values can use one bounded
                # identifier mention when no declaration keyword is present.
                escaped = re.escape(leaf)
                identifier = rf"(?<![A-Za-z0-9_$]){escaped}(?![A-Za-z0-9_$])"
                for line_number, text in lines:
                    if line_number not in used_lines and re.search(identifier, text):
                        return line_number
                return None



            for path, symbols, raw_lines in blocks:
                extension = path.rsplit(".", 1)[-1].lower() if "." in path else ""
                lines = raw_lines
                if extension in {"ts", "tsx", "js", "jsx", "mts", "mjs", "cts", "cjs", "java", "cs", "c", "cc", "cpp", "cxx", "h", "hh", "hpp", "hxx", "php"}:
                    lines = sanitize_c_style(raw_lines)
                ambiguity_counts = {}
                for symbol, kind in symbols:
                    key = (leaf_name(symbol), kind)
                    ambiguity_counts[key] = ambiguity_counts.get(key, 0) + 1
                used_lines = set()
                for symbol, kind in symbols:
                    leaf = leaf_name(symbol)
                    ambiguous = ambiguity_counts[(leaf, kind)] > 1
                    line_number = symbol_line(symbol, kind, lines, used_lines, ambiguous)
                    if line_number is not None:
                        used_lines.add(line_number)
                        add(path, line_number)
    elif tool == "graphify":
        for line in stdout.splitlines():
            m = re.match(r"^NODE .*\[src=(\S*) loc=L(\d+)", line)
            if m and m.group(1):
                add(m.group(1), m.group(2))
    return out


def run_tool_trial(repo_name: str, source: Path, tool: str, trial_idx: int,
                   build_timeout: int, lookup_timeout: int, task_timeout: int,
                   rng: random.Random):
    spec = REPOS[repo_name]
    events = []
    with tempfile.TemporaryDirectory() as tmp_str:
        tmp = Path(tmp_str)
        work = tmp / "repo"
        linked = tmp / "repo-linked"
        tags = tmp / "tags"
        linked_tags = tmp / "tags-linked"
        subprocess.run(
            ["git", "clone", "-q", "--no-local", "--depth=1", str(source), str(work)],
            check=True,
            stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            ["git", "worktree", "add", "-q", "--detach", str(linked)],
            cwd=work,
            check=True,
            stderr=subprocess.DEVNULL,
        )
        env = dict(
            PATH=os.environ["PATH"],
            HOME=tmp_str,
            XDG_RUNTIME_DIR=tmp_str,
            XDG_DATA_HOME=tmp_str + "/data",
            XDG_STATE_HOME=tmp_str + "/state",
            LANG="C.UTF-8",
            NO_COLOR="1",
            CI="1",
            GIT_CONFIG_NOSYSTEM="1",
        )

        server_pid = None
        overhead_ms = 0.0
        build_ok = True

        def record(phase, res, **extra):
            row = dict(
                repo=repo_name,
                trial=trial_idx,
                tool=tool,
                phase=phase,
                ms=round(res["ms"], 3),
                exit=res["exit"],
                timed_out=res["timed_out"],
                bytes=res["bytes"],
                rss_kb=res["rss_kb"],
                **extra,
            )
            events.append(row)
            return row

        try:
            if tool == "codebot":
                r_start = run_with_rss([BIN, "start"], work, env, timeout=30)
                record("start", r_start)
                overhead_ms += r_start["ms"]
                if r_start["exit"] != 0:
                    return events
                st = json.loads(output(BIN, "status", "--json", cwd=work) if False else
                                subprocess.check_output([str(BIN), "status", "--json"], cwd=work, env=env, text=True))
                server_pid = st["data"]["pid"]
                r_add = run_with_rss([BIN, "add", "."], work, env, timeout=30)
                record("add", r_add)
                overhead_ms += r_add["ms"]
                if r_add["exit"] != 0:
                    return events

            # 1. Cold build
            if tool == "codebot":
                r_build = run_with_rss([BIN, "index", "--json"], work, env, timeout=build_timeout)
                r_build["rss_kb"] = max(r_build["rss_kb"], read_vmhwm_kb(server_pid))
            elif tool == "ctags":
                r_build = run_with_rss(
                    [CTAGS / "ctags", "--options=NONE", "-n", "-f", tags, "-R", "."],
                    work, env, timeout=build_timeout,
                )
            elif tool == "trail":
                r_build = run_with_rss([NODE / "trail", "build"], work, env, timeout=build_timeout)
            elif tool == "codegraph":
                r_build = run_with_rss([NODE / "codegraph", "init"], work, env, timeout=build_timeout)
            elif tool == "graphify":
                r_build = run_with_rss(
                    [GRAPHIFY, "extract", ".", "--code-only"],
                    work, env, timeout=build_timeout,
                )
            else:
                r_build = None

            if r_build is not None:
                disk_bytes = index_disk_bytes(tool, work, tmp)
                record("cold_build", r_build, disk_bytes=disk_bytes, overhead_ms=round(overhead_ms, 3))
                print(
                    f"  [{repo_name} t{trial_idx} {tool:9s}] cold_build: {r_build['ms']:8.1f} ms  "
                    f"rss={r_build['rss_kb']/1024:6.1f} MB  disk={disk_bytes/1024:7.1f} KB  rc={r_build['exit']}",
                    flush=True,
                )
                if r_build["exit"] != 0:
                    build_ok = False
                    return events
            else:
                record("cold_build", dict(ms=0.0, exit=0, timed_out=False, bytes=0, rss_kb=0),
                       disk_bytes=0, overhead_ms=0.0)

            # 2. Multi-query lookups: bare (8) + qualified (2) + missing (2), shuffled
            queries = (
                [("bare", q, targets) for q, targets in spec["bare"].items()]
                + [("qualified", q, targets) for q, targets in spec["qualified"].items()]
                + [("missing", q, []) for q in MISSING_QUERIES]
            )
            rng.shuffle(queries)
            first_bare_ms = None
            for kind, q, targets in queries:
                res = run_measured(lookup_cmd(tool, q, tags), work, env, timeout=lookup_timeout)
                ok = is_lookup_ok(tool, res["exit"])
                cands = parse_candidates(tool, res["stdout"]) if ok else []
                if kind == "missing":
                    record("lookup_missing", res, query=q, ok=ok, count=len(cands),
                           zero_matches=(ok and len(cands) == 0))
                else:
                    exact_rank, file_rank = score_locations(cands, targets)
                    record(f"lookup_{kind}", res, query=q, ok=ok, count=len(cands),
                           exact_rank=exact_rank, file_rank=file_rank)
                    if kind == "bare" and first_bare_ms is None and ok:
                        first_bare_ms = res["ms"]

            if first_bare_ms is not None:
                build_ms = r_build["ms"] if r_build is not None else 0.0
                ttfa = overhead_ms + build_ms + first_bare_ms
                record("ttfa", dict(ms=ttfa, exit=0, timed_out=False, bytes=0, rss_kb=0))

            # 2b. Natural-language task queries: only tools with a native NL interface
            # run them. ctags/rg match literal symbols or text and stay unsupported.
            # Compact mode uses each tool's default location-oriented interface;
            # source mode uses its best native source-bearing interface when one exists.
            if tool in TASK_QUERY_TOOLS:
                for source_mode in (False, True):
                    phase = "lookup_task_src" if source_mode else "lookup_task"
                    ttfa_phase = "ttfa_task_src" if source_mode else "ttfa_task"
                    for task_index, task in enumerate(TASKS[repo_name], 1):
                        question = task["question"]
                        targets = task["targets"]
                        res = run_measured(task_cmd(tool, question, source_mode), work, env, timeout=task_timeout)
                        ok = is_lookup_ok(tool, res["exit"])
                        cands = parse_task_candidates(tool, res["stdout"]) if ok else []
                        exact_rank, file_rank = score_locations(cands, targets)
                        hit_target = None
                        if exact_rank is not None:
                            hit_target = target_for_location(cands[exact_rank - 1], targets)
                        cost = evidence_cost(res["stdout"], work, hit_target, res["bytes"])
                        record(phase, res, query=question, ok=ok, count=len(cands),
                               exact_rank=exact_rank, file_rank=file_rank, task_index=task_index,
                               task_id=task["id"], source_mode=source_mode, **cost)
                        if task_index == 1 and ok:
                            build_ms = r_build["ms"] if r_build is not None else 0.0
                            record(ttfa_phase, dict(ms=overhead_ms + build_ms + res["ms"], exit=0,
                                                    timed_out=False, bytes=0, rss_kb=0))
                if tool == "codebot" and server_pid is not None:
                    record("memory_after_tasks", dict(ms=0.0, exit=0, timed_out=False, bytes=0,
                                                       rss_kb=read_vmhwm_kb(server_pid)))

            # 3. Incremental: unchanged re-index
            if tool == "codebot":
                r_unc = run_measured([BIN, "index", "--json"], work, env, timeout=build_timeout)
                record("reindex_unchanged", r_unc)
            elif tool == "ctags":
                r_unc = run_measured([CTAGS / "ctags", "--options=NONE", "-n", "-f", tags, "-R", "."],
                                     work, env, timeout=build_timeout)
                record("reindex_unchanged", r_unc)
            elif tool == "trail":
                r_unc = run_measured([NODE / "trail", "build"], work, env, timeout=build_timeout)
                record("reindex_unchanged", r_unc)
            elif tool == "codegraph":
                r_unc = run_measured([NODE / "codegraph", "sync"], work, env, timeout=build_timeout)
                record("reindex_unchanged", r_unc)
            elif tool == "graphify":
                # Measure Graphify's incremental refresh interface rather than
                # penalizing it with a full extraction. Cold and linked-worktree
                # indexing still use `extract` below; this is the update path a
                # user is expected to run after the graph already exists.
                r_unc = run_measured([GRAPHIFY, "update", "."],
                                     work, env, timeout=build_timeout)
                record("reindex_unchanged", r_unc)

            # 4. Incremental: 1-file edit + re-index + verify new symbol found
            edit_path = work / spec["edit_file"]
            original = edit_path.read_bytes()
            try:
                edit_path.write_bytes(original + spec["edit_snippet"].encode())
                if tool == "codebot":
                    r_ed = run_measured([BIN, "index", "--json"], work, env, timeout=build_timeout)
                elif tool == "ctags":
                    r_ed = run_measured([CTAGS / "ctags", "--options=NONE", "-n", "-f", tags, "-R", "."],
                                        work, env, timeout=build_timeout)
                elif tool == "trail":
                    r_ed = run_measured([NODE / "trail", "build"], work, env, timeout=build_timeout)
                elif tool == "codegraph":
                    r_ed = run_measured([NODE / "codegraph", "sync"], work, env, timeout=build_timeout)
                elif tool == "graphify":
                    r_ed = run_measured([GRAPHIFY, "update", "."],
                                        work, env, timeout=build_timeout)
                else:
                    r_ed = None

                if r_ed is not None:
                    r_chk = run_measured(lookup_cmd(tool, MARKER, tags), work, env, timeout=lookup_timeout)
                    cands = parse_candidates(tool, r_chk["stdout"]) if is_lookup_ok(tool, r_chk["exit"]) else []
                    found = any(c.startswith(spec["edit_file"] + ":") for c in cands)
                    record("reindex_edit", r_ed, marker_found=found)
            finally:
                edit_path.write_bytes(original)

            # 5. Linked Git worktree cold index + isolation check
            if tool == "codebot":
                r_wt = run_measured([BIN, "index", "--json"], linked, env, timeout=build_timeout)
                r_iso = run_measured(lookup_cmd(tool, MARKER, linked_tags), linked, env, timeout=lookup_timeout)
                isolated = len(parse_candidates(tool, r_iso["stdout"])) == 0
                record("worktree_index", r_wt, isolated=isolated)
            elif tool == "ctags":
                r_wt = run_measured([CTAGS / "ctags", "--options=NONE", "-n", "-f", linked_tags, "-R", "."],
                                    linked, env, timeout=build_timeout)
                record("worktree_index", r_wt, isolated=True)
            elif tool == "trail":
                r_wt = run_measured([NODE / "trail", "build"], linked, env, timeout=build_timeout)
                record("worktree_index", r_wt, isolated=True)
            elif tool == "codegraph":
                r_wt = run_measured([NODE / "codegraph", "init"], linked, env, timeout=build_timeout)
                record("worktree_index", r_wt, isolated=True)
            elif tool == "graphify":
                r_wt = run_measured([GRAPHIFY, "extract", ".", "--code-only"],
                                    linked, env, timeout=build_timeout)
                record("worktree_index", r_wt, isolated=True)

            print(
                f"  [{repo_name} t{trial_idx} {tool:9s}] done (bare={sum(1 for e in events if e['phase']=='lookup_bare' and (e['exact_rank'] or 999)<=1)}/8 hit@1)",
                flush=True,
            )
        finally:
            if tool == "codebot":
                subprocess.run([str(BIN), "stop"], cwd=work, env=env,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return events


def p95(values):
    if not values:
        return None
    s = sorted(values)
    return s[math.ceil(0.95 * len(s)) - 1]


def fmt_ms(v):
    if v is None:
        return "—"
    if v >= 1000:
        return f"{v/1000:.2f} s"
    return f"{v:.2f} ms"


def report(data):
    events = data["events"]
    repos = data["repos"]
    tools = data["tools"]

    print("## 1. Cold Index Build, Memory, Disk Footprint & Time to First Answer\n")
    print("| Repo | Tool | Cold Build | Peak RSS | Index Disk | Time to 1st Answer | NL TTFA | Status |")
    print("|---|---|---:|---:|---:|---:|---:|---|")
    for repo in repos:
        for tool in tools:
            builds = [e for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "cold_build"]
            if not builds:
                continue
            ok_b = [e for e in builds if e["exit"] == 0]
            ttfas = [e["ms"] for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "ttfa"]
            task_ttfas = [e["ms"] for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "ttfa_task"]
            if not ok_b:
                reason = "timeout" if any(e["timed_out"] for e in builds) else f"err({builds[0]['exit']})"
                print(f"| {repo} | {tool} | — | — | — | — | — | {reason} |")
                continue
            b_ms = "—" if tool == "rg" else fmt_ms(median(e["ms"] for e in ok_b))
            rss_values = []
            for build in ok_b:
                peak = build["rss_kb"]
                for measured in events:
                    if (measured["repo"] == repo and measured["tool"] == tool
                            and measured["trial"] == build["trial"]
                            and measured["phase"] == "memory_after_tasks"):
                        peak = max(peak, measured["rss_kb"])
                rss_values.append(peak)
            rss = "—" if tool == "rg" else f"{median(rss_values)/1024:.1f} MB"
            disk_kb = median(e["disk_bytes"] for e in ok_b) / 1024
            disk = "0 KB" if tool == "rg" else (f"{disk_kb/1024:.2f} MB" if disk_kb >= 1024 else f"{disk_kb:.0f} KB")
            ttfa = fmt_ms(median(ttfas)) if ttfas else "—"
            task_ttfa = fmt_ms(median(task_ttfas)) if task_ttfas else "—"
            status = f"{len(ok_b)}/{len(builds)} ok"
            print(f"| {repo} | {tool} | {b_ms} | {rss} | {disk} | {ttfa} | {task_ttfa} | {status} |")

    print("\n## 2. Bare Definition Lookups (8 verified targets per repo)\n")
    print("| Repo | Tool | n | Median | P95 | Hit@1 | Hit@5 | File@5 | Median Bytes |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|")
    for repo in repos:
        for tool in tools:
            rows = [e for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "lookup_bare" and e.get("ok")]
            if not rows:
                continue
            n = len(rows)
            ms_list = [e["ms"] for e in rows]
            h1 = sum((e["exact_rank"] or 999) <= 1 for e in rows) / n
            h5 = sum((e["exact_rank"] or 999) <= 5 for e in rows) / n
            f5 = sum((e["file_rank"] or 999) <= 5 for e in rows) / n
            sz = round(median(e["bytes"] for e in rows))
            print(f"| {repo} | {tool} | {n} | {fmt_ms(median(ms_list))} | {fmt_ms(p95(ms_list))} | {h1:.0%} | {h5:.0%} | {f5:.0%} | {sz:,} |")

    print("\n## 3. Aggregate Across All Repositories (Bare, Qualified & Missing)\n")
    print("| Tool | Bare Hit@1 | Bare Hit@5 | Bare File@5 | Qualified Hit@1 | Qualified Hit@5 | Missing 0-Match | Bare Median | Bare Median Bytes |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for tool in tools:
        bare = [e for e in events if e["tool"] == tool and e["phase"] == "lookup_bare" and e.get("ok")]
        qual = [e for e in events if e["tool"] == tool and e["phase"] == "lookup_qualified" and e.get("ok")]
        miss = [e for e in events if e["tool"] == tool and e["phase"] == "lookup_missing" and e.get("ok")]
        if not bare:
            continue
        bh1 = sum((e["exact_rank"] or 999) <= 1 for e in bare) / len(bare)
        bh5 = sum((e["exact_rank"] or 999) <= 5 for e in bare) / len(bare)
        bf5 = sum((e["file_rank"] or 999) <= 5 for e in bare) / len(bare)
        qh1 = sum((e["exact_rank"] or 999) <= 1 for e in qual) / len(qual) if qual else 0
        qh5 = sum((e["exact_rank"] or 999) <= 5 for e in qual) / len(qual) if qual else 0
        m0 = sum(1 for e in miss if e.get("zero_matches")) / len(miss) if miss else 0
        bmed = fmt_ms(median(e["ms"] for e in bare))
        bbytes = round(median(e["bytes"] for e in bare))
        print(f"| {tool} | {bh1:.1%} | {bh5:.1%} | {bf5:.1%} | {qh1:.1%} | {qh5:.1%} | {m0:.0%} | {bmed} | {bbytes:,} |")

    print("\n## 4. Incremental Refresh & Linked Git Worktree Indexing\n")
    print("| Repo | Tool | Cold Build | Unchanged Re-index | 1-File Edit Refresh | Edit Found | Linked Worktree Index |")
    print("|---|---|---:|---:|---:|---:|---:|")
    for repo in repos:
        for tool in tools:
            if tool == "rg":
                continue
            cold = [e["ms"] for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "cold_build" and e["exit"] == 0]
            unc = [e["ms"] for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "reindex_unchanged" and e["exit"] == 0]
            ed = [e for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "reindex_edit" and e["exit"] == 0]
            wt = [e["ms"] for e in events if e["repo"] == repo and e["tool"] == tool and e["phase"] == "worktree_index" and e["exit"] == 0]
            if not cold:
                continue
            ed_ms = fmt_ms(median(e["ms"] for e in ed)) if ed else "—"
            ed_ok = f"{sum(1 for e in ed if e.get('marker_found'))}/{len(ed)}" if ed else "—"
            wt_ms = fmt_ms(median(wt)) if wt else "—"
            unc_ms = fmt_ms(median(unc)) if unc else "—"
            print(f"| {repo} | {tool} | {fmt_ms(median(cold))} | {unc_ms} | {ed_ms} | {ed_ok} | {wt_ms} |")

    # Natural-language task queries: rendered only when this results file measured
    # them, so reports from older suite-results.json stay readable.
    task_phases = []
    if any(e["phase"] == "lookup_task" for e in events):
        task_phases.append(("lookup_task", "Compact/Default Natural-Language Task Queries"))
    if any(e["phase"] == "lookup_task_src" for e in events):
        task_phases.append(("lookup_task_src", "Source-Bearing Natural-Language Task Queries"))

    def response_tokens(event):
        return event.get("response_tokens", math.ceil(event["bytes"] / 4))

    def evidence_tokens(event):
        return event.get("evidence_tokens", response_tokens(event))

    def print_task_phase(phase, title, number):
        print(f"\n## {number}. {title}\n")
        print("Each question has multiple acceptable, manually verified definition spans. "
              "A returned line inside a target span is an exact hit; Hit@1/Hit@5 count exact "
              "target hits and File@5 counts any hit in a target file. Response tokens are "
              "estimated at four bytes per token. Evidence tokens add the first 80 lines of "
              "the target definition when the response does not already contain that source "
              "window, approximating the follow-up file read an agent would otherwise pay.\n")
        print("| Repo | Tool | n | First | Warm Median | P95 | Hit@1 | Hit@5 | File@5 | Median Resp Tok | Median Evidence Tok | Complete Src | Tok/Correct |")
        print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
        for repo in repos:
            for tool in tools:
                rows = [e for e in events if e["repo"] == repo and e["tool"] == tool
                        and e["phase"] == phase and e.get("ok")]
                if not rows:
                    continue
                n = len(rows)
                ms_list = [e["ms"] for e in rows]
                h1 = sum((e["exact_rank"] or 999) <= 1 for e in rows) / n
                h5 = sum((e["exact_rank"] or 999) <= 5 for e in rows) / n
                f5 = sum((e["file_rank"] or 999) <= 5 for e in rows) / n
                resp = round(median(response_tokens(e) for e in rows))
                evidence = round(median(evidence_tokens(e) for e in rows))
                complete = sum(1 for e in rows if e.get("source_complete")) / n
                correct = [e for e in rows if e.get("exact_rank") is not None and e["exact_rank"] <= 5]
                cost_correct = sum(evidence_tokens(e) for e in rows) / len(correct) if correct else None
                cost = f"{cost_correct:,.0f}" if cost_correct is not None else "∞"
                first = [e["ms"] for e in rows if e.get("task_index") == 1]
                warm = [e["ms"] for e in rows if e.get("task_index", 2) > 1]
                first_ms = fmt_ms(median(first)) if first else "—"
                warm_ms = fmt_ms(median(warm)) if warm else "—"
                print(f"| {repo} | {tool} | {n} | {first_ms} | {warm_ms} | {fmt_ms(p95(ms_list))} | "
                      f"{h1:.0%} | {h5:.0%} | {f5:.0%} | {resp:,} | {evidence:,} | {complete:.0%} | {cost} |")

        print(f"\n### Aggregate Across All Repositories ({title})\n")
        print("| Tool | Task Hit@1 | Task Hit@5 | Task File@5 | First | Warm Median | Median Resp Tok | Median Evidence Tok | Complete Src | Tok/Correct |")
        print("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
        for tool in tools:
            if tool not in TASK_QUERY_TOOLS:
                print(f"| {tool} | unsupported | — | — | — | — | — | — | — | — |")
                continue
            rows = [e for e in events if e["tool"] == tool and e["phase"] == phase and e.get("ok")]
            if not rows:
                continue
            h1 = sum((e["exact_rank"] or 999) <= 1 for e in rows) / len(rows)
            h5 = sum((e["exact_rank"] or 999) <= 5 for e in rows) / len(rows)
            f5 = sum((e["file_rank"] or 999) <= 5 for e in rows) / len(rows)
            resp = round(median(response_tokens(e) for e in rows))
            evidence = round(median(evidence_tokens(e) for e in rows))
            complete = sum(1 for e in rows if e.get("source_complete")) / len(rows)
            correct = [e for e in rows if e.get("exact_rank") is not None and e["exact_rank"] <= 5]
            cost_correct = sum(evidence_tokens(e) for e in rows) / len(correct) if correct else None
            cost = f"{cost_correct:,.0f}" if cost_correct is not None else "∞"
            first = [e["ms"] for e in rows if e.get("task_index") == 1]
            warm = [e["ms"] for e in rows if e.get("task_index", 2) > 1]
            first_ms = fmt_ms(median(first)) if first else "—"
            warm_ms = fmt_ms(median(warm)) if warm else "—"
            print(f"| {tool} | {h1:.1%} | {h5:.1%} | {f5:.1%} | {first_ms} | {warm_ms} | "
                  f"{resp:,} | {evidence:,} | {complete:.0%} | {cost} |")

        print(f"\n### Automatic Failure Classification ({title})\n")
        print("Classification is based only on returned ranks, not on guessed intent: "
              "`file-only` means an acceptable file but not an acceptable target span was "
              "returned in the results; `ranked >5` means an acceptable target was returned "
              "below rank five; `unrelated` means results were returned but none named an "
              "acceptable file; `empty/failed` means no usable results.\n")
        print("| Tool | Hit@5 | File-only | Ranked >5 | Unrelated | Empty/failed |")
        print("|---|---:|---:|---:|---:|---:|")
        for tool in tools:
            if tool not in TASK_QUERY_TOOLS:
                print(f"| {tool} | unsupported | — | — | — | — |")
                continue
            rows = [e for e in events if e["tool"] == tool and e["phase"] == phase]
            if not rows:
                continue
            hit = file_only = ranked_late = unrelated = failed = 0
            for event in rows:
                exact = event.get("exact_rank")
                file_rank = event.get("file_rank")
                if exact is not None and exact <= 5:
                    hit += 1
                elif exact is not None and exact > 5:
                    ranked_late += 1
                elif file_rank is not None:
                    file_only += 1
                elif not event.get("ok") or event.get("count", 0) == 0:
                    failed += 1
                else:
                    unrelated += 1
            total = len(rows)
            print(f"| {tool} | {hit/total:.1%} | {file_only/total:.1%} | "
                  f"{ranked_late/total:.1%} | {unrelated/total:.1%} | {failed/total:.1%} |")

    for number, (phase, title) in enumerate(task_phases, 5):
        print_task_phase(phase, title, number)

    if task_phases:
        unsupported = [t for t in tools if t not in TASK_QUERY_TOOLS]
        if unsupported:
            names = " and ".join(unsupported)
            print(f"\n{names} {'have' if len(unsupported) > 1 else 'has'} no native "
                  "natural-language query command and are marked unsupported rather than "
                  "approximated with literal text search.")
        if any(phase == "lookup_task_src" for phase, _ in task_phases):
            print("\nSource-bearing interfaces measured: `codebot ask --source --budget 1500`, "
                  "`trail ask --source`, `codegraph explore` (the same interface exposed to MCP "
                  "agents), and `graphify query` (Graphify has no source-inlining mode).")


def detect_versions(tools):
    versions = {}
    for tool in tools:
        if tool == "codebot":
            versions[tool] = output(BIN, "--version").splitlines()[0]
        elif tool == "ctags":
            versions[tool] = output(CTAGS / "ctags", "--version").splitlines()[0]
        elif tool == "rg":
            versions[tool] = output("rg", "--version").splitlines()[0]
        elif tool == "trail":
            versions[tool] = json.loads((NODE.parent / "@trailhq/trail-code/package.json").read_text())["version"]
        elif tool == "codegraph":
            versions[tool] = json.loads((NODE.parent / "@colbymchenry/codegraph/package.json").read_text())["version"]
        elif tool == "graphify":
            versions[tool] = output(GRAPHIFY.parent / "python", "-c",
                                    "import importlib.metadata as m; print(m.version('graphifyy'))")
    return versions


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, help="Print Markdown tables from an existing JSON file")
    parser.add_argument("--repos", choices=list(REPOS), nargs="+", default=list(REPOS))
    parser.add_argument("--tools", choices=list(ALL_TOOLS), nargs="+", default=list(ALL_TOOLS))
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--build-timeout", type=int, default=180)
    parser.add_argument("--lookup-timeout", type=int, default=30)
    parser.add_argument("--task-timeout", type=int, default=60)
    parser.add_argument("--out", type=Path, default=ROOT / "target/suite-results.json")
    parser.add_argument("--resume", action="store_true",
                        help="Resume a checkpointed measurement from --out without repeating completed tool trials")
    args = parser.parse_args()

    if args.report:
        report(json.loads(args.report.read_text()))
        return

    lock_dir = ROOT / "target"
    lock_dir.mkdir(exist_ok=True)
    lock_file = (lock_dir / "benchmark-suite.lock").open("w")
    try:
        fcntl.flock(lock_file, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        parser.error("another benchmarks/suite.py measurement is already running")

    if "codebot" in args.tools:
        cargo = shutil.which("cargo") or Path.home() / ".cargo/bin/cargo"
        subprocess.run([str(cargo), "build", "--release", "--locked"], cwd=ROOT, check=True)

    versions = detect_versions(args.tools)
    cpu = next((s.split(":")[-1].strip() for s in Path("/proc/cpuinfo").read_text().splitlines()
                if s.startswith("model name")), platform.machine())

    rng = random.Random(42)
    all_events = []
    completed_keys = []
    completed_set = set()
    sources = {r: ensure_repo(r) for r in args.repos}

    metadata = dict(
        cpu=cpu,
        kernel=platform.release(),
        python=platform.python_version(),
        revision=output("git", "rev-parse", "HEAD"),
        versions=versions,
        repos=args.repos,
        tools=args.tools,
        trials=args.trials,
        build_timeout=args.build_timeout,
        lookup_timeout=args.lookup_timeout,
        task_timeout=args.task_timeout,
        task_query_tools=[t for t in args.tools if t in TASK_QUERY_TOOLS],
        task_corpus_version=json.loads((ROOT / "benchmarks/tasks.json").read_text()).get("version"),
        task_count=sum(len(TASKS[repo]) for repo in args.repos),
    )

    if args.resume:
        if not args.out.exists():
            parser.error(f"cannot resume missing measurement file {args.out}")
        try:
            previous = json.loads(args.out.read_text())
        except (OSError, json.JSONDecodeError) as error:
            parser.error(f"cannot resume unreadable measurement file {args.out}: {error}")
        comparable = [
            "cpu", "kernel", "python", "revision", "versions", "repos", "tools", "trials",
            "build_timeout", "lookup_timeout", "task_timeout", "task_query_tools",
            "task_corpus_version", "task_count",
        ]
        mismatches = [
            key for key in comparable
            if previous.get(key) != metadata[key]
        ]
        if mismatches:
            parser.error(
                "cannot resume measurement with different "
                + ", ".join(mismatches)
            )
        old_completed = previous.get("completed_trials")
        old_events = previous.get("events")
        if not isinstance(old_completed, list) or not all(isinstance(key, str) for key in old_completed):
            parser.error("cannot resume measurement without valid completed_trials checkpoints")
        if not isinstance(old_events, list):
            parser.error("cannot resume measurement without an events list")
        completed_keys = list(dict.fromkeys(old_completed))
        completed_set = set(completed_keys)
        all_events = old_events
        print(
            f"Resuming {args.out}: {len(completed_keys)} completed tool trials, "
            f"{len(all_events)} recorded events",
            flush=True,
        )

    def write_payload():
        payload = dict(
            metadata,
            completed_trials=completed_keys,
            events=all_events,
        )
        args.out.parent.mkdir(parents=True, exist_ok=True)
        temporary = args.out.with_name(args.out.name + ".tmp")
        temporary.write_text(json.dumps(payload, indent=2) + "\n")
        os.replace(temporary, args.out)
        return payload

    if not args.resume:
        # Replace any stale artifact before the first trial. An interrupted
        # checkpoint is then distinguishable from a completed measurement.
        write_payload()

    for repo_name in args.repos:
        print(f"\n=== Repository: {repo_name} ({REPOS[repo_name]['slug']} @ {REPOS[repo_name]['tag']}) ===", flush=True)
        for t in range(1, args.trials + 1):
            order = rng.sample(args.tools, len(args.tools))
            for tool in order:
                key = f"{repo_name}:{t}:{tool}"
                if key in completed_set:
                    print(f"  [{repo_name} t{t} {tool:9s}] checkpoint present; skipping", flush=True)
                    continue
                # Derive the query order from the trial key rather than the
                # number of preceding trials. A resumed run therefore follows
                # the same order as an uninterrupted run.
                trial_rng = random.Random(f"codebot-benchmark-v1:{repo_name}:{t}:{tool}")
                ev = run_tool_trial(
                    repo_name, sources[repo_name], tool, t,
                    args.build_timeout, args.lookup_timeout, args.task_timeout, trial_rng,
                )
                all_events.extend(ev)
                completed_set.add(key)
                completed_keys.append(key)
                write_payload()

    payload = write_payload()
    print(f"\nSaved results to {args.out}\n", flush=True)
    report(payload)


if __name__ == "__main__":
    main()
