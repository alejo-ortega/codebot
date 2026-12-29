---
title: CLI reference
description: Every codebot command, its JSON output, exit codes, and error codes.
---
## Find code

| Command | Effect |
| --- | --- |
| `ask QUESTION [--lang IDS] [--kind KINDS] [--limit N] [--source] [--full] [--budget N]` | Rank definitions for a plain-language question using deterministic lexical and structural evidence. Alias `query`. Default 5, maximum 50. `--source` adds focused line-numbered evidence within the token budget; `--full` prefers whole spans. No model, no network, no key |
| `search NAME [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | Case-sensitive qualified name substring search, exact names first. Default 20, maximum 200. `locations` keeps only `path`, `start_line` and `end_line` |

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
| `add [path]` | Register a Git repository and discover linked worktrees |
| `index [--lang IDS]` | Refresh the current checkout, optionally limited to comma-separated IDs |
| `list` / `info` | Show registered checkouts / current checkout |
| `worktree list` / `worktree sync` | Inspect / refresh registered paths from Git |
| `languages` | Show built-in language IDs, extensions and special filenames, even offline |
| `remove` | Forget the current project and all linked indexes, then prune unused objects |

## Server and maintenance

| Command | Effect |
| --- | --- |
| `serve` / `start` | Run in the foreground / background |
| `stop` / `status` | Stop the server / inspect process and counts |
| `doctor` | Report Git availability, paths and connectivity |
| `update [--check]` | Install a newer GitHub release in place, or just check for one |
| `skill show\|install\|status\|update\|uninstall` | Manage the agent skill. `--dir` sets the skills directory, in a project or your home directory |
| `visualize [--port PORT] [--no-open]` | Serve an interactive snapshot of the indexed worktree on loopback until Ctrl+C. The default port is automatic. |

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
| `data.indexed_at` | `search`, `info` | Last index time, in Unix seconds |
| `data.source` | `ask --source` | Evidence mode, budget, byte count and truncation summary |

`ask` results include `name`, `kind`, `path`, `start_line` and `end_line`. Container results may also include `related` implementation methods, and thin wrappers may use the same field to point at backing implementations, with the same location fields. With `--source`, results or related entries can include an `evidence` object with `text`, `complete`, `truncated`, `bytes` and the evidence line range. `search` adds `language`, `qualified_name` and `parent`; `--format locations` keeps only `path`, `start_line` and `end_line`. Paths are relative to the checkout root and line numbers start at 1.

The error codes are `SERVER_UNAVAILABLE`, `PROJECT_NOT_REGISTERED`, `WORKTREE_UNKNOWN`, `INDEX_MISSING`, `INDEX_STALE`, `GIT_ERROR`, `INVALID_ARGUMENT` and `COMMAND_FAILED`. The [agent guide](../skill/#recover-from-errors) lists the fix for each one.

## How `ask` ranks results

Use `ask` when you only know what the code should do and `search` when you know the exact name. `ask` ignores common English filler words, matches the remaining words against identifier and path words plus indexed documentation, signatures and bounded implementation text, and uses simple stemming. It also uses language-neutral import and delegation evidence to distinguish implementations from same-named wrappers when those relationships are explicit. It weights the main clause above trailing context after words such as `before` or `when`, gives clustered evidence in one file a small corroboration bonus, and ranks test, fixture and example files lower. Questions work best in English, the language of most identifiers. It does not understand meaning — unrelated synonyms do not match — so treat the ranking as a shortlist and verify the source. Each `ask` hit includes `name`, `kind`, `path`, `start_line` and `end_line`, and the response lists the `terms` actually used. The goal is cheap, deterministic evidence about which locations to open first, not a prose answer or a complete call graph.

## What the index records

`info` reports file and symbol totals by language. `index` also reports parse counts, content-cache hits, unchanged-file reuses, removed rows, evicted cache objects, and skipped binary or invalid UTF-8 files. Each detailed search hit includes `language`, `kind`, `name`, `qualified_name`, `parent`, `path`, `start_line` and `end_line`. The graph records file-to-definition relationships and syntactic nesting. It does not expand macros, resolve calls or verify types.

## Browser viewer

`codebot visualize` prints a local URL and opens a map of the indexed worktree in a WebGL browser. The viewer is built in, so you don’t need Node.js.

- **Architecture** groups files by directory or package. Click a group to browse its files.
- **Dependencies** shows imports. Double-click a file to see what it imports and which files import it.
- **Symbols** shows definitions in a group. Press **Ctrl+K** (**Cmd+K** on macOS) to search, **F** to fit the map, or **Esc** to go back.

Larger files on the map have more incoming links or definitions. With more than 5,000 files across multiple groups, the overview combines files and links by group. Use `--no-open --port 4399` to pick a port and skip browser launch. With `--json`, the first line contains `data.url`.

Import links cover static JavaScript, TypeScript, and TSX imports and re-exports between indexed files. codebot supports relative paths and `baseUrl` or `paths` in a root `tsconfig.json` written in plain JSON. It skips external packages, dynamic imports, CommonJS calls, inherited configs, and JSON with comments.

Anyone who can access the local port can read the paths, definitions, and links in the snapshot. Press **Ctrl+C** to close the viewer. After edits, run `codebot index` and reopen it.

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
