# codebot

[English](README.md) · [Español](README.es.md) · **简体中文**

不知道某个行为在哪里实现时，可以直接用自然语言提问。codebot 会把问题中的单词转换为本地、确定性的词法查询，在定义名称、路径、文档、签名和源码开头证据中查找，并给出值得优先阅读的文件和行号。例如，在 `requests` 仓库中运行 `codebot ask "how are outgoing HTTP requests prepared before sending"`，排在第一位的是 [`src/requests/models.py` 第 351 行](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351)，也就是 `PreparedRequest.prepare` 的起点。如果已经知道确切名称，`search` 能提供更精准的查找。

codebot 在本地搜索，支持 [53 种语言和文件格式](https://codebot.alejo-ortega.xyz/zh/languages/)。一个可执行文件就包含了命令行工具、后台服务和浏览器查看器，还提供了可选的编程智能体使用说明。

[快速入门](https://codebot.alejo-ortega.xyz/zh/quickstart/) · [命令行参考](https://codebot.alejo-ortega.xyz/zh/commands/) · [版本下载](https://github.com/alejo-ortega/codebot/releases)

## 安装

先安装 [Git](https://git-scm.com/downloads)，然后选择适合你系统的命令。

**Linux（x86_64 或 ARM64）和 macOS（Apple 芯片）**

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

**Windows（x64），在 PowerShell 中运行**

```powershell
irm https://codebot.alejo-ortega.xyz/install.ps1 | iex
```

[Shell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) 和 [PowerShell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.ps1) 安装脚本会校验下载的文件，并将 `codebot` 安装到 `~/.local/bin`。如果终端提示找不到命令，请按照脚本的提示将该目录加入 `PATH`，然后重新打开终端。

<details>
<summary>指定版本、手动安装或从源码编译</summary>

- 设置 `CODEBOT_VERSION` 或 `CODEBOT_INSTALL_DIR` 可以指定版本或安装目录。
- 如需手动安装，请下载[对应平台的压缩包](https://github.com/alejo-ortega/codebot/releases/latest)和配套的 `.sha256` 文件。核对校验和后，将可执行文件解压到 `PATH` 中的某个目录。
- 如果你的 Mac 使用 Intel 芯片，或你想从源码编译，请先安装 Rust 稳定版、C 编译器和 Make，然后在本仓库的根目录下运行 `cargo install --locked --path .`。

</details>

## 提出第一个问题

在想要理解的 Git 仓库中打开终端。想一个你不知道在哪里实现的行为，然后询问它在何处或如何实现：

```sh
codebot start
codebot add .
codebot index
codebot ask "where are responses cached" --limit 5
```

`start` 启动本地服务，`add .` 注册当前仓库，`index` 读取磁盘上的文件，包括已保存但尚未提交的修改。每条 `ask` 结果中的 `path` 是相对于仓库根目录的路径，`start_line` 是定义的起始行。行号从 1 开始。

尽量使用可能出现在标识符、路径或文档中的名词和动词。由于大多数标识符使用英语，用英语提问效果通常更好。`ask`（也可写作 `query`）是在本地运行的确定性词法检索，并不理解语义，所以请把排序结果当作候选清单：打开排名靠前的结果核实；如果不相关，就用项目中的领域词汇重新提问。在脚本中加上 `--json`，还能查看实际参与搜索的 `terms`。

**修改文件或切换分支后，请重新运行 `codebot index`。** 提问和搜索都使用最近一次成功建立的索引。用完后，运行 `codebot stop` 停止服务。索引会保留在磁盘上，下次运行 `codebot start` 即可继续使用。

## 查找已知名称

如果已经知道函数、类或方法的名称，请使用更精准的 `search`：

```sh
codebot search main --limit 5
```

## 缩小搜索范围

搜索区分大小写。你可以只输入名称的一部分，完全匹配的结果会排在前面。如果多个类都定义了 `render`，可以试试 `Widget.render`，也可以按语言和定义类型筛选：

```sh
codebot search Widget.render
codebot search render --lang python,typescript --kind method --json
```

运行 `codebot languages` 查看可用的语言标识符。在脚本中可以加上 `--json`，方便处理搜索结果。如果想让[编程智能体](https://codebot.alejo-ortega.xyz/zh/skill/)使用同一份索引，请运行 `codebot skill install`。使用说明默认保存在 `~/.agents/skills/codebot/SKILL.md`。

## 在浏览器中探索项目

建立索引后，运行 `codebot visualize`。终端会显示一个本地网址，支持 WebGL 的浏览器会打开项目结构图。查看器已内置，无需安装 Node.js。

- **Architecture** 按目录或软件包对文件分组。点击一个分组即可浏览其中的文件。
- **Dependencies** 显示导入关系。双击文件可以查看它导入了哪些文件，以及哪些文件导入了它。
- **Symbols** 展示分组中的定义。按 **Ctrl+K**（macOS 上按 **Cmd+K**）搜索，按 **F** 让整个结构图适应窗口大小，按 **Esc** 返回上一步。

任何能访问该本地端口的人都可以看到图中的路径、定义信息和关联关系。按 **Ctrl+C** 关闭查看器。修改代码后，运行 `codebot index` 并重新打开查看器，就能看到更新后的结构图。

<details>
<summary>查看器选项和支持的导入方式</summary>

使用 `codebot visualize --no-open --port 4399` 可以指定端口并关闭自动启动浏览器的功能。加上 `--json` 时，第一行的 `data.url` 字段会给出访问地址。

文件被引用的次数越多，或包含的定义越多，在图中就显示得越大。如果项目有多个分组，且文件总数超过 5,000，概览图会按组汇总文件和关联关系。

codebot 可以解析已索引文件之间的 JavaScript、TypeScript 和 TSX 静态导入与再导出。它支持相对路径，也支持仓库根目录下 `tsconfig.json` 中的 `baseUrl` 和 `paths`。配置文件必须使用无注释的标准 JSON。外部依赖包、动态导入、CommonJS 调用和继承的配置不在解析范围内。其他语言也可以浏览文件和定义。

</details>

## 使用多个 Git 工作树

`codebot add .` 会自动发现关联的工作树。运行 `codebot worktree list` 查看列表，添加或移除工作树后运行 `codebot worktree sync`。每个工作树都需要单独建立索引。文件内容相同时，codebot 可以复用已有的解析结果。要只更新 Rust 和 Go 文件，请运行 `codebot index --lang rust,go`。

请将 [codebot 数据目录](https://codebot.alejo-ortega.xyz/zh/storage/)和智能体的技能文件放在仓库之外。codebot 不会自动监控文件变化或清理缓存，也不做类型解析或生成函数调用图。

## 升级

运行 `codebot update --check` 查看 GitHub 上是否有新版本。运行 `codebot update` 会校验下载文件并在原位置替换可执行文件。如果当前版本低于 0.5.1，请先重新运行一次安装脚本。如果是从源码安装的，请更新本地源码并运行 `cargo install --locked --path .`。

如果服务正在运行，请依次运行 `codebot stop` 和 `codebot start` 重启服务。在每个工作树中运行不带筛选条件的 `codebot index`，更新定义和导入关系。如果安装了智能体技能，请运行 `codebot skill update` 更新使用说明。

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

你可以选择 [MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE) 许可证。
