#!/usr/bin/env bash
# Windows 向けの単体試験を、Linux の Wine で流す。Linux の cargo test では動かない、画面や Win32 の分も含む。
#
#   tools/wine/unit.sh

source "$(dirname "$0")/common.sh"

cargo test --lib --no-run --locked --target $gnu 2>&1 | tee "$work/unit.log"
exe=$(sed -n 's/^ *Executable .*(\(.*\.exe\))$/\1/p' "$work/unit.log")

# 時間を縮めるために、3つの画面に分ける。同じ画面では、ウィンドウどうしが重ならないように1つずつ流す。
lanes=("ui::" "app:: hub:: platform:: render::")
rest=()
for module in ${lanes[*]}; do rest+=(--skip "$module"); done

open_screens 3
# shellcheck disable=SC2086 # 列の中のモジュールを、別々の引数にする
for i in 0 1; do on_screen $i wine "$exe" ${lanes[$i]} --test-threads=1 >"$work/unit-$i.txt" & done
on_screen 2 wine "$exe" "${rest[@]}" --test-threads=1 >"$work/unit-2.txt" &
wait $(jobs -p | grep -vxF "$(printf '%s\n' "${servers[@]}")") || true

failed=0
for log in "$work"/unit-?.txt; do
  # 途中で止まると、まとめの行が出ない。
  if grep -q '^test result: ok' "$log"; then
    grep '^test result' "$log"
  else
    echo "NG  $log"
    grep -v '\.\.\. ok' "$log" | tail -40
    failed=1
  fi
done
exit $failed
