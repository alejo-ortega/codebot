# codebot

Local definition search for Git worktrees. One executable for
Linux, macOS and Windows contains the server, CLI, web visualizer and an optional [agent skill](skills/codebot/SKILL.md).

## Install

With Git on Linux (x86_64 or ARM64) or macOS (Apple Silicon):

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot start
codebot skill install  # optional: ~/.agents/skills/codebot/SKILL.md
```

On Windows (x64), run this in PowerShell instead of the first line:

```powershell
irm https://codebot-silk.vercel.app/install.ps1 | iex
```

The [shell](docs/public/install.sh) and
[PowerShell](docs/public/install.ps1) scripts verify the checksum and install to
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

## Explore a graph

After indexing a checkout, run `codebot visualize`. It opens a local WebGL
viewer and prints its URL. Press Ctrl+C to stop serving. Use
`codebot visualize --no-open --port 4399` to choose a port and skip browser
launch. With `--json`, read the URL from `data.url` on the first line.

- **Architecture** groups files by directory or by child of `packages/`.
  File size on the map reflects incoming links and definition count.
  For more than 5,000 files across multiple groups, the overview combines
  files and links by group. Click a group to open its file tree.
- **Dependencies** shows directed imports. Double-click a file to isolate
  its neighborhood. The inspector lists imports, importers and definitions.
- **Symbols** expands definitions within a selected group. Search files
  and definitions with Ctrl+K or Cmd+K. Press F to fit and Esc to step back.

The snapshot contains relative paths, definition metadata and links.
Anyone with local access to the port can read it. Reindex and reopen after edits.
Static JavaScript, TypeScript and TSX imports and re-exports resolve against
indexed paths, including relative paths and a root JSON `tsconfig.json`
with `baseUrl` or `paths`. External packages, dynamic imports, CommonJS
calls, inherited configs and JSON with comments are outside this resolver.
Other languages support file and definition navigation.

The [visualizer development guide](web/README.md) covers builds and browser tests.

## Upgrade

Run the install script again, then restart the server with `codebot stop` and
`codebot start`. Run `codebot skill update` if using the skill.
Run a full `codebot index` in each checkout to populate the import cache.
The viewer is bundled with the binary. It needs a WebGL browser and no Node.js runtime.

The 0.2 server upgrades 0.1 databases on startup. Run `codebot index` in each
checkout to populate new languages and scopes.

## Release archives

The release workflow builds Linux x86_64 and ARM64, macOS ARM64 and Windows x64
archives on `v*` tags. To install one manually, download it with its `.sha256`
file, verify the checksum and extract the binary to a directory on PATH.

## Development

See the [benchmarks](https://codebot-silk.vercel.app/benchmarks/) for
six-tool comparisons and optimization priorities. The
[comparison guide](benchmarks/README.md) covers setup, reproduction and
the original pilot.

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
