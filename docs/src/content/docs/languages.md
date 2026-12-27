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
| `go` | Types, interfaces, functions and receiver methods |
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

## Infrastructure and documents

| IDs | Examples of indexed symbols |
| --- | --- |
| `dockerfile` | Named stages and build arguments |
| `make`, `cmake` | Make targets, CMake functions and macros |
| `yaml`, `json`, `toml`, `nix` | Top-level mapping keys, tables or bindings |
| `markdown`, `mdx` | Headings; embedded JSX and fenced code are skipped |

## Detection

Special names such as `Gemfile`, `Dockerfile`, `Makefile` and `CMakeLists.txt` take precedence over extensions. Extensionless scripts can use interpreter shebangs, including `#!/usr/bin/env python3`. Headers ending in `.h` use C, `.hpp` uses C++, `.m` and `.mm` use Objective-C, and `.sh` uses Bash. Use `ocaml-interface` for `.mli` and `tsx` for `.tsx`. `--lang` filters detected files; it does not override the parser.

Qualified names use dots for syntactic parents, such as `Widget.render`. Scope information is best effort. Check the source when a language uses dynamic declarations, macros or complex type expressions.
