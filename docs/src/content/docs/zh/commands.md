---
title: CLI 参考
---
| 命令 | 用途 |
| --- | --- |
| `serve` / `start` | 在前台 / 后台启动服务器 |
| `stop` / `status` | 停止服务器 / 查看进程状态和统计数量 |
| `doctor` | 检查 Git 是否可用，并报告路径和连接状态 |
| `update [--check]` | 从 GitHub 安装新版本，加上 `--check` 则仅检查更新 |
| `add [path]` | 注册 Git 仓库并发现关联工作树 |
| `list` / `info` | 显示已注册的工作树 / 当前工作树的信息 |
| `worktree list` / `worktree sync` | 查看已注册的路径 / 从 Git 同步路径 |
| `languages` | 显示内置语言标识符、扩展名和特殊文件名，离线时也可使用 |
| `index [--lang IDS]` | 更新当前工作树的索引，可用逗号分隔的标识符列表限制范围 |
| `search NAME [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | 在限定名中查找子字符串，区分大小写，完全匹配的名称优先显示。默认最多返回 20 条结果，上限为 200 条。`locations` 只保留 `path`、`start_line` 和 `end_line` |
| `ask QUESTION [--lang IDS] [--kind KINDS] [--limit N]` | 针对自然语言问题，使用来自名称、限定名、路径、文档、签名和源码开头证据的确定性词法信息为相关定义排序。别名 `query`。默认最多返回 5 条结果，上限为 50 条。不使用模型、不联网、不需要密钥 |
| `visualize [--port PORT] [--no-open]` | 在本地浏览器中查看工作树索引的交互式快照。默认自动选择端口。按 Ctrl+C 停止查看器。 |
| `remove` | 注销当前项目并删除其关联的所有索引，然后清理未使用的对象 |
| `skill show\|install\|status\|update\|uninstall` | 管理内置指令 |

加上 `--json` 后，输出为 `{"ok":true,"data":...}` 或 `{"ok":false,"error":{"code":"...","message":"..."}}`。退出状态为 0 表示成功，1 表示执行错误，2 表示用法有误。没有匹配结果也视为成功。查看 `data.truncated` 可判断是否还有未返回的匹配项。

```sh
codebot index --lang python,go
codebot search Widget.render --kind method --json
codebot search Widget --lang typescript,tsx --kind class,interface
codebot search Widget.render --format locations --json
codebot ask "where are redirects resolved" --limit 5 --json
```

知道确切名称时用 `search`；只知道代码应该做什么时用 `ask`。`ask` 会忽略常见的英语虚词，对其余单词做简单的词干处理，再与标识符、路径，以及已索引的文档、签名和源码开头证据相匹配。它会提高主句相对于 `before` 或 `when` 等词之后上下文的重要性，给同一文件中聚集的证据少量加分，并降低测试、fixture 和示例文件中结果的排名。它并不理解语义——没有字面重合的近义词不会被匹配——因此请把结果当作候选清单，先读一读排名靠前的命中再作判断。每条 `ask` 结果包含 `name`、`kind`、`path`、`start_line` 和 `end_line`，响应中还会列出实际使用的 `terms`。它的目标是以低廉的成本确定性地给出一份优先阅读的位置清单，而不是一段文字回答或一张调用图。用英语提问效果更好，因为大多数标识符都是英文的。

`info` 按语言显示文件和符号总数。`index` 还会报告解析次数、内容缓存命中次数、未更改文件的复用次数、删除的行数、清理的缓存对象数，以及跳过的二进制文件或 UTF-8 编码无效的文件数。每条详细的搜索结果都包含 `language`、`kind`、`name`、`qualified_name`、`parent`、`path`、`start_line` 和 `end_line`。索引图记录文件与定义之间的关系以及语法上的嵌套关系。它不会展开宏、解析调用目标或检查类型。

## 更新命令行工具

在任意目录运行 `codebot update --check`，即可通过 `curl` 查询 GitHub Releases，无需启动服务。加上 `--json` 后，`data.current` 表示执行命令时的版本，`data.latest` 表示最新发布的版本，`data.available` 表示是否有更新，`data.updated` 表示本次是否安装了更新。

`codebot update` 使用内置的 Bash 或 PowerShell 安装脚本校验 SHA-256 校验和，并在原位置替换可执行文件。如果服务正在运行，请依次运行 `codebot stop` 和 `codebot start` 重启服务。如需更新已安装的智能体技能，请另行运行 `codebot skill update`。

如果当前版本低于 0.5.1，请先重新运行一次安装脚本。如果通过 Cargo 安装，请更新本地源码并运行 `cargo install --locked --path .`。
