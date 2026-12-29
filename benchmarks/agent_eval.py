"""Agent-level retrieval evaluation using Devin CLI sessions.

Unlike suite.py, which measures CLI output directly, this harness asks a real
agent to answer implementation-location questions in isolated repository copies.
It records correctness, wall time, tool usage, and ATIF token telemetry.

Example pilot:
  python3 benchmarks/agent_eval.py --repos requests --tasks prepare-request \
    --arms baseline codebot-compact codebot-source --trials 1
"""
import argparse
import collections
import json
import random
import math
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parents[1]
if str(Path(__file__).parent) not in sys.path:
    sys.path.insert(0, str(Path(__file__).parent))
from suite import GRAPHIFY, NODE, REPOS, TASKS, ensure_repo  # noqa: E402

BIN = ROOT / "target/release/codebot"
DEVIN = shutil.which("devin") or "devin"
MODEL = "swe-2-1-medium"

ARMS = {
    "baseline": {
        "setup": "none",
        "instruction": "Use ordinary shell file inspection and text search. Do not use codebot, Trail, CodeGraph, or Graphify.",
        "marker": None,
    },
    "codebot-compact": {
        "setup": "codebot",
        "instruction": "First use the already-indexed codebot locator: `codebot ask QUESTION --limit 10` (use the absolute binary path given below). Treat it as a ranked locator, then inspect only the most promising target definitions with targeted file reads.",
        "marker": "codebot",
    },
    "codebot-source": {
        "setup": "codebot",
        "instruction": "First use the already-indexed source-bearing codebot retriever: `codebot ask QUESTION --limit 10 --source --budget 1500 --json` (use the absolute binary path given below). Treat `evidence.text` as a file read already performed and `related` entries as targeted implementation leads; only inspect files directly for evidence explicitly marked incomplete or insufficient when necessary, using the narrowest line range possible.",
        "marker": "codebot",
    },
    "codebot-source-text": {
        "setup": "codebot",
        "instruction": "First use the already-indexed source-bearing codebot retriever in its compact text output mode: `codebot ask QUESTION --limit 10 --source --budget 1500` (use the absolute binary path given below; do not add --json). Treat line-numbered evidence as a file read already performed and `related` lines as targeted implementation leads; only inspect files directly for evidence marked truncated or insufficient when necessary, using the narrowest line range possible.",
        "marker": "codebot",
    },
    "trail-compact": {
        "setup": "trail",
        "instruction": "First use the already-indexed Trail locator: `trail ask QUESTION --json --no-refresh` (use the absolute binary path given below). Treat it as a ranked locator, then inspect only the most promising target definitions with targeted file reads.",
        "marker": "trail",
    },
    "trail-source": {
        "setup": "trail",
        "instruction": "First use the already-indexed source-bearing Trail retriever: `trail ask QUESTION --json --no-refresh --source` (use the absolute binary path given below). Treat inlined source as already read; only inspect files directly when necessary.",
        "marker": "trail",
    },
    "codegraph-explore": {
        "setup": "codegraph",
        "instruction": "First use the already-indexed CodeGraph explorer: `codegraph explore QUESTION` (use the absolute binary path given below). Treat its line-numbered source as already read; only inspect files directly for missing details.",
        "marker": "codegraph",
    },
    "graphify": {
        "setup": "graphify",
        "instruction": "First use the already-indexed Graphify retriever: `graphify query QUESTION --budget 1500` (use the absolute binary path given below). Treat it as ranked structural evidence, then inspect only the most promising target definitions with targeted file reads.",
        "marker": "graphify",
    },
}

DEFAULT_ARMS = ["baseline", "codebot-compact", "codebot-source-text", "trail-source", "codegraph-explore", "graphify"]


def isolated_env(tmp: Path) -> dict:
    return dict(
        PATH=os.environ["PATH"],
        HOME=str(tmp),
        XDG_RUNTIME_DIR=str(tmp),
        XDG_DATA_HOME=str(tmp / "data"),
        XDG_STATE_HOME=str(tmp / "state"),
        LANG="C.UTF-8",
        NO_COLOR="1",
        CI="1",
        GIT_CONFIG_NOSYSTEM="1",
    )


def run(cmd, cwd, env, timeout=180):
    start = time.perf_counter_ns()
    proc = subprocess.run(
        [str(c) for c in cmd], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout,
    )
    return dict(
        ms=(time.perf_counter_ns() - start) / 1e6,
        exit=proc.returncode,
        stdout=proc.stdout.decode(errors="replace"),
        stderr=proc.stderr.decode(errors="replace"),
    )


def prepare_workspace(arm: str, work: Path, tmp: Path, env: dict):
    setup = ARMS[arm]["setup"]
    started = time.perf_counter_ns()
    errors = []
    if setup == "codebot":
        for cmd in ([BIN, "start"], [BIN, "add", "."], [BIN, "index", "--json"]):
            result = run(cmd, work, env, timeout=180)
            if result["exit"] != 0:
                errors.append({"cmd": [str(c) for c in cmd], "stderr": result["stderr"][-1000:]})
                break
    elif setup == "trail":
        result = run([NODE / "trail", "build"], work, env, timeout=180)
        if result["exit"] != 0:
            errors.append({"cmd": ["trail", "build"], "stderr": result["stderr"][-1000:]})
    elif setup == "codegraph":
        result = run([NODE / "codegraph", "init"], work, env, timeout=180)
        if result["exit"] != 0:
            errors.append({"cmd": ["codegraph", "init"], "stderr": result["stderr"][-1000:]})
    elif setup == "graphify":
        result = run([GRAPHIFY, "extract", ".", "--code-only"], work, env, timeout=180)
        if result["exit"] != 0:
            errors.append({"cmd": ["graphify", "extract"], "stderr": result["stderr"][-1000:]})
    return dict(
        setup_ms=(time.perf_counter_ns() - started) / 1e6,
        setup_errors=errors,
    )


def prompt_for(arm: str, question: str, work: Path, tmp: Path) -> str:
    spec = ARMS[arm]
    binaries = {
        "codebot": tmp / "codebot-eval",
        "trail": NODE / "trail",
        "codegraph": NODE / "codegraph",
        "graphify": GRAPHIFY,
    }
    binary_lines = "\n".join(f"- {name}: {path}" for name, path in binaries.items())
    instruction = spec["instruction"].replace("QUESTION", shlex.quote(question))
    tool_discipline = ""
    if spec["marker"]:
        tool_discipline = """
- The designated retrieval call replaces broad search. Do not run rg, grep, find, or any recursive text search in this arm.
- Compact locator arms: perform at most one targeted file/line inspection; if the top-ranked result is clearly responsive, answer without inspection.
- Source-bearing arms: treat complete inlined evidence as authoritative; answer without another file read unless the evidence is incomplete or insufficient for the behavior, and then use the narrowest line range possible.
"""
    return f"""You are participating in a controlled code-retrieval evaluation. Work only in the current repository copy. Do not modify files. Do not spawn subagents. Do not use MCP servers. Be efficient.

Question: {question}

Required retrieval strategy:
{instruction}

Available absolute tool paths:
{binary_lines}

Rules:
- Follow the required retrieval strategy first. In a tool arm, do not use a competing retrieval/index tool.
- After the designated retrieval step, use only targeted inspection of promising files/spans if more evidence is needed.{tool_discipline}
- Do not edit, format, install, or test the project.
- Choose the single best implementation definition answering the question.
- The reported line must be inside that definition.
- End with exactly these two lines and nothing else:

ANSWER <relative/path>:<line>
CONFIDENCE <number between 0 and 1>
"""


def parse_answer(stdout: str):
    matches = re.findall(r"(?im)^ANSWER\s+([^\s]+):(\d+)(?:-\d+)?\s*$", stdout)
    if not matches:
        return None, None
    path, line = matches[-1]
    return path, int(line)


def answer_correct(path, line, targets):
    if path is None or line is None:
        return False
    normalized = path.replace("\\", "/").lstrip("./")
    for target in targets:
        if normalized == target["path"] and target["start_line"] <= line <= target["end_line"]:
            return True
    return False


def parse_atif(path: Path):
    missing_tokens = dict(
        prompt_tokens=None,
        completion_tokens=None,
        cached_tokens=None,
        uncached_prompt_tokens=None,
        total_tokens=None,
        uncached_total_tokens=None,
        total_steps=None,
    )
    try:
        data = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError):
        return dict(
            **missing_tokens,
            tool_calls=None,
            exec_calls=None,
            subagent_calls=None,
            tool_counts={},
            commands=[],
            models=[],
            telemetry_complete=False,
        )
    metrics = data.get("final_metrics", {})
    tool_counts = collections.Counter()
    commands = []
    models = set()
    for step in data.get("steps", []):
        if step.get("model_name"):
            models.add(step["model_name"])
        extra = step.get("extra", {})
        if extra.get("generation_model"):
            models.add(extra["generation_model"])
        for call in step.get("tool_calls", []) or []:
            name = call.get("function_name", "unknown")
            tool_counts[name] += 1
            arguments = call.get("arguments") or {}
            if name == "exec" and arguments.get("command"):
                commands.append(arguments["command"])
    complete = bool(metrics)
    if complete:
        prompt_tokens = metrics.get("total_prompt_tokens", 0)
        completion_tokens = metrics.get("total_completion_tokens", 0)
        cached_tokens = metrics.get("total_cached_tokens", 0)
        token_metrics = dict(
            prompt_tokens=prompt_tokens,
            completion_tokens=completion_tokens,
            cached_tokens=cached_tokens,
            uncached_prompt_tokens=max(0, prompt_tokens - cached_tokens),
            total_tokens=prompt_tokens + completion_tokens,
            uncached_total_tokens=max(0, prompt_tokens - cached_tokens) + completion_tokens,
            total_steps=metrics.get("total_steps", 0),
        )
    else:
        token_metrics = missing_tokens
    return dict(
        **token_metrics,
        tool_calls=sum(tool_counts.values()),
        exec_calls=tool_counts.get("exec", 0),
        subagent_calls=tool_counts.get("run_subagent", 0),
        tool_counts=dict(tool_counts),
        commands=commands,
        models=sorted(models),
        telemetry_complete=complete,
    )


def command_uses_tool(command: str, tool: str) -> bool:
    """Whether a shell command invokes a retrieval executable.

    Benchmark tool paths live below this repository, whose own directory is
    literally named `codebot`; matching path substrings would therefore mark
    every competitor command as contaminated. Inspect whitespace-delimited
    executable/path basenames instead of any component in the absolute path.
    """
    try:
        tokens = shlex.split(command)
    except ValueError:
        tokens = command.split()
    for token in tokens:
        basename = token.strip(";&|()'\"").replace("\\", "/").rsplit("/", 1)[-1]
        if basename == tool or (tool == "codebot" and basename == "codebot-eval"):
            return True
    return False


def usage_flags(arm: str, commands):
    marker = ARMS[arm]["marker"]
    retrieval_calls = 0
    competing = 0
    broad_search = 0
    for command in commands:
        if marker and command_uses_tool(command, marker):
            retrieval_calls += 1
        for other in ("codebot", "trail", "codegraph", "graphify"):
            if other != marker and command_uses_tool(command, other):
                competing += 1
        if any(command_uses_tool(command, tool) for tool in ("rg", "grep", "find")):
            broad_search += 1
    prohibited_tool_use = not marker and any(
        command_uses_tool(command, tool)
        for command in commands
        for tool in ("codebot", "trail", "codegraph", "graphify")
    )
    return dict(
        retrieval_calls=retrieval_calls,
        competing_tool_calls=competing,
        broad_search_calls=broad_search,
        contaminated=bool(
            competing
            or (marker and retrieval_calls == 0)
            or (marker and broad_search)
            or prohibited_tool_use
        ),
    )


def run_case(repo_name, task, arm, trial, args, transcript_dir: Path):
    spec = REPOS[repo_name]
    started = time.perf_counter_ns()
    with tempfile.TemporaryDirectory(prefix="codebot-agent-eval-") as tmp_str:
        tmp = Path(tmp_str)
        work = tmp / "repo"
        env = isolated_env(tmp / "home")
        subprocess.run(
            ["git", "clone", "-q", "--no-local", "--depth=1", str(ensure_repo(repo_name)), str(work)],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        (tmp / "home").mkdir(parents=True, exist_ok=True)
        # Isolate the evaluated agent from the developer's plugins, skills and
        # MCP configuration while preserving only the local CLI credential it
        # needs to authenticate. Token telemetry should measure the controlled
        # retrieval prompt, not unrelated user-level context.
        credentials = Path.home() / ".local/share/devin/credentials.toml"
        if credentials.exists():
            for target in (
                tmp / "home/.local/share/devin/credentials.toml",
                tmp / "home/data/devin/credentials.toml",
            ):
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(credentials, target)
        devin_config = work / ".devin"
        devin_config.mkdir()
        (devin_config / "config.json").write_text(json.dumps({
            "permissions": {
                "allow": [
                    f"Write({tmp / 'home'}/**)",
                    "Exec(env)",
                    f"Exec({tmp / 'codebot-eval'})",
                ]
            }
        }, indent=2) + "\n")
        (devin_config / "mcp_config.local.json").write_text(json.dumps({
            "mcpServers": {
                "n8n": {"url": "http://127.0.0.1/disabled", "disabled": True}
            }
        }, indent=2) + "\n")
        setup = prepare_workspace(arm, work, tmp, env)
        if ARMS[arm]["setup"] == "codebot":
            wrapper = tmp / "codebot-eval"
            home = tmp / "home"
            wrapper.write_text(
                "#!/bin/sh\n"
                f"export HOME='{home}'\n"
                f"export XDG_RUNTIME_DIR='{home}'\n"
                f"export XDG_DATA_HOME='{home / 'data'}'\n"
                f"export XDG_STATE_HOME='{home / 'state'}'\n"
                f"exec '{BIN}' \"$@\"\n"
            )
            wrapper.chmod(0o755)
        prompt = prompt_for(arm, task["question"], work, tmp)
        export = tmp / "atif.json"
        cmd = [
            DEVIN,
            "--model", args.model,
            "--sandbox",
            "--permission-mode", "dangerous",
            "--respect-workspace-trust", "false",
            "--export", str(export),
            "-p", prompt,
        ]
        stdout = ""
        stderr = ""
        exit_code = 1
        timed_out = False
        agent_started = time.perf_counter_ns()
        try:
            result = subprocess.run(
                [str(c) for c in cmd], cwd=work, env=env, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=args.timeout,
            )
            stdout = result.stdout.decode(errors="replace")
            stderr = result.stderr.decode(errors="replace")
            exit_code = result.returncode
        except subprocess.TimeoutExpired as exc:
            timed_out = True
            stdout = (exc.stdout or b"").decode(errors="replace")
            stderr = (exc.stderr or b"").decode(errors="replace")
        agent_ms = (time.perf_counter_ns() - agent_started) / 1e6
        wall_ms = (time.perf_counter_ns() - started) / 1e6
        if ARMS[arm]["setup"] == "codebot":
            try:
                subprocess.run([str(BIN), "stop"], cwd=work, env=env, timeout=10,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            except (OSError, subprocess.TimeoutExpired):
                pass

        transcript_dir.mkdir(parents=True, exist_ok=True)
        key = f"{repo_name}-{task['id']}-{arm}-t{trial}"
        if export.exists():
            shutil.copy2(export, transcript_dir / f"{key}.atif.json")
        (transcript_dir / f"{key}.stdout").write_text(stdout)
        (transcript_dir / f"{key}.stderr").write_text(stderr)

        telemetry = parse_atif(export)
        answer_path, answer_line = parse_answer(stdout)
        flags = usage_flags(arm, telemetry.get("commands", []))
        if not telemetry.get("telemetry_complete"):
            flags["contaminated"] = None
        elif telemetry.get("subagent_calls"):
            flags["contaminated"] = True
        correct = answer_correct(answer_path, answer_line, task["targets"])
        return dict(
            repo=repo_name,
            task_id=task["id"],
            question=task["question"],
            arm=arm,
            trial=trial,
            model=args.model,
            wall_ms=round(wall_ms, 3),
            agent_ms=round(agent_ms, 3),
            setup_ms=round(setup["setup_ms"], 3),
            setup_errors=setup["setup_errors"],
            exit=exit_code,
            timed_out=timed_out,
            answer_path=answer_path,
            answer_line=answer_line,
            correct=correct,
            stdout_bytes=len(stdout.encode()),
            stderr_bytes=len(stderr.encode()),
            transcript=f"{key}.atif.json",
            **telemetry,
            **flags,
        )


def completed_keys(path: Path):
    keys = set()
    if not path.exists():
        return keys
    for line in path.read_text().splitlines():
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            continue
        keys.add((row["repo"], row["task_id"], row["arm"], row["trial"]))
    return keys


def publish_results(rows, path: Path):
    """Write the stable publication artifact consumed by the docs.

    The JSONL log is append-only operational data. This artifact validates the
    complete matrix and sorts it deterministically so benchmark reviews compare
    data rather than execution order.
    """
    if not rows:
        raise SystemExit("No agent evaluation rows to publish")
    repos = list(REPOS)
    arms = list(DEFAULT_ARMS)
    missing_repos = [repo for repo in repos if not any(row["repo"] == repo for row in rows)]
    unexpected_arms = sorted({row["arm"] for row in rows} - set(arms))
    if missing_repos or unexpected_arms:
        raise SystemExit(f"Incomplete publication matrix: missing_repos={missing_repos} unexpected_arms={unexpected_arms}")
    tasks = []
    for repo in repos:
        repo_tasks = sorted({row["task_id"] for row in rows if row["repo"] == repo})
        if len(repo_tasks) != 1:
            raise SystemExit(f"Published agent evaluation expects one task per repo; {repo} has {repo_tasks}")
        tasks.append(repo_tasks[0])
    trials = max(row["trial"] for row in rows)
    models = sorted({row.get("model", MODEL) for row in rows})
    if len(models) != 1:
        raise SystemExit(f"Cannot publish mixed models: {models}")
    repo_tasks = dict(zip(repos, tasks))
    expected = {
        (repo, repo_tasks[repo], arm, trial)
        for repo in repos
        for arm in arms
        for trial in range(1, trials + 1)
    }
    seen = collections.Counter((row["repo"], row["task_id"], row["arm"], row["trial"]) for row in rows)
    duplicates = sorted(key for key, count in seen.items() if count > 1)
    missing = sorted(expected - set(seen))
    extra = sorted(set(seen) - expected)
    if duplicates or missing or extra:
        raise SystemExit(f"Incomplete publication matrix: duplicates={duplicates[:3]} missing={missing[:5]} extra={extra[:5]}")
    bad_setup = sorted({(row["repo"], row["task_id"], row["arm"], row["trial"]) for row in rows if row.get("setup_errors")})
    if bad_setup:
        raise SystemExit(f"Cannot publish sessions with failed tool setup: {bad_setup[:5]}")
    telemetry_keys = [
        "prompt_tokens", "completion_tokens", "cached_tokens", "uncached_prompt_tokens",
        "total_tokens", "uncached_total_tokens", "total_steps", "tool_calls", "exec_calls",
        "subagent_calls",
    ]
    for row in rows:
        if "telemetry_complete" not in row:
            row["telemetry_complete"] = "prompt_tokens" in row
        if not row["telemetry_complete"]:
            for key in telemetry_keys:
                row.setdefault(key, None)
            row["contaminated"] = None
    telemetry_missing = sum(1 for row in rows if not row["telemetry_complete"])
    order = {
        (repo, task, arm, trial): index
        for index, (repo, task, arm, trial) in enumerate(sorted(expected, key=lambda k: (repos.index(k[0]), arms.index(k[2]), k[3])))
    }
    published_rows = sorted(rows, key=lambda row: order[(row["repo"], row["task_id"], row["arm"], row["trial"])])
    date = datetime.now(timezone.utc).date().isoformat()
    payload = {
        "protocol_version": 2,
        "generated_at": date,
        "date": date,
        "description": f"Controlled Devin CLI agent-level retrieval pilot: one manually selected implementation-location task per pinned repository, {trials} fresh sessions per arm/task, isolated repositories and homes, identical model and prompt structure, ATIF token telemetry, correctness checked against accepted definition spans, and contamination detection for competing retrieval tools, broad search or subagents.",
        "token_note": "ATIF prompt tokens are cumulative model-input tokens across turns. uncached subtracts cached prompt tokens and is closer to marginal uncached context cost, but it is timing-sensitive and neither column is a billing measurement. The Devin system prompt is constant across arms. Correctness includes timed-out sessions; token, tool-call and contamination aggregates omit sessions whose ATIF telemetry could not be exported.",
        "model": models[0],
        "repos": repos,
        "tasks": tasks,
        "arms": arms,
        "trials_per_arm_task": trials,
        "tasks_per_repo": 1,
        "telemetry_missing": telemetry_missing,
        "prompt": "Choose the single best implementation definition answering the question; return ANSWER path:line and CONFIDENCE.",
        "rows": published_rows,
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2) + "\n")
    print(f"Wrote {len(rows)} published rows to {path}")


def fmt_ms(ms):
    return f"{ms/1000:.1f} s" if ms >= 1000 else f"{ms:.1f} ms"


def numeric(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def print_report(rows):
    def show_number(value, token=False):
        if value is None:
            return "—"
        return f"{value:,.0f}" if token else str(value)

    print("## Agent-Level Retrieval Evaluation\n")
    print("| Arm | n | Correct | Median Total Tok | Median Uncached Tok | Median Completion Tok | Median Wall | Median Tool Calls | Contaminated |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for arm in sorted({row["arm"] for row in rows}):
        group = [row for row in rows if row["arm"] == arm]
        n = len(group)
        correct = sum(1 for row in group if row.get("correct")) / n
        def med(key):
            values = [row[key] for row in group if numeric(row.get(key))]
            return median(values) if values else None
        total = med("total_tokens")
        uncached = med("uncached_total_tokens")
        completion = med("completion_tokens")
        wall = med("agent_ms")
        calls = med("tool_calls")
        contamination_rows = [
            row for row in group
            if row.get("contaminated") is not None
            and (row.get("telemetry_complete") or "prompt_tokens" in row)
        ]
        contaminated = (
            sum(1 for row in contamination_rows if row.get("contaminated")) / len(contamination_rows)
            if contamination_rows else None
        )
        wall_text = fmt_ms(wall) if wall is not None else "—"
        calls_text = f"{calls:.0f}" if calls is not None else "—"
        contaminated_text = f"{contaminated:.0%}" if contaminated is not None else "—"
        print(f"| {arm} | {n} | {correct:.0%} | {show_number(total, True)} | {show_number(uncached, True)} | {show_number(completion, True)} | {wall_text} | {calls_text} | {contaminated_text} |")
    print("\nToken note: ATIF prompt tokens are cumulative model-input tokens across turns. "
          "`uncached` subtracts cached prompt tokens and is closer to marginal uncached context cost, "
          "but it is timing-sensitive and neither column is a billing measurement. The Devin system prompt is constant across arms. "
          "Correctness includes timed-out sessions; token, tool-call and contamination medians exclude "
          "sessions whose ATIF telemetry could not be exported.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repos", choices=list(REPOS), nargs="+", default=["requests"])
    parser.add_argument("--tasks", nargs="+", help="Task IDs from benchmarks/tasks.json; default all tasks for each repo")
    parser.add_argument("--arms", choices=list(ARMS), nargs="+", default=DEFAULT_ARMS)
    parser.add_argument("--trials", type=int, default=1)
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--model", default=MODEL)
    parser.add_argument("--seed", type=int, default=20261228, help="Deterministic case-order seed")
    parser.add_argument("--out", type=Path, default=ROOT / "target/agent-eval.jsonl")
    parser.add_argument("--transcripts", type=Path, default=ROOT / "target/agent-eval-transcripts")
    parser.add_argument("--report", type=Path, help="Report an existing JSONL result file")
    parser.add_argument("--publish", type=Path, help="Write the complete matrix as the publication JSON consumed by the docs")
    args = parser.parse_args()

    if args.report:
        rows = [json.loads(line) for line in args.report.read_text().splitlines() if line.strip()]
        print_report(rows)
        if args.publish:
            publish_results(rows, args.publish)
        return

    if not shutil.which(DEVIN):
        raise SystemExit("devin CLI is not on PATH")
    done = completed_keys(args.out)
    cases = []
    for repo in args.repos:
        tasks = TASKS[repo]
        if args.tasks:
            wanted = set(args.tasks)
            tasks = [task for task in tasks if task["id"] in wanted]
            missing = wanted - {task["id"] for task in tasks}
            if missing:
                raise SystemExit(f"Unknown task IDs for {repo}: {sorted(missing)}")
        for task in tasks:
            for arm in args.arms:
                for trial in range(1, args.trials + 1):
                    if (repo, task["id"], arm, trial) not in done:
                        cases.append((repo, task, arm, trial))

    random.Random(args.seed).shuffle(cases)
    print(f"Running {len(cases)} agent evaluation cases with {args.jobs} worker(s)", flush=True)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    failures = 0
    with args.out.open("a") as out:
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            futures = {
                pool.submit(run_case, repo, task, arm, trial, args, args.transcripts): (repo, task["id"], arm, trial)
                for repo, task, arm, trial in cases
            }
            for future in as_completed(futures):
                key = futures[future]
                try:
                    row = future.result()
                except Exception as exc:
                    failures += 1
                    print(f"failed {key}: {exc}", flush=True)
                    continue
                print(json.dumps(row) + "\n", end="", file=out, flush=True)
                print(
                    f"{key}: correct={row['correct']} total_tokens={row.get('total_tokens', 0)} "
                    f"wall={row['wall_ms'] / 1000:.1f}s contaminated={row['contaminated']}",
                    flush=True,
                )
    rows = [json.loads(line) for line in args.out.read_text().splitlines() if line.strip()]
    print_report(rows)
    if args.publish:
        publish_results(rows, args.publish)
    if failures:
        raise SystemExit(f"{failures} cases failed before producing rows")


if __name__ == "__main__":
    main()
