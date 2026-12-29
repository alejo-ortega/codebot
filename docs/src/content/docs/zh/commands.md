---
title: CLI 参考
description: codebot 的全部命令、JSON 输出、退出状态和错误码。
---
## 查找代码

| 命令 | 用途 |
| --- | --- |
| `ask QUESTION [--lang IDS] [--kind KINDS] [--limit N] [--source] [--full] [--budget N]` | 针对自然语言问题，使用确定性的词法和结构证据为相关定义排序。别名 `query`。默认最多返回 5 条结果，上限为 50 条。`--source` 在 token 预算内加入带行号的精简证据；`--full` 优先返回完整代码范围。不使用模型、不联网、不需要密钥 |
| `search NAME [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | 在限定名中查找子字符串，区分大小写，完全匹配的名称优先显示。默认最多返回 20 条结果，上限为 200 条。`locations` 只保留 `path`、`start_line` 和 `end_line` |

```sh
codebot index --lang python,go
codebot ask "where are redirects resolved" --limit 5
codebot search Widget.render --kind method
codebot search Widget --lang typescript,tsx --kind class,interface
codebot search Widget.render --format locations
```

## 索引和项目

| 命令 | 用途 |
| --- | --- |
| `add [path]` | 注册 Git 仓库并发现关联工作树 |
| `index [--lang IDS]` | 更新当前工作树的索引，可用逗号分隔的标识符列表限制范围 |
| `list` / `info` | 显示已注册的工作树 / 当前工作树的信息 |
| `worktree list` / `worktree sync` | 查看已注册的路径 / 从 Git 同步路径 |
| `languages` | 显示内置语言标识符、扩展名和特殊文件名，离线时也可使用 |
| `remove` | 注销当前项目并删除其关联的所有索引，然后清理未使用的对象 |

## 服务器和维护

| 命令 | 用途 |
| --- | --- |
| `serve` / `start` | 在前台 / 后台启动服务器 |
| `stop` / `status` | 停止服务器 / 查看进程状态和统计数量 |
| `doctor` | 检查 Git 是否可用，并报告路径和连接状态 |
| `update [--check]` | 从 GitHub 安装新版本，加上 `--check` 则仅检查更新 |
| `skill show\|install\|status\|update\|uninstall` | 管理智能体技能。`--dir` 指定技能目录，可以位于项目中或用户主目录中 |
| `visualize [--port PORT] [--no-open]` | 在本地浏览器中查看工作树索引的交互式快照。默认自动选择端口。按 Ctrl+C 停止查看器。 |

## 输出格式

默认情况下，`ask` 和 `search` 会输出适合人和智能体阅读的紧凑行格式。自动化场景下，任何命令都可以加上 `--json`。输出是一个 JSON 对象，包含 `ok`，以及 `data` 或 `error`：

```json
{"ok":true,"data":{}}
{"ok":false,"error":{"code":"INDEX_MISSING","message":"INDEX_MISSING: run codebot index"}}
```

| 退出状态 | 含义 |
| --- | --- |
| 0 | 成功，包括没有匹配项的搜索 |
| 1 | 命令执行失败，请查看 `error.code` |
| 2 | 用法有误，`error.code` 为 `INVALID_ARGUMENT` |

| 字段 | 返回该字段的命令 | 含义 |
| --- | --- | --- |
| `data.results` | `ask`、`search` | 匹配的定义，最佳结果在前 |
| `data.truncated` | `ask`、`search` | 匹配项多于 `--limit` 允许的数量时为 `true` |
| `data.terms` | `ask` | 去掉虚词和词尾后实际检索的单词 |
| `data.indexed_at` | `search`、`info` | 最近一次索引时间（Unix 时间戳，单位为秒） |
| `data.source` | `ask --source` | 证据模式、预算、字节数和截断摘要 |

`ask` 的结果包含 `name`、`kind`、`path`、`start_line` 和 `end_line`。容器结果还可能包含带有相同位置字段的 `related` 实现方法，小型包装函数也可以用该字段指向背后的实现。使用 `--source` 时，结果或相关条目可以包含 `evidence` 对象，其中有 `text`、`complete`、`truncated`、`bytes` 和证据行范围。`search` 还包含 `language`、`qualified_name` 和 `parent`；`--format locations` 只保留 `path`、`start_line` 和 `end_line`。路径相对于工作树根目录，行号从 1 开始。

错误码包括 `SERVER_UNAVAILABLE`、`PROJECT_NOT_REGISTERED`、`WORKTREE_UNKNOWN`、`INDEX_MISSING`、`INDEX_STALE`、`GIT_ERROR`、`INVALID_ARGUMENT` 和 `COMMAND_FAILED`。每个错误的处理方法见[智能体指南](../skill/#从错误中恢复)。

## `ask` 如何排序

只知道代码应该做什么时用 `ask`；知道确切名称时用 `search`。`ask` 会忽略常见的英语虚词，对其余单词做简单的词干处理，再与标识符、路径，以及已索引的文档、签名和有限的实现片段证据相匹配。关系明确时，它还会利用导入和委托证据，把真正的实现与同名包装器区分开。它会提高主句相对于 `before` 或 `when` 等词之后上下文的重要性，给同一文件中聚集的证据少量加分，并降低测试、fixture 和示例文件中结果的排名。它并不理解语义——没有字面重合的近义词不会被匹配——因此请把结果当作候选清单，先读一读排名靠前的命中再作判断。每条 `ask` 结果包含 `name`、`kind`、`path`、`start_line` 和 `end_line`，响应中还会列出实际使用的 `terms`。它的目标是以低廉的成本确定性地给出一份优先阅读的位置清单，而不是一段文字回答或一张调用图。用英语提问效果更好，因为大多数标识符都是英文的。

## 索引记录的内容

`info` 按语言显示文件和符号总数。`index` 还会报告解析次数、内容缓存命中次数、未更改文件的复用次数、删除的行数、清理的缓存对象数，以及跳过的二进制文件或 UTF-8 编码无效的文件数。每条详细的搜索结果都包含 `language`、`kind`、`name`、`qualified_name`、`parent`、`path`、`start_line` 和 `end_line`。索引图记录文件与定义之间的关系以及语法上的嵌套关系。它不会展开宏、解析调用目标或检查类型。

## 浏览器查看器

`codebot visualize` 会输出一个本地网址，并在支持 WebGL 的浏览器中打开已索引工作树的结构图。查看器已内置，无需安装 Node.js。

- **Architecture** 按目录或包对文件分组。点击分组即可浏览其中的文件。
- **Dependencies** 显示导入关系。双击文件可查看它导入了哪些文件，以及哪些文件导入了它。
- **Symbols** 显示分组中的定义。按 **Ctrl+K**（macOS 上按 **Cmd+K**）搜索，按 **F** 适配视图，按 **Esc** 返回。

图中较大的文件拥有更多传入链接或定义。当文件超过 5,000 个且分属多个分组时，总览会按分组合并文件和链接。使用 `--no-open --port 4399` 可以指定端口且不打开浏览器。加上 `--json` 后，第一行包含 `data.url`。

导入链接涵盖已索引文件之间的 JavaScript、TypeScript 和 TSX 静态导入与重新导出。codebot 支持相对路径，以及根目录下纯 JSON 格式 `tsconfig.json` 中的 `baseUrl` 或 `paths`。外部包、动态导入、CommonJS 调用、继承的配置和带注释的 JSON 会被跳过。

能访问该本地端口的任何人都可以读取快照中的路径、定义和链接。按 **Ctrl+C** 关闭查看器。修改文件后，请运行 `codebot index` 并重新打开。

## 更新命令行工具

在任意目录运行 `codebot update --check`，即可通过 `curl` 查询 GitHub Releases，无需启动服务。加上 `--json` 后，`data.current` 表示执行命令时的版本，`data.latest` 表示最新发布的版本，`data.available` 表示是否有更新，`data.updated` 表示本次是否安装了更新。

`codebot update` 使用内置的 Bash 或 PowerShell 安装脚本校验 SHA-256 校验和，并在原位置替换可执行文件。如果服务正在运行，请依次运行 `codebot stop` 和 `codebot start` 重启服务。如需更新已安装的智能体技能，请另行运行 `codebot skill update`；如果是通过 skills.sh 安装的，请运行 `npx skills update codebot`。

如果当前版本低于 0.5.1，请先重新运行一次安装脚本。如果通过 Cargo 安装，请更新本地源码并运行 `cargo install --locked --path .`。
