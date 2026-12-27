---
title: Benchmarks
description: Reproduce the first definition lookup, indexing and worktree experiments.
---

## First results · 27 December 2026

**Ctags built the index and returned candidates fastest on both repositories.**
Codebot and the ripgrep declaration search placed the intended definition in
the first five for 19 of 20 names. Ctags did so for 18. All three ranked
the intended `build` seventh; Ctags also ranked `RegexMatcher` seventh.
One name accounts for the entire Hit@5 difference.

Codebot's strongest result was reuse. In every trial the second worktree
reused all 36 Python files or all 98 Rust files. A one-file edit caused
exactly one parse, and all ten isolation checks passed. On the ripgrep
repository, indexing the second checkout took a median 15.84 ms versus
586.81 ms for the first.

| Repo | Tool | Operation | n | Median ms | P95 ms | Hit@1 / Hit@5 | Mean bytes |
|---|---|---|---:|---:|---:|---:|---:|
| requests | codebot | cold | 5 | 161.10 | — | — | — |
| requests | ctags | cold | 5 | 18.78 | — | — | — |
| requests | codebot | unchanged | 5 | 13.55 | — | — | — |
| requests | codebot | linked | 5 | 15.45 | — | — | — |
| requests | codebot | edit | 5 | 26.12 | — | — | — |
| requests | codebot | lookup | 100 | 9.45 | 12.08 | 90% / 100% | 1406 |
| requests | ctags | lookup | 100 | 1.63 | 2.55 | 90% / 100% | 55 |
| requests | rg | lookup | 100 | 7.99 | 10.81 | 90% / 100% | 84 |
| ripgrep | codebot | cold | 5 | 586.81 | — | — | — |
| ripgrep | ctags | cold | 5 | 45.39 | — | — | — |
| ripgrep | codebot | unchanged | 5 | 14.62 | — | — | — |
| ripgrep | codebot | linked | 5 | 15.84 | — | — | — |
| ripgrep | codebot | edit | 5 | 25.99 | — | — | — |
| ripgrep | codebot | lookup | 100 | 8.91 | 13.51 | 60% / 90% | 1876 |
| ripgrep | ctags | lookup | 100 | 1.38 | 2.12 | 60% / 80% | 257 |
| ripgrep | rg | lookup | 100 | 8.56 | 13.31 | 60% / 90% | 322 |

Host: Intel Core i5-10300H, Linux 7.4.0-6-cachyos, Python 3.14.10.
Tools: codebot 0.2.0 (`6499052`), Universal Ctags 6.1.0 and ripgrep 16.0.0.
Source snapshots: [Requests v2.32.3](https://github.com/psf/requests/tree/0e322af87745eff34caffe4df68456ebc20d9068)
and [ripgrep 14.1.1](https://github.com/BurntSushi/ripgrep/tree/4649aa9700619f94cf9c66876e9549d83420e16c).
This is a single-host pilot without CPU isolation. Small timing differences
may reflect host load. It does not measure agent performance.

## Strategy

The [comparison guide](https://github.com/alejo-ortega/codebot/tree/main/benchmarks)
includes a separate CLI runner for Trail (Graft), CodeGraph, Graphify, codebot
and ripgrep, plus instructions to delegate a run to another agent.

Start with a task all three tools can perform: given a bare name, return
candidate definition locations. Measure time and check the answers together.
Separate the cost of building an index from repeated lookups. For codebot,
also test whether a cache hit avoids parsing and whether an edit stays local
to one checkout.

The next comparison should add larger repositories, missing names, qualified
names and more ambiguous targets. Rotate index build order and record peak
memory, storage and time from startup to the first correct result. Compare
CodeGraph, Graphify and Trail-code (formerly Graft) on operations they support.
Keep agent experiments separate: hold model, prompts, tools available to the
baseline and budgets constant; repeat each task in fresh sessions; grade patches
with tests and report success, tool usage, elapsed time and cost per success.

## What the pilot measures

Each repository gets five trials with a fresh temporary home, XDG paths,
server and tags file. `cold` means empty application storage. OS caches
remain warm across runs. Codebot always indexes first, followed by Ctags.
Both restrict indexing to the repository's primary language using their
own file discovery rules. Timings exclude installation, checkout, server
startup and registration. Ripgrep searches files directly.

After indexing, each tool gets ten names twice per trial, shuffled together
with a fixed seed. The timer covers process launch through exit and stdout
capture, excluding Python parsing. The three commands differ:

- `codebot search NAME --limit 10 --json` returns ranked substring matches
  with metadata from a running server.
- Universal Ctags builds a sorted numeric tags file; `readtags` returns
  exact-name entries in file order.
- `rg` scans `.py` or `.rs` files with an anchored declaration regex, sorted
  by path for reproducibility. Sorting restricts parallelism. This measures
  one practical search recipe, not maximum ripgrep throughput.

Hit@1 and Hit@5 count trials where the intended path **and** declaration
line appear within the first one or five candidates. Each name has one
hand-checked target. Other definitions of `send` or `build` can be valid
but score as misses. The 100 observations per tool and repository represent
only ten distinct names. P95 is the nearest-rank 95th percentile. Bytes
measure raw stdout, including formatting, not model tokens.

Finally, codebot reindexes the unchanged checkout, indexes an identical
linked worktree, then reindexes the original after appending one function.
The run fails if the new name is missing or leaks into the linked checkout.
These three operations test codebot alone.

## Reproduce the pilot

[Runner](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/run.py)
and [raw observations](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/pilot.json)

From the project root on Linux, use Python 3.9+, stable Rust, Git, ripgrep,
curl, tar, a C toolchain, GNU Make, Autoconf, Automake and pkg-config.
Network access is required for builds and shallow clones.

```sh
python3 benchmarks/run.py
python3 benchmarks/run.py --report benchmarks/pilot.json
```

The first command builds the locked release binary, builds Universal Ctags
from a checksum-verified archive under `target/bench-tools`, and verifies
the commit of each cloned tag. It writes `target/pilot.json` and prints
Markdown. The second command regenerates the published table offline.
The system `rg` version is recorded, so use the same version for comparisons.
