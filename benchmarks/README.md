# Run a code navigation benchmark

Run these commands from the root of a clean codebot checkout. To delegate
the work, copy the [agent brief](#agent-brief) into a fresh session.

| Question | Command |
|---|---|
| What did the 6-tool, 10-repo suite measure? | `python3 benchmarks/suite.py --report benchmarks/suite-results.json` (offline) |
| Can I reproduce the full 6-tool suite? | `python3 benchmarks/suite.py --repos requests gin ripgrep vue django commons-lang newtonsoft fmt composer jekyll --trials 3` (setup below) |
| What did the original pilot measure? | `python3 benchmarks/run.py --report benchmarks/pilot.json` (offline) |
| Can I reproduce the pilot with Ctags and ripgrep? | `python3 benchmarks/run.py` ([requirements and results](https://codebot.alejo-ortega.xyz/benchmarks/)) |
| What raw output does each graph tool return for one name? | `python3 benchmarks/compare.py --repo requests --tools codebot rg trail graphify codegraph` (setup below) |
| How are task-style questions benchmarked? | See [Task-style questions](#task-style-questions) — published with the reviewed suite snapshot |
| What did the controlled Devin-agent pilot measure? | Inspect `benchmarks/agent-results.json`; see [If the agent itself is being evaluated](#if-the-agent-itself-is-being-evaluated) |

`compare.py` runs native CLIs without an agent or paid model. It measures
setup and lookup separately and saves the responses for inspection. It uses
one name per repository. Repeating a name gives timing samples, not new
evidence about accuracy. Keep these results separate from `pilot.json`.

## 1. Install only the tools you want

Use Linux, Git, Python 3.11.5–3.14, stable Rust, a C toolchain and ripgrep.
The runner builds codebot in release mode if selected. For a quick check:

```sh
python3 benchmarks/compare.py --repo requests --tools codebot rg
```

For [Trail (formerly Graft)](https://github.com/trailhq/Trail-Code) and
[CodeGraph](https://github.com/colbymchenry/codegraph), use Node.js 24+
and npm. These installs are local to `target/`. Trail and Graft share a
codebase; use `trail` once. No agent installation or `trail init` is needed.

```sh
npm install --prefix target/bench-tools/graph --ignore-scripts --no-audit --no-fund \
  @trailhq/trail-code@0.34.1 @colbymchenry/codegraph@1.6.7
```

For [Graphify](https://github.com/Graphify-Labs/graphify), enable Python's
`venv` and `pip` first:

```sh
python3 -m venv target/bench-tools/graphify
target/bench-tools/graphify/bin/python -m pip install graphifyy==0.9.138
```

For the full `suite.py` comparison, also build Universal Ctags 6.1.0 and
`readtags` using the pilot's checksum-verified setup. Install curl, tar,
GNU Make, Autoconf, Automake and pkg-config, then run from the project root:

```sh
python3 -c 'from benchmarks.run import build; build()'
python3 benchmarks/suite.py --repos requests gin ripgrep vue django commons-lang newtonsoft fmt composer jekyll --trials 3
```

The runner checkpoints the JSON atomically after each completed
repository/trial/tool unit. If the measurement is interrupted, rerun the same
command with `--resume` and the same `--out`. It verifies the host, source
revision, tool versions, repository list, trial count and task corpus before
reusing completed units; the interrupted unit is repeated. A partial checkpoint
is not publishable until every expected unit is present.

To check a codebot change quickly, run `python3 benchmarks/suite.py --tools codebot --repos requests gin`
before and after on the same host. Use `--out target/before.json` and
`--out target/after.json` to retain both runs. Compare the same targets and
check edit verification, qualified lookups and missing names alongside timings.

The [benchmark page](https://codebot.alejo-ortega.xyz/benchmarks/) reads
`benchmarks/suite-results.json` at build time. When publishing a reviewed
six-tool run, archive the previous observations and update the snapshot,
date, examples, versions and proposed goals in `docs/src/content/docs/benchmarks.mdx`
and `docs/src/benchmarks/`. The charts pool trials automatically.

The top-level versions are pinned. Transitive dependencies and host tools can
vary. Keep the npm lockfile and `pip freeze` output with any formal experiment.
The runner uses temporary homes and checkouts and passes no API keys. This
is process configuration, not a security sandbox. Use a disposable environment
for third-party packages. No global agent hooks or provider login are required.

## 2. Choose a snapshot

| `--repo` | Tag | Query | Reference declaration |
|---|---|---|---|
| `requests` | v2.32.3 | HTTPAdapter | [src/requests/adapters.py:167](https://github.com/psf/requests/blob/0e322af87745eff34caffe4df68456ebc20d9068/src/requests/adapters.py#L167) |
| `ripgrep` | 14.1.1 | Searcher | [crates/searcher/src/searcher/mod.rs:577](https://github.com/BurntSushi/ripgrep/blob/4649aa9700619f94cf9c66876e9549d83420e16c/crates/searcher/src/searcher/mod.rs#L577) |
| `gin` | v1.10.0 | ServeHTTP | [gin.go:583](https://github.com/gin-gonic/gin/blob/75ccf94d605a05fe24817fc2f166f6f2959d5cea/gin.go#L583) |
| `vue` | v3.5.13 | reactive | [packages/reactivity/src/reactive.ts:92](https://github.com/vuejs/core/blob/6eb29d345aa73746207f80c89ee8b37ff7b949c9/packages/reactivity/src/reactive.ts#L92) |
| `django` | 5.1 | QuerySet | [django/db/models/query.py:293](https://github.com/django/django/blob/373cb3037fe4e67adbac9ac43340391e859aa957/django/db/models/query.py#L293) |
| `commons-lang` | rel/commons-lang-3.22.0 | StringUtils | [src/main/java/org/apache/commons/lang3/StringUtils.java:142](https://github.com/apache/commons-lang/blob/562de6e40e0742f471adefcf05bd4b273d995028/src/main/java/org/apache/commons/lang3/StringUtils.java#L142) |
| `newtonsoft` | 13.0.4 | JsonSerializer | [Src/Newtonsoft.Json/JsonSerializer.cs:49](https://github.com/JamesNK/Newtonsoft.Json/blob/4e13299d4b0ec96bd4df9954ef646bd2d1b5bf2a/Src/Newtonsoft.Json/JsonSerializer.cs#L49) |
| `fmt` | 12.2.1 | format_error | [include/fmt/format.h:954](https://github.com/fmtlib/fmt/blob/208219daff58f2a7438f6931cc2ddc358acf33ef/include/fmt/format.h#L954) |
| `composer` | 2.11.4 | Installer | [src/Composer/Installer.php:84](https://github.com/composer/composer/blob/d55fa03e49a8196d671e0a2ad8358b642ae85f2e/src/Composer/Installer.php#L84) |
| `jekyll` | v4.4.1 | Site | [lib/jekyll/site.rb:4](https://github.com/jekyll/jekyll/blob/1f319fb273b6cdf876bc6edd38d7477935cdda8c/lib/jekyll/site.rb#L4) |

Start small. Check that each tool returns useful output before running larger
repositories. Internet access is needed for cloning. Each invocation verifies
the tag's full commit SHA and prints a new output directory.

```sh
python3 benchmarks/compare.py --repo requests \
  --tools codebot rg trail graphify codegraph --trials 1 --lookups 2
```

For a repeatable series, run sequentially on an otherwise idle machine. The
suite refuses overlapping measured runs because they distort timings; offline
`--report` inspection remains available while a measurement is active:

```sh
for repo in requests ripgrep gin vue django commons-lang newtonsoft fmt composer jekyll; do
  python3 benchmarks/compare.py --repo "$repo" \
    --tools codebot rg trail graphify codegraph --trials 5 --lookups 10 \
    || break
done
```

Each trial shuffles tool order with a seeded generator. Each tool gets a
fresh clone and home. The OS filesystem cache remains shared. Each lookup
starts a new CLI process; codebot's server stays up within its trial.
The runner measures wall time through process exit, including output capture.

| Tool | Build | Lookup |
|---|---|---|
| codebot | `index --json` after `start` and `add .` | `search NAME --limit 10 --format locations` |
| rg | none | literal whole-word search, sorted by path, including mentions |
| trail | `build` | `grep NAME --fixed --json` (grouped matches) |
| graphify | `extract . --code-only` | `query NAME --budget 1500` (related nodes) |
| codegraph | `init` | `query NAME --limit 10 --json` |

This uses default repository coverage for each tool. The pilot instead
restricted languages and gave `rg` a declaration regex. Graph construction
also does additional work beyond finding definitions. In the full suite,
refresh measurements use each tool's native update interface where one exists:
`codebot index`, a full Ctags rebuild, `trail build`, `codegraph sync` and
`graphify update .`.

## 3. Review and share

Use the exact path printed at the start of the run:

```sh
python3 benchmarks/compare.py --report target/comparisons/requests-REPLACE_WITH_RUN_ID
```

- `run.json`: versions, revision, query and expected location.
- `TRIAL-TOOL/events.jsonl`: command, elapsed milliseconds, stdout bytes and exit status.
- `TRIAL-TOOL/*.out` and `*.err`: original output and diagnostics. Check
  `build.err` and `lookup-0.out` first. A command failure stops that tool's
  trial; the runner continues other trials and exits nonzero.
- The Markdown summary counts successful commands against planned counts.
  Medians exclude failed commands. `start`, `add` and `stop` are logged
  separately. Add startup, registration, build and first lookup per trial
  when comparing time to first answer.

Review the **first response per trial** against the reference. Score `exact`
if it identifies the declaration path and starting line, `file` if it
identifies only the right file, `miss` otherwise, or `error` for failed
commands. Flag truncation separately. For example, Graphify's Requests
response can truncate at 1,500 estimated tokens. Check what was actually
returned. Do not increase the budget for selected misses. A mention in a
test or import is insufficient. Report counts, not just timing.

Record machine/OS, tool versions, command, commit, repetitions, failures,
score counts and limitations with the table. `target/` is ignored and
`cargo clean` can erase it. Copy reviewed artifacts elsewhere before cleaning.
Remove private paths and inspect logs before sharing. Keep published runs
immutable and submit new findings in a separate change.

To add a repository, extend `CASES` in [compare.py](compare.py) with a
GitHub slug, tag, full commit SHA, bare name and manually verified
`path:line`. For a new tool, add its executable, build and lookup arguments
to `COMMANDS` and update version detection. Test with one trial first.

## Task-style questions

Exact-name lookup is only part of the job agents do. Real tasks start with
questions like "where does the client retry failed requests?", not with a
symbol. `suite.py` therefore includes eight manually reviewed task questions
per repository (80 total), stored in `benchmarks/tasks.json`. Each question
has several acceptable definition spans because preparation, routing or
evaluation can legitimately begin at more than one definition in a pipeline.
Review those targets before changing ranking behavior; do not widen them to
fit a tool.

The suite measures both compact location-oriented retrieval and the best
native source-bearing interface exposed by each tool:

| Tool | Compact task command tested | Source-bearing task command tested |
|---|---|---|
| codebot | `ask QUESTION --limit 10` | `ask QUESTION --limit 10 --source --budget 1500` |
| Trail | `ask QUESTION --json` | `ask QUESTION --json --source` |
| CodeGraph | `context QUESTION --format json` | `explore QUESTION` |
| Graphify | `query QUESTION --budget 1500` | `query QUESTION --budget 1500` (no separate source mode) |

A hit requires a returned line inside an accepted definition span. Hit@1
and Hit@5 measure exact accepted-span ranks; File@5 accepts any line in an
accepted file. The report separates the first question (cold retrieval-cache
cost for codebot) from the warm median, and NL TTFA adds startup,
registration, cold indexing and the first task query. Ctags and ripgrep have
no native natural-language query interface, so they are marked unsupported
rather than approximated with literal text search.

CodeGraph's markdown `explore` output is a context packet rather than a ranked
location list. The parser preserves its explicit blast-radius symbol pointers,
then infers at most one definition line for each symbol named in a source-file
heading. Heading kinds distinguish methods from same-named functions, and
function-valued variables require callable initializer syntax. Before matching
TypeScript and JavaScript callables, comments, strings and regex literals are
masked without moving line numbers; that lexical state resets wherever the
packet omits source lines. Qualified
duplicate methods require evidence inside their owner scope, and repeated
unqualified names remain unresolved when the packet lacks enough context to
distinguish them. Focused headings without kinds require visible declaration
syntax. Rows labeled as calls, imports or other uses may contribute a location
only when declaration syntax is visible; they do not fall back to arbitrary
identifier mentions. Individual evidence rows are used
for coverage and cost but are never counted as separate ranked definitions.
This is a conservative approximation of how an agent can use that interface,
not a claim that `explore` exposes the same ranking contract as JSON location
output.

`ask` (alias `query`) is deterministic and offline: it ranks definitions by
matching the question's words against names, qualified names, paths,
documentation, signatures, bounded implementation evidence and structural
import/delegation evidence. Without `--json`, it emits compact line-oriented
locations; `--source` adds focused line-numbered excerpts and may add
`related` implementation methods for container types or backing implementations
for thin wrappers. It does not produce a prose answer or a complete call graph.

Response tokens are estimated at four bytes per token. Because a compact
location list can shift cost into a follow-up file read, the suite also
models evidence tokens: if the returned source does not cover at least 98%
of the source bytes in the first 80 lines of the correct target span, the
model conservatively adds that target window as a required read. This is a
comparable cost model, not a billing measurement. For real end-to-end
model-input and turn costs, use the agent-evaluation protocol below.

## Agent brief

Copy this into your preferred coding agent with the codebot checkout open.
Change the repository list or tools as needed.

```text
Read benchmarks/README.md. Run the native CLI comparison on requests first,
then gin, using codebot, rg, trail, graphify and codegraph. Use the documented
local installs only. No global installs, agent hooks, API keys or paid models.
First run one trial and two lookups on requests. Inspect stdout and stderr
for every tool. If setup works, run five trials and ten lookups per tool per
repository, sequentially. Preserve failures; report missing prerequisites.
Do not change code, tool flags, the reference answers or published results.
Use --report on each run directory. Review lookup-0.out for each trial
against the reference and count exact/file/miss/error plus truncations.
Return the commands, machine, versions, output directories, timing tables,
scores, failures and caveats. Do not commit, push or publish.
```

## If the agent itself is being evaluated

Use a separate operator to prepare a clean checkout at the pinned SHA and
configure one tool per session. Keep this guide and answer key outside the
agent workspace. `compare.py` deletes its temporary checkouts, so prepare
these sessions independently. Use the same base tools (read, shell, rg),
model, reasoning settings, budget and prompt for every configuration,
including a baseline without an extra tool. Start fresh sessions in shuffled
order, at least three per configuration. Example task for Requests:

> Find where outgoing HTTP requests are prepared before sending. Choose the
> single best implementation definition, cite its path and line, and do not edit files.

Verify citations and behavior against the pinned source. Record correctness,
actual tool adoption, elapsed time, tool calls, cached and uncached input,
output tokens and cost when available. Compare tools within each agent/model
pair. Obtain a spending limit before paid runs.

`agent_eval.py` automates that protocol with Devin CLI sessions using the
free SWE-2.1 Medium model. It prepares isolated repository copies, enforces
tool-specific retrieval discipline, exports ATIF telemetry, checks answers
against the accepted spans, applies a 300-second agent cap by default, and
flags competing-tool or broad-search contamination. Case order is deterministically
shuffled with a seed to reduce manual ordering bias, but wall-time and cache
behavior remain noisy in a small parallel matrix. Example:

```sh
python3 benchmarks/agent_eval.py --repos requests --tasks prepare-request \
  --trials 3 --jobs 3 --out target/agent-eval.jsonl \
  --transcripts target/agent-transcripts
```

The published cross-repository pilot uses one reviewed task per repository.
Run each repository into the same output file so completed cases are not
repeated, then validate and format the complete matrix for publication with
`--publish`:

```sh
python3 benchmarks/agent_eval.py --repos requests --tasks prepare-request --trials 3 --jobs 3 --out target/agent-eval.jsonl --transcripts target/agent-transcripts
python3 benchmarks/agent_eval.py --repos gin --tasks middleware-chain --trials 3 --jobs 3 --out target/agent-eval.jsonl --transcripts target/agent-transcripts
python3 benchmarks/agent_eval.py --repos ripgrep --tasks gitignore-matching --trials 3 --jobs 3 --out target/agent-eval.jsonl --transcripts target/agent-transcripts
python3 benchmarks/agent_eval.py --repos vue --tasks refs-computed --trials 3 --jobs 3 --out target/agent-eval.jsonl --transcripts target/agent-transcripts
python3 benchmarks/agent_eval.py --repos django --tasks auth-password --trials 3 --jobs 3 --out target/agent-eval.jsonl --transcripts target/agent-transcripts
python3 benchmarks/agent_eval.py --report target/agent-eval.jsonl --publish benchmarks/agent-results.json
```

ATIF prompt tokens are cumulative model-input tokens across turns. The report
also subtracts cached prompt tokens as a marginal-context estimate; that estimate
is timing-sensitive and neither token column is a billing measurement. Keep the
Devin system prompt, model, tasks and tool instructions constant across
compared arms. Correctness includes timed-out sessions. If ATIF telemetry
cannot be exported, token, tool-call and contamination aggregates omit that
session and publish it as unknown rather than treating the missing measurement
as zero.
