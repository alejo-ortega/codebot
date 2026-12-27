---
title: Inicio rápido
---
En Linux (x86_64 o ARM64), instala Git y ejecuta:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot doctor
codebot start
```

El [script](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) necesita `curl`, `tar`, `xz` y `sha256sum`. Verifica la suma de comprobación e instala en `~/.local/bin`, que debe estar en tu `PATH`. Para elegir una versión u otro directorio, define `CODEBOT_VERSION` o `CODEBOT_INSTALL_DIR`:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | CODEBOT_VERSION=0.2.0 CODEBOT_INSTALL_DIR=~/bin bash
```

Si prefieres compilar desde el código fuente, instala la versión estable de Rust, un compilador de C y Make. Desde el directorio del código fuente de codebot, ejecuta `cargo install --locked --path .`.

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
