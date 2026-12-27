#!/usr/bin/env bash
# Installs a prebuilt codebot binary from GitHub releases.
#
#   curl -fsSL https://codebot-silk.vercel.app/install.sh | bash
#
# CODEBOT_VERSION      release to install, e.g. 0.2.0 (default: latest)
# CODEBOT_INSTALL_DIR  destination directory (default: ~/.local/bin)
set -euo pipefail

releases=https://github.com/alejo-ortega/codebot/releases
tmp=
staged=

cleanup() {
  if [ -n "$tmp" ]; then rm -rf -- "$tmp"; fi
  if [ -n "$staged" ]; then rm -f -- "$staged"; fi
}

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

download() {
  curl -fsSL --proto '=https' --retry 3 -o "$2" "$1" ||
    fail "could not download $1 (see $releases for available versions)"
}

main() {
  local arch target cmd url version dir archive installed upgrade=
  [ "$(uname -s)" = Linux ] || fail "codebot supports Linux only, found $(uname -s)"
  arch=$(uname -m)
  case $arch in
    x86_64 | amd64) target=x86_64-unknown-linux-musl ;;
    aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
    *) fail "no prebuilt binary for $arch, build from source instead" ;;
  esac
  for cmd in curl tar xz sha256sum; do
    command -v "$cmd" >/dev/null || fail "$cmd is required, install it and try again"
  done

  dir=${CODEBOT_INSTALL_DIR:-${HOME:?HOME is not set}/.local/bin}
  version=${CODEBOT_VERSION:-latest}
  if [ "$version" = latest ]; then
    url=$releases/latest/download
  else
    url=$releases/download/v${version#v}
  fi

  trap cleanup EXIT
  tmp=$(mktemp -d)
  archive=codebot-$target.tar.xz
  echo "Downloading codebot ($version, $target)"
  download "$url/$archive" "$tmp/$archive"
  download "$url/$archive.sha256" "$tmp/$archive.sha256"
  (cd "$tmp" && sha256sum -c "$archive.sha256" >/dev/null) ||
    fail "checksum mismatch, nothing was installed"
  tar -xJf "$tmp/$archive" -C "$tmp" codebot

  mkdir -p -- "$dir"
  dir=$(cd -- "$dir" && pwd)
  [ ! -d "$dir/codebot" ] || fail "$dir/codebot is a directory"
  if [ -e "$dir/codebot" ]; then upgrade=1; fi
  # Stage beside the destination so the final rename is atomic, even while the
  # old binary is running.
  staged=$(mktemp "$dir/.codebot.XXXXXX")
  cp -- "$tmp/codebot" "$staged"
  chmod 755 "$staged"
  installed=$("$staged" --version) || fail "the downloaded binary does not run on this system"
  mv -f -- "$staged" "$dir/codebot"
  staged=

  echo "Installed $installed to $dir/codebot"
  command -v git >/dev/null || echo "warning: codebot needs git at runtime, please install it" >&2
  case ":$PATH:" in
    *":$dir:"*) ;;
    *)
      echo
      echo "$dir is not on your PATH. Add it to your shell configuration:"
      echo "  bash, zsh: export PATH=\"$dir:\$PATH\""
      echo "  fish:      fish_add_path \"$dir\""
      ;;
  esac
  echo
  if [ -n "$upgrade" ]; then
    echo "To finish upgrading, restart a running server and update the skill if you use it:"
    echo "  codebot stop"
    echo "  codebot start"
    echo "  codebot skill update"
  else
    echo "Next, from any Git checkout:"
    echo "  codebot start"
    echo "  codebot add ."
    echo "  codebot index"
  fi
}

main "$@"
