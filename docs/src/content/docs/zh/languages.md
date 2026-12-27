---
title: 语言和格式
---

全部 53 种模式都包含在同一个可执行文件中。运行 `codebot languages --json` 可查看各模式对应的确切扩展名和文件名。将下表中的标识符传给 `--lang` 即可筛选。每种模式会提取一部分有名称的声明。结果反映源代码的语法结构，包括未启用的代码分支和尚未写完的文件。

## 编程语言

| 标识符 | 已索引的符号示例 |
| --- | --- |
| `rust` | 函数、`impl` 块中的方法、结构体、特征（trait）、枚举、模块和宏 |
| `javascript`, `typescript`, `tsx` | 类、方法、函数、命名箭头函数、接口、别名和自定义元素注册。JSX 使用 JavaScript 模式。 |
| `python` | 类、方法和函数，包括异步定义 |
| `go` | 类型、接口、函数和带接收者的方法 |
| `java`, `csharp` | 类、记录类型、构造函数、方法和接口 |
| `c`, `cpp`, `objc` | 函数、命名聚合类型、`typedef` 声明、宏、类和方法 |
| `php`, `ruby` | 类、方法、模块或命名空间 |
| `bash`, `powershell`, `lua` | 命名函数 |
| `kotlin`, `swift`, `dart`, `scala` | 命名类型和函数 |
| `zig` | 命名容器、常量和函数 |
| `elixir` | 模块以及 `def` / `defp` 函数 |
| `haskell`, `ocaml`, `ocaml-interface`, `erlang`, `fsharp` | 模块和命名函数或签名 |
| `julia`, `r` | 命名函数或函数赋值 |
| `solidity` | 合约和函数 |
| `clojure` | 命名空间、定义和宏 |
| `perl` | 包和子例程 |
| `gleam` | 类型和函数 |

## Web 和模式定义

| 标识符 | 已索引的符号示例 |
| --- | --- |
| `vue`, `svelte`, `astro` | 根据文件名命名的组件、内联脚本和样式，以及 Astro 中的 TypeScript frontmatter |
| `html` | 嵌入的 JavaScript 和 CSS 声明 |
| `css`, `scss` | 选择器、变量和混入（mixin） |
| `graphql` | 命名类型、操作和片段 |
| `sql` | 定义具名对象的 `CREATE` 语句，例如创建表或视图 |
| `prisma` | 模型和枚举 |
| `protobuf` | 消息、枚举、服务和 RPC |
| `hcl` | Terraform 资源、模块、变量和输出 |

嵌入代码沿用所在文件的语言标识符和原始行号。HTML 解析会定位内联脚本和样式。这一步不提取框架模板表达式、生成的代码或外部脚本。

## 基础设施和文档

| 标识符 | 已索引的符号示例 |
| --- | --- |
| `dockerfile` | 命名构建阶段和构建参数 |
| `make`, `cmake` | Make 目标、CMake 函数和宏 |
| `yaml`, `json`, `toml`, `nix` | 顶层映射键、表或绑定 |
| `markdown`, `mdx` | 标题；跳过嵌入的 JSX 和有围栏标记的代码块 |

## 检测方式

`Gemfile`、`Dockerfile`、`Makefile` 和 `CMakeLists.txt` 等特殊文件名优先于扩展名。没有扩展名的脚本可以在首行用 shebang 指定解释器，例如 `#!/usr/bin/env python3`。`.h` 头文件使用 C 模式，`.hpp` 使用 C++，`.m` 和 `.mm` 使用 Objective-C，`.sh` 使用 Bash。`.mli` 对应 `ocaml-interface`，`.tsx` 对应 `tsx`。`--lang` 只筛选已检测到的文件，不会更换解析器。

限定名用点号分隔语法上的外层结构和成员，例如 `Widget.render`。作用域信息仅供参考。遇到使用动态声明、宏或复杂类型表达式的语言时，请核对源代码。
