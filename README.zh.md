# codebot

[English](README.md) · [Español](README.es.md) · **简体中文**

**面向编程智能体的本地代码索引。** 智能体用自然语言询问某个行为在哪里实现，codebot 返回排序后的文件和行号，并可提供精简的源码证据，让智能体直接打开正确的代码，不必四处搜索。

https://github.com/user-attachments/assets/ef561687-8a0f-47bc-a0f5-2e9f8c7c7ad9

```sh
codebot ask "how are outgoing HTTP requests prepared" --limit 1
```

在 Python `requests` 仓库中，答案是 [`PreparedRequest.prepare`](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351)：

```text
terms: outgo http request prepar
1 src/requests/models.py:351-377 method prepare
… additional ranked results omitted
```

- **本地运行。** 搜索时不使用模型、API 密钥或网络，代码始终留在你的电脑上。
- **结果可预测。** 索引和问题相同，排序就相同；`terms` 会显示实际检索的单词。
- **易于调用。** 为智能体提供紧凑文本，为自动化提供 `--json`，并具备稳定的错误码和内置智能体技能。
- **覆盖广泛。** 一个可执行文件支持 [53 种语言和文件格式](https://codebot.alejo-ortega.xyz/zh/languages/)，并为每个 Git 工作树建立独立索引。

[智能体指南](https://codebot.alejo-ortega.xyz/zh/skill/) · [快速入门](https://codebot.alejo-ortega.xyz/zh/quickstart/) · [命令行参考](https://codebot.alejo-ortega.xyz/zh/commands/) · [基准测试](https://codebot.alejo-ortega.xyz/benchmarks/) · [版本下载](https://github.com/alejo-ortega/codebot/releases)

codebot 的设计受到 [Graphify](https://github.com/Graphify-Labs/graphify)
和 [Trail](https://github.com/trailhq/Trail-Code) 的启发。它把二者对高效
智能体上下文的关注，应用到本地、确定性的自然语言定义检索中。

## 设置 codebot

你可以让智能体完成设置，也可以手动设置。两种方式都支持 Linux（x86_64 或 ARM64）和 Windows（x64），并且都需要 [Git](https://git-scm.com/downloads)。

macOS 暂停发布新的二进制包。Mac 用户可从源码编译。使用 Apple 芯片的用户仍可设置 `CODEBOT_VERSION=0.7.0` 安装 [v0.7.0](https://github.com/alejo-ortega/codebot/releases/tag/v0.7.0)。

### 让智能体完成设置

在要索引的仓库中，把下面的内容粘贴给编程智能体：

```text
请在当前 Git 仓库中配置 codebot。先确认系统已安装 Git，再根据我的操作系统选择相应的命令：

Linux：curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
Windows PowerShell：irm https://codebot.alejo-ortega.xyz/install.ps1 | iex

1. 运行 `codebot --version`。如果找不到命令，请使用 ~/.local/bin 下的可执行文件，并告诉我如何将该目录加入 PATH。
2. 依次运行 `codebot add .` 和 `codebot index`。
3. 如果你还没有 codebot 技能，请先问我要在所有项目中使用，还是只在当前项目中使用。然后运行 `codebot skill install --dir DIR`：所有项目使用 ~/.agents/skills，仅当前项目使用 .agents/skills。如果你是 Claude Code，请改用 ~/.claude/skills 或 .claude/skills。
4. 运行 `codebot info`，按语言汇总已建立索引的文件数量。

如果某一步失败，请停止并显示错误信息。不要使用 sudo，也不要从源码编译。
```

[codebot 技能](skills/codebot/SKILL.md)中也包含安装步骤。如果已安装 Node.js，可以先通过 [skills.sh](https://skills.sh/alejo-ortega/codebot) 添加技能，再让智能体设置 codebot：

```sh
npx skills add alejo-ortega/codebot
```

### 手动设置

**1. 安装 codebot。** 在 Linux 上运行：

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

在 Windows 的 PowerShell 中运行：

```powershell
irm https://codebot.alejo-ortega.xyz/install.ps1 | iex
```

[Shell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) 和 [PowerShell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.ps1) 安装脚本会校验下载的文件，并将 `codebot` 安装到 `~/.local/bin`。如果终端提示找不到命令，请按照脚本的提示将该目录加入 `PATH`，然后重新打开终端。

<details>
<summary>指定版本、手动安装或从源码编译</summary>

- 设置 `CODEBOT_VERSION` 或 `CODEBOT_INSTALL_DIR` 可以指定版本或安装目录。
- 如需手动安装，请下载[对应平台的压缩包](https://github.com/alejo-ortega/codebot/releases/latest)和配套的 `.sha256` 文件。核对校验和后，将可执行文件解压到 `PATH` 中的某个目录。
- 如果你想在 macOS 或其他平台上从源码编译，请先安装 Rust 稳定版、C 编译器和 Make，然后在本仓库的根目录下运行 `cargo install --locked --path .`。

</details>

**2. 为仓库建立索引。** 在仓库内打开终端，运行：

```sh
codebot add .
codebot index
```

`add .` 会按需启动本地服务器并注册仓库。你可以运行 `index` 提前建立索引并查看文件数，也可以直接查询。

在仓库外运行 `codebot add projects`，列出 `projects` 下第一层目录中的 Git 仓库。输入编号或范围（如 `1,3-5`），输入 `all` 全选，或输入 `q` 取消。自动化脚本可以先列出候选项，然后按名称选择或全选。

```sh
codebot add projects --discover --json
codebot add projects --select api --select web --json
# 或者注册所有发现的仓库
codebot add projects --all --json
```

**3. 安装智能体技能。** 可以为所有项目安装，也可以只为一个项目安装。只为一个项目安装时，请在仓库根目录下运行命令。

| 智能体 | 所有项目 | 单个项目 |
|---|---|---|
| 大多数智能体 | `codebot skill install` | `codebot skill install --dir .agents/skills` |
| Claude Code | `codebot skill install --dir ~/.claude/skills` | `codebot skill install --dir .claude/skills` |

这一步也可以改用 `npx skills add alejo-ortega/codebot`。它默认只为当前项目安装，加上 `-g` 则为所有项目安装。

### 在项目中使用

新开一个智能体会话，让它用 codebot 在项目中查找一段代码。如果希望在某个仓库中默认使用 codebot，请将以下内容加入该仓库的 `AGENTS.md` 或 `CLAUDE.md`：

```md
## Finding code

- Use `codebot ask "QUESTION" --source --budget 1500` to find where a behavior is implemented. Add `--json` only for automation.
- Use `codebot search NAME --format locations` when you know the name.
- Queries refresh automatically. Use `codebot index --verify --json` if file sizes and timestamps were preserved.
- Treat inlined evidence as a targeted read; when it is incomplete, inspect the
  narrowest useful returned or related span. Use `rg` for strings, callers, and
  anything codebot misses.
```

`ask`、`search` 和 `visualize` 会自动建立或更新当前工作树的索引，包括保存的修改和分支切换。使用 `--no-refresh` 读取上次快照。如果编辑器保留文件大小和时间戳，请运行 `codebot index --verify` 核对内容哈希。

`codebot stop` 停止服务并保留磁盘索引。下次操作仓库时服务会自动启动。`codebot doctor` 检查 Git、存储和连接，不会启动服务。

## 查找代码

| 已知信息 | 使用 |
|---|---|
| 代码的作用 | `codebot ask "where are responses cached" --source` |
| 完整或部分名称 | `codebot search Widget.render` |
| 某个字符串，或需要查找某个函数的调用方 | 文本搜索或语言服务器 |

- `ask` 将问题中的单词与名称、路径、文档、签名、有限的实现片段以及导入和委托结构进行匹配。目前支持依赖结构解析的语言包括 Python、Rust、JavaScript/TypeScript/TSX（包括嵌入脚本）、Go、Java、PHP、Ruby、C# 和 C/C++；其他模式只使用符号和词法检索，不做依赖解析。它并不理解语义：如果代码没有把二者联系起来，“authentication” 就找不到 `login`。用英语提问，并使用项目中的词汇，效果最好。
- 添加 `--source --budget 1500` 可以在同一次响应中加入带行号的精简证据。容器结果可能包含指向实现方法的 `related` 线索，小型工厂或包装函数也可以指向背后的实现；证据不完整时，只查看所需的最小范围。
- `search` 区分大小写，完全匹配的结果排在前面。
- 两者都可以用 `--lang python,typescript` 或 `--kind method` 缩小范围。运行 `codebot languages` 可查看语言标识符。
- 排名第一的结果只是线索。请打开 `path` 的 `start_line` 处进行确认。

命令失败时，`--json` 会返回 `error.code`，例如 `INDEX_MISSING`。[智能体指南](https://codebot.alejo-ortega.xyz/zh/skill/)列出了每个错误码的处理方法。

## 在浏览器中探索项目

`codebot list` 按仓库分组列出工作树。在任意目录运行 `codebot visualize`，点击工作树名称即可切换已索引的工作树。用 **Ask** 按相关性查找定义并在图中定位。能访问该本地端口的任何人都能查询列出的所有索引。按 **Ctrl+C** 关闭。操作方式和限制见[查看器参考](https://codebot.alejo-ortega.xyz/zh/commands/#浏览器查看器)。

## 使用多个 Git 工作树

已注册仓库的新关联工作树会在首次使用时自动发现。每个工作树拥有独立索引，内容相同的文件可复用解析结果。`codebot worktree list` 会根据 Git 同步新增、移动和删除的工作树。也可继续使用 `codebot worktree sync`。

只更新 Rust 和 Go 文件时，运行 `codebot index --lang rust,go`。

请将 [codebot 数据目录](https://codebot.alejo-ortega.xyz/zh/storage/)放在仓库之外。codebot 按需检查文件并清理不再被引用的解析结果，不做类型解析或生成函数调用图。

## 升级

运行 `codebot update --check` 查看 GitHub 上是否有新版本。运行 `codebot update` 会校验下载文件并在原位置替换可执行文件。如果当前版本低于 0.5.1，请先重新运行一次安装脚本。如果是从源码安装的，请更新本地源码并运行 `cargo install --locked --path .`。

如果服务正在运行，请依次运行 `codebot stop` 和 `codebot start` 重启服务。在每个工作树中运行不带筛选条件的 `codebot index`，更新定义和导入关系。如果安装了智能体技能，请使用安装时的 `--dir` 运行 `codebot skill update`；如果是通过 skills.sh 安装的，请运行 `npx skills update codebot`。

## 基准测试

固定版本的对比覆盖十个开源仓库和六种工具，衡量精确查询与自然语言查询的
准确率、冷索引与增量索引、延迟、内存、索引体积、输出大小以及证据成本的
估算。受控的 Devin CLI/SWE-2.1 Medium 评测还会衡量智能体端到端的令牌消耗。

在包含 90 次会话的受控智能体评测中（5 个固定任务 × 6 种检索方式 × 3 次重复），
带源码证据的 codebot 方式在所有会话中都回答正确。其总令牌消耗中位数为 28,619；
基线中位数是该数值的 4.1 倍，竞争对手的最低中位数是该数值的 1.6 倍。完整表格
会保留正确性、污染和缺失遥测信息；这些受控测量值不是计费数据。

在当前固定版本的运行中，240 次任务尝试（80 个问题 × 3 次重复）里，codebot
在 66.25% 的尝试中把可接受的定义排在第一，在 96.25% 的尝试中排进前五；竞争对手
在紧凑模式下的最佳比例分别为 16.25% 和 36.25%。精确名称查询的 Hit@1 为 100%，
中位耗时 6.3 ms。带源码证据的回答保持了 96.25% Hit@5，严格源码完整率为
68.75%，每个正确答案约消耗 824 个估算证据令牌；竞争对手的最低成本约为
5,572。阅读[完整的基准结果和方法](https://codebot.alejo-ortega.xyz/benchmarks/)（英文），
或[复现这些对比](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md)。

## 开发

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# 对比每种语言和格式首次解析与使用缓存时的耗时：
cargo test --release --locked --test cli all_modes_share_one_server -- --nocapture
```

在本地预览使用 Astro 和 Starlight 构建的文档：

```sh
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 dev
```

运行 `pnpm build` 生成 `docs/dist`。如果网站部署在子路径下，请设置 `DOCS_BASE`。

[查看器开发指南](https://github.com/alejo-ortega/codebot/blob/main/web/README.md) · [性能测试](https://codebot.alejo-ortega.xyz/zh/benchmarks/) · [复现对比测试](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md)（英文）

## 支持 codebot

codebot 免费且开源。如果它对你有帮助，欢迎[在 GitHub 上赞助开发](https://github.com/sponsors/alejo-ortega)。

你可以选择 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 许可证。
