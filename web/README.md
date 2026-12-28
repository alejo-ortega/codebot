# Visualizer development

Cargo embeds the three files in `web/dist` so end users only need the
Codebot binary. After editing the frontend, rebuild and include the updated
bundle with the source changes. Update `THIRD-PARTY.txt` if bundled dependencies
change. The viewer serves those notices at `/licenses`.

From the repository root with Node 26 and npm installed, run

```sh
(cd web && npm ci && npm run build)
cargo build --release --locked
```

## Browser test

The browser test expects the Vue Core v3.5.13 benchmark checkout. Use a
fresh set of XDG directories outside your repositories for isolated testing.
Start the freshly built binary and leave the preview running in one terminal.

```sh
bin="$PWD/target/release/codebot"
cd /path/to/vue-core
"$bin" start
"$bin" add .
"$bin" index
"$bin" visualize --no-open --port 4401
```

In another terminal, from this directory run

```sh
npx playwright install chromium
npm test
```

Set `CHROMIUM_PATH` to use an existing executable and `CODEBOT_URL` to
target another preview port. The test covers desktop, laptop and high-DPI
mobile viewports, writes screenshots to the OS temporary directory, then
substitutes a 50,000-file, 150,000-link synthetic snapshot. It checks
package drill-down, search, focus, filters, view switching and camera controls.

## Local measurements

One release run at 1440 × 900 on an Intel Core i5-10300H with headless
Chromium 160.0.8195.19 and software WebGL produced the following results.

| Snapshot | First view | Pan | Wheel zoom |
| --- | ---: | ---: | ---: |
| Vue Core v3.5.13, 641 files, 12,499 definitions, 1,762 links | 616 ms | 57 FPS | 37 FPS |
| Synthetic, 50,000 files across 50 groups, 150,000 links | 1,542 ms | 54 FPS | 30 FPS |

First view measures navigation through two animation frames after graph
initialization. It excludes indexing and server startup. The large graph
opens aggregated by group. Pan and zoom numbers count animation callbacks
during two-second scripted gestures. These rates fell short of the 60 FPS
goal. Searching for `renderer.ts` took 9.6–11.2 ms in the input handler
across three viewport sizes. Hardware acceleration and system load can
change these results.
