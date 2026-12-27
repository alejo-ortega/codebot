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
cp "$PACKAGES/${url##*/}" "$out"
if [ -n "${CORRUPT:-}" ] && [[ $out == *.xz ]]; then echo x >> "$out"; fi
STUB
chmod +x "$work/stub/curl"
PATH=$work/stub:$PATH

if CORRUPT=1 bash "$installer"; then echo "accepted a corrupt archive" >&2; exit 1; fi
[ ! -e "$bin" ]
bash "$installer"
"$bin" start
bash "$installer" # replace the binary while its server runs
"$bin" status
"$bin" stop
"$bin" start
"$bin" stop
echo "installer tests passed"
