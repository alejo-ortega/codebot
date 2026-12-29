# Local server and index freshness measurements

Measured on Linux x86-64 with an Intel Core i5-10300H. The baseline was
`49361cf`. The comparison used the working tree with automatic startup and
refresh. Both binaries were built in release mode with the locked dependencies.
The same machine ran both versions, with separate temporary data, runtime and
state directories. These measurements are separate from the published suite.

## Five pinned repositories

The table shows baseline → updated medians in milliseconds across three
trials per repository. The search column uses 24 bare name lookups per
repository. The old search used the last snapshot. The updated search checks
the working tree on every call.

| Repository | Cold index | Unchanged index | One edit | Linked index | Search |
|---|---:|---:|---:|---:|---:|
| Requests | 61.62 → 61.78 | 6.97 → 2.79 | 16.78 → 16.88 | 16.90 → 16.34 | 1.66 → 3.26 |
| Gin | 86.72 → 98.82 | 8.23 → 2.86 | 11.35 → 14.66 | 9.77 → 8.72 | 1.74 → 3.18 |
| ripgrep | 186.84 → 179.97 | 12.37 → 3.33 | 18.84 → 18.23 | 17.75 → 18.64 | 1.79 → 4.43 |
| Vue | 379.60 → 421.57 | 9.18 → 5.13 | 14.39 → 14.70 | 15.91 → 16.29 | 1.77 → 5.13 |
| Django | 1740 → 1880 | 45.14 → 35.47 | 84.92 → 82.09 | 89.06 → 95.13 | 2.61 → 30.41 |

All 15 edits were found. All 420 lookup events matched the baseline on
success, exact rank, file rank, result count and stdout bytes. The task
response and evidence token estimates were unchanged. These are repeated
measurements of the same questions.

The largest index, Django, grew from 21.49 to 21.59 MiB and peak RSS grew
from 166.1 to 170.6 MiB. Cold scans now capture extra file metadata and
check it again after reading. Batching candidate lookups in one SQLite
transaction reduced the initial implementation's Django cold median from
2.22 s to 1.88 s. Cold and one-edit timings varied between runs. Three
samples give limited precision.

## Focused Vue workflow

The separate harness uses three fresh clones and ten warm iterations per
clone. Warm timings include CLI process startup. Each iteration explicitly
refreshes an unchanged checkout before asking the same question. This
exercises the ranking cache invalidation that used to happen on every
refresh. The speedup below applies to that sequence.

| Operation | Baseline median / p95 (ms) | Updated median / p95 (ms) |
|---|---:|---:|
| Status | 1.18 / 1.79 | 1.01 / 1.30 |
| Unchanged index | 14.73 / 19.14 | 5.12 / 6.38 |
| Ask after unchanged index | 119.10 / 145.91 | 9.17 / 11.38 |
| Search | 2.41 / 3.86 | 5.35 / 7.33 |
| Ask with explicit snapshot | — | 5.98 / 8.12 |
| Search with explicit snapshot | — | 1.92 / 2.53 |

Startup plus registration took 36.79 → 16.31 ms. Discovery plus indexing
a newly linked checkout took 44.55 → 43.62 ms. The updated warm pass reused
641 files and parsed zero. The edit parsed one file. The linked checkout
reused 640 parse objects and parsed one file that differed from the edited
checkout. Compact ask and search output stayed at 454 and 70 bytes.

Checking Git and file metadata on each query adds latency, especially for
large repositories. Use `--no-refresh` only when a snapshot is appropriate.
A snapshot can miss edits, and source evidence still checks for stale files.

## Reproduce

Run from the repository root with the [suite prerequisites](README.md).
Keep the baseline release executable before rebuilding the updated version.
Run the suite on each revision with distinct output paths. The focused
harness accepts either binary, detects snapshot support from help, and
emits JSON with median and nearest-rank p95 timing pairs, output sizes and
index counters. Choose a temporary directory outside any Git checkout.

```sh
TMPDIR=/var/tmp python3 benchmarks/suite.py --tools codebot --trials 3 --out target/dx-checked.json
TMPDIR=/var/tmp python3 benchmarks/freshness.py target/release/codebot >target/dx-micro-checked.json
```
