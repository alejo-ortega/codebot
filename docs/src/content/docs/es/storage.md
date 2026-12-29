---
title: Almacenamiento y árboles de trabajo
description: Cómo guarda codebot su índice, comparte trabajo entre árboles de trabajo de Git y decide qué archivos leer.
---
## Usa un árbol de trabajo para cada agente

Cada árbol de trabajo tiene su propio índice, así que los agentes de ramas distintas no ven en sus resultados los cambios de los demás. Todos comparten un servidor. Después de crear un árbol, ejecuta estos comandos dentro de él:

```sh
codebot worktree sync
codebot index
```

Consulta `cache_hits` en la salida para saber cuántos archivos reutilizaron un análisis anterior. Después de eliminar un árbol, ejecuta otra vez `codebot worktree sync` desde uno de los que quedan.

## Cómo funciona la indexación

El directorio común de Git identifica un repositorio. Cada raíz de un árbol de trabajo tiene su propio mapa de archivos y la fecha de la última indexación (en segundos desde la época de Unix). Se puede cambiar de rama sin mover el árbol de trabajo.

`index` lee los archivos compatibles, tanto los que Git rastrea como los que no rastrea pero tampoco ignora. Omite los enlaces simbólicos, los datos binarios con bytes NUL y los datos que no son UTF-8 válido. Cada fila guarda el tamaño y la fecha de modificación del archivo. Si ambos coinciden con la fila anterior y el lenguaje, la gramática y la revisión del extractor siguen vigentes, el archivo se reutiliza sin leerlo ni calcular su hash. En caso contrario, codebot lo lee y calcula su hash BLAKE3. SQLite almacena en caché las definiciones según el lenguaje, la versión de la gramática, la revisión del extractor y el hash, de modo que los archivos idénticos con el mismo modo de análisis comparten trabajo entre proyectos. Los nombres de archivo de los componentes se guardan por separado de las definiciones compartidas. Esta optimización confía en la fecha de modificación; si una herramienta cambia el contenido conservando el tamaño y la fecha, actualiza la fecha (por ejemplo con `touch path`) antes de indexar.

Una transacción aplica conjuntamente las altas, modificaciones y eliminaciones de archivos de los lenguajes seleccionados. Si una actualización falla, conserva los mapas anteriores. El servidor procesa una solicitud a la vez. `indexed_at` indica la última actualización, aunque haya sido parcial. Después de cambiar de rama o mover archivos de un lenguaje a otro, ejecuta `codebot index` sin filtros.

Para la recuperación en lenguaje natural, cada definición también guarda una proyección acotada de vocabulario ponderado procedente de la documentación cercana, la firma y muestras del código y los comentarios de implementación. En los lenguajes compatibles, las importaciones pueden incluir símbolos finales normalizados como evidencia estructural. Son tokens léxicos, pesos y datos de importación, no el contenido completo de los archivos ni un grafo de llamadas resuelto. Permanecen en la base SQLite local y solo se reutilizan mientras la revisión del extractor siga vigente.

Las versiones 0.6 y 0.7 usan el esquema 5. Al iniciarse, migra las versiones de esquema 1 a 4 cuando es posible y conserva los registros de proyectos y los resultados de análisis compatibles. Las filas sin metadatos vigentes o sin la revisión actual del extractor se leen una vez y después se reutilizan. Detén el servidor antiguo antes de actualizar y ejecuta `codebot index` completo en cada árbol de trabajo. Las migraciones del esquema son irreversibles.

| Ubicación | Contenido |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registro de proyectos y datos en caché |
| `$XDG_RUNTIME_DIR/codebot` | `server.sock` y `server.lock` |
| `$XDG_STATE_HOME/codebot` | Registro del servidor en segundo plano |

Las rutas predeterminadas son `~/.local/share`, `~/.cache` y `~/.local/state`, respectivamente. En Windows, `~` es tu perfil de usuario, cuyos permisos predeterminados mantienen privado el índice. codebot solo comprueba los permisos de los directorios en Linux y macOS, así que asegúrate de que cualquier ubicación personalizada sea privada. Usa directorios privados fuera de tus proyectos. Usa el mismo entorno para el servidor y la CLI. La indexación elimina los objetos en caché cuando ningún archivo registrado los referencia. No hay limpieza por antigüedad o tamaño para los objetos que siguen en uso.

Las importaciones estáticas de JavaScript y TypeScript se guardan por hash de contenido y se resuelven en cada árbol de trabajo. Reinicia el servidor y ejecuta `codebot index` después de actualizar. Los usuarios locales con acceso al puerto del visor pueden ver rutas, símbolos y dependencias.
