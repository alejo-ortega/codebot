#!/bin/sh
set -eu
target=${1:?expected target triple}
dir=${2:?expected binary directory}
out=target/packages
run_check=${3:-yes}
if [ "$run_check" != false ]; then
  "$dir/codebot" --version
fi
mkdir -p "$out"
case $target in
  *windows*)
    name=codebot-$target.zip
    root=$PWD
    7z a -bso0 "$out/$name" README.md README.es.md README.zh.md LICENSE-MIT LICENSE-APACHE
    (cd "$dir" && 7z a -bso0 "$root/$out/$name" codebot.exe)
    ;;
  *)
    name=codebot-$target.tar.xz
    # Keep macOS metadata files out of the archive.
    COPYFILE_DISABLE=1 tar -cJf "$out/$name" README.md README.es.md README.zh.md LICENSE-MIT LICENSE-APACHE -C "$dir" codebot
    ;;
esac
cd "$out"
if command -v sha256sum >/dev/null; then
  sha256sum "$name" > "$name.sha256"
else
  shasum -a 256 "$name" > "$name.sha256"
fi
