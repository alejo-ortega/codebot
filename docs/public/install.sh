#!/usr/bin/env bash
# Installs a prebuilt codebot binary from GitHub releases.
#
#   curl -fsSL https://codebot.alejo-ortega.xyz/install.sh | bash
#
# CODEBOT_VERSION      release to install, e.g. 0.3.0 (default: latest)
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
  local arch target='' need sum cmd url version dir archive installed upgrade=''
  arch=$(uname -m)
  case $(uname -s) in
    Linux)
      case $arch in
        x86_64 | amd64) target=x86_64-unknown-linux-musl ;;
        aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
      esac
      need="curl tar xz sha256sum"
      sum="sha256sum"
      ;;
    Darwin)
      # Keep previously published versions available by explicit request.
      if [[ ! ${CODEBOT_VERSION:-latest} =~ ^v?0\.([0-6]\.[0-9]+|7\.0)$ ]]; then
        fail "macOS binaries are temporarily paused. Build from source or set CODEBOT_VERSION=0.7.0 on Apple silicon."
      fi
      # A shell running under Rosetta reports x86_64 on Apple Silicon.
      if [ "$arch" = arm64 ] || [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
        target=aarch64-apple-darwin
      fi
      # The system tar reads xz archives without a separate xz command.
      need="curl tar shasum"
      sum="shasum -a 256"
      ;;
    MINGW* | MSYS* | CYGWIN*)
      fail "on Windows, run this in PowerShell: irm https://codebot.alejo-ortega.xyz/install.ps1 | iex"
      ;;
  esac
  [ -n "$target" ] || fail "no prebuilt binary for $(uname -s) $arch, build from source instead"
  for cmd in $need; do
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
  (cd "$tmp" && $sum -c "$archive.sha256" >/dev/null) ||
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
