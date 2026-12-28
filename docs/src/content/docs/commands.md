---
title: CLI reference
---
| Command | Effect |
| --- | --- |
| `serve` / `start` | Run in the foreground / background |
| `stop` / `status` | Stop the server / inspect process and counts |
| `doctor` | Report Git availability, paths and connectivity |
| `update [--check]` | Install a newer GitHub release in place, or just check for one |
| `add [path]` | Register a Git repository and discover linked worktrees |
| `list` / `info` | Show registered checkouts / current checkout |
| `worktree list` / `worktree sync` | Inspect / refresh registered paths from Git |
| `languages` | Show built-in language IDs, extensions and special filenames, even offline |
| `index [--lang IDS]` | Refresh the current checkout, optionally limited to comma-separated IDs |
| `search NAME [--lang IDS] [--kind KINDS] [--limit N]` | Case-sensitive qualified name substring search, exact names first. Default 20, maximum 200 |
| `visualize [--port PORT] [--no-open]` | Serve an interactive snapshot of the indexed worktree on loopback until Ctrl+C. The default port is automatic. |
| `remove` | Forget the current project and all linked indexes, then prune unused objects |
| `skill show\|install\|status\|update\|uninstall` | Manage the embedded instructions |

Add `--json` to receive `{"ok":true,"data":...}` or `{"ok":false,"error":{"code":"...","message":"..."}}`. Exit status is 0 on success, 1 on execution errors, 2 for incorrect usage. Zero matches is a success. Check `data.truncated` for additional matches.

```sh
codebot index --lang python,go
codebot search Widget.render --kind method --json
codebot search Widget --lang typescript,tsx --kind class,interface
```

`info` reports file and symbol totals by language. `index` also reports parse counts, cache hits and skipped binary or invalid UTF-8 files. Each search hit includes `language`, `kind`, `name`, `qualified_name`, `parent`, `path`, `start_line` and `end_line`. The graph records file-to-definition relationships and syntactic nesting. It does not expand macros, resolve calls or verify types.

The WebGL viewer groups indexed files and definitions by directory. Static
JavaScript and TypeScript import links use relative paths and root
`tsconfig.json` aliases. Reindex and relaunch to refresh the snapshot.
The viewer exposes paths, symbols and links to local users with access to
its port. With `--json`, the first line contains `data.url`.

## Update the CLI

Run `codebot update --check` from any directory, even with the server stopped.
It uses `curl` to check GitHub Releases. With `--json`, `data.current` is the
version you started with, `data.latest` is the latest release, `data.available`
indicates whether it was newer, and `data.updated` reports whether it was installed.

`codebot update` uses the bundled Bash or PowerShell installer to verify the
SHA-256 checksum and replace the running CLI in its original directory. If the
server was running, run `codebot stop` then `codebot start`. Use `codebot skill
update` separately to refresh an installed agent skill.

Before 0.5.1, rerun the installer once to get the command. For Cargo installations,
update your source checkout and run `cargo install --locked --path .`.
