#!/usr/bin/env bash
# 配布する exe を作る。Windows の Git Bash で、MSVC の道具を使って動かす(GitHub Actions が使う)。
#
#   tools/build_release.sh
#
# 安全のための設定(マニフェスト、DLL の検索先の限定、CFG、CRT の静的リンク)は build.rs と .cargo/config.toml に
# あるので、`cargo build --release` だけでも入る。ここでは、依存クレートの置き場所(ビルドした人の名前を含む
# パス)が panic の位置の文字列として exe に残らないよう、短い名前に置き換える。パスは環境ごとに違うので、
# .cargo/config.toml には書けない。

set -euo pipefail

home=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}")
cargo build --release --locked \
  --config "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$home\\registry\\src=crates']"
