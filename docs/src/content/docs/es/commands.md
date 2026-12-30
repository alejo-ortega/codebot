---
title: Referencia de la CLI
description: Todos los comandos de codebot, su salida JSON y sus códigos de salida y de error.
---
## Encontrar código

`add .` inicia el servidor local cuando hace falta y registra el repositorio. Usa `index` para crear el índice de antemano y ver el recuento de archivos. También puedes pasar directamente a la primera consulta. `ask`, `search` y `visualize` crean o actualizan el índice automáticamente, incluidos los cambios guardados y los cambios de rama. Usa `--no-refresh` para consultar la última instantánea. Si el editor conserva el tamaño y las fechas, ejecuta `codebot index --verify` para comprobar el contenido.

| Comando | Efecto |
| --- | --- |
| `ask QUESTION [--no-refresh] [--lang IDS] [--kind KINDS] [--limit N] [--source] [--full] [--budget N]` | Ordena las definiciones relevantes para una pregunta en lenguaje natural con evidencia léxica y estructural determinista. Alias `query`. Devuelve hasta 5 resultados por defecto y admite un máximo de 50. `--source` añade evidencia numerada dentro del presupuesto de tokens; `--full` prefiere tramos completos. Sin modelo, red ni clave |
| `search NAME [--no-refresh] [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | Busca coincidencias parciales en nombres cualificados, distingue mayúsculas de minúsculas y muestra primero las coincidencias exactas. Devuelve hasta 20 resultados por defecto y admite un máximo de 200. `locations` conserva solo `path`, `start_line` y `end_line` |

```sh
codebot index --lang python,go
codebot ask "where are redirects resolved" --limit 5
codebot search Widget.render --kind method
codebot search Widget --lang typescript,tsx --kind class,interface
codebot search Widget.render --format locations
```

## Índice y proyectos

| Comando | Efecto |
| --- | --- |
| `add [path] [--discover\|--all\|--select NAME…]` | Registra un repositorio de Git y detecta los árboles de trabajo vinculados |
| `index [--verify] [--lang IDS]` | Actualiza el índice del árbol de trabajo actual; se puede limitar a una lista de identificadores separados por comas |
| `list` / `info` | Actualiza y agrupa los árboles de trabajo por repositorio / inspecciona el árbol actual |
| `worktree list` / `worktree sync` | Sincroniza los árboles registrados con Git y muestra la lista |
| `languages` | Muestra los identificadores de lenguajes incorporados, sus extensiones y nombres de archivo especiales, incluso sin conexión |
| `remove` | Elimina el registro del proyecto actual y todos sus índices vinculados, y luego limpia los objetos sin usar |

Fuera de un repositorio, `codebot add projects` muestra los repositorios Git del primer nivel de `projects`. Elige números o intervalos como `1,3-5`, escribe `all` o cancela con `q`. Para automatizarlo, consulta los candidatos y selecciona nombres concretos o todos los repositorios.

```sh
codebot add projects --discover --json
codebot add projects --select api --select web --json
# Como alternativa, registra todos los repositorios encontrados
codebot add projects --all --json
```

La detección devuelve un candidato por directorio común de Git, ordenado por nombre, con `name`, `root`, `registered` y `worktrees` (cantidad). El registro devuelve la lista habitual de árboles. Las llamadas con JSON o sin terminal nunca preguntan. Repite `--select` por cada nombre autorizado o usa `--all` si todos están autorizados.

codebot detecta los nuevos árboles de trabajo vinculados de repositorios registrados al usarlos por primera vez. Cada uno tiene su propio índice y reutiliza el análisis de archivos idénticos. `codebot worktree list` consulta Git y actualiza las altas, los traslados y las bajas. También puedes usar `codebot worktree sync`.

## Servidor y mantenimiento

| Comando | Efecto |
| --- | --- |
| `serve` / `start` | Inicia el servidor en primer / segundo plano |
| `stop` / `status` | Detiene el servidor / muestra el estado del proceso y los recuentos |
| `doctor` | Informa sobre la disponibilidad de Git, las rutas y la conectividad |
| `update [--check]` | Instala una versión más reciente de GitHub o solo comprueba si hay una disponible |
| `skill show\|install\|status\|update\|uninstall` | Gestiona la habilidad para agentes. `--dir` define el directorio de habilidades, en un proyecto o en tu directorio personal |
| `visualize [--no-refresh] [--port PORT] [--no-open]` | Abre una vista interactiva del índice en el navegador local. El puerto se elige automáticamente. Ctrl+C detiene el visor. |

El servidor sigue activo hasta que lo detengas. Los inicios simultáneos comparten un proceso. Si la versión es incompatible, espera a que terminen los demás clientes, ejecuta `codebot stop` y vuelve a intentarlo. Con el servidor detenido, `status` y `stop` devuelven `SERVER_UNAVAILABLE`.

`codebot stop` detiene el servidor y conserva el índice en disco. El próximo comando de repositorio lo inicia de nuevo. `codebot doctor` comprueba Git, el almacenamiento y la conexión sin iniciar el servidor.

`info` comprueba el árbol sin actualizar el índice. `coverage` indica su alcance (missing, partial, full) y `freshness` lo compara con el disco (missing, stale, current). En `index`, `verified` indica si se solicitó verificar el contenido. `status` incluye `protocol` y `compatible`. `doctor` muestra `git_version`, `server_status`, `socket`, `log` y las comprobaciones de `storage`. Ninguno de estos dos últimos comandos inicia el servidor.

## Formatos de salida

De forma predeterminada, `ask` y `search` imprimen texto compacto por líneas para personas y agentes. Añade `--json` a cualquier comando para automatización. La salida es un objeto JSON con `ok` y, según el resultado, `data` o `error`:

```json
{"ok":true,"data":{}}
{"ok":false,"error":{"code":"INDEX_MISSING","message":"INDEX_MISSING: run codebot index"}}
```

| Código de salida | Significado |
| --- | --- |
| 0 | Correcto, incluida una búsqueda sin coincidencias |
| 1 | El comando falló. Consulta `error.code` |
| 2 | Uso incorrecto. `error.code` es `INVALID_ARGUMENT` |

| Campo | Lo devuelven | Significado |
| --- | --- | --- |
| `data.results` | `ask`, `search` | Definiciones que coinciden, de mejor a peor |
| `data.truncated` | `ask`, `search` | `true` si hay más coincidencias de las que permite `--limit` |
| `data.terms` | `ask` | Palabras buscadas, sin palabras vacías ni terminaciones |
| `data.indexed_at` | `search`, `info` | Último cambio del índice en segundos Unix |
| `data.source` | `ask --source` | Modo de evidencia, presupuesto, bytes y resumen de truncamiento |

Los resultados de `ask` incluyen `name`, `kind`, `path`, `start_line` y `end_line`. Los contenedores también pueden incluir métodos de implementación `related`, y las funciones delegadas pequeñas pueden usar el mismo campo para apuntar a la implementación subyacente, con los mismos campos de ubicación. Con `--source`, los resultados o las entradas relacionadas pueden incluir un objeto `evidence` con `text`, `complete`, `truncated`, `bytes` y el rango de líneas de la evidencia. `search` añade `language`, `qualified_name` y `parent`; `--format locations` conserva solo `path`, `start_line` y `end_line`. Las rutas son relativas a la raíz del árbol de trabajo y las líneas se cuentan desde 1.

Los códigos de error son `SERVER_UNAVAILABLE`, `SELECTION_REQUIRED`, `PROJECT_NOT_REGISTERED`, `WORKTREE_UNKNOWN`, `INDEX_MISSING`, `INDEX_STALE`, `GIT_ERROR`, `INVALID_ARGUMENT` y `COMMAND_FAILED`. La [guía para agentes](../skill/#recupérate-de-los-errores) indica cómo resolver cada uno.

## Cómo ordena `ask` los resultados

Usa `ask` cuando solo sabes qué debería hacer el código y `search` cuando conoces el nombre exacto. `ask` ignora las palabras vacías habituales del inglés, compara el resto con identificadores y rutas además de documentación, firmas y texto acotado de implementación indexados, y aplica una reducción simple a raíces. Cuando las relaciones son explícitas, también usa evidencia determinista de dependencias y delegación para distinguir implementaciones de envoltorios con el mismo nombre. El resolvedor cubre Python, Rust, JavaScript/TypeScript/TSX —incluidos los scripts incrustados—, Go, Java, PHP, Ruby, C# y C/C++; la matriz de lenguajes detalla la semántica y los límites exactos. Da más peso a la cláusula principal que al contexto posterior a palabras como `before` o `when`, otorga una pequeña bonificación a la evidencia concentrada en un mismo archivo, premia que varios conceptos de la pregunta aparezcan en un mismo identificador y sitúa más abajo las pruebas, fixtures, ejemplos, herramientas de documentación y scripts de build salvo que la pregunta se refiera a ellos. Las preguntas rinden mejor en inglés, que es el idioma de la mayoría de los identificadores. No entiende el significado —los sinónimos sin coincidencia literal no aparecen— así que trata el resultado como una lista preliminar y lee las primeras coincidencias antes de fiarte de ellas. Cada resultado de `ask` incluye `name`, `kind`, `path`, `start_line` y `end_line`, y la respuesta indica los `terms` que realmente se usaron. El objetivo es una lista corta, barata y determinista de ubicaciones por donde empezar a leer, no una respuesta en prosa ni un grafo de llamadas.

## Qué registra el índice

`info` muestra el total de archivos y símbolos por lenguaje. `index` también muestra cuántos archivos se analizaron, los aciertos de la caché de contenido, las reutilizaciones de archivos sin cambios, las filas eliminadas, los objetos de caché expulsados y los archivos omitidos por ser binarios o contener UTF-8 no válido. Cada resultado detallado de búsqueda incluye `language`, `kind`, `name`, `qualified_name`, `parent`, `path`, `start_line` y `end_line`. El grafo registra las relaciones entre archivos y definiciones, y el anidamiento sintáctico. No expande macros, resuelve llamadas ni comprueba tipos.

## Visor del navegador

Ejecuta `codebot visualize` desde cualquier directorio. Muestra una URL local y abre un navegador con WebGL. Pulsa el nombre del árbol para ver los árboles indexados por repositorio. El visor abre primero el árbol registrado actual si está disponible. Al abrir un mapa solo se actualiza ese árbol, salvo con `--no-refresh`. Reinicia el visor para detectar nuevos índices.

**Ask** muestra hasta cinco definiciones por relevancia en el último índice del árbol seleccionado. Pulsa un resultado para ubicarlo en el mapa. Recarga la página tras editar archivos.

- **Architecture** agrupa los archivos por directorio o paquete. Haz clic en un grupo para ver sus archivos.
- **Dependencies** muestra las importaciones. Haz doble clic en un archivo para ver qué importa y qué archivos lo importan.
- **Symbols** muestra las definiciones de un grupo. Pulsa **Ctrl+K** (**Cmd+K** en macOS) para buscar, **F** para ajustar el mapa o **Esc** para volver.

Los archivos más grandes en el mapa tienen más enlaces entrantes o definiciones. Con más de 5000 archivos repartidos en varios grupos, la vista general combina archivos y enlaces por grupo. Usa `--no-open --port 4399` para elegir el puerto sin abrir el navegador. Con `--json`, la primera línea contiene `data.url`.

Los enlaces de dependencia usan el mismo resolvedor compartido que `ask` y cubren Python, Rust, JavaScript/TypeScript/TSX, Go, Java, PHP, Ruby, C# y C/C++ entre archivos indexados. La compatibilidad con TypeScript incluye módulos relativos, `baseUrl`/`paths` del `tsconfig.json` raíz —se aceptan comentarios JSONC normales y comas finales—, reexportaciones, `require` de CommonJS e `import()` dinámico. Los scripts incrustados en Vue, Svelte, Astro y HTML usan el mismo extractor. Los paquetes externos, los especificadores no literales, la expansión de macros, el código generado y la carga dinámica específica de cada lenguaje quedan fuera del grafo. La matriz de lenguajes describe la evidencia exacta capturada en cada caso.

Cualquiera con acceso al puerto local puede ver las rutas y los mapas y consultar todos los índices del visor. Pulsa **Ctrl+C** para cerrarlo.

## Actualiza la CLI

Ejecuta `codebot update --check` desde cualquier directorio, incluso con el servidor detenido. Usa `curl` para consultar GitHub Releases. Con `--json`, `data.current` indica la versión inicial, `data.latest` la última publicada, `data.available` si había una versión más reciente y `data.updated` si se instaló.

`codebot update` usa el instalador incluido de Bash o PowerShell para verificar la suma SHA-256 y reemplazar el ejecutable en su ubicación actual. Si el servidor estaba activo, ejecuta `codebot stop` y luego `codebot start`. Para actualizar las instrucciones del agente, usa `codebot skill update` por separado, o `npx skills update codebot` si las instalaste con skills.sh.

Si tu versión es anterior a la 0.5.1, vuelve a ejecutar el instalador una vez. Si instalaste con Cargo, actualiza tu copia del repositorio y ejecuta `cargo install --locked --path .`.
