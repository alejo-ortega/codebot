---
title: Storage and worktrees
---
Git's common directory identifies a repository. Each checkout root has its own file map and last index time (Unix seconds). Branch names can change without moving the checkout.

`index` reads tracked and non-ignored untracked `.rs` files, skipping symlinks. Each refresh hashes files again. SQLite stores extracted definitions by BLAKE3 digest and extractor version so identical files across projects share parsing work. A transaction replaces the checkout's file map. Failed refreshes preserve the previous map. The server processes one request at a time.

| Location | Contents |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registry and cached facts |
| `$XDG_RUNTIME_DIR/codebot` | `server.sock` and `server.lock` |
| `$XDG_STATE_HOME/codebot` | Background server log |

Defaults are `~/.local/share`, `~/.cache` and `~/.local/state` respectively. Use private directories outside your projects. Keep the same environment for the server and CLI. There is no automatic cache eviction yet.
