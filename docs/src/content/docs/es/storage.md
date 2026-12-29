---
title: Almacenamiento y árboles de trabajo
description: Cómo guarda codebot su índice, comparte trabajo entre árboles de trabajo de Git y decide qué archivos leer.
---
## Usa un árbol de trabajo para cada agente

codebot detecta los nuevos árboles de trabajo vinculados de repositorios registrados al usarlos por primera vez. Cada uno tiene su propio índice y reutiliza el análisis de archivos idénticos. `codebot worktree list` consulta Git y actualiza las altas, los traslados y las bajas. También puedes usar `codebot worktree sync`.

`codebot stop` detiene el servidor y conserva el índice en disco. El próximo comando de repositorio lo inicia de nuevo. `codebot doctor` comprueba Git, el almacenamiento y la conexión sin iniciar el servidor.

## Cómo funciona la indexación

El directorio común de Git identifica un repositorio. Cada raíz de un árbol de trabajo tiene su propio mapa de archivos y la fecha de la última indexación (en segundos desde la época de Unix). Se puede cambiar de rama sin mover el árbol de trabajo.

Git proporciona los archivos rastreados y los no rastreados que no se ignoran. Se omiten enlaces simbólicos, datos binarios y UTF-8 no válido. Se comprueban el tamaño, la fecha de modificación y las versiones de gramática y extractor, además del dispositivo, inodo y hora de cambio en Unix o la fecha de creación en Windows. Los archivos sin cambios reutilizan definiciones. Los demás comparten resultados por hash BLAKE3 y modo de análisis. Si se conservan todos los metadatos, un cambio puede pasar inadvertido.

`ask`, `search` y `visualize` crean o actualizan el índice automáticamente, incluidos los cambios guardados y los cambios de rama. Usa `--no-refresh` para consultar la última instantánea. Si el editor conserva el tamaño y las fechas, ejecuta `codebot index --verify` para comprobar el contenido.

Cada actualización es transaccional. Si falla, se conserva la instantánea anterior. Sin cambios se mantienen `indexed_at` y la caché de clasificación en memoria. La siguiente consulta completa una actualización parcial.

Para la recuperación en lenguaje natural, cada definición también guarda una proyección acotada de vocabulario ponderado procedente de la documentación cercana, la firma y muestras del código y los comentarios de implementación. En los lenguajes compatibles, las importaciones pueden incluir símbolos finales normalizados como evidencia estructural. Son tokens léxicos, pesos y datos de importación, no el contenido completo de los archivos ni un grafo de llamadas resuelto. Permanecen en la base SQLite local y solo se reutilizan mientras la revisión del extractor siga vigente.

Al iniciarse, el servidor migra los esquemas 1–5 al 6 y conserva los registros y los análisis compatibles. Comprueba las filas antiguas una vez. Detén el servidor anterior antes de actualizar. La migración es irreversible.

| Ubicación | Contenido |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registro de proyectos y datos en caché |
| `$XDG_RUNTIME_DIR/codebot` | `startup.lock`, `server.sock` y `server.lock` |
| `$XDG_STATE_HOME/codebot` | Registro del servidor en segundo plano |

Las rutas predeterminadas son `~/.local/share`, `~/.cache` y `~/.local/state`, respectivamente. En Windows, `~` es tu perfil de usuario, cuyos permisos predeterminados mantienen privado el índice. codebot solo comprueba los permisos de los directorios en Linux y macOS, así que asegúrate de que cualquier ubicación personalizada sea privada. Usa directorios privados fuera de tus proyectos. Usa el mismo entorno para el servidor y la CLI. La indexación elimina los objetos en caché cuando ningún archivo registrado los referencia. No hay limpieza por antigüedad o tamaño para los objetos que siguen en uso.

Las importaciones estáticas de JavaScript y TypeScript se guardan por hash de contenido y se resuelven en cada árbol de trabajo. Reinicia el servidor y ejecuta `codebot index` después de actualizar. Los usuarios locales con acceso al puerto del visor pueden ver rutas, símbolos y dependencias.
