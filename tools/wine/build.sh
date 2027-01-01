#!/usr/bin/env bash
# Wine で試すための exe を、Linux で作る。配布する exe は tools/build_release.sh で作る。
#
#   tools/wine/build.sh
#
# 中身は同じだが、Windows 用のリンカーの設定(build.rs と .cargo/config.toml の、DLL の検索先の限定と CFG)は
# 入らない。

set -euo pipefail

gnu=x86_64-pc-windows-gnu
objects=$PWD/target/wine/objects
mkdir -p "$objects"
x86_64-w64-mingw32-windres -J res -O coff assets/Monitoaster.res -o "$objects/resources.o"
printf '1 24 "assets/Monitoaster.exe.manifest"\n' |
  x86_64-w64-mingw32-windres -O coff -o "$objects/manifest.o"
cargo rustc --release --locked --target $gnu --bin Monitoaster -- \
  "-Clink-arg=$objects/resources.o" "-Clink-arg=$objects/manifest.o"
