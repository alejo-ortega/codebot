# codebot

Local definition search for Git worktrees. One Linux executable contains
the server, CLI and an optional [agent skill](skills/codebot/SKILL.md).

## Install

On Linux (x86_64 or ARM64) with Git:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot start
codebot skill install  # optional: ~/.agents/skills/codebot/SKILL.md
```

The [script](docs/public/install.sh) verifies the checksum and installs to
`~/.local/bin`, which must be on PATH. Set `CODEBOT_VERSION` or
`CODEBOT_INSTALL_DIR` to change the release or destination. To build from
source instead, install stable Rust and a C toolchain, then run
`cargo install --locked --path .` from this directory.

From any Git checkout:

```sh
codebot add .
codebot languages
codebot index
codebot search main --limit 5 --json
codebot search render --lang python,typescript --kind method --json
codebot worktree list
codebot stop
```

`add` discovers linked worktrees. Run `worktree sync` after adding or removing
checkouts. Run `index` separately in each checkout and after changes. All
[53 language and format modes](docs/src/content/docs/languages.md) are built in.
`index --lang rust,go` refreshes only the selected languages. Indexing reads
working files and reuses parsed definitions by content hash. There is no file
watcher, automatic cache eviction, type resolution or call graph yet.

Keep XDG paths and the skill directory outside managed repositories. See
[storage](docs/src/content/docs/storage.md) and [CLI reference](docs/src/content/docs/commands.md).

## Upgrade

Run the install script again, then restart the server with `codebot stop` and
`codebot start`. Run `codebot skill update` if using the skill.
The 0.2 server upgrades 0.1 databases on startup. Run `codebot index` in each
checkout to populate new languages and scopes.

## Linux archives

The release workflow builds x86_64 and ARM64 musl archives on `v*` tags. To
install one manually, download it with its `.sha256` file, run
`sha256sum -c` on the latter and extract `codebot` to a directory on PATH.

## Development

See the [benchmark strategy and first results](docs/src/content/docs/benchmarks.md)
for the definition lookup and indexing pilot. Run `python3 benchmarks/run.py`
to repeat it on Linux.
For Trail (Graft), Graphify, CodeGraph and a prompt to give another agent,
see the [comparison guide](benchmarks/README.md).

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# Time a cold and cached pass over one small fixture per parsing mode:
cargo test --release --locked --test cli all_modes_share_one_server -- --nocapture
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 dev
```

The docs use Astro and Starlight. Run `pnpm build` to generate `docs/dist`.
Set `DOCS_BASE` when hosting below a URL prefix.

Licensed under MIT or Apache-2.0, at your option.
