---
title: Languages and formats
---

All 53 modes ship in one executable. Run `codebot languages --json` for exact extensions and filenames. Use the IDs below with `--lang`. Each mode extracts a selection of named declarations. Results describe syntax, including inactive branches and partially written files.

## Programming languages

| IDs | Examples of indexed symbols |
| --- | --- |
| `rust` | Functions, impl methods, structs, traits, enums, modules, macros |
| `javascript`, `typescript`, `tsx` | Classes, methods, functions, named arrows, interfaces, aliases, custom element registrations. JSX uses JavaScript. |
| `python` | Classes, methods and functions, including async definitions |
| `go` | Types, interfaces, package constants and variables, functions and receiver methods |
| `java`, `csharp` | Classes, records, constructors, methods, interfaces |
| `c`, `cpp`, `objc` | Functions, named aggregates, typedefs, macros, classes and methods |
| `php`, `ruby` | Classes, methods, modules or namespaces |
| `bash`, `powershell`, `lua` | Named functions |
| `kotlin`, `swift`, `dart`, `scala` | Named types and functions |
| `zig` | Named containers, constants, functions |
| `elixir` | Modules and `def` / `defp` functions |
| `haskell`, `ocaml`, `ocaml-interface`, `erlang`, `fsharp` | Modules and named functions or signatures |
| `julia`, `r` | Named functions or function assignments |
| `solidity` | Contracts and functions |
| `clojure` | Namespaces, definitions, macros |
| `perl` | Packages and subroutines |
| `gleam` | Types and functions |

## Web and schemas

| IDs | Examples of indexed symbols |
| --- | --- |
| `vue`, `svelte`, `astro` | Filename-based component, inline scripts and styles, Astro TypeScript frontmatter |
| `html` | Embedded JavaScript and CSS declarations |
| `css`, `scss` | Selectors, variables, mixins |
| `graphql` | Named types, operations and fragments |
| `sql` | Named CREATE statements such as tables and views |
| `prisma` | Models and enums |
| `protobuf` | Messages, enums, services and RPCs |
| `hcl` | Terraform resources, modules, variables and outputs |

Embedded code uses the containing file's language ID and original line numbers. HTML parsing locates inline scripts and styles. Framework template expressions, generated code and external scripts are outside that extraction pass.

## Dependency-aware retrieval

`ask` and the browser viewer share one deterministic syntactic dependency resolver. It is not a compiler, type checker or call-graph engine. Explicit leaf imports are the strongest evidence; qualified type, constant and receiver uses are medium evidence; package, module and include relationships are weaker contextual evidence. Edges are resolved only between indexed files in the current checkout.

| IDs | Static dependency evidence | Important boundaries |
| --- | --- | --- |
| `typescript`, `tsx`, `javascript` | Relative modules, root `tsconfig.json` `baseUrl`/`paths` (ordinary JSONC comments and trailing commas accepted), named/default/namespace/type-only imports, re-export traversal, CommonJS `require`, dynamic `import()` | External packages, inherited configs and non-literal specifiers are unresolved |
| `python` | Module and `from` imports, aliases, package and source-layout resolution, plain-module usage, wildcard and barrel re-export traversal | Dynamic imports, reflection, import hooks and ambiguous installed packages are unresolved |
| `rust` | `use` through `crate`, `self` and `super`, module-file layouts, workspace-style crates, `pub use` re-export traversal | Macro-generated items, build-script output and external crate contents are unresolved |
| `go` | Module/package imports, aliases, dot imports and qualified `pkg.Symbol` usage | Module-cache contents, generated code and reflection are outside the checkout graph |
| `java` | Package contexts, normal/static/wildcard imports, same-package types, type, constructor and static-member usage | Classpath and annotation-processed/generated types are unresolved |
| `php` | Namespaces, normal/group/aliased `use`, object and scoped usage, `include`/`require` file links | Autoloader state, conditional includes and dynamic class names are unresolved |
| `ruby` | `require` and `require_relative`, repository and `lib/` layouts, constants, nested constants and receiver-method usage | `$LOAD_PATH` mutation, metaprogramming and dynamic constant access are unresolved |
| `csharp` | Namespace contexts, normal/aliased/static `using`, object, base-type and member usage, partial-type identity | NuGet/framework sources, reflection and source generators are unresolved |
| `c`, `cpp`, `objc` | Quoted and angle-bracket includes, include-conditioned qualified and unqualified usage | The preprocessor is not expanded; macro-generated declarations and compile-time include paths are unresolved |

TypeScript and JavaScript embedded in `vue`, `svelte`, `astro` and `html` use the same script dependency extractor while retaining the outer file's language ID and line numbers. Other modes currently provide symbol extraction and lexical retrieval without dependency-aware resolution.

## Infrastructure and documents

| IDs | Examples of indexed symbols |
| --- | --- |
| `dockerfile` | Named stages and build arguments |
| `make`, `cmake` | Make targets, CMake functions and macros |
| `yaml`, `json`, `toml`, `nix` | Top-level mapping keys, tables or bindings |
| `markdown`, `mdx` | Headings; embedded JSX and fenced code are skipped |

## Detection

Special names such as `Gemfile`, `Dockerfile`, `Makefile` and `CMakeLists.txt` take precedence over extensions. Extensionless scripts can use interpreter shebangs, including `#!/usr/bin/env python3`. Headers ending in `.h` use C by default and switch to C++ when the first 256 KB contain clear C++ syntax outside comments and strings. `.hpp` uses C++, `.m` and `.mm` use Objective-C, and `.sh` uses Bash. Use `ocaml-interface` for `.mli` and `tsx` for `.tsx`. `--lang` filters detected files; it does not override the parser.

Qualified names use dots for syntactic parents, such as `Widget.render`. Scope information is best effort. Check the source when a language uses dynamic declarations, macros or complex type expressions.
