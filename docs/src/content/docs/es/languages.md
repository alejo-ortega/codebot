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
| `go` | Tipos, interfaces, constantes y variables de paquete, funciones y métodos con receptor |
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

## Recuperación consciente de dependencias

`ask` y el visor del navegador comparten un único resolvedor sintáctico y determinista de dependencias. No es un compilador, un comprobador de tipos ni un motor de grafo de llamadas. Las importaciones explícitas de un símbolo son la evidencia más fuerte; los usos cualificados de tipos, constantes y receptores aportan evidencia media; las relaciones de paquete, módulo o inclusión son evidencia contextual más débil. Las aristas solo se resuelven entre archivos indexados del árbol actual.

| Identificadores | Evidencia estática de dependencias | Límites importantes |
| --- | --- | --- |
| `typescript`, `tsx`, `javascript` | Módulos relativos, `baseUrl`/`paths` del `tsconfig.json` raíz —se aceptan comentarios JSONC normales y comas finales—, importaciones con nombre, por defecto, de espacio de nombres y solo de tipos, reexportaciones, `require` de CommonJS e `import()` dinámico | No se resuelven paquetes externos, configuraciones heredadas ni especificadores no literales |
| `python` | Importaciones de módulos y `from`, alias, resolución de paquetes y de estructuras `src`, uso de módulos simples y reexportaciones con comodines o barrel | No se resuelven importaciones dinámicas, reflexión, hooks de importación ni paquetes instalados ambiguos |
| `rust` | `use` mediante `crate`, `self` y `super`, archivos de módulos, estructuras de workspace y reexportaciones `pub use` | No se resuelven elementos generados por macros, salidas de build scripts ni el contenido de crates externos |
| `go` | Importaciones de módulos/paquetes, alias, importaciones con punto y uso cualificado `pkg.Symbol` | El caché de módulos, el código generado y la reflexión quedan fuera del grafo del árbol |
| `java` | Contextos de paquete, importaciones normales, estáticas y con comodín, tipos del mismo paquete y uso de tipos, constructores y miembros estáticos | No se resuelven el classpath ni los tipos generados o producidos por anotaciones |
| `php` | Espacios de nombres, `use` normal, agrupado o con alias, uso de objetos y de `::`, y vínculos de `include`/`require` | No se resuelven el estado del autoloader, includes condicionales ni nombres dinámicos de clases |
| `ruby` | `require` y `require_relative`, estructuras de repositorio y `lib/`, constantes, constantes anidadas y métodos llamados sobre receptores | No se resuelven cambios de `$LOAD_PATH`, metaprogramación ni acceso dinámico a constantes |
| `csharp` | Contextos de espacios de nombres, `using` normal, con alias o estático, uso de objetos, tipos base y miembros, e identidad de tipos parciales | No se resuelven fuentes de NuGet/framework, reflexión ni generadores de código |
| `c`, `cpp`, `objc` | Includes con comillas o corchetes y uso cualificado o no cualificado condicionado por esos includes | El preprocesador no se expande; las declaraciones generadas por macros y las rutas de include de compilación quedan sin resolver |

El TypeScript y JavaScript incrustados en `vue`, `svelte`, `astro` y `html` usan el mismo extractor de dependencias, pero conservan el identificador del archivo exterior y sus números de línea. Los demás modos ofrecen actualmente extracción de símbolos y recuperación léxica sin resolución de dependencias.

## Infraestructura y documentos

| Identificadores | Ejemplos de símbolos indexados |
| --- | --- |
| `dockerfile` | Etapas con nombre y argumentos de compilación |
| `make`, `cmake` | Objetivos de Make, y funciones y macros de CMake |
| `yaml`, `json`, `toml`, `nix` | Claves de mapas, tablas o vinculaciones de nivel superior |
| `markdown`, `mdx` | Encabezados; se omiten el JSX incrustado y los bloques de código delimitados |

## Detección

Los nombres especiales como `Gemfile`, `Dockerfile`, `Makefile` y `CMakeLists.txt` tienen prioridad sobre las extensiones. Los scripts sin extensión pueden indicar el intérprete en la primera línea (shebang), por ejemplo `#!/usr/bin/env python3`. Las cabeceras `.h` usan C por defecto y cambian a C++ cuando los primeros 256 KB contienen sintaxis inequívoca de C++ fuera de comentarios y cadenas. Se usa C++ para `.hpp`, Objective-C para `.m` y `.mm`, y Bash para `.sh`. Usa `ocaml-interface` para `.mli` y `tsx` para `.tsx`. `--lang` filtra los archivos detectados; no cambia el analizador.

Los nombres cualificados separan los elementos contenedores con puntos, como en `Widget.render`. La información de ámbito es aproximada. Consulta el código fuente cuando un lenguaje use declaraciones dinámicas, macros o expresiones de tipo complejas.
