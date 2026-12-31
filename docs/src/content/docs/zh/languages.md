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
| `go` | 类型、接口、包级常量和变量、函数和带接收者的方法 |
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

## 基于依赖关系的检索

`ask` 和浏览器可视化界面共用同一个确定性的语法依赖解析器。它不是编译器、类型检查器，也不是调用图引擎。显式导入某个符号是最强证据；对类型、常量和接收者的限定使用是中等强度证据；包、模块或 include 关系则是较弱的上下文证据。依赖边只在当前工作树中已索引的文件之间解析。

| 标识符 | 静态依赖证据 | 主要边界 |
| --- | --- | --- |
| `typescript`, `tsx`, `javascript` | 相对模块、根目录 `tsconfig.json` 的 `baseUrl`/`paths`（支持普通 JSONC 注释和尾逗号）、命名导入、默认导入、命名空间导入、仅类型导入、重导出追踪、CommonJS `require` 和动态 `import()` | 不解析外部包、继承的配置以及非字面量模块说明符 |
| `python` | 模块导入和 `from` 导入、别名、包结构与 `src` 布局解析、普通模块使用，以及通配符和 barrel 重导出追踪 | 不解析动态导入、反射、导入钩子或有歧义的已安装包 |
| `rust` | 经由 `crate`、`self`、`super` 的 `use`、模块文件布局、workspace 风格的 crate，以及 `pub use` 重导出 | 不解析宏生成的项、构建脚本输出或外部 crate 的内容 |
| `go` | 模块/包导入、别名、点导入，以及 `pkg.Symbol` 形式的限定使用 | 模块缓存、生成代码和反射不属于当前工作树依赖图 |
| `java` | 包上下文、普通/静态/通配符导入、同包类型，以及类型、构造函数和静态成员的使用 | 不解析 classpath，也不解析注解处理或生成的类型 |
| `php` | 命名空间、普通/分组/别名 `use`、对象和 `::` 使用，以及 `include`/`require` 文件链接 | 不解析自动加载器状态、条件 include 或动态类名 |
| `ruby` | `require` 和 `require_relative`、仓库与 `lib/` 布局、常量、嵌套常量以及接收者方法使用 | 不解析 `$LOAD_PATH` 修改、元编程或动态常量访问 |
| `csharp` | 命名空间上下文、普通/别名/静态 `using`、对象、基类型和成员使用，以及 partial 类型身份 | 不解析 NuGet/框架源代码、反射或源代码生成器 |
| `c`, `cpp`, `objc` | 引号和尖括号 include，以及由 include 约束的限定和非限定使用 | 不展开预处理器；宏生成的声明和编译期 include 路径无法解析 |

嵌入在 `vue`、`svelte`、`astro` 和 `html` 中的 TypeScript/JavaScript 使用相同的脚本依赖提取器，同时保留外层文件的语言标识符和行号。其他模式目前只提供符号提取和词法检索，不提供依赖解析。

## 基础设施和文档

| 标识符 | 已索引的符号示例 |
| --- | --- |
| `dockerfile` | 命名构建阶段和构建参数 |
| `make`, `cmake` | Make 目标、CMake 函数和宏 |
| `yaml`, `json`, `toml`, `nix` | 顶层映射键、表或绑定 |
| `markdown`, `mdx` | 标题；跳过嵌入的 JSX 和有围栏标记的代码块 |

## 检测方式

`Gemfile`、`Dockerfile`、`Makefile` 和 `CMakeLists.txt` 等特殊文件名优先于扩展名。没有扩展名的脚本可以在首行用 shebang 指定解释器，例如 `#!/usr/bin/env python3`。`.h` 头文件默认使用 C；如果前 256 KB 在注释和字符串之外含有明确的 C++ 语法，则改用 C++。`.hpp` 使用 C++，`.m` 和 `.mm` 使用 Objective-C，`.sh` 使用 Bash。`.mli` 对应 `ocaml-interface`，`.tsx` 对应 `tsx`。`--lang` 只筛选已检测到的文件，不会更换解析器。

限定名用点号分隔语法上的外层结构和成员，例如 `Widget.render`。作用域信息仅供参考。遇到使用动态声明、宏或复杂类型表达式的语言时，请核对源代码。
