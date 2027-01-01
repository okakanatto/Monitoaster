#!/usr/bin/env bash
# 通し試験(tools/e2e)を、Linux の Wine で並行に流す。
#
#   tools/wine/e2e.sh              すべての台本
#   tools/wine/e2e.sh pick pause   名前を挙げた台本だけ
#
# 結果と画面の写しは target/wine/out/。DirectComposition とキャプチャ除外は Wine で動かないので、エフェクトの
# 表示は確かめられない。

source "$(dirname "$0")/common.sh"

# 1本の列は、1つの仮想画面で順に流す。長い台本が偏らないように分けてある。
lanes=("detect offscreen" "pause banner" "keyboard" "triggers window" "idle fixed"
  "disabled neighbor pick" "own-banner stand-in" "change cover partial" "seen readonly own-window stopped-image hidden-at-once" "continue closing")
# 列に入れ忘れた台本が、流れないまま通ったことにならないように、先に見比べる。effects、exclude、planted は
# Wine で確かめられない。
missing=$(comm -13 <(printf '%s\n' ${lanes[*]} effects exclude planted | sort) \
  <(sed -n 's/^    ("\([a-z-]*\)", [a-z_]*::.*/\1/p' tools/e2e/src/scripts/mod.rs | sort))
[[ -z $missing ]] || { echo "列に入っていない台本: $missing" >&2; exit 2; }
if [[ $# -gt 0 ]]; then
  lanes=("$@")
fi

mkdir -p "$work/bin"
{ bash tools/wine/build.sh && cargo build --locked --target $gnu -p e2e; } >"$work/build.log" 2>&1 ||
  { tail -30 "$work/build.log" >&2; exit 1; }
cp target/$gnu/release/Monitoaster.exe target/$gnu/debug/e2e.exe "$work/bin/"
rm -rf "$work/out"
mkdir -p "$work/out"

run_lane() { # run_lane <列の番号> <台本...>
  local i=$1 name
  shift
  cd "$work/bin"
  for name in "$@"; do
    WINE_TIMEOUT=90 on_screen "$i" wine e2e.exe Monitoaster.exe "..\\out\\$name" --no-composition "$name" |
      tr -d '\r' >"$work/out/$name.txt" || true
    # 時間切れや起動の失敗では、まとめの行が出ない。
    grep -q '^まとめ' "$work/out/$name.txt" || echo "NG 台本 $name が終わらない" >>"$work/out/$name.txt"
  done
}
open_screens "${#lanes[@]}"
pids=()
for i in "${!lanes[@]}"; do
  # shellcheck disable=SC2086 # 列の中の台本を、別々の引数にする
  run_lane "$i" ${lanes[$i]} &
  pids+=($!)
done
wait "${pids[@]}"

ok=$(cat "$work"/out/*.txt | grep -c '^OK' || true)
ng=$(cat "$work"/out/*.txt | grep -c '^NG' || true)
grep -H '^NG' "$work"/out/*.txt | sed "s#$work/out/##" || true
echo "通し試験: OK $ok 件、NG $ng 件"
[[ $ng -eq 0 && $ok -gt 0 ]]
