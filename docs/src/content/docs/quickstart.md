---
title: Quickstart
---
Install Git. On Linux (x86_64 or ARM64) or macOS (Apple Silicon), run:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot doctor
codebot start
```

On Windows (x64), run this in PowerShell instead of the first line:

```powershell
irm https://codebot-silk.vercel.app/install.ps1 | iex
```

On Linux, the script needs `curl`, `tar`, `xz` and `sha256sum`. Both scripts verify the checksum and install to `~/.local/bin`, which must be on your PATH. To choose a release or another directory, set `CODEBOT_VERSION` or `CODEBOT_INSTALL_DIR`:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | CODEBOT_VERSION=0.4.0 CODEBOT_INSTALL_DIR=~/bin bash
```

On an Intel Mac, or to build from source elsewhere, install stable Rust, a C compiler and Make. From the codebot source directory, run `cargo install --locked --path .`.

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

## Explore a codebase

After indexing, run `codebot visualize` to explore files and symbols in a WebGL browser. Use Ctrl+K or Cmd+K to search. Double-click a file to see its direct dependencies. Press Ctrl+C in the terminal to stop the viewer.

Run `codebot stop` when finished. Your index persists across restarts.
