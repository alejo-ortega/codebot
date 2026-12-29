---
title: Storage and worktrees
description: How codebot stores its index, shares work between Git worktrees, and decides which files to read.
---
## Use a separate worktree for each agent

Each worktree has its own index, so agents on different branches don’t see each other’s changes in their results. All of them share one server. After creating a worktree, run these commands inside it:

```sh
codebot worktree sync
codebot index
```

Check `cache_hits` in the output to see how many files reused earlier analysis. After removing a worktree, run `codebot worktree sync` again from one that remains.

## How indexing works

Git's common directory identifies a repository. Each checkout root has its own file map and last index time (Unix seconds). Branch names can change without moving the checkout.

`index` reads supported tracked and non-ignored untracked files, skipping symlinks, binary data containing NUL bytes and invalid UTF-8. Each file row stores its size and modification time. When both match the previous row and the language, grammar and extractor revisions are still current, the file is reused without reading or hashing it. Otherwise codebot reads the file and hashes it with BLAKE3. SQLite caches definitions by language, grammar version, extractor revision and digest, so identical files with the same parsing mode share work across projects. Component filenames are stored separately from the shared definitions. The metadata shortcut trusts modification times; if a tool changes content while preserving both size and timestamp, update the timestamp (for example with `touch path`) before indexing.

A transaction applies the selected languages' file additions, changes and deletions together. Failed refreshes preserve the previous maps. The server processes one request at a time. `indexed_at` records the last refresh, including a partial refresh. After changing branches or moving files between languages, run `codebot index` without language filters.

For natural-language retrieval, each definition also stores a bounded weighted vocabulary projection derived from nearby documentation, the signature and sampled implementation and comment text. Import rows can include normalized leaf symbols in supported languages for structural retrieval evidence. These are lexical tokens, weights and import facts, not complete file contents or a resolved call graph. They stay in the local SQLite database and are reused only while the extractor revision is current.

The visualizer adds an import cache to the existing schema. Static imports are cached
by content hash and resolved separately for each worktree. Restart the server
and run a full index after upgrading.

Versions 0.6 and 0.7 use schema 5. Startup migrates schema versions 1 through 4 where possible, preserving project registrations and compatible parse results. File rows without current metadata or extractor revisions are read once and then reused. Stop the old server before upgrading and run a full `codebot index` in each checkout. Schema migrations are one-way.

| Location | Contents |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registry and cached facts |
| `$XDG_RUNTIME_DIR/codebot` | `server.sock` and `server.lock` |
| `$XDG_STATE_HOME/codebot` | Background server log |

Defaults are `~/.local/share`, `~/.cache` and `~/.local/state` respectively. On Windows, `~` is your user profile, whose default permissions keep the index private. codebot checks directory permissions only on Linux and macOS, so keep any custom location private yourself. Use private directories outside your projects. Keep the same environment for the server and CLI. Indexing prunes cached objects once no registered file references them. There is no age- or size-based eviction for objects still in use.
