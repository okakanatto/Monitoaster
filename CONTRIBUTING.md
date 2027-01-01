# 開発する人へ

Monitoaster は Rust で書いた Windows 用のアプリです。ビルドと試験のしかた、コードの見取り図、直すときの決まりをまとめました。

> Monitoaster is a small Windows app that watches a region of the screen and notifies you when it changes. It is written in Rust. Code comments and documents are in Japanese; identifiers and test names are in English. Issues in English are welcome.

## ビルドと試験

Rust は [rustup](https://rustup.rs/) で入れます。版は `rust-toolchain.toml` で決めてあり、初めてビルドするときに自動で入ります。Windows では、C++ のビルド ツール([Visual Studio Build Tools](https://visualstudio.microsoft.com/ja/visual-cpp-build-tools/))も要ります。

```bash
cargo build --release                       # target/release/Monitoaster.exe ができる
cargo test                                  # 単体試験と、安全のための決まりの検査
cargo clippy --all-targets -- -D warnings   # 型と書き方の検査。使わない決まりの API も見つける
cargo fmt
```

`cargo test` は、Windows ではウィンドウをいくつも出したり消したりします(約2分)。終わるまで、ほかのウィンドウを重ねないでください。

できた exe を実際に動かして操作する試験(通し試験)もあります。始めに、開いているウィンドウをすべて最小化し、マウスとキーボードを使って操作するので、流している間(約7分)は PC に触らないでください。結果と、画面全体の写しが `target/e2e-out` に残ります。どちらの試験も、画面の大きさは 1920×1080 以上が要ります。

```bash
cargo run -p e2e -- target/release/Monitoaster.exe target/e2e-out
```

ほかの人に渡す exe は、Git Bash で次のように作ります。`cargo build --release` だけでは、ユーザー名の入ったパスが exe に残ります。

```bash
tools/build_release.sh
tools/check_exe.sh target/release/Monitoaster.exe   # 使っている DLL と関数、残った文字列などを調べる
```

### Linux で開発する

画面を使わない部分(判定、状態、設定、エフェクトの動き、音など)は Linux でもビルドでき、`cargo test` で試せます。Windows 向けのコードも、型の検査まではできます。まとめて流すには次を使います。

```bash
tools/check_all.sh          # 書式、型の検査(Linux と Windows 向け)、単体試験。cargo-deny があれば、依存の検査も
tools/check_all.sh --wine   # 上に加えて、Windows 向けの単体試験と通し試験を Wine で流す
```

`--wine` には Ubuntu の `gcc-mingw-w64-x86-64`、`clang`、`lld`、`xvfb` と、[Wine](https://www.winehq.org/) 12 が要ります。Wine を PATH に通していないときは、`WINE_BIN` で `bin` のフォルダーを渡します。作業用のフォルダー `target/wine` に約 8GB 使います。エフェクトの表示は Wine では動かないので、Windows で確かめます。

## コードの見取り図

監視は別のスレッドで動き、結果を出来事として送ります。状態を変えるのは `app` だけです。

```text
 watch(スレッド) ── 取り込む → judge → detect ──┐
 ui(画面の操作)、render(エフェクトの終わり)、OS ──┤ event(出来事)
                                                  ▼
                                    hub → app → session(次にすることを決める)
                                           │
                          ui(画面に映す)、render(エフェクト)、audio(音)、watch(指示)
```

| 場所 | 役目 |
|---|---|
| `src/app` | 出来事を受けて、だれに何を伝えるかを決める。通知の音・エフェクト・バナーを出して止めるのは `alert.rs` |
| `src/session` | 停止中・監視中・通知した・一時停止中の移り変わり |
| `src/watch` | 監視のスレッド。画面を取り込んで `judge` に渡し、結果を送る |
| `src/judge` | 監視1回分の進行。ウィンドウが動いた・隠れたときに、休むか続けるかを決める |
| `src/detect` | 取り込んだ画像から、条件を満たしたかを判定する |
| `src/health` | 監視しているウィンドウを追い、続けられるかを見る |
| `src/occlusion.rs` | 範囲を、ほかのウィンドウが隠しているかを決める |
| `src/config` | 設定の型、設定ファイルの形、読み書き |
| `src/face`、`src/text` | 状態ごとの見た目の決め方と、画面に出すすべての文言 |
| `src/effects`、`src/synth`、`src/icon` | エフェクトの動き、音の合成、アイコンの絵 |
| `src/ui` | メインウィンドウ、バナー、範囲の選択、枠、タスクバーの右端のアイコン |
| `src/render` | エフェクトを画面に描くスレッド |
| `src/platform` | Windows の機能を呼ぶ所。`unsafe` はここだけ |
| `tools/e2e`、`tools/wine` | 通し試験と、それを Wine で流す道具 |
| `tools/resgen` | exe に埋め込むアイコンとバージョン情報を作る道具 |

`#[cfg(windows)]` の付いていないモジュールは Windows の機能に頼りません。判断はできるだけそちらに置き、単体試験を付けます。

## 直すときの決まり

- [SECURITY.md](SECURITY.md) の「守っている決まり」を破らない。`cargo clippy` と `cargo test` が見つけます。
- 外部の部品を増やさない。
- 画面に出す文言は `src/text.rs` に集める。ほかのアプリで見慣れた言い方にし、造語や仕組みの言葉を使わない。
- 動きを変えたら、その動きを確かめる試験を付ける。
- コメントは日本語で、コードを読んでも分からないこと(理由、守らないと壊れること)だけを書く。識別子と試験の名前は英語にする。
- 時間はミリ秒の整数で、位置と大きさは物理ピクセルで持つ。

## よくある直し

| したいこと | 見る所 |
|---|---|
| 変化していないのに通知される、変化したのに通知されない | `src/detect`。色の見分けは `color.rs`、止まったかどうかは `trail.rs`。同じ場面を試験に足してから直す |
| ウィンドウを動かしたとき、隠したときの動きがおかしい | `src/judge`。動いた・閉じたの見分けは `src/health`、隠れているかは `src/occlusion.rs` |
| 一時停止から戻らない、監視が終わらない | `src/session`。試験 `tests.rs` の表に、今の状態と出来事の組み合わせがある |
| 音やエフェクトが止まらない、バナーが出ない | `src/app/alert.rs` |
| 文言を変える | `src/text.rs`。画面の単体試験(`src/ui`。Linux では動かない)、通し試験(`tools/e2e/src`)、README も同じ文言を使っているので、検索して合わせる |
| 画面の並びや見た目を変える | 置き場所は `src/ui/main_window/pages/layout.rs`、部品の描き方と色は `src/ui/parts` |
| 設定の項目を足す | `src/config/mod.rs`(型と既定値)、`src/config/format`(読み書き。忘れると試験が見つける)、`src/ui/main_window`(画面)、`src/app`(変えたときの動き。`settings.rs` の `change_settings` など) |
| エフェクトを足す | `src/effects/presets/mod.rs` の先頭の説明 |
| Windows の新しい機能を使う | `src/platform` に安全な関数を作り、ほかからはそれを呼ぶ。`windows` の feature は `Cargo.toml`、新しく使う DLL は `tools/check_exe.sh` の一覧に足す |

判定やウィンドウの追い方を変えたら、操作をでたらめに組み合わせる試験を多めに流します。失敗すると番号が出て、同じ番号で何度でも再現できます。

```bash
SHUFFLES=1-500 cargo test --release --lib shuffled
```

## 脆弱性に対応する

[SECURITY.md](SECURITY.md) に書いた窓口(「Report a vulnerability」)は、リポジトリの設定の「Private vulnerability reporting」を有効にしておくと使えます。

使っている部品に脆弱性が見つかると、GitHub の Dependabot alerts が知らせます(リポジトリの設定で有効にしておきます)。ほかに、毎週の検査(`.github/workflows/audit.yml`)でも調べています。毎週の検査は、リポジトリに60日動きがないと、GitHub が止めます。止めたという知らせが来たら、「Actions」の画面で有効に戻してください。手元では次で調べられます。

```bash
cargo install cargo-deny --locked
cargo deny --locked --workspace check
```

### 部品を上げる

```bash
cargo update -p <部品の名前>
```

`windows` を大きく上げるときは、`Cargo.toml` と `tools/e2e/Cargo.toml` の版を書き換えます。直す所は、ほとんどが `src/platform` です。新しい部品が増えたら、`deny.toml` の一覧と `assets/licenses.txt` に足します。忘れると検査が止まります。

### Rust を上げる

`rust-toolchain.toml` の版を書き換えます。Rust 本体の脆弱性は上の検査では分からないので、[Rust のブログ](https://blog.rust-lang.org/)の知らせを見て上げます。知らせがなくても、半年に1回は最新にします。新しい書き方の指摘が出たら、`cargo clippy --fix` で直し、別のコミットに分けます。

### GitHub Actions を上げる

検査とリリースに使うアクションは、Dependabot が月に1回、まとめて上げるプルリクエストを作ります(`.github/dependabot.yml`)。CI が通れば取り込みます。`ubuntu-24.04` のような動かす環境の名前と、`audit.yml` に書いた cargo-deny の版は、Rust を上げるときに一緒に見直します。

### 修正版を出す

1. `Cargo.toml` の版を上げ、`cargo run -p resgen` で、exe に埋め込むバージョン情報を作り直す。
2. `.github/release-notes.md` に、変わったことを書く。
3. `main` に入れて、CI(検査と、Windows での試験)が通ることを確かめる。
4. GitHub の「Actions」→「リリース」→「Run workflow」を押す。検査と試験をもう一度通した exe が、`SHA256SUMS.txt` と、作られた場所の証明を付けて公開される。版を上げ忘れていたら、何もせずに止まる。

## 変更を送る

小さな直しは、そのままプルリクエストを送ってください。新しい機能や大きな変更は、先に Issue で相談してください。軽くて分かりやすいことを大切にしているので、機能は増やさない方を選ぶことがあります。

脆弱性は、Issue に書かずに [SECURITY.md](SECURITY.md) の方法で知らせてください。
