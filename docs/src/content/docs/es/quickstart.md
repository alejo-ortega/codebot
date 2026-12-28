---
title: Inicio rápido
---
Instala Git. En Linux (x86_64 o ARM64) o macOS (Apple Silicon), ejecuta:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
codebot doctor
codebot start
```

En Windows (x64), ejecuta esto en PowerShell en lugar de la primera línea:

```powershell
irm https://codebot-silk.vercel.app/install.ps1 | iex
```

En Linux, el script necesita `curl`, `tar`, `xz` y `sha256sum`. Ambos scripts verifican la suma de comprobación e instalan en `~/.local/bin`, que debe estar en tu `PATH`. Para elegir una versión u otro directorio, define `CODEBOT_VERSION` o `CODEBOT_INSTALL_DIR`:

```sh
curl -fsSL https://codebot-silk.vercel.app/install.sh | CODEBOT_VERSION=0.4.0 CODEBOT_INSTALL_DIR=~/bin bash
```

En un Mac con Intel, o si prefieres compilar desde el código fuente, instala la versión estable de Rust, un compilador de C y Make. Desde el directorio del código fuente de codebot, ejecuta `cargo install --locked --path .`.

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

## Explorar un repositorio

Después de indexar, ejecuta `codebot visualize` para explorar archivos y símbolos en un navegador con WebGL. Busca con Ctrl+K o Cmd+K. Haz doble clic en un archivo para ver sus dependencias directas. Pulsa Ctrl+C en la terminal para cerrar el visor.

Ejecuta `codebot stop` cuando termines. El índice se conserva al reiniciar el servidor.
