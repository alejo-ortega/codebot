---
title: CLI reference
---
| Command | Effect |
| --- | --- |
| `serve` / `start` | Run in the foreground / background |
| `stop` / `status` | Stop the server / inspect process and counts |
| `doctor` | Report Git availability, paths and connectivity |
| `add [path]` | Register a Git repository and discover linked worktrees |
| `list` / `info` | Show registered checkouts / current checkout |
| `worktree list` / `worktree sync` | Inspect / refresh registered paths from Git |
| `index` | Refresh the current checkout |
| `search NAME [--limit N]` | Case-sensitive substring search, exact names first. Default 20, maximum 200 |
| `remove` | Forget the current project and all linked indexes, then prune unused objects |
| `skill show\|install\|status\|update\|uninstall` | Manage the embedded instructions |

Add `--json` to receive `{"ok":true,"data":...}` or `{"ok":false,"error":{"code":"...","message":"..."}}`. Exit status is 0 on success, 1 on execution errors, 2 for incorrect usage. Zero matches is a success. Check `data.truncated` for additional matches.

The first graph records file-to-definition relationships. Tree-sitter extracts named Rust items, including methods and trait signatures. Results may include inactive conditional code. It does not expand macros, resolve calls or verify types.
