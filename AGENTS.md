# Working on codebot

codebot is a Rust CLI and local server that indexes Git checkouts and answers
`ask` and `search` with file paths and line ranges. To use codebot rather than
change it, read the [agent guide](https://codebot.alejo-ortega.xyz/skill/).

## Layout

| Path | Contents |
|---|---|
| `src/main.rs` | CLI arguments, JSON envelope, error codes |
| `src/server.rs` | Background server, sockets, storage directories |
| `src/indexer.rs`, `src/extract.rs`, `src/languages.rs` | File discovery, Tree-sitter extraction, language list |
| `src/graph.rs`, `src/lexical.rs`, `src/schema.sql` | SQLite storage, `ask` ranking, `search` |
| `src/visualize.rs`, `web/` | Browser viewer. `web/dist` is embedded in the binary |
| `skills/codebot/SKILL.md` | Agent instructions embedded in the binary |
| `tests/cli.rs`, `fixtures/` | End-to-end tests and language samples |
| `benchmarks/` | Tool comparisons and their published results |
| `docs/` | Astro and Starlight site |

## Check your changes

Run what CI runs:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

For `docs/`:

```sh
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 build
```

For `web/`, follow [web/README.md](web/README.md) and include the rebuilt
`web/dist` with your change.

## Rules

- Increase `INDEX_EXTRACTION_VERSION` in `src/main.rs` when extracted data
  changes. Otherwise old cached results are reused.
- Keep `ask` local and deterministic: no model, network call, or random order.
- Treat JSON fields and error codes as a public interface. When they change,
  update `skills/codebot/SKILL.md`, the agent guide, and the CLI reference.
- Update English, Spanish, and Chinese together: `README.md`, `README.es.md`,
  `README.zh.md`, and the pages under `docs/src/content/docs`. The benchmark
  page is in English only.
- Document released behavior, and run each example before adding it.
- Don’t edit published benchmark results or accepted answers to improve a
  score. Follow [benchmarks/README.md](benchmarks/README.md).
- Test against temporary `XDG_DATA_HOME`, `XDG_RUNTIME_DIR` and
  `XDG_STATE_HOME` directories so you don’t disturb the developer’s own server.

## Homepage scene

The homepage shows real codebot output for a pinned Vue checkout, stored in
`docs/src/landing/graph.json`. Regenerate it with
`docs/scripts/build-graph.mjs`, which documents the steps. Don’t edit results
by hand.
