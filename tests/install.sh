#!/usr/bin/env bash
# Runs docs/public/install.sh against locally built packages.
set -euo pipefail
packages=$(cd "${1:?expected package directory}" && pwd)
installer=$(cd "$(dirname "$0")/.." && pwd)/docs/public/install.sh
# A short path: macOS limits Unix socket paths to 104 bytes.
work=$(mktemp -d /tmp/codebot.XXXXXX)
export HOME=$work/home PACKAGES=$packages
unset XDG_RUNTIME_DIR XDG_DATA_HOME XDG_STATE_HOME CODEBOT_VERSION CODEBOT_INSTALL_DIR
bin=$HOME/.local/bin/codebot
trap '"$bin" stop >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
mkdir -p "$work/stub" "$HOME"
cat > "$work/stub/curl" <<'STUB'
#!/usr/bin/env bash
while [ $# -gt 0 ]; do
  case $1 in
    -o) out=$2; shift ;;
    https://*) url=$1 ;;
  esac
  shift
done
if [[ $url == https://github.com/alejo-ortega/codebot/releases/latest ]]; then
  echo "https://github.com/alejo-ortega/codebot/releases/tag/v${LATEST:?}"
  exit 0
fi
if [[ -n ${LATEST:-} ]]; then
  [[ $url == */download/v"$LATEST"/* ]] || exit 1
  touch "$HOME/downloaded"
fi
cp "$PACKAGES/${url##*/}" "$out"
if [ -n "${CORRUPT:-}" ] && [[ $out == *.xz ]]; then echo x >> "$out"; fi
STUB
chmod +x "$work/stub/curl"
PATH=$work/stub:$PATH

# A default Mac install must stop before requesting a missing archive.
mkdir "$work/mac"
printf '%s\n' '#!/usr/bin/env bash' 'echo Darwin' > "$work/mac/uname"
chmod +x "$work/mac/uname"
for version in latest v0.7.2; do
  if message=$(PATH="$work/mac:$PATH" CODEBOT_VERSION="$version" bash "$installer" 2>&1); then
    echo "unexpected macOS install" >&2
    exit 1
  fi
  [[ $message == *"macOS binaries are temporarily paused"* ]]
done
[ ! -e "$bin" ]

if CORRUPT=1 bash "$installer"; then echo "accepted a corrupt archive" >&2; exit 1; fi
[ ! -e "$bin" ]
bash "$installer"
LATEST=0.0.1 "$bin" update --json | grep '"available":false'
export LATEST=99.0.0
"$bin" update --check --json | grep '"available":true'
[ ! -e "$HOME/downloaded" ]
ln "$bin" "$work/original"
if CORRUPT=1 "$bin" update; then echo "accepted a corrupt update" >&2; exit 1; fi
[[ $bin -ef $work/original ]]
CODEBOT_INSTALL_DIR="$work/other" CODEBOT_VERSION=0.0.1 "$bin" update --json | grep '"updated":true'
[[ ! $bin -ef $work/original ]]
unset LATEST
"$bin" start
bash "$installer" # replace the binary while its server runs
"$bin" status
"$bin" stop
"$bin" start
"$bin" stop
echo "installer tests passed"
