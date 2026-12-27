#!/bin/sh
set -eu
target=${1:?expected target triple}
dir=${2:?expected binary directory}
"$dir/codebot" --version
mkdir -p target/packages
name="codebot-$target.tar.xz"
tar -cJf "target/packages/$name" README.md LICENSE-MIT LICENSE-APACHE -C "$dir" codebot
cd target/packages
sha256sum "$name" > "$name.sha256"
