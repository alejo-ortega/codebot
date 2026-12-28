# codebot

[English](README.md) · **Español** · [简体中文](README.zh.md)

Cuando no sepas dónde se implementa un comportamiento, pregúntalo en lenguaje
natural. codebot convierte las palabras en una consulta léxica local y
determinista sobre nombres de definiciones, rutas, documentación, firmas y texto
inicial del código, y luego muestra las ubicaciones por donde conviene empezar
a leer. Por ejemplo, en el repositorio `requests`, `codebot ask "how are outgoing HTTP requests prepared before sending"`
sitúa en primer lugar la [línea 351 de `src/requests/models.py`](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351),
donde empieza `PreparedRequest.prepare`. Si ya conoces el nombre exacto,
`search` ofrece una búsqueda más precisa.

codebot busca en tu equipo y admite [53 lenguajes y formatos de archivo](https://codebot.alejo-ortega.xyz/es/languages/).
Un solo ejecutable incluye la interfaz de línea de comandos, un servidor en
segundo plano, un visor para el navegador e instrucciones opcionales para tu
agente de programación.

[Inicio rápido](https://codebot.alejo-ortega.xyz/es/quickstart/) · [Referencia de la CLI](https://codebot.alejo-ortega.xyz/es/commands/) · [Versiones](https://github.com/alejo-ortega/codebot/releases)

## Instalación

Instala [Git](https://git-scm.com/downloads) y ejecuta el comando para tu sistema.

**Linux (x86_64 o ARM64) y macOS (chips de Apple)**

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

**Windows (x64), en PowerShell**

```powershell
irm https://codebot.alejo-ortega.xyz/install.ps1 | iex
```

Los instaladores de [shell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.sh) y
[PowerShell](https://github.com/alejo-ortega/codebot/blob/main/docs/public/install.ps1)
verifican la descarga y guardan `codebot` en `~/.local/bin`.
Si la terminal no reconoce el comando, sigue las instrucciones del instalador
para añadir ese directorio al `PATH` y abre otra terminal.

<details>
<summary>Elegir una versión, instalar a mano o compilar desde el código fuente</summary>

- Define `CODEBOT_VERSION` o `CODEBOT_INSTALL_DIR` para cambiar la versión o el directorio de instalación.
- Para instalar a mano, descarga el [paquete para tu sistema](https://github.com/alejo-ortega/codebot/releases/latest) y su archivo `.sha256`. Verifica la suma de comprobación y extrae el ejecutable en un directorio del `PATH`.
- Para compilar desde el código fuente, incluidos los Mac con Intel, instala la versión estable de Rust, un compilador de C y Make. Ejecuta `cargo install --locked --path .` desde la raíz de este repositorio.

</details>

## Haz tu primera pregunta

Abre una terminal en el repositorio Git que quieras entender. Piensa en un
comportamiento cuya ubicación desconozcas y pregunta dónde o cómo se implementa:

```sh
codebot start
codebot add .
codebot index
codebot ask "where are responses cached" --limit 5
```

`start` inicia el servidor local. `add .` registra tu repositorio.
`index` lee los archivos del disco, incluidos los cambios que hayas guardado
sin hacer un *commit*. En cada resultado de `ask`, `path` indica la ruta desde
la raíz del repositorio y `start_line` la línea donde empieza la definición.
Las líneas se cuentan desde 1.

Usa sustantivos y verbos que puedan aparecer en identificadores, rutas o
documentación. Las preguntas rinden mejor en inglés, porque es el idioma de la
mayoría de los identificadores. `ask` (también se puede escribir `query`) es
recuperación léxica local y determinista —no comprensión semántica—, así que
trata el orden como una lista preliminar: abre las primeras coincidencias y, si
no son relevantes, reformula la pregunta con palabras del dominio del proyecto.
Añade `--json` en scripts para ver los `terms` que realmente se buscaron.

**Vuelve a ejecutar `codebot index` cuando edites archivos o cambies de rama.**
Las preguntas y búsquedas usan el último índice que se generó correctamente.
Cuando termines, ejecuta `codebot stop`. El índice se conserva en el disco para
la próxima vez que ejecutes `codebot start`.

## Busca un nombre conocido

Cuando ya sepas el nombre de una función, clase o método, usa `search` para una
búsqueda exacta más precisa:

```sh
codebot search main --limit 5
```

## Acota la búsqueda

La búsqueda distingue entre mayúsculas y minúsculas. Puedes escribir parte
del nombre y las coincidencias exactas aparecerán primero. Si varias clases
definen `render`, prueba con `Widget.render` o filtra por lenguaje y tipo de definición:

```sh
codebot search Widget.render
codebot search render --lang python,typescript --kind method --json
```

Ejecuta `codebot languages` para ver los identificadores de los lenguajes.
Usa `--json` en tus scripts. Si quieres que tu
[agente de programación](https://codebot.alejo-ortega.xyz/es/skill/) consulte
el mismo índice, ejecuta `codebot skill install`. Por defecto, las instrucciones
se guardan en `~/.agents/skills/codebot/SKILL.md`.

## Explora un proyecto en el navegador

Una vez creado el índice, ejecuta `codebot visualize`. Verás una URL local
en la terminal y se abrirá un mapa en un navegador con WebGL. El visor viene
incluido y funciona sin Node.js.

- **Architecture** agrupa los archivos por directorio o paquete. Haz clic en un grupo para ver sus archivos.
- **Dependencies** muestra las importaciones. Haz doble clic en un archivo para ver qué archivos importa y cuáles lo importan.
- **Symbols** muestra las definiciones de un grupo. Pulsa **Ctrl+K** (**Cmd+K** en macOS) para buscar, **F** para ajustar el mapa a la pantalla o **Esc** para volver.

Cualquiera que tenga acceso al puerto local puede ver las rutas, definiciones
y enlaces del mapa. Pulsa **Ctrl+C** para cerrar el visor. Cuando edites archivos,
ejecuta `codebot index` y vuelve a abrir el visor para ver los cambios.

<details>
<summary>Opciones del visor e importaciones compatibles</summary>

Usa `codebot visualize --no-open --port 4399` para elegir el puerto y evitar
que se abra el navegador. Con `--json`, la primera línea contiene `data.url`.

Los archivos con más enlaces entrantes o más definiciones aparecen más grandes
en el mapa. Si hay más de 5000 archivos repartidos en varios grupos, la vista
general reúne los archivos y enlaces de cada grupo.

codebot sigue las importaciones y reexportaciones estáticas de JavaScript,
TypeScript y TSX entre archivos indexados. Admite rutas relativas y las opciones
`baseUrl` o `paths` de un `tsconfig.json` en la raíz escrito en JSON sin comentarios.
Omite los paquetes externos, las importaciones dinámicas, las llamadas CommonJS
y la configuración heredada. En otros lenguajes puedes explorar los archivos
y las definiciones.

</details>

## Trabaja con varios árboles de trabajo de Git

`codebot add .` detecta los árboles de trabajo vinculados. Consulta la lista
con `codebot worktree list` y ejecuta `codebot worktree sync` cuando añadas
o elimines uno. Crea el índice de cada árbol por separado. Si dos archivos
tienen el mismo contenido, codebot puede reutilizar el análisis anterior.
Para actualizar solo los archivos de Rust y Go, usa `codebot index --lang rust,go`.

Guarda los [datos de codebot](https://codebot.alejo-ortega.xyz/es/storage/) y
las instrucciones del agente fuera de tus repositorios. codebot no detecta
cambios ni limpia la caché de forma automática. Tampoco resuelve tipos ni
genera un grafo de llamadas.

## Actualiza codebot

Usa `codebot update --check` para comprobar si hay una versión más reciente en
GitHub. `codebot update` verifica la descarga y reemplaza el ejecutable en su
ubicación actual. Si usas una versión anterior a la 0.5.1, vuelve a ejecutar el
instalador una vez. Si compilaste desde el código fuente, actualiza tu copia
del repositorio y ejecuta `cargo install --locked --path .`.

Si el servidor estaba activo, detenlo con `codebot stop` y vuelve a arrancar
el servidor con `codebot start`. Ejecuta `codebot index` sin filtros en cada
árbol de trabajo para actualizar las definiciones e importaciones. Si instalaste
las instrucciones para el agente, actualízalas con `codebot skill update`.

## Desarrollo

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# Compara la primera ejecución con la que usa la caché para cada lenguaje y formato:
cargo test --release --locked --test cli all_modes_share_one_server -- --nocapture
```

Para previsualizar la documentación de Astro y Starlight:

```sh
cd docs
npx -y pnpm@10.34.10 install --frozen-lockfile
npx -y pnpm@10.34.10 dev
```

Ejecuta `pnpm build` para generar `docs/dist`. Define `DOCS_BASE` si vas
a publicar el sitio bajo un prefijo de URL.

[Desarrollo del visor](https://github.com/alejo-ortega/codebot/blob/main/web/README.md) · [Pruebas de rendimiento](https://codebot.alejo-ortega.xyz/es/benchmarks/) · [Cómo reproducir las comparaciones](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md) (en inglés)

Puedes elegir entre las licencias [MIT](LICENSE-MIT) y [Apache-2.0](LICENSE-APACHE).
