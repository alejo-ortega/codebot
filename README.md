# codebot

**English** · [Español](README.es.md) · [简体中文](README.zh.md)

**A local code index for coding agents.** Your agent asks where a behavior
lives, in plain language. codebot returns ranked files and line numbers,
with optional focused source evidence, so the agent can open the right code
instead of searching for it.

https://github.com/user-attachments/assets/f59edc44-805e-4860-8c18-29637ad28b6f

```sh
codebot ask "how are outgoing HTTP requests prepared" --limit 1
```

In the Python `requests` repository, the answer is
[`PreparedRequest.prepare`](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351):

```text
terms: outgo http request prepar
1 src/requests/models.py:351-377 method prepare
… additional ranked results omitted
```

- **Local.** No model, API key, or network access when you search. Your code stays on your machine.
- **Predictable.** The same index and question give the same ranking, and `terms` shows the words searched.
- **Easy to call.** Compact text for agents, `--json` for automation, stable error codes, and a built-in agent skill.
- **Broad.** One executable for [53 languages and file formats](https://codebot.alejo-ortega.xyz/languages/), with a separate index for each Git worktree.

[Agent guide](https://codebot.alejo-ortega.xyz/skill/) · [Quickstart](https://codebot.alejo-ortega.xyz/quickstart/) · [CLI reference](https://codebot.alejo-ortega.xyz/commands/) · [Benchmarks](https://codebot.alejo-ortega.xyz/benchmarks/) · [Releases](https://github.com/alejo-ortega/codebot/releases)

codebot was inspired by [Graphify](https://github.com/Graphify-Labs/graphify)
and [Trail](https://github.com/trailhq/Trail-Code). It applies their focus on
token-efficient agent context to deterministic, local natural-language
definition retrieval.

## Set up codebot

Set it up with your agent or do it yourself. Both ways work on Linux (x86_64
or ARM64) and Windows (x64), and need
[Git](https://git-scm.com/downloads).

We’ve paused macOS binary releases. On a Mac, build the latest version from source. Apple silicon users can still install [v0.7.0](https://github.com/alejo-ortega/codebot/releases/tag/v0.7.0) by setting `CODEBOT_VERSION=0.7.0`.

### Set up with your agent

Paste this into your coding agent from the repository you want to index:

```text
Set up codebot in this Git repository. Check that Git is installed, then use the command for my platform:

Linux: curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
Windows PowerShell: irm https://codebot.alejo-ortega.xyz/install.ps1 | iex

1. Check `codebot --version`. If needed, use the executable in ~/.local/bin and tell me how to add that directory to PATH.
2. Run `codebot add .` and `codebot index`.
3. If you don't have the codebot skill yet, ask whether I want it in all my projects or only this one. Run `codebot skill install --dir DIR`, where DIR is ~/.agents/skills for all projects or .agents/skills for this one. For Claude Code, use ~/.claude/skills or .claude/skills.
4. Run `codebot info` and summarize the file counts by language.

If a step fails, stop and show me the error. Do not use sudo or build from source.
```

The [codebot skill](skills/codebot/SKILL.md) contains the install steps too. If you
have Node.js, you can add the skill first with [skills.sh](https://skills.sh/alejo-ortega/codebot),
then ask your agent to set up codebot:

```sh
npx skills add alejo-ortega/codebot
```

### Set up manually

**1. Install codebot.** On Linux:

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

On Windows, in PowerShell:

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
- To build from source, including on macOS, install stable Rust, a C compiler, and Make. From the root of this repository, run `cargo install --locked --path .`.

</details>

**2. Index your repository.** From a terminal inside it, run:

```sh
codebot add .
codebot index
```

`add .` starts the local server on demand and registers the repository. Use `index` to build the index ahead of time and see file counts. You can also go straight to your first query.

Outside a checkout, `codebot add projects` lists Git repositories directly inside `projects`. Select numbers or ranges such as `1,3-5`, enter `all`, or cancel with `q`. For automation, discover candidates, then choose specific names or all repositories.

```sh
codebot add projects --discover --json
codebot add projects --select api --select web --json
# Alternatively, register every discovered repository
codebot add projects --all --json
```

**3. Install the agent skill.** Add it for all your projects or for one. For a
single project, run the command from the repository root.

| Your agent | All your projects | One project |
|---|---|---|
| Most agents | `codebot skill install` | `codebot skill install --dir .agents/skills` |
| Claude Code | `codebot skill install --dir ~/.claude/skills` | `codebot skill install --dir .claude/skills` |

You can use `npx skills add alejo-ortega/codebot` for this step instead. It
installs for the current project unless you add `-g`.

### Use it in your project

Start a new agent session and ask it to use codebot to find something in your
project. To make codebot the default in a repository, add this to its
`AGENTS.md` or `CLAUDE.md`:

```md
## Finding code

- Use `codebot ask "QUESTION" --source --budget 1500` to find where a behavior is implemented. Add `--json` only for automation.
- Use `codebot search NAME --format locations` when you know the name.
- Queries refresh automatically. Use `codebot index --verify --json` if file sizes and timestamps were preserved.
- Treat inlined evidence as a targeted read; when it is incomplete, inspect the
  narrowest useful returned or related span. Use `rg` for strings, callers, and
  anything codebot misses.
```

`ask`, `search` and `visualize` build or refresh the current checkout automatically, including saved edits and branch switches. Use `--no-refresh` to read the last snapshot. If an editor preserves file sizes and timestamps, run `codebot index --verify` to check content hashes.

`codebot stop` stops the server and keeps the index on disk. The next repository command starts it again. `codebot doctor` checks Git, storage and connectivity without starting the server.

## Find code

| You know | Use |
|---|---|
| What the code does | `codebot ask "where are responses cached" --source` |
| A full or partial name | `codebot search Widget.render` |
| A string, or a function whose callers you need | Text search or a language server |

- `ask` matches the words in your question against names, paths, documentation,
  signatures, bounded implementation evidence, and import/delegation structure.
  Dependency-aware retrieval currently covers Python, Rust, JavaScript/TypeScript/TSX
  (including embedded scripts), Go, Java, PHP, Ruby, C# and C/C++; other modes use
  symbol and lexical retrieval without dependency resolution. It doesn’t understand
  meaning, so “authentication” won’t find `login` unless the code connects them.
  Questions work best in English with words the project uses.
- Add `--source --budget 1500` to include focused line-numbered evidence in the
  same response. Container results can include `related` implementation methods, and
  thin factory or wrapper functions can point to backing implementations;
  treat incomplete evidence as a lead and inspect the narrowest needed span.
- `search` is case-sensitive and lists exact matches first.
- Narrow either one with `--lang python,typescript` or `--kind method`. Run
  `codebot languages` for the language IDs.
- Treat the top result as a lead. Open `path` at `start_line` and verify it.

If a command fails, `--json` returns an `error.code` such as `INDEX_MISSING`.
The [agent guide](https://codebot.alejo-ortega.xyz/skill/) lists the fix for each code.

## Explore a project in your browser

`codebot list` groups worktrees by repository. Run `codebot visualize` from
any directory and click the checkout name to switch between indexed worktrees.
Use **Ask** to rank definitions and locate them on the map. Anyone with access
to the local port can browse all listed indexes. Press **Ctrl+C** to close it. See the
[viewer reference](https://codebot.alejo-ortega.xyz/commands/#browser-viewer) for controls and limits.

## Use multiple Git worktrees

New linked worktrees of registered repositories are discovered on first use. Each has its own index and reuses parsed content from identical files. `codebot worktree list` reconciles additions, moves and removals with Git. `codebot worktree sync` remains available.

To refresh only Rust and Go files, run `codebot index --lang rust,go`.

Keep [storage directories](https://codebot.alejo-ortega.xyz/storage/) outside your
repositories. codebot checks files on demand and removes unreferenced parse objects. It does not resolve types or build a call graph.

## Upgrade

Run `codebot update --check` to see whether a newer GitHub release is available.
`codebot update` verifies the download and replaces the executable in place.
For versions before 0.5.1, rerun the installer once. For source builds, update
your checkout and run `cargo install --locked --path .`.

If the server was running, restart it with `codebot stop` followed by
`codebot start`. Run a full `codebot index` in each worktree to refresh
definitions and imports. If you installed the agent skill, run
`codebot skill update` with the same `--dir`, or `npx skills update codebot` if you
used skills.sh.

## Benchmarks

The pinned comparison covers ten open-source repositories and six tools. It
measures exact and natural-language retrieval accuracy, cold and incremental
indexing, latency, memory, index size, output size and modeled evidence cost.
A controlled Devin CLI/SWE-2.1 Medium evaluation also measures end-to-end agent
token use.

In the 90-session controlled agent pilot (5 fixed tasks × 6 retrieval arms ×
3 trials), the source-bearing codebot arm was correct in every session. Its
median total token use was 28,619; the baseline median was 4.1× that figure
and the lowest competitor median was 1.6×. The full table keeps correctness,
contamination and missing telemetry visible; these controlled measurements are
not billing data.

In the current pinned run, across 240 task attempts (80 questions × 3 trials),
codebot ranked an accepted definition first in 66.25% of attempts and in the top
five in 96.25%; the best competitor compact-mode rates were 16.25% and 36.25%.
Exact name lookup was 100% Hit@1 with a 6.3 ms median. Source-bearing answers
kept 96.25% Hit@5, with 68.75% strict source completeness and about 824 modeled
evidence tokens per correct answer; the lowest competitor cost was about
5,572. Read the [full benchmark results and methodology](https://codebot.alejo-ortega.xyz/benchmarks/)
or [reproduce the comparisons](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md).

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

## Support codebot

codebot is free and open source. If it’s useful to you, you can
[sponsor its development on GitHub](https://github.com/sponsors/alejo-ortega).

Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
