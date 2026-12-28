---
title: Referencia de la CLI
---
| Comando | Efecto |
| --- | --- |
| `serve` / `start` | Inicia el servidor en primer / segundo plano |
| `stop` / `status` | Detiene el servidor / muestra el estado del proceso y los recuentos |
| `doctor` | Informa sobre la disponibilidad de Git, las rutas y la conectividad |
| `update [--check]` | Instala una versión más reciente de GitHub o solo comprueba si hay una disponible |
| `add [path]` | Registra un repositorio de Git y detecta los árboles de trabajo vinculados |
| `list` / `info` | Muestra los árboles de trabajo registrados / el árbol de trabajo actual |
| `worktree list` / `worktree sync` | Consulta / actualiza las rutas registradas a partir de Git |
| `languages` | Muestra los identificadores de lenguajes incorporados, sus extensiones y nombres de archivo especiales, incluso sin conexión |
| `index [--lang IDS]` | Actualiza el índice del árbol de trabajo actual; se puede limitar a una lista de identificadores separados por comas |
| `search NAME [--lang IDS] [--kind KINDS] [--limit N] [--format detailed\|locations]` | Busca coincidencias parciales en nombres cualificados, distingue mayúsculas de minúsculas y muestra primero las coincidencias exactas. Devuelve hasta 20 resultados por defecto y admite un máximo de 200. `locations` conserva solo `path`, `start_line` y `end_line` |
| `ask QUESTION [--lang IDS] [--kind KINDS] [--limit N]` | Ordena las definiciones relevantes para una pregunta en lenguaje natural con evidencia léxica determinista procedente de nombres, nombres cualificados, rutas, documentación, firmas y texto inicial del código. Alias `query`. Devuelve hasta 5 resultados por defecto y admite un máximo de 50. Sin modelo, sin red y sin clave |
| `visualize [--port PORT] [--no-open]` | Abre una vista interactiva del índice en el navegador local. El puerto se elige automáticamente. Ctrl+C detiene el visor. |
| `remove` | Elimina el registro del proyecto actual y todos sus índices vinculados, y luego limpia los objetos sin usar |
| `skill show\|install\|status\|update\|uninstall` | Gestiona las instrucciones incluidas |

Añade `--json` para recibir `{"ok":true,"data":...}` o `{"ok":false,"error":{"code":"...","message":"..."}}`. El código de salida es 0 si la ejecución fue correcta, 1 si hubo errores de ejecución y 2 si el uso del comando fue incorrecto. Obtener cero coincidencias no es un error. Consulta `data.truncated` para saber si hay más coincidencias.

```sh
codebot index --lang python,go
codebot search Widget.render --kind method --json
codebot search Widget --lang typescript,tsx --kind class,interface
codebot search Widget.render --format locations --json
codebot ask "where are redirects resolved" --limit 5 --json
```

Usa `search` cuando conoces el nombre exacto y `ask` cuando solo sabes qué debería hacer el código. `ask` ignora las palabras vacías habituales del inglés, compara el resto con identificadores y rutas además de documentación, firmas y texto inicial del código indexados, y aplica una reducción simple a raíces. Da más peso a la cláusula principal que al contexto posterior a palabras como `before` o `when`, otorga una pequeña bonificación a la evidencia concentrada en un mismo archivo y sitúa más abajo los archivos de pruebas, fixtures y ejemplos. Las preguntas rinden mejor en inglés, que es el idioma de la mayoría de los identificadores. No entiende el significado —los sinónimos sin coincidencia literal no aparecen— así que trata el resultado como una lista preliminar y lee las primeras coincidencias antes de fiarte de ellas. Cada resultado de `ask` incluye `name`, `kind`, `path`, `start_line` y `end_line`, y la respuesta indica los `terms` que realmente se usaron. El objetivo es una lista corta, barata y determinista de ubicaciones por donde empezar a leer, no una respuesta en prosa ni un grafo de llamadas.

`info` muestra el total de archivos y símbolos por lenguaje. `index` también muestra cuántos archivos se analizaron, los aciertos de la caché de contenido, las reutilizaciones de archivos sin cambios, las filas eliminadas, los objetos de caché expulsados y los archivos omitidos por ser binarios o contener UTF-8 no válido. Cada resultado detallado de búsqueda incluye `language`, `kind`, `name`, `qualified_name`, `parent`, `path`, `start_line` y `end_line`. El grafo registra las relaciones entre archivos y definiciones, y el anidamiento sintáctico. No expande macros, resuelve llamadas ni comprueba tipos.

## Actualiza la CLI

Ejecuta `codebot update --check` desde cualquier directorio, incluso con el servidor detenido. Usa `curl` para consultar GitHub Releases. Con `--json`, `data.current` indica la versión inicial, `data.latest` la última publicada, `data.available` si había una versión más reciente y `data.updated` si se instaló.

`codebot update` usa el instalador incluido de Bash o PowerShell para verificar la suma SHA-256 y reemplazar el ejecutable en su ubicación actual. Si el servidor estaba activo, ejecuta `codebot stop` y luego `codebot start`. Para actualizar las instrucciones del agente, usa `codebot skill update` por separado.

Si tu versión es anterior a la 0.5.1, vuelve a ejecutar el instalador una vez. Si instalaste con Cargo, actualiza tu copia del repositorio y ejecuta `cargo install --locked --path .`.
