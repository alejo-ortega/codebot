---
title: Storage and worktrees
---
Git's common directory identifies a repository. Each checkout root has its own file map and last index time (Unix seconds). Branch names can change without moving the checkout.

`index` reads supported tracked and non-ignored untracked files, skipping symlinks, binary data containing NUL bytes and invalid UTF-8. Each refresh hashes files again. SQLite caches definitions by language, grammar version, extractor revision and BLAKE3 digest. Identical files with the same parsing mode share work across projects. Component filenames are stored separately from the shared definitions.

A transaction replaces the selected languages' file maps. Failed refreshes preserve the previous maps. The server processes one request at a time. `indexed_at` records the last refresh, including a partial refresh. After changing branches or moving files between languages, run a full `codebot index`.

The visualizer adds an import cache to the existing schema. Static imports are cached
by content hash and resolved separately for each worktree. Restart the server
and run a full index after upgrading.

Version 0.2 upgrades a 0.1 database on startup, preserving project registrations and previous Rust results. Stop the old server before upgrading and refresh each checkout to get qualified names and multilingual results. The schema upgrade is one-way.

| Location | Contents |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registry and cached facts |
| `$XDG_RUNTIME_DIR/codebot` | `server.sock` and `server.lock` |
| `$XDG_STATE_HOME/codebot` | Background server log |

Defaults are `~/.local/share`, `~/.cache` and `~/.local/state` respectively. On Windows, `~` is your user profile, whose default permissions keep the index private. codebot checks directory permissions only on Linux and macOS, so keep any custom location private yourself. Use private directories outside your projects. Keep the same environment for the server and CLI. There is no automatic cache eviction yet.
