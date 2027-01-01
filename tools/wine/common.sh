# Linux の Wine で試験を流すときの、共通の準備。unit.sh と e2e.sh が読み込む。リポジトリのルートで実行する。
#
# 要るもの: Wine 12(WINE_BIN に bin のフォルダーを渡すか、PATH に通す)、Xvfb、mingw(gcc-mingw-w64-x86-64)、clang、lld。
# 画面ごとに約 900MB の Wine の環境を target/wine に作る。画面の大きさは WINE_SCREEN で変えられる。

set -euo pipefail

gnu=x86_64-pc-windows-gnu
work=$PWD/target/wine
export PATH=${WINE_BIN:+$WINE_BIN:}$PATH
export WINEDEBUG=-all WINEDLLOVERRIDES="mscoree=;mshtml="
command -v wine >/dev/null && command -v Xvfb >/dev/null || {
  echo "wine と Xvfb が要る(CONTRIBUTING.md)" >&2
  exit 2
}
mkdir -p "$work"

displays=()
servers=()

# 残った wineserver は前の画面につながったままで、次の試験が始まらなくなる。この道具の分だけを止める。
close_screens() {
  local prefix
  for prefix in "$work"/prefix-*; do
    [[ -d $prefix ]] || continue
    WINEPREFIX=$prefix wineserver -k 2>/dev/null && WINEPREFIX=$prefix timeout 10 wineserver -w || true
  done
  [[ ${#servers[@]} -eq 0 ]] || kill "${servers[@]}" 2>/dev/null || true
}

# open_screens <数>: 仮想の画面と Wine の環境を、数の分だけ用意する。登録したホットキーやウィンドウが
# 混ざらないように、環境も画面ごとに分ける。
open_screens() {
  local i log
  close_screens
  trap close_screens EXIT
  for ((i = 0; i < $1; i++)); do
    log=$work/xvfb-$i
    rm -f "$log"
    # 空いている番号を Xvfb に選ばせて、受け取る。
    Xvfb -displayfd 3 -screen 0 "${WINE_SCREEN:-1920x1080x24}" 3>"$log" >/dev/null 2>&1 &
    servers+=($!)
    for _ in {1..50}; do [[ -s $log ]] && break; sleep 0.1; done
    displays+=("$(tr -d '\n' <"$log")")
  done
  if [[ ! -d $work/prefix-0 ]]; then
    on_screen 0 wineboot -i
    WINEPREFIX=$work/prefix-0 wineserver -w
  fi
  for ((i = 1; i < $1; i++)); do
    [[ -d $work/prefix-$i ]] || cp -a "$work/prefix-0" "$work/prefix-$i"
  done
}

# on_screen <番号> <コマンド...>: その番号の画面と環境で動かす。
on_screen() {
  local prefix=$work/prefix-$1 display=:${displays[$1]} status=0
  shift
  WINEPREFIX=$prefix DISPLAY=$display timeout "${WINE_TIMEOUT:-100}" "$@" 2>/dev/null || status=$?
  # 時間切れでは、起動した子のプロセスが残って出力をつかみ続け、受け取る側がいつまでも終わらない。
  [[ $status -ne 124 ]] || WINEPREFIX=$prefix wineserver -k || true
  return "$status"
}
