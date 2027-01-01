#!/usr/bin/env bash
# 配布する exe の検査。安全のための決まり(SECURITY.md)が、できた exe で守られているかを調べる。
#
#   tools/check_exe.sh <exe>
#
# DLL の関数を呼ぶと、exe のインポート表に名前が載る。ソースの検査(clippy.toml、tests/rules.rs)をすり抜けても、
# ここで見つかる。ただし、次の2つは見分けられないので、ソースの検査が受け持つ。
#
# - ファイルに書くこと。標準ライブラリも、同じ関数(CreateFileW など)を使う
# - 名前を文字列で渡して探した関数(GetProcAddress)。標準ライブラリも使う
#
# 1つでも NG なら、終了コード 1。

set -euo pipefail
export LC_ALL=C

# 読み込んでよい DLL(小文字。* は任意の文字)。Windows に付属するものだけで、通信用と、
# 別に配らないといけない C のランタイム(vcruntime など)は入れない。
allowed_dlls=(
  kernel32.dll ntdll.dll user32.dll gdi32.dll
  'api-ms-win-core-*.dll' bcryptprimitives.dll       # Rust の標準ライブラリ
  comctl32.dll shell32.dll dwmapi.dll                # 画面の部品、タスクバーのアイコン、ウィンドウの見た目
  shcore.dll 'api-ms-win-shcore-scaling-*.dll'       # モニターごとの拡大率
  winmm.dll wtsapi32.dll                             # 音、画面のロックの知らせ
  oleaut32.dll                                       # windows クレートのエラーの説明
  d3d11.dll dxgi.dll dcomp.dll d2d1.dll dwrite.dll   # エフェクトの描画
)

# 使ってはいけない関数(前方一致)。
banned_functions=(
  OpenProcess ReadProcessMemory WriteProcessMemory CreateRemoteThread       # ほかのプロセスに触れる
  CreateProcess ShellExecute ShellExec_ WinExec SHCreateProcess SHOpenWith  # ほかのプログラムを動かす
  SendInput keybd_event mouse_event InjectTouch InjectSynthetic BlockInput  # 入力をまねる、止める
  SetWindowsHook RegisterRawInput GetAsyncKeyState                          # ほかのアプリへの入力を読む
  OpenClipboard SetClipboardData OleSetClipboard                            # クリップボード
  RegSetValue RegSetKeyValue RegCreateKey SHSetValue WriteProfile WritePrivateProfile # レジストリ、INI
  CreateEnhMetaFile CreateMetaFile CopyEnhMetaFile CopyMetaFile             # 画面を写せるファイル
  SHAddToRecentDocs SHFileOperation SHCreateDirectory                       # エクスプローラーの操作
  OutputDebugString                                                         # ログ
)

# 使っていなければならない関数。呼ぶのをやめると、守りが1つ減る。
required_functions=(
  WerSetFlags              # 異常終了の報告に、メモリの中身(取り込んだ画面)を含めない
  SetDefaultDllDirectories # DLL を System32 からだけ探す
)

max_size=$((3 * 1024 * 1024))

exe=${1:?使い方: tools/check_exe.sh <exe>}
sysroot=$(rustc --print sysroot)
host=$(rustc -vV | sed -n 's/^host: //p')
readobj=$(echo "$sysroot/lib/rustlib/$host/bin"/llvm-readobj*) # rust-toolchain.toml の llvm-tools

failed=0
report() { # report <内容> <原因>: 原因が空なら OK
  if [[ -z $2 ]]; then
    echo "OK  $1"
  else
    echo "NG  $1"
    sed '/^$/d; s/^/      /' <<<"$2"
    failed=1
  fi
}

# ---- 使っている DLL と関数 ----

imports=$("$readobj" --coff-imports "$exe" | tr -d '\r')
dlls=$(sed -n 's/^ *Name: //p' <<<"$imports" | tr 'A-Z' 'a-z' | sort -u)
functions=$(sed -n 's/^ *Symbol: \([^ ]*\) (.*/\1/p' <<<"$imports" | sort -u)
[[ -n $dlls && -n $functions ]] || { echo "インポート表を読めない: $exe" >&2; exit 2; }

unknown=""
for dll in $dlls; do
  for pattern in "${allowed_dlls[@]}"; do
    # shellcheck disable=SC2053 # 右辺はパターン
    [[ $dll == $pattern ]] && continue 2
  done
  unknown+="$dll"$'\n'
done
report "読み込む DLL は、Windows に付属する、一覧にあるものだけ" "$unknown"

pattern="^($(IFS='|'; echo "${banned_functions[*]}"))"
report "使ってはいけない関数がない" "$(grep -E "$pattern" <<<"$functions" || true)"

missing=""
for function in "${required_functions[@]}"; do
  grep -qxF "$function" <<<"$functions" || missing+="$function を呼んでいない"$'\n'
done
report "守りのための関数を呼んでいる" "$missing"

# ---- 攻撃への備え ----

headers=$("$readobj" --file-headers --coff-load-config "$exe" | tr -d '\r')
missing=""
for flag in DYNAMIC_BASE HIGH_ENTROPY_VA NX_COMPAT GUARD_CF; do # 番地のランダム化、データの実行の禁止、CFG
  grep -q "IMAGE_DLL_CHARACTERISTICS_$flag" <<<"$headers" || missing+="$flag がない"$'\n'
done
grep -qE 'GuardCFFunctionCount: [1-9]' <<<"$headers" || missing+="CFG の、呼んでよい関数の表がない"$'\n'
grep -qE 'DependentLoadFlags: 0x800$' <<<"$headers" || missing+="DLL の検索先が System32 に限られていない"$'\n'
report "攻撃への備え(ASLR、DEP、CFG、DLL の検索先の限定)がある" "$missing"

missing=""
grep -aqE "level=[\"']asInvoker[\"']" "$exe" || missing+="asInvoker がない"$'\n'
grep -aqE "uiAccess=[\"']false[\"']" "$exe" || missing+="uiAccess=false がない"$'\n'
! grep -aqE "requireAdministrator|highestAvailable" "$exe" || missing+="管理者の権限を求めている"$'\n'
report "管理者の権限を求めない(マニフェスト)" "$missing"

# ---- 大きさと、残ってはいけない文字 ----

size=$(wc -c <"$exe")
report "大きさが 3MiB 以下($((size)) バイト)" "$([[ $size -le $max_size ]] || echo "上限は $max_size バイト")"

# 読める文字の並びごとに、1行にして探す。機械語の中の、たまたま同じ形のバイトをつなげない。UTF-16 の文字列も、NUL を
# 抜いた形で探す。
leaks='([A-Za-z]:[\\/]+Users[\\/]|/home/|/root/|[\\/]\.cargo[\\/]|runneradmin|[\\/][^\\/]+\.pdb)[ -~]{0,80}'
found=$({ cat "$exe"; tr -d '\000' <"$exe"; } | tr -c '[:print:]' '\n' | grep -oiE "$leaks" | sort -u || true)
report "ビルドした環境のパスが残っていない" "$found"

exit $failed
