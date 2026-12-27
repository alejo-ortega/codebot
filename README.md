# codebot

Local Rust definition search for Git worktrees. One Linux executable contains
the server, CLI and an optional [agent skill](skills/codebot/SKILL.md).

## Run from source

Requires stable Rust, a C toolchain and Git. From this source directory:

```sh
cargo install --locked --path .
codebot start
codebot skill install  # optional: ~/.agents/skills/codebot/SKILL.md
```

From a Rust Git checkout:

```sh
codebot add .
codebot index
codebot search main --limit 5 --json
codebot worktree list
codebot stop
```

`add` discovers linked worktrees. Run `worktree sync` after adding or removing
checkouts. Run `index` separately in each checkout and after changes. It reads
working files and reuses parsed definitions by content hash. There is no file
watcher, automatic cache eviction, type resolution or call graph yet.

Keep XDG paths and the skill directory outside managed repositories. See
[storage](docs/src/content/docs/storage.md) and [CLI reference](docs/src/content/docs/commands.md).

## Linux archives

The release workflow builds x86_64 and ARM64 musl archives on `v*` tags.
Download the matching archive and its `.sha256` file. For example:

```sh
sha256sum -c codebot-x86_64-unknown-linux-musl.tar.xz.sha256
tar -xJf codebot-x86_64-unknown-linux-musl.tar.xz codebot
install -Dm755 codebot "$HOME/.local/bin/codebot"
```

Make sure `~/.local/bin` is on PATH. Stop any running server before upgrading.
Afterwards, run `codebot start` and `codebot skill update` if using the skill.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 dev
```

The docs use Astro and Starlight. Run `pnpm build` to generate `docs/dist`.
Set `DOCS_BASE` when hosting below a URL prefix.

Licensed under MIT or Apache-2.0, at your option.
