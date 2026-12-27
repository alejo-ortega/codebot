---
title: Lenguajes y formatos
---

Los 53 modos se incluyen en un solo ejecutable. Ejecuta `codebot languages --json` para consultar las extensiones y los nombres de archivo exactos. Usa los identificadores de abajo con `--lang`. Cada modo extrae un conjunto de declaraciones con nombre. Los resultados describen la sintaxis, incluso en ramas de código inactivas y en archivos incompletos.

## Lenguajes de programación

| Identificadores | Ejemplos de símbolos indexados |
| --- | --- |
| `rust` | Funciones, métodos de `impl`, estructuras, traits, enumeraciones, módulos y macros |
| `javascript`, `typescript`, `tsx` | Clases, métodos, funciones, funciones flecha con nombre, interfaces, alias y registros de elementos personalizados. JSX usa JavaScript. |
| `python` | Clases, métodos y funciones, incluidas las definiciones asíncronas |
| `go` | Tipos, interfaces, funciones y métodos con receptor |
| `java`, `csharp` | Clases, registros, constructores, métodos e interfaces |
| `c`, `cpp`, `objc` | Funciones, tipos agregados con nombre, declaraciones `typedef`, macros, clases y métodos |
| `php`, `ruby` | Clases, métodos, módulos o espacios de nombres |
| `bash`, `powershell`, `lua` | Funciones con nombre |
| `kotlin`, `swift`, `dart`, `scala` | Tipos y funciones con nombre |
| `zig` | Contenedores, constantes y funciones con nombre |
| `elixir` | Módulos y funciones `def` / `defp` |
| `haskell`, `ocaml`, `ocaml-interface`, `erlang`, `fsharp` | Módulos y funciones o firmas con nombre |
| `julia`, `r` | Funciones con nombre o asignaciones de funciones |
| `solidity` | Contratos y funciones |
| `clojure` | Espacios de nombres, definiciones y macros |
| `perl` | Paquetes y subrutinas |
| `gleam` | Tipos y funciones |

## Web y esquemas

| Identificadores | Ejemplos de símbolos indexados |
| --- | --- |
| `vue`, `svelte`, `astro` | Componentes nombrados a partir del archivo, scripts y estilos en línea y bloques de frontmatter de Astro escritos en TypeScript |
| `html` | Declaraciones de JavaScript y CSS incrustadas |
| `css`, `scss` | Selectores, variables y mixins |
| `graphql` | Tipos, operaciones y fragmentos con nombre |
| `sql` | Declaraciones `CREATE` con nombre, como tablas y vistas |
| `prisma` | Modelos y enumeraciones |
| `protobuf` | Mensajes, enumeraciones, servicios y RPC |
| `hcl` | Recursos, módulos, variables y salidas de Terraform |

El código incrustado usa el identificador de lenguaje del archivo que lo contiene y conserva los números de línea originales. El análisis de HTML localiza los scripts y estilos en línea. Esta fase de extracción no abarca expresiones de plantillas de frameworks, código generado ni scripts externos.

## Infraestructura y documentos

| Identificadores | Ejemplos de símbolos indexados |
| --- | --- |
| `dockerfile` | Etapas con nombre y argumentos de compilación |
| `make`, `cmake` | Objetivos de Make, y funciones y macros de CMake |
| `yaml`, `json`, `toml`, `nix` | Claves de mapas, tablas o vinculaciones de nivel superior |
| `markdown`, `mdx` | Encabezados; se omiten el JSX incrustado y los bloques de código delimitados |

## Detección

Los nombres especiales como `Gemfile`, `Dockerfile`, `Makefile` y `CMakeLists.txt` tienen prioridad sobre las extensiones. Los scripts sin extensión pueden indicar el intérprete en la primera línea (shebang), por ejemplo `#!/usr/bin/env python3`. Se usa C para las cabeceras `.h`, C++ para `.hpp`, Objective-C para `.m` y `.mm`, y Bash para `.sh`. Usa `ocaml-interface` para `.mli` y `tsx` para `.tsx`. `--lang` filtra los archivos detectados; no cambia el analizador.

Los nombres cualificados separan los elementos contenedores con puntos, como en `Widget.render`. La información de ámbito es aproximada. Consulta el código fuente cuando un lenguaje use declaraciones dinámicas, macros o expresiones de tipo complejas.
