---
title: CLI reference
description: Every codebot command, its JSON output, exit codes, and error codes.
---
## Find code

`add .` starts the local server on demand and registers the repository. Use `index` to build the index ahead of time and see file counts. You can also go straight to your first query. `ask`, `search` and `visualize` build or refresh the current checkout automatically, including saved edits and branch switches. Use `--no-refresh` to read the last snapshot. If an editor preserves file sizes and timestamps, run `codebot index --verify` to check content hashes.

| Command | Effect |
| --- | --- |
| `ask QUESTION [--no-refresh] [--lang IDS] [--kind KINDS] [--limit N] [--source] [--full] [--budget N]` | Rank definitions for a plain-language question using deterministic lexical and structural evidence. Alias `query`. Default 5, maximum 50. `--source` adds focused line-numbered evidence within the token budget; `--full` prefers whole spans. No model, no network, no key |
| `search NAME [--no-refresh] [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | Case-sensitive qualified name substring search, exact names first. Default 20, maximum 200. `locations` keeps only `path`, `start_line` and `end_line` |

```sh
codebot index --lang python,go
codebot ask "where are redirects resolved" --limit 5
codebot search Widget.render --kind method
codebot search Widget --lang typescript,tsx --kind class,interface
codebot search Widget.render --format locations
```

## Index and projects

| Command | Effect |
| --- | --- |
| `add [path] [--discover\|--all\|--select NAME…]` | Register a Git repository and discover linked worktrees |
| `index [--verify] [--lang IDS]` | Refresh the current checkout, optionally limited to comma-separated IDs |
| `list` / `info` | Refresh and list worktrees grouped by repository / inspect the current checkout |
| `worktree list` / `worktree sync` | Reconcile registered worktrees with Git and list them |
| `languages` | Show built-in language IDs, extensions and special filenames, even offline |
| `remove` | Forget the current project and all linked indexes, then prune unused objects |

Outside a checkout, `codebot add projects` lists Git repositories directly inside `projects`. Select numbers or ranges such as `1,3-5`, enter `all`, or cancel with `q`. For automation, discover candidates, then choose specific names or all repositories.

```sh
codebot add projects --discover --json
codebot add projects --select api --select web --json
# Alternatively, register every discovered repository
codebot add projects --all --json
```

Discovery returns one candidate per Git common directory, ordered by child name. Fields are `name`, `root`, `registered` and `worktrees` (count). Registration returns the usual checkout array. JSON and non-interactive calls never prompt. Pass `--select` once per approved name or `--all` when all are in scope.

New linked worktrees of registered repositories are discovered on first use. Each has its own index and reuses parsed content from identical files. `codebot worktree list` reconciles additions, moves and removals with Git. `codebot worktree sync` remains available.

## Server and maintenance

| Command | Effect |
| --- | --- |
| `serve` / `start` | Run in the foreground / background |
| `stop` / `status` | Stop the server / inspect process and counts |
| `doctor` | Report Git availability, paths and connectivity |
| `update [--check]` | Install a newer GitHub release in place, or just check for one |
| `skill show\|install\|status\|update\|uninstall` | Manage the agent skill. `--dir` sets the skills directory, in a project or your home directory |
| `visualize [--no-refresh] [--port PORT] [--no-open]` | Browse indexed worktrees and run Ask on loopback until Ctrl+C. The default port is automatic. |

The server runs until stopped. Concurrent launches share one process. If the server is incompatible, ensure other clients have finished, then run `codebot stop` and retry. `status` and `stop` return `SERVER_UNAVAILABLE` when stopped.

`codebot stop` stops the server and keeps the index on disk. The next repository command starts it again. `codebot doctor` checks Git, storage and connectivity without starting the server.

`info` checks the checkout without refreshing it. `coverage` describes the last index (missing, partial, full) and `freshness` compares it with disk (missing, stale, current). `index` reports `verified` when hash verification was requested. `status` includes `protocol` and `compatible`. `doctor` reports `git_version`, `server_status`, `socket`, `log` and `storage` checks. Neither probe starts the server.

## Output formats

By default, `ask` and `search` print compact line-oriented output for people and agents. Add `--json` to any command for automation. The output is one JSON object with `ok` and either `data` or `error`:

```json
{"ok":true,"data":{}}
{"ok":false,"error":{"code":"INDEX_MISSING","message":"INDEX_MISSING: run codebot index"}}
```

| Exit status | Meaning |
| --- | --- |
| 0 | Success, including a search with no matches |
| 1 | The command failed. See `error.code` |
| 2 | Incorrect usage. `error.code` is `INVALID_ARGUMENT` |

| Field | Returned by | Meaning |
| --- | --- | --- |
| `data.results` | `ask`, `search` | Matching definitions, best first |
| `data.truncated` | `ask`, `search` | `true` if there are more matches than `--limit` allowed |
| `data.terms` | `ask` | The words searched, after filler words and endings are removed |
| `data.indexed_at` | `search`, `info` | Last change to the index, in Unix seconds |
| `data.source` | `ask --source` | Evidence mode, budget, byte count and truncation summary |

`ask` results include `name`, `kind`, `path`, `start_line` and `end_line`. Container results may also include `related` implementation methods, and thin wrappers may use the same field to point at backing implementations, with the same location fields. With `--source`, results or related entries can include an `evidence` object with `text`, `complete`, `truncated`, `bytes` and the evidence line range. `search` adds `language`, `qualified_name` and `parent`; `--format locations` keeps only `path`, `start_line` and `end_line`. Paths are relative to the checkout root and line numbers start at 1.

The error codes are `SERVER_UNAVAILABLE`, `SELECTION_REQUIRED`, `PROJECT_NOT_REGISTERED`, `WORKTREE_UNKNOWN`, `INDEX_MISSING`, `INDEX_STALE`, `GIT_ERROR`, `INVALID_ARGUMENT` and `COMMAND_FAILED`. The [agent guide](../skill/#recover-from-errors) lists the fix for each one.

## How `ask` ranks results

Use `ask` when you only know what the code should do and `search` when you know the exact name. `ask` ignores common English filler words, matches the remaining words against identifier and path words plus indexed documentation, signatures and bounded implementation text, and uses simple stemming. It also uses deterministic dependency and delegation evidence to distinguish implementations from same-named wrappers when those relationships are explicit. The resolver covers Python, Rust, JavaScript/TypeScript/TSX (including embedded scripts), Go, Java, PHP, Ruby, C# and C/C++; see the language support matrix for exact semantics and boundaries. It weights the main clause above trailing context after words such as `before` or `when`, gives clustered evidence in one file a small corroboration bonus, rewards several query concepts encoded in one identifier, and ranks test, fixture, example, documentation-tooling and build-script files lower unless the question asks for them. Questions work best in English, the language of most identifiers. It does not understand meaning — unrelated synonyms do not match — so treat the ranking as a shortlist and verify the source. Each `ask` hit includes `name`, `kind`, `path`, `start_line` and `end_line`, and the response lists the `terms` actually used. The goal is cheap, deterministic evidence about which locations to open first, not a prose answer or a complete call graph.

## What the index records

`info` reports file and symbol totals by language. `index` also reports parse counts, content-cache hits, unchanged-file reuses, removed rows, evicted cache objects, and skipped binary or invalid UTF-8 files. Each detailed search hit includes `language`, `kind`, `name`, `qualified_name`, `parent`, `path`, `start_line` and `end_line`. The graph records file-to-definition relationships and syntactic nesting. It does not expand macros, resolve calls or verify types.

## Browser viewer

Run `codebot visualize` from any directory. It prints a local URL and opens a WebGL browser. Click the checkout name to see indexed worktrees grouped by repository. The current registered checkout opens first when available. Opening a graph refreshes only that checkout unless you pass `--no-refresh`. Restart the viewer to discover newly indexed worktrees.

Use **Ask** to rank up to five definitions in the selected worktree’s latest index. Select a result to locate it on the graph. Reload the page to refresh the graph after edits.

- **Architecture** groups files by directory or package. Click a group to browse its files.
- **Dependencies** shows imports. Double-click a file to see what it imports and which files import it.
- **Symbols** shows definitions in a group. Press **Ctrl+K** (**Cmd+K** on macOS) to search, **F** to fit the map, or **Esc** to go back.

Larger files on the map have more incoming links or definitions. With more than 5,000 files across multiple groups, the overview combines files and links by group. Use `--no-open --port 4399` to pick a port and skip browser launch. With `--json`, the first line contains `data.url`.

Dependency links use the same shared resolver as `ask` and cover Python, Rust, JavaScript/TypeScript/TSX, Go, Java, PHP, Ruby, C# and C/C++ between indexed files. TypeScript support includes relative modules, root `tsconfig.json` `baseUrl`/`paths` (ordinary JSONC comments and trailing commas accepted), re-exports, CommonJS `require` and dynamic `import()`. Embedded scripts in Vue, Svelte, Astro and HTML use the same extractor. External packages, non-literal specifiers, macro expansion, generated code and language-specific dynamic loading remain outside the graph. See the language support matrix for the exact evidence captured in each language.

Anyone who can access the local port can read checkout paths, browse graphs and query all listed indexes. Press **Ctrl+C** to close the viewer.

## Update the CLI

Run `codebot update --check` from any directory, even with the server stopped.
It uses `curl` to check GitHub Releases. With `--json`, `data.current` is the
version you started with, `data.latest` is the latest release, `data.available`
indicates whether it was newer, and `data.updated` reports whether it was installed.

`codebot update` uses the bundled Bash or PowerShell installer to verify the
SHA-256 checksum and replace the running CLI in its original directory. If the
server was running, run `codebot stop` then `codebot start`. Use `codebot skill
update` separately to refresh an installed agent skill, or `npx skills update codebot`
if you installed it with skills.sh.

Before 0.5.1, rerun the installer once to get the command. For Cargo installations,
update your source checkout and run `cargo install --locked --path .`.
