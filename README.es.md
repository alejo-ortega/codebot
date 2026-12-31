# codebot

[English](README.md) · **Español** · [简体中文](README.zh.md)

**Un índice de código local para agentes de programación.** Tu agente pregunta
en lenguaje natural dónde está un comportamiento. codebot devuelve archivos
y líneas ordenados por relevancia, con evidencia de código opcional, para que
abra el código correcto sin tener que buscarlo.

https://github.com/user-attachments/assets/d25c92c8-cc0e-4dfe-aa4f-70426cab1dff

```sh
codebot ask "how are outgoing HTTP requests prepared" --limit 1
```

En el repositorio Python `requests`, la respuesta es
[`PreparedRequest.prepare`](https://github.com/psf/requests/blob/v2.32.3/src/requests/models.py#L351):

```text
terms: outgo http request prepar
1 src/requests/models.py:351-377 method prepare
… additional ranked results omitted
```

- **Local.** Las búsquedas no usan modelos, claves de API ni la red. Tu código no sale de tu equipo.
- **Predecible.** El mismo índice y la misma pregunta dan el mismo orden, y `terms` muestra las palabras buscadas.
- **Fácil de invocar.** Texto compacto para agentes, salida `--json` para automatización, códigos de error estables y una habilidad para agentes incluida.
- **Amplio.** Un solo ejecutable para [53 lenguajes y formatos](https://codebot.alejo-ortega.xyz/es/languages/), con un índice independiente por cada árbol de trabajo de Git.

[Guía para agentes](https://codebot.alejo-ortega.xyz/es/skill/) · [Inicio rápido](https://codebot.alejo-ortega.xyz/es/quickstart/) · [Referencia de la CLI](https://codebot.alejo-ortega.xyz/es/commands/) · [Pruebas de rendimiento](https://codebot.alejo-ortega.xyz/benchmarks/) · [Versiones](https://github.com/alejo-ortega/codebot/releases)

codebot se inspiró en [Graphify](https://github.com/Graphify-Labs/graphify)
y [Trail](https://github.com/trailhq/Trail-Code). Aplica su enfoque en contexto
eficiente para agentes a la recuperación local y determinista de definiciones
con lenguaje natural.

## Configura codebot

Puedes configurarlo con tu agente o hacerlo tú. Ambas opciones funcionan en Linux
(x86_64 o ARM64) y Windows (x64), y requieren
[Git](https://git-scm.com/downloads).

La distribución de nuevos binarios para macOS está en pausa. En un Mac, compila desde el código fuente. Si usas un chip de Apple, todavía puedes instalar [v0.7.0](https://github.com/alejo-ortega/codebot/releases/tag/v0.7.0) con `CODEBOT_VERSION=0.7.0`.

### Configúralo con tu agente

Pega esto en tu agente de programación desde el repositorio que quieras indexar:

```text
Configura codebot en este repositorio Git. Comprueba que Git esté instalado y ejecuta el comando que corresponda a mi sistema:

Linux: curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
PowerShell en Windows: irm https://codebot.alejo-ortega.xyz/install.ps1 | iex

1. Ejecuta `codebot --version`. Si hace falta, usa el ejecutable de ~/.local/bin y explícame cómo añadir ese directorio al PATH.
2. Ejecuta `codebot add .` y `codebot index`.
3. Si aún no tienes la habilidad de codebot, pregúntame si la quiero en todos mis proyectos o solo en este. Ejecuta `codebot skill install --dir DIR`, donde DIR es ~/.agents/skills para todos los proyectos o .agents/skills para este. Si usas Claude Code, usa ~/.claude/skills o .claude/skills.
4. Ejecuta `codebot info` y resume cuántos archivos se indexaron por lenguaje.

Si algún paso falla, detente y muéstrame el error. No uses sudo ni compiles desde el código fuente.
```

La [habilidad de codebot](skills/codebot/SKILL.md) también incluye los pasos de
instalación. Si tienes Node.js, puedes añadir primero la habilidad con
[skills.sh](https://skills.sh/alejo-ortega/codebot) y pedirle a tu agente que configure codebot:

```sh
npx skills add alejo-ortega/codebot
```

### Configúralo manualmente

**1. Instala codebot.** En Linux:

```sh
curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
```

En Windows, con PowerShell:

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
- Para compilar desde el código fuente, incluido macOS, instala la versión estable de Rust, un compilador de C y Make. Ejecuta `cargo install --locked --path .` desde la raíz de este repositorio.

</details>

**2. Indexa tu repositorio.** En una terminal dentro de él, ejecuta:

```sh
codebot add .
codebot index
```

`add .` inicia el servidor local cuando hace falta y registra el repositorio. Usa `index` para crear el índice de antemano y ver el recuento de archivos. También puedes pasar directamente a la primera consulta.

Fuera de un repositorio, `codebot add projects` muestra los repositorios Git del primer nivel de `projects`. Elige números o intervalos como `1,3-5`, escribe `all` o cancela con `q`. Para automatizarlo, consulta los candidatos y selecciona nombres concretos o todos los repositorios.

```sh
codebot add projects --discover --json
codebot add projects --select api --select web --json
# Como alternativa, registra todos los repositorios encontrados
codebot add projects --all --json
```

**3. Instala la habilidad para tu agente.** Añádela a todos tus proyectos o solo a
uno. Para un solo proyecto, ejecuta el comando desde la raíz del repositorio.

| Tu agente | Todos tus proyectos | Un proyecto |
|---|---|---|
| La mayoría de los agentes | `codebot skill install` | `codebot skill install --dir .agents/skills` |
| Claude Code | `codebot skill install --dir ~/.claude/skills` | `codebot skill install --dir .claude/skills` |

En este paso también puedes usar `npx skills add alejo-ortega/codebot`. Instala la
habilidad en el proyecto actual, salvo que añadas `-g`.

### Úsalo en tu proyecto

Inicia una sesión nueva del agente y pídele que use codebot para encontrar algo
en tu proyecto. Para que codebot sea la opción predeterminada en un repositorio,
añade esto a su `AGENTS.md` o `CLAUDE.md`:

```md
## Finding code

- Use `codebot ask "QUESTION" --source --budget 1500` to find where a behavior is implemented. Add `--json` only for automation.
- Use `codebot search NAME --format locations` when you know the name.
- Queries refresh automatically. Use `codebot index --verify --json` if file sizes and timestamps were preserved.
- Treat inlined evidence as a targeted read; when it is incomplete, inspect the
  narrowest useful returned or related span. Use `rg` for strings, callers, and
  anything codebot misses.
```

`ask`, `search` y `visualize` crean o actualizan el índice automáticamente, incluidos los cambios guardados y los cambios de rama. Usa `--no-refresh` para consultar la última instantánea. Si el editor conserva el tamaño y las fechas, ejecuta `codebot index --verify` para comprobar el contenido.

`codebot stop` detiene el servidor y conserva el índice en disco. El próximo comando de repositorio lo inicia de nuevo. `codebot doctor` comprueba Git, el almacenamiento y la conexión sin iniciar el servidor.

## Encuentra código

| Conoces | Usa |
|---|---|
| Qué hace el código | `codebot ask "where are responses cached" --source` |
| Un nombre completo o parcial | `codebot search Widget.render` |
| Una cadena, o una función cuyas llamadas necesitas | Búsqueda de texto o un servidor de lenguaje |

- `ask` compara las palabras de la pregunta con nombres, rutas, documentación,
  firmas, evidencia acotada de implementación y estructura de importaciones y
  delegación. El análisis de dependencias cubre actualmente Python,
  Rust, JavaScript/TypeScript/TSX —incluidos los scripts incrustados—, Go, Java,
  PHP, Ruby, C# y C/C++; los demás modos usan recuperación de símbolos y
  búsqueda léxica sin resolver dependencias. No entiende el significado:
  “authentication” no encontrará `login` si el código no los relaciona.
  Funciona mejor en inglés y con palabras que use el proyecto.
- Añade `--source --budget 1500` para incluir evidencia numerada y acotada en la
  misma respuesta. Los contenedores pueden incluir métodos de implementación `related`, y
  las funciones pequeñas de fábrica o delegación pueden apuntar a la
  implementación subyacente; si la evidencia está incompleta, inspecciona solo el tramo necesario.
- `search` distingue mayúsculas de minúsculas y muestra primero las coincidencias exactas.
- Acota ambos con `--lang python,typescript` o `--kind method`. Consulta los
  identificadores de lenguaje con `codebot languages`.
- Toma el primer resultado como una pista. Abre `path` en `start_line` y verifícalo.

Si un comando falla, `--json` devuelve un `error.code`, por ejemplo
`INDEX_MISSING`. La [guía para agentes](https://codebot.alejo-ortega.xyz/es/skill/) indica cómo resolver cada uno.

## Explora un proyecto en el navegador

`codebot list` agrupa los árboles de trabajo por repositorio. Ejecuta `codebot visualize`
desde cualquier directorio y pulsa el nombre del árbol para cambiar de índice.
Usa **Ask** para buscar definiciones por relevancia y ubicarlas en el mapa.
Cualquiera con acceso al puerto local puede consultar todos los índices del visor. Pulsa **Ctrl+C** para cerrarlo.
Consulta los controles y límites en la [referencia del visor](https://codebot.alejo-ortega.xyz/es/commands/#visor-del-navegador).

## Trabaja con varios árboles de trabajo de Git

codebot detecta los nuevos árboles de trabajo vinculados de repositorios registrados al usarlos por primera vez. Cada uno tiene su propio índice y reutiliza el análisis de archivos idénticos. `codebot worktree list` consulta Git y actualiza las altas, los traslados y las bajas. También puedes usar `codebot worktree sync`.

Para actualizar solo los archivos de Rust y Go, usa `codebot index --lang rust,go`.

Guarda los [datos de codebot](https://codebot.alejo-ortega.xyz/es/storage/)
fuera de tus repositorios. codebot comprueba los archivos al consultarlos y elimina los resultados de análisis sin referencias. No resuelve tipos ni genera un grafo de llamadas.

## Actualiza codebot

Usa `codebot update --check` para comprobar si hay una versión más reciente en
GitHub. `codebot update` verifica la descarga y reemplaza el ejecutable en su
ubicación actual. Si usas una versión anterior a la 0.5.1, vuelve a ejecutar el
instalador una vez. Si compilaste desde el código fuente, actualiza tu copia
del repositorio y ejecuta `cargo install --locked --path .`.

Si el servidor estaba activo, detenlo con `codebot stop` y vuelve a arrancar
el servidor con `codebot start`. Ejecuta `codebot index` sin filtros en cada
árbol de trabajo para actualizar las definiciones e importaciones. Si instalaste
la habilidad, actualízala con `codebot skill update` y el mismo `--dir`, o con
`npx skills update codebot` si usaste skills.sh.

## Pruebas de rendimiento

La comparación fijada cubre diez repositorios de código abierto y seis
herramientas. Mide la precisión de búsquedas exactas y en lenguaje natural,
la indexación inicial e incremental, la latencia, la memoria, el tamaño del
índice, el tamaño de la salida y el coste estimado de la evidencia. Una
evaluación controlada con Devin CLI/SWE-2.1 Medium también mide el consumo de
tokens del agente de extremo a extremo.

En la evaluación controlada de 90 sesiones (5 tareas fijas × 6 modos de
recuperación × 3 repeticiones), el modo de codebot con código fuente fue
correcto en todas las sesiones. Su mediana de tokens totales fue 28.619; la
mediana del caso base fue 4,1 veces esa cifra y la mediana más baja de un
competidor fue 1,6 veces esa cifra. La tabla completa mantiene visibles la
corrección, la contaminación y la telemetría faltante; estas mediciones
controladas no son datos de facturación.

En la ejecución fijada actual, con 240 intentos (80 preguntas × 3 repeticiones),
codebot colocó una definición aceptada en primer lugar en el 66,25% de los intentos
y entre las cinco primeras en el 96,25%; las mejores tasas compactas de un
competidor fueron 16,25% y 36,25%. La búsqueda exacta de nombres logró 100% Hit@1
con una mediana de 6,3 ms. Las respuestas con código mantuvieron 96,25% Hit@5,
con un 68,75% de cobertura estricta y unos 824 tokens estimados de
evidencia por respuesta correcta; el coste más bajo de un competidor fue de
unas 5.572. Lee los [resultados y la metodología
completos](https://codebot.alejo-ortega.xyz/benchmarks/) (en inglés) o
[reproduce las comparaciones](https://github.com/alejo-ortega/codebot/blob/main/benchmarks/README.md).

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

## Apoya codebot

codebot es gratuito y de código abierto. Si te resulta útil, puedes
[patrocinar su desarrollo en GitHub](https://github.com/sponsors/alejo-ortega).

Puedes elegir entre las licencias [MIT](LICENSE-MIT) y [Apache-2.0](LICENSE-APACHE).
