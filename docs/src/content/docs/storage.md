---
title: Storage and worktrees
description: How codebot stores its index, shares work between Git worktrees, and decides which files to read.
---
## Use a separate worktree for each agent

New linked worktrees of registered repositories are discovered on first use. Each has its own index and reuses parsed content from identical files. `codebot worktree list` reconciles additions, moves and removals with Git. `codebot worktree sync` remains available.

`codebot stop` stops the server and keeps the index on disk. The next repository command starts it again. `codebot doctor` checks Git, storage and connectivity without starting the server.

## How indexing works

Git's common directory identifies a repository. Each checkout root has its own file map and last index time (Unix seconds). Branch names can change without moving the checkout.

Git supplies tracked and non-ignored untracked paths. codebot skips symlinks, binary data and invalid UTF-8. It checks size, modification time, grammar and extractor versions, plus device, inode and change time on Unix or creation time on Windows. Matching files reuse their definitions. Changed files share BLAKE3 content hashes within each parsing mode. Metadata can miss edits that preserve all checked fields.

`ask`, `search` and `visualize` build or refresh the current checkout automatically, including saved edits and branch switches. Use `--no-refresh` to read the last snapshot. If an editor preserves file sizes and timestamps, run `codebot index --verify` to check content hashes.

Each refresh is transactional. Failures preserve the previous snapshot. Unchanged checks preserve `indexed_at` and the in-memory ranking cache. A partial refresh leaves other languages for the next full query.

For natural-language retrieval, each definition also stores a bounded weighted vocabulary projection derived from nearby documentation, the signature and sampled implementation and comment text. Import rows can include normalized leaf symbols in supported languages for structural retrieval evidence. These are lexical tokens, weights and import facts, not complete file contents or a resolved call graph. They stay in the local SQLite database and are reused only while the extractor revision is current.

The visualizer adds an import cache to the existing schema. Static imports are cached
by content hash and resolved separately for each worktree. Restart the server
and run a full index after upgrading.

Startup migrates schemas 1–5 to schema 6, preserving registrations and compatible parse objects. Older rows are checked once. Stop the old server before upgrading. Migration is one-way.

| Location | Contents |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registry and cached facts |
| `$XDG_RUNTIME_DIR/codebot` | `startup.lock`, `server.sock` and `server.lock` |
| `$XDG_STATE_HOME/codebot` | Background server log |

Defaults are `~/.local/share`, `~/.cache` and `~/.local/state` respectively. On Windows, `~` is your user profile, whose default permissions keep the index private. codebot checks directory permissions only on Linux and macOS, so keep any custom location private yourself. Use private directories outside your projects. Keep the same environment for the server and CLI. Indexing prunes cached objects once no registered file references them. There is no age- or size-based eviction for objects still in use.
