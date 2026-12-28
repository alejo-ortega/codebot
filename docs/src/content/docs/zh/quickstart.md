---
title: 快速入门
---
安装 Git。在 Linux（x86_64 或 ARM64）或 macOS（Apple 芯片）上运行：

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot doctor
codebot start
```

在 Windows（x64）上，请在 PowerShell 中运行以下命令代替第一行：

```powershell
irm https://codebot-silk.vercel.app/install.ps1 | iex
```

在 Linux 上，脚本需要 `curl`、`tar`、`xz` 和 `sha256sum`。两个脚本都会校验下载内容，并安装到 `~/.local/bin`；该目录必须在 `PATH` 中。如需指定版本或其他目录，请设置 `CODEBOT_VERSION` 或 `CODEBOT_INSTALL_DIR`：

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | CODEBOT_VERSION=0.4.0 CODEBOT_INSTALL_DIR=~/bin bash
```

在 Intel Mac 上，或需要从源代码编译时，请安装 Rust 稳定版、C 编译器和 Make，然后在 codebot 源代码目录中运行 `cargo install --locked --path .`。

在 Git 工作树内的任意目录中运行：

```sh
codebot add .
codebot worktree list
codebot languages
codebot index
codebot info
codebot search main --json
```

返回的路径相对于工作树根目录，请据此打开文件。行号从 1 开始。搜索使用最近一次成功生成的索引。修改文件或切换分支后，请运行 `codebot index`。

创建关联工作树后，在该工作树中运行 `codebot worktree sync` 和 `codebot index`。未更改的内容应计入 `cache_hits`。

## 浏览代码库

建立索引后，运行 `codebot visualize`，即可在支持 WebGL 的浏览器中浏览文件和符号。按 Ctrl+K 或 Cmd+K 搜索，双击文件查看直接依赖。在终端中按 Ctrl+C 停止查看器。

使用完毕后，运行 `codebot stop`。服务器重启后，索引仍会保留。
