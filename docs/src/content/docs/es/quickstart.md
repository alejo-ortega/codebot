---
title: Inicio rápido
---
En Linux, instala Git, la versión estable de Rust, un compilador de C y Make. Desde el directorio del código fuente de codebot:

```sh
cargo install --locked --path .
codebot doctor
codebot start
```

Desde cualquier directorio dentro de un árbol de trabajo de Git:

```sh
codebot add .
codebot worktree list
codebot languages
codebot index
codebot info
codebot search main --json
```

Abre la ruta devuelta, que es relativa a la raíz del árbol de trabajo. Las líneas se numeran a partir de uno. La búsqueda usa el último índice que se haya generado por completo. Ejecuta `codebot index` después de editar archivos o cambiar de rama.

Después de crear un árbol de trabajo vinculado, ejecuta `codebot worktree sync` y `codebot index` desde ese árbol. El contenido que no haya cambiado debería contabilizarse en `cache_hits`.

Ejecuta `codebot stop` cuando termines. El índice se conserva al reiniciar el servidor.
