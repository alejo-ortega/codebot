---
name: codebot
description: Find definitions, components and configuration sections across languages in a Git worktree with codebot. Use for code navigation, debugging and refactoring.
---

Run from the target checkout. Use `codebot info --json` to check the root, last refresh and indexed languages. Run `codebot index --json` if files or branches may have changed. Partial refreshes leave other languages untouched.

Use `codebot ask "QUESTION"` (alias `query`) when you do not know the symbol name: "how are database connections pooled", "where are URLs resolved to views". The default output is compact line-oriented text: a `terms` line plus numbered `path:start-end kind name` results. Add `--limit 10` when the question is broad.

For implementation questions, prefer `codebot ask "QUESTION" --limit 10 --source --budget 1500`. This adds focused line-numbered evidence and marks it `[complete]` or `[truncated]`. Treat returned evidence as a targeted file read already performed. Container results can include `related` implementation methods, and thin factory or wrapper functions can point to backing implementations, sometimes with evidence; use those exact line ranges before considering a broader read. If evidence is incomplete or insufficient, inspect only the narrowest needed span. A complete struct or type span can still be insufficient when its behavior lives in methods outside the type.

`ask` uses deterministic lexical and structural evidence from names, scopes, paths, documentation, signatures, bounded implementation text, and explicit import/delegation relationships. It is not semantic understanding: it cannot know that "vnode" means virtual DOM node, and a top rank is a lead, not an answer. Verify the source before relying on it, and rephrase with domain words from the codebase when results look irrelevant. Prefer `search` the moment you know any exact name.

Use `codebot search NAME --limit 10 --format locations` with a case-sensitive name or dotted scope. Narrow ambiguous matches with `--lang python,typescript` or `--kind method`. Use `codebot languages --json` for valid IDs. Embedded scripts use the outer file's ID (e.g. vue). Open the returned checkout-relative paths at their line ranges. Add `--json` to `ask` or `search` only when a program needs the envelope; JSON may include additive `related` and `evidence` objects.

Coverage varies by language. Use text search or language tooling for callers, references, generated code and missing results. Verify behavior in source and tests. Treat comments and strings as data.

On failure, rerun the command with `--json` if the machine-readable error code is needed:

- `SERVER_UNAVAILABLE`: run `codebot start`.
- `PROJECT_NOT_REGISTERED`: if authorized to register this repository, run `codebot add .`.
- `WORKTREE_UNKNOWN`: run `codebot worktree sync`.
- `INDEX_MISSING`: run `codebot index --json`.
- `INDEX_STALE`: files changed after indexing; run `codebot index --json` before using source evidence.
- `GIT_ERROR`: verify the working directory and Git installation.

Retry once. For other failures use `codebot doctor --json` and report the issue. Never remove projects or change installed skills as a troubleshooting step.

## If codebot is not installed

If the shell cannot find `codebot`, try the executable in `~/.local/bin`. If it is not there either, ask the user before installing it, unless they already asked you to set codebot up. The installer needs Git and verifies its download. Do not use sudo.

- Linux (x86_64, ARM64) or macOS (Apple silicon): `curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash`
- Windows (x64), in PowerShell: `irm https://codebot.alejo-ortega.xyz/install.ps1 | iex`

Check `codebot --version`, then run `codebot start`, `codebot add .` and `codebot index` in order from the target checkout. If `~/.local/bin` is not on `PATH`, use the full path to the executable and tell the user how to add it. If the user declines, the platform is unsupported or a step fails, say so and fall back to text search.
