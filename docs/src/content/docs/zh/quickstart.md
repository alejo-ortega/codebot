---
title: 快速入门
---
在 Linux 上，安装 Git、Rust 稳定版、C 编译器和 Make。在 codebot 源代码目录中运行：

```sh
cargo install --locked --path .
codebot doctor
codebot start
```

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

使用完毕后，运行 `codebot stop`。服务器重启后，索引仍会保留。
