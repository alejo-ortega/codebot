---
title: Agent skill
---
Install the embedded instructions once per user:

```sh
codebot skill show
codebot skill install
codebot skill status
```

The default location is `~/.agents/skills/codebot/SKILL.md`. For a client that reads a different directory, use `codebot skill install --dir ~/.claude/skills` instead. Pass the same `--dir` to later commands. Keep the directory outside source checkouts.

Reload your agent and ask it where a Rust behavior is implemented using codebot. The binary must be on the agent's PATH and the server must be accessible to that user.

After upgrading the binary, run `codebot skill update`. Use `codebot skill uninstall` to remove the file. Both commands refuse to overwrite local edits; back them up and move the modified file aside before reinstalling.
