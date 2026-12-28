---
title: Almacenamiento y árboles de trabajo
---
El directorio común de Git identifica un repositorio. Cada raíz de un árbol de trabajo tiene su propio mapa de archivos y la fecha de la última indexación (en segundos desde la época de Unix). Se puede cambiar de rama sin mover el árbol de trabajo.

`index` lee los archivos compatibles, tanto los que Git rastrea como los que no rastrea pero tampoco ignora. Omite los enlaces simbólicos, los datos binarios con bytes NUL y los datos que no son UTF-8 válido. En cada actualización vuelve a calcular el hash de los archivos. SQLite almacena en caché las definiciones según el lenguaje, la versión de la gramática, la revisión del extractor y el hash BLAKE3. Los archivos idénticos que usan el mismo modo de análisis reutilizan ese trabajo entre proyectos. Los nombres de archivo de los componentes se guardan por separado de las definiciones compartidas.

Una transacción reemplaza los mapas de archivos de los lenguajes seleccionados. Si una actualización falla, conserva los mapas anteriores. El servidor procesa una solicitud a la vez. `indexed_at` indica la última actualización, aunque haya sido parcial. Después de cambiar de rama o mover archivos de un lenguaje a otro, ejecuta `codebot index` sin filtros.

Al iniciarse, la versión 0.2 actualiza las bases de datos de la versión 0.1 y conserva los registros de proyectos y los resultados anteriores de Rust. Detén el servidor antiguo antes de actualizar y vuelve a indexar cada árbol de trabajo para obtener nombres cualificados y resultados de varios lenguajes. La actualización del esquema es irreversible.

| Ubicación | Contenido |
| --- | --- |
| `$XDG_DATA_HOME/codebot` | `graph.sqlite`, registro de proyectos y datos en caché |
| `$XDG_RUNTIME_DIR/codebot` | `server.sock` y `server.lock` |
| `$XDG_STATE_HOME/codebot` | Registro del servidor en segundo plano |

Las rutas predeterminadas son `~/.local/share`, `~/.cache` y `~/.local/state`, respectivamente. En Windows, `~` es tu perfil de usuario, cuyos permisos predeterminados mantienen privado el índice. codebot solo comprueba los permisos de los directorios en Linux y macOS, así que asegúrate de que cualquier ubicación personalizada sea privada. Usa directorios privados fuera de tus proyectos. Usa el mismo entorno para el servidor y la CLI. La caché aún no se limpia automáticamente.

Las importaciones estáticas de JavaScript y TypeScript se guardan por hash de contenido y se resuelven en cada árbol de trabajo. Reinicia el servidor y ejecuta `codebot index` después de actualizar. Los usuarios locales con acceso al puerto del visor pueden ver rutas, símbolos y dependencias.
