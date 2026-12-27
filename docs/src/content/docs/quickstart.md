---
title: Quickstart
---
On Linux (x86_64 or ARM64), install Git, then run:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot doctor
codebot start
```

The [script](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) needs `curl`, `tar`, `xz` and `sha256sum`. It verifies the checksum and installs to `~/.local/bin`, which must be on your PATH. To choose a release or another directory, set `CODEBOT_VERSION` or `CODEBOT_INSTALL_DIR`:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | CODEBOT_VERSION=0.2.0 CODEBOT_INSTALL_DIR=~/bin bash
```

To build from source instead, install stable Rust, a C compiler and Make. From the codebot source directory, run `cargo install --locked --path .`.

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
