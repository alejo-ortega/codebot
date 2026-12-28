# codebot

**English** · [Español](README.es.md) · [简体中文](README.zh.md)

When you do not know where a behavior lives, ask the question in plain
language. codebot turns the words into a deterministic local lexical query over
definition names, paths, documentation, signatures, and leading source text,
then shows the files and lines to read first. For example, in the `requests`
repository, `codebot ask "how are outgoing HTTP requests prepared before sending"`
ranks [`src/requests/models.py`, line 351](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351),
where `PreparedRequest.prepare` starts. If you already know the exact name,
`search` gives a sharper exact lookup.

codebot searches locally across [53 languages and file formats](https://codebot.alejo-ortega.xyz/languages/).
One executable includes the command line, a background server, a browser
viewer, and optional instructions for your coding agent.

[Quickstart](https://codebot.alejo-ortega.xyz/quickstart/) · [CLI reference](https://codebot.alejo-ortega.xyz/commands/) · [Releases](https://github.com/alejo-ortega/codebot/releases)

## Install

Install [Git](https://git-scm.com/downloads), then run the command for your system.

**Linux (x86_64 or ARM64) and macOS (Apple silicon)**

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

**Windows (x64), in PowerShell**

```powershell
irm https://codebot.alejo-ortega.xyz/install.ps1 | iex
```

The [shell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) and
[PowerShell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.ps1)
installers verify the download and put `codebot` in `~/.local/bin`.
If your terminal can’t find the command, follow the installer’s instructions
to add that directory to `PATH`, then open a new terminal.

<details>
<summary>Choose a version, install manually, or build from source</summary>

- Set `CODEBOT_VERSION` or `CODEBOT_INSTALL_DIR` to change the release or destination.
- To install manually, download the [release archive](https://github.com/alejo-ortega/codebot/releases/latest) for your platform and its `.sha256` file. Verify the checksum and extract the executable to a directory on `PATH`.
- To build from source, including on Intel Macs, install stable Rust, a C compiler, and Make. From the root of this repository, run `cargo install --locked --path .`.

</details>

## Ask your first question

Open a terminal in the Git repository you want to understand. Think of a
behavior whose location you do not know, then ask where or how it is implemented:

```sh
codebot start
codebot add .
codebot index
codebot ask "where are responses cached" --limit 5
```

`start` launches the local server. `add .` registers your repository.
`index` reads the files on disk, including saved changes you haven’t committed.
In each `ask` result, open `path` relative to the repository root and go to
`start_line`. Line numbers start at 1.

Use nouns and verbs likely to appear in identifiers, paths, or documentation.
Questions work best in English, the language of most identifiers. `ask` (alias
`query`) is local, deterministic lexical retrieval — not semantic understanding —
so treat the ranking as a shortlist, open the top hits, and rephrase with domain
words from the codebase when they look irrelevant. Add `--json` in scripts to
see the exact `terms` that were searched.

**Run `codebot index` again after editing files or switching branches.**
Questions and searches use the last completed index. When you’re done, run
`codebot stop`. Your index stays on disk for the next `codebot start`.

## Look up a name you know

When you already know a function, class, or method name, use `search` for a
sharper exact lookup:

```sh
codebot search main --limit 5
```

## Narrow a search

Search is case-sensitive. You can use part of a name, and exact matches
come first. If several classes define `render`, try `Widget.render` or
filter by language and kind:

```sh
codebot search Widget.render
codebot search render --lang python,typescript --kind method --json
```

Run `codebot languages` to see the available language IDs. Use `--json`
in scripts, or run `codebot skill install` to let a
[coding agent](https://codebot.alejo-ortega.xyz/skill/) use the same index.
By default, this writes `~/.agents/skills/codebot/SKILL.md`.

## Explore a project in your browser

Run `codebot visualize` after indexing. It prints a local URL and opens a
map in a WebGL browser. The viewer is built in; you don’t need Node.js.

- **Architecture** groups files by directory or package. Click a group to browse its files.
- **Dependencies** shows imports. Double-click a file to see what it imports and which files import it.
- **Symbols** shows definitions in a group. Press **Ctrl+K** (**Cmd+K** on macOS) to search, **F** to fit the map, or **Esc** to go back.

Anyone who can access the local port can read the paths, definitions, and links
in the snapshot. Press **Ctrl+C** to close the viewer. After edits, run
`codebot index` and reopen it to refresh the map.

<details>
<summary>Viewer options and import support</summary>

Use `codebot visualize --no-open --port 4399` to pick a port and skip browser
launch. With `--json`, the first line contains `data.url`.

Larger files on the map have more incoming links or definitions. With more
than 5,000 files across multiple groups, the overview combines files and links
by group.

codebot follows static JavaScript, TypeScript, and TSX imports and re-exports
between indexed files. It supports relative paths and `baseUrl` or `paths` in
a root `tsconfig.json` written in plain JSON. It skips external packages,
dynamic imports, CommonJS calls, inherited configs, and JSON with comments.
You can still browse files and definitions in other languages.

</details>

## Use multiple Git worktrees

`codebot add .` finds linked worktrees. Run `codebot worktree list` to see
them and `codebot worktree sync` after adding or removing one. Index each
worktree separately. Identical files can reuse earlier analysis, so the
second pass has less work to do. To refresh just Rust and Go files, run
`codebot index --lang rust,go`.

Keep [storage directories](https://codebot.alejo-ortega.xyz/storage/) and the
agent skill outside your repositories. codebot doesn’t watch for changes,
automatically evict cached files, resolve types, or build a call graph.

## Upgrade

Run `codebot update --check` to see whether a newer GitHub release is available.
`codebot update` verifies the download and replaces the executable in place.
For versions before 0.5.1, rerun the installer once. For source builds, update
your checkout and run `cargo install --locked --path .`.

If the server was running, restart it with `codebot stop` followed by
`codebot start`. Run a full `codebot index` in each worktree to refresh
definitions and imports. If you installed the agent skill, run `codebot skill update`.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# Compare the first and cached passes for every language and format:
cargo test --release --locked --test cli all_modes_share_one_server -- --nocapture
```

To preview the Astro and Starlight docs:

```sh
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 dev
```

Run `pnpm build` to generate `docs/dist`. Set `DOCS_BASE` to host the site
under a URL prefix.

[Viewer development](https://github.com/alejo-ortega/codebot/blob/main/web/README.md) · [Benchmarks](https://codebot.alejo-ortega.xyz/benchmarks/) · [Reproduce the comparisons](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md)

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
