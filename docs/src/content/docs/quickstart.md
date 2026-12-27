---
title: Quickstart
---
On Linux, install Git, stable Rust, a C compiler and Make. From the codebot source directory:

```sh
cargo install --locked --path .
codebot doctor
codebot start
```

From any directory inside a Git checkout:

```sh
codebot add .
codebot worktree list
codebot languages
codebot index
codebot info
codebot search main --json
```

Open the returned path relative to the checkout root. Line numbers start at one. Search reads the last completed index. Run `codebot index` after edits or switching branches.

After creating a linked checkout, run `codebot worktree sync` and `codebot index` from that checkout. Unchanged content should appear in `cache_hits`.

Run `codebot stop` when finished. Your index persists across restarts.
