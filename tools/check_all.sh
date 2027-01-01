#!/usr/bin/env bash
# Linux でできる検査を、まとめて並行に流す。リポジトリのルートで実行する。
#
#   tools/check_all.sh          書式、型検査、単体試験、決まりの検査、依存の脆弱性
#   tools/check_all.sh --wine   上に加えて、Windows 向けの単体試験と通し試験を Wine で流す
#
# 1つでも NG なら終了コード 1。NG の中身は最後に出す。

set -uo pipefail

logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
names=()

run() { # run <名前> <コマンド...>: 裏で動かし、出力と結果を残す
  local name=$1
  shift
  names+=("$name")
  ("$@" >"$logs/$name" 2>&1 && touch "$logs/$name.ok") &
}

msvc=x86_64-pc-windows-msvc
run fmt cargo fmt --check --all
run clippy cargo clippy --locked --all-targets -p monitoaster -p resgen -- -D warnings
run clippy-windows env CARGO_TARGET_DIR=target/check-windows \
  cargo clippy --locked --all-targets --target $msvc -p monitoaster -p e2e -- -D warnings
run test env CARGO_TARGET_DIR=target/check-test cargo test --locked
run resources env CARGO_TARGET_DIR=target/check-test cargo run -q --locked -p resgen -- --check
if command -v cargo-deny >/dev/null; then
  run dependencies cargo deny --locked --workspace check bans licenses sources
  run advisories cargo deny --locked --workspace check advisories # 脆弱性の一覧を取りに行く
else
  echo "--  cargo-deny がないので、依存の一覧、ライセンス、脆弱性を調べていない"
fi
wait

# Wine での試験は時間の決まりがあるので、ほかが終わってから流す。
if [[ ${1:-} == --wine ]]; then
  run wine-unit bash tools/wine/unit.sh
  wait
  run wine-e2e bash tools/wine/e2e.sh
  wait
fi

failed=0
for name in "${names[@]}"; do
  if [[ -e $logs/$name.ok ]]; then
    echo "OK  $name"
  else
    echo "NG  $name"
    failed=1
  fi
done
for name in "${names[@]}"; do
  [[ -e $logs/$name.ok ]] || { echo; echo "---- $name"; tail -40 "$logs/$name"; }
done
exit $failed
