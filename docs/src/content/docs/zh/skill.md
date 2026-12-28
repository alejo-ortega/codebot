---
title: 智能体技能
---
每个用户只需安装一次内置指令：

```sh
codebot skill show
codebot skill install
codebot skill status
```

默认路径为 `~/.agents/skills/codebot/SKILL.md`。如果客户端从其他目录读取技能，可改用 `codebot skill install --dir ~/.claude/skills`。后续命令需使用相同的 `--dir` 参数。请将技能目录放在源码工作树之外。

重新加载智能体，请它使用 codebot 询问某个 Rust 行为在哪里实现。智能体的 `PATH` 必须包含可执行文件所在的目录，并且运行智能体的用户必须能够访问服务器。

升级可执行文件后，运行 `codebot skill update`。如需删除技能文件，运行 `codebot skill uninstall`。这两个命令都不会覆盖本地修改；重新安装前，请先备份并移走修改过的文件。
