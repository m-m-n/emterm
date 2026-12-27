# eMterm

Linux/Windows向けのネイティブターミナルエミュレータ。ターミナル本体は winit + wgpu + swash でネイティブ描画します。Markdownビューア・HTMLビューア・設定パネルは wry（WebKitGTK / WebView2）の子ウィンドウで表示し、JSON/YAMLビューアと画像ビューアはターミナル本体と同じ winit + wgpu によるネイティブウィンドウです。

## 機能

- **コアターミナル**
  - ANSI/VT100/VT220/xterm 制御シーケンス完全対応
  - 独立したPTYセッションを持つマルチタブターミナル（各タブが独立したターミナルグリッドサイズを保持）
  - デバイスクエリ応答（DA1/DA2/DSR/XTWINOPS）はクエリを発行したアプリケーション（`tmux`など）にそのまま渡され、可視テキストとして描画されない
  - グローバルシェル設定で新規タブを開くショートカット（`Ctrl+Shift+G`、プロファイルセレクタをバイパス）
  - 新規タブチューザーに稼働中のtmuxセッションを一覧表示（Linux/Unix）。行を選ぶとそのセッションにアタッチした新規タブを開く
  - 新規タブチューザーの「グローバル設定」行とデフォルトプロファイル行の横にキーボードショートカットを表示
  - `term_core` Rustクレートによるパーサ・グリッド・Unicode 幅
  - リサイズ時の全バッファリフローに対応したリングバッファ（UnifiedBuffer）
  - SlimCellスクロールバック圧縮: StyleTable/CharTable重複排除によるセルあたり76%のメモリ削減（34B→8B）
  - winit イベントループ駆動の wgpu レンダーパイプライン（ダーティ行追跡付き）
  - BCE（背景色消去）対応
  - 拡張OSC対応: カラーパレット設定・照会（応答付き）とリセット（OSC 4/10/11/12、104/110/111/112）、デスクトップ通知/プログレス（OSC 9）、マウスカーソル形状（OSC 22）、iTerm2互換 OSC 1337 File / SetUserVar
  - Synchronized Output（DECプライベートモード2026）と DECRPM による対応検出
  - スクロール領域のスクロールバック: DECSTBMによる非全画面スクロール領域から外れた行を破棄せずスクロールバックに保持（Ghosttyと同一挙動、設定で切替可能・デフォルトON）
  - COLRv1ベクター絵文字レンダリング（skrifa + tiny-skia）: 端数DPIでのカラー絵文字のシャープ化、従来のCBDTビットマップフォントより約5MB小さいバンドルフォント

- **リッチコンテンツ表示**
  - 独自OSC 777拡張によるインラインMarkdown描画（CommonMark、GFM、シンタックスハイライト、Mermaidダイアグラム）
  - 大容量ドキュメント対応: ファイルサイズ制限なし、チャンク受信毎にセッションタイムアウトリセット
  - Markdown フロントマター: 先頭のYAML/TOML/JSONフロントマターを検出して本文から分離し、折りたたみ可能なメタデータブロック（展開可能なツリー表示）として表示。パース失敗時はエラー表示と生テキストを表示
  - アウトラインパネル（目次）・ズーム・Space/Shift+Spaceスクロール対応のフルスクリーンMarkdownビューアー
  - Markdownビューアーリンクナビゲーション: `.md`リンクをクリックして関連ファイルを閲覧、インライン画像の遅延読み込み（SSH越しでも動作）
  - Markdownドキュメント内のMermaidダイアグラム描画（フローチャート、シーケンス図など）とチャート/コード/拡大表示（Spreadボタンでズーム・パン可能なフルスクリーンポップアップ）/コピートグルツールバー
  - インライン画像表示（Kitty Graphics ProtocolおよびSIXEL対応）
  - Kittyプロトコル互換性: kitten icat、ratatui-image、treemdなど外部ツールと連携
  - フルスクリーン画像ビューアー（ピクセルパーフェクト・フィット表示、パン操作、ホイールスクロール、Space/Shift+Spaceスクロール）
  - HTMLビューアー: `emterm html <file>` でローカルHTMLファイルを子WebViewウィンドウにそのまま表示（JSは実行、ネットワークアクセスは遮断、basedir配下のローカルリソースのみ読み込み、外部リンクはシステムブラウザで開く）
  - JSON/YAMLビューアー: `emterm json <file>` / `emterm yaml <file>` でネイティブのフルスクリーンウィンドウに構造化データを表示。アウトライン表示（ツリー+詳細ペイン、デフォルト）とRAW表示を切替可能、シンタックスハイライトとJSON整形トグル付き
  - ビューアーはターミナルコンテンツ領域内に描画（ビューアー表示中もタブバーにアクセス可能）
  - CLIコマンド: `emterm markdown` / `emterm html` / `emterm json` / `emterm yaml` / `emterm image`（SSH越しでも動作、CLIのみビルド対応）
  - OSC 777ファイルダウンロード: ストリーミングI/Oによるファイルサイズ無制限のダウンロード、転送開始時に保存ダイアログを表示

- **ターミナルマルチプレクサ**
  - `emterm mux` でネイティブマルチプレクサデーモンを起動（GUIが生のPTYバイトを受信、二重パースなし）
  - デタッチ（`prefix+Ctrl+D`）／リアタッチ（`emterm mux attach`）と画面状態の完全な復元
  - セッションあたり複数ウィンドウ（全ウィンドウ同時ストリーミングによる瞬時切り替え）
  - 縦タブサイドバー（egui ネイティブ描画）: ウィンドウ番号・名前・アクティブマークを一覧表示。デフォルトは右端オーバーレイ（アイドル時は不透明度35%に減光、ホバー中またはウィンドウ切替直後は明るく表示）で、キーバインド（`Ctrl+Z Ctrl+W`）でトグル可能。設定で常に不透明な右端固定パネルにも切替可能。アタッチ中はトップタブバーに `mux: <ウィンドウ名>` の単一タブのみ表示
  - ウィンドウ切り替え時にペインごとのスクロール位置とスクロールバック履歴を保持（デタッチ→リアタッチ不要）
  - ウィンドウ管理: `prefix+Ctrl+C`（新規）、`prefix+Ctrl+N`/`prefix+Ctrl+P`（切替）、`prefix+Ctrl+R`（リネーム）、`prefix+Ctrl+T`（移動/並び替え、`[N]`位置バッジ表示）
  - tmux.conf インポート: プレフィックスキー、キーバインド、マウス
  - インバンドAPCプロトコル: PTYストリーム経由でmux制御メッセージを送受信（SSH透過、追加ソケット転送不要）
  - `emterm mux new-window [-n 名前] [-c コマンド]`: CLIからウィンドウを作成し初期コマンドを実行
  - `emterm mux send-keys [-t ウィンドウ]`: 標準入力のデータをmuxウィンドウにキー入力として送信
  - `emterm mux script`: デーモン起動のみ（アタッチなし）、スクリプトによるワークスペース初期化に使用
  - `emterm mux kill`: IPC経由でデーモンと全PTYセッションをgracefulに終了
  - エージェント状態: 各ペインがOSC 777または`emterm agent-status`でAIエージェントの状態（idle/working/blocked/done）を報告。絵文字バッジ（working ⚡、idle 💤、blocked ❓/❔、done ✅/💤）としてタブ/ウィンドウバッジとOS通知に反映。明示的なdone/clear報告がないままシェルがプロンプトに戻った場合（Ctrl+Cなど）はバッジが自動的にクリアされる
  - Program Status Protocol（OSC 7501）: draft 0.3 対応エージェントを、eMterm専用のフックなしで同じバッジと通知に反映。新しい`error`状態に対応し、ステータスバーのテンプレート変数`{agent_status}`でアクティブタブの状態を表示
  - 設定 > エージェントカテゴリの通知トグル: ターン終了（done）・質問待ち（blocked）・可視ペイン通知（フォーカス中ウィンドウのアクティブタブでも通知）を個別にON/OFF可能（デフォルトすべてON）
  - `next-agent-window`（デフォルト`prefix+Ctrl+A`）: エージェント状態が報告されているウィンドウのみを順に切り替え
  - エージェント向けAPI: `emterm mux read` / `emterm mux send` / `emterm mux wait` で他のペインの読み取り・書き込み・状態待機が可能
  - OSCタイトル伝播: デーモンがシェルのOSC 0/2シーケンスからウィンドウ名を更新（GUI未接続中も有効）
  - デタッチ中のシェル終了を正しくreap; 最後のセッションが空になるとデーモンが自動終了
  - メインバッファスナップショット修正: スクロールバックリングが未ラップのメインバッファペインではデーモンvt100スクリーンダンプを省略し、スクロールバックバイトを直接リプレイ（`apt install`などの実行後にスナップショット復元でプログレスバー表示が崩れる問題を解消）。リングがラップ済みの場合はスクロールバックリプレイの後にデーモン自身のスクリーンダンプを追加し、`top`のカラムヘッダーなど一度しか書かれない行がタブ切り替え・再アタッチ・可視化復帰後も残る
  - リサイズを挟んだ出力もウィンドウ/タブ切り替え後に正しく復元: デーモンがスクロールバックにペインのリサイズマーカーを記録し、各セグメントを記録時の端末サイズでリプレイ
  - ウィンドウ切り替え・再接続・可視化復帰・デーモンのアップグレード後も、オルタネートスクリーンのアプリのOSC 8リンクと入力モード（マウスレポート、アプリケーションカーソル/キーパッド、bracketed paste）を復元
  - 大量のスクロールバックを持つペインへの切り替えも数十ミリ秒で完了
  - 一方のペインが大量出力中でも、ウィンドウ切り替えや他ペインへの入力は応答性を維持
  - クリーンな再接続: スクロールバックに残るデバイスクエリの応答シーケンス（DA1/DSR/XTWINOPS/DECRPM）はリプレイ前に除去され、デタッチ→アタッチ後にシェルプロンプトへ余分なクエリ文字列が入力されない
  - タブ切り替え・再接続・可視化復帰での二重適用を解消: スナップショットに含まれた出力は再転送されず、重なったチャンク内の端末問い合わせとビューア起動は1回だけ再送されるため、画面と問い合わせへの応答は重なりが無い場合と一致
  - muxブリッジが最後の有効なスクロールバック容量の報告を保持し、アップグレードに伴う再接続後に再送
  - `emterm mux upgrade`: 実行中のデーモンを`execve`でその場で入れ替え（Unixのみ）、更新中も全ペインのシェル（Claude Codeなどオルタネートスクリーンのアプリを含む）を継続動作。`emterm mux attach` / `emterm mux` は互換性のない（バージョン不一致の）デーモンを検出すると、まずホットアップグレードを試み、対応していない場合のみ完全な再起動にフォールバック。デーモンはアタッチ時・mux起動時にもバイナリ更新を自動検出し、`emterm mux upgrade`を手動実行しなくても自己アップグレードする
  - Windows対応: Named Pipe IPCとプロセスデタッチ（ターミナル終了後もデーモン継続）
  - CLIのみビルドにも同梱: GUI依存なしで `emterm mux --daemon` がヘッドレスなSSHホスト上で動作

- **ステータスバー**
  - ウィンドウ下部に表示する設定可能なステータスバー（デフォルトOFF、設定から有効化）
  - テンプレート変数: `{time}`、`{cwd}`、`{git_branch}`、`{cmd:name}`（変数ごとのリフレッシュレート設定可能）
  - gitブランチカラー: クリーン（緑）、ダーティ（黄色）
  - OSC 777 statusbarプロトコルによる外部コンテンツ注入（set/clear/show/hide）
  - カスタムコマンド: ユーザー定義の実行ファイルを設定したインターバルで実行

- **入力・IME**
  - 高スループットなキー入力（winit `WindowEvent::KeyboardInput` を直接処理、JSONシリアライズ不要）
  - winit `WindowEvent::Ime` によるネイティブIME（X11 / Wayland / Windows）
  - Windows IME入力（CorvusSKKなどのサードパーティIMEを含む）でアプリがフリーズしなくなった
  - TUIアプリ使用時のIME位置自動調整（カーソル非表示時は左下に配置）
  - IMEと共存するキャプチャフェーズのクリップボードショートカット（Ctrl+Shift+C/V）
  - ミドルクリックペースト（Windowsは設定で切替可能、Linuxはネイティブ挙動に固定）
  - Linux X11/Wayland PRIMARYセレクション: テキスト選択で自動的にPRIMARYへコピーし、ミドルクリックはPRIMARYから貼り付け（空の場合はCLIPBOARDにフォールバック）。PRIMARYとCLIPBOARDは独立しているため`Ctrl+C`の内容が選択操作で失われない。Linuxでは「選択時にコピー」「ミドルクリックペースト」の設定項目はPRIMARYがネイティブに処理するため非表示（`settings.json`の値も無視される）
  - Shift+Enter動作設定: そのまま送信 / Alt+Enterとして送信（デフォルト） / LFとして送信、AIインターフェースでのマルチライン入力に対応
  - 単語・行選択ドラッグ: ダブルクリック（単語）またはトリプルクリック（行）の後にドラッグしても、最初にクリックした単語/行がドラッグ中ずっと選択に含まれ続ける。ドラッグ中にホイール操作や別ボタンの押下が挟まっても、またボタンを押したままフォーカスを失っても、ドラッグは継続する
  - Enter送信時またはコピー時にマウス選択がクリアされ、TUIの行書き換え（Claude Codeなど）による選択ハイライトの残留を防ぐ
  - 包括的な特殊キーマッピング（Ctrl+記号、修飾キー付き矢印キー・ファンクションキー、Shift+Tab）
  - Alternate Scroll モード（DECSET 1007）: オルタネートスクリーンのアプリではマウスホイールを矢印キーとして送信（デフォルトON、設定で切替可能）
  - DEC プライベートモード 1000/1002/1003 のマウスレポート（X10 / SGR(1006) エンコーディング）: vim・tmux・htop・Claude Code などの TUI/フルスクリーンアプリがクリック・ドラッグ・ホイール操作を受け取れる。Shift を押すとテキスト選択・リンクオープン・ミドルクリックペースト・スクロールバック/Alternate Scroll といったeMtermのローカル動作を強制できる。タブバー・ステータスバー・スクロールバー・muxサイドバー・ウィンドウ端などeMterm自身のUIは常にローカル動作を維持する

- **ナビゲーション**
  - OSC 133 セマンティックプロンプトジャンプ（Ctrl+上/下）
  - マッチハイライト付きインクリメンタルテキスト検索（Ctrl+F）
  - コマンド出力の折りたたみ（展開/折りたたみ）
  - スクロール固定: スクロールバック閲覧中は新しい出力で表示が流れない。キー入力で自動的に最新表示（live tail）へ復帰
  - ファイルパスのCtrl+クリックでエディタ起動（ホバー時のみ下線表示）
  - URLのCtrl+クリックでブラウザ起動（ホバー時のみ下線表示）
  - ターミナル領域・タブ・タブバーへの右クリックコンテキストメニュー
  - OSC 8ハイパーリンク: Ctrl+ホバーでリンクセルに下線表示、Ctrl+クリックで開く。正規表現によるURL検出と異なりオルタネートスクリーン内でもクリック可能

- **設定・外観**
  - アイコン付き折りたたみナビゲーションレール搭載の7カテゴリ設定パネル
  - ダーク・ライト・システムテーマと5種のアクセントカラープリセット（パープル・ブルー・グリーン・オレンジ・ピンク）
  - ターミナルカラースキーム: 内蔵プリセット＋ユーザーカスタムパレット（横並びレイアウト）
  - ANSIボールド時の輝度アップ（ボールド+標準色(0-7)が明るいバリアント(8-15)に自動切替、設定可能）
  - フォント設定（プライマリ・CJK/セカンダリ・カラー/モノクロ絵文字を個別指定）とシステムフォントピッカー（クリアボタン付き）
  - 4段階のフォント解決順序: 設定パス > ユーザーフォントディレクトリ（ファイル配置による差し替え） > システムフォント > バンドルフォント
  - 設定パネル用UIフォント設定
  - 設定・Markdown・JSON/YAMLビューアーウィンドウは最大化状態で起動。全ウィンドウが1つのドックアイコンにグループ化（`WM_CLASS` / `app_id` = `emterm`）
  - ターミナルプロファイル: シェル・引数・環境変数・作業ディレクトリを持つ名前付きシェル設定
  - SSH接続管理: sshコマンド自動検出、~/.ssh/configからのインポート、接続エントリのCRUD
  - SFTPファイルアップロード: SSHタブへのドラッグ&ドロップでファイル転送（非SSHタブはファイルパスをペースト）（Linux Waylandでは現在利用不可 — [既知の問題](#既知の問題)参照）
  - WSLディストリビューション検出・インポート・プロファイル統合（Windowsのみ）
  - カーソル形状、スクロールバー、透明度、行高、スクロールバック行数、シェルなど各種設定
  - 全キーボードショートカット設定可能
  - モーダルダイアログ（ネイティブ・WebView共通）はMaterial Design 3ベースの単一デザインシステムに統一され、レイアウト・キーボード操作・配色ルールが一貫

- **通知**
  - バックグラウンドタブで新しい出力やプロセスイベントがあると、タブにアクティビティドットを表示
  - ウィンドウが非フォーカス時のOSデスクトップ通知（設定で切替可能）
  - 高頻度出力時の通知スロットリングによるスパム防止
  - 通知のタイトル・本文はマークアップ対応の通知サーバーに送る前にエスケープされ、ログファイルにも書き出されない
  - 通知の送出は専用のバックグラウンドスレッドで行われるため、OS通知デーモンが遅い・ハングしていてもタイプ入力のレイテンシに影響しない。キュー（容量8）が満杯になると以降の通知はドロップされる
  - `apt`/`dpkg`等のパッケージ更新でバイナリが差し替わった際、実行中のバイナリと一致しなくなったことを検知して再起動を促すトースト表示（Linuxのみ）
  - Windows: `.exe` に埋め込まれたアプリケーションアイコンを全ウィンドウに表示。シェルの自然終了（`exit`、Ctrl+D）で確実にタブが閉じる

- **国際化**
  - 日本語・英語UI（OSロケールから自動検出）
  - Unicode 17.0 / Emoji 17.0 の文字幅対応
  - TUIアプリ互換のEAW=A（曖昧幅）文字レンダリング
  - Extended_Pictographic文字のテキスト表示形式の強制適用

- **CLI引数の扱い**
  - `emterm --version` はバージョンを表示して終了、`emterm --help`/`-h` は使用方法を表示（GUI版・CLI単体版とも対応）
  - 未知のトップレベルフラグは無視されず、stderrに使用方法エラーを出力して終了コード2で終了

- **[Claude Codeプラグイン](plugins/emterm/README.md)**
  - インストール可能なClaude Codeプラグイン（Linux）。フックを通じてClaude Codeのライフサイクル状態（working/blocked/done）をeMtermのエージェント状態機構に報告
  - eMtermの表示コマンド（`display-markdown`、`display-json`、`display-yaml`、`display-image`）とmuxコマンド（`mux-read`、`mux-send`、`mux-wait`）をClaude Codeスキルとして公開
  - インストール手順とフック仕様: [plugins/emterm/README.md](plugins/emterm/README.md)

## 必要条件

- [Rust](https://rustup.rs/) 1.85以上
- [Bun](https://bun.sh/) 1.0以上（子WebView用 TypeScript バンドルのビルドに使用）

### Linux (Ubuntu/Debian)

```bash
sudo apt update
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libglib2.0-dev \
                 libasound2-dev librsvg2-dev librsvg2-bin build-essential dpkg
```

子WebView（Markdownビューア・設定パネル・データビューア）が wry 経由で `libwebkit2gtk-4.1-dev` / `libgtk-3-dev` を必要とします。`libasound2-dev` はベル音用、`librsvg2-bin` の `rsvg-convert` はアイコン生成に使用します。

### Windows

[Microsoft Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) をインストールしてください。WebView2 ランタイムは Windows 10/11 標準で組み込まれており別途インストール不要です。

## インストール

```bash
# リポジトリをクローン
git clone https://github.com/m-m-n/emterm.git
cd emterm

# JS 依存と Rust ツールチェイン（クロスビルド用）をインストール
bun install
make setup   # rustup target add x86_64-pc-windows-msvc + cargo install cargo-xwin
```

## 開発

```bash
make dev   # bun run build:viewer + build:settings → cargo run
```

## ビルド

```bash
make build   # Linux GUI リリース（src-tauri/target-host/release/emterm）
make dpkg    # build/emterm_<ver>_<arch>.deb（GUI、libwebkit2gtk-4.1-0 に依存）
```

### CLI単体ビルド

GUI 不要の軽量バイナリです。SSH 越しに `emterm markdown` / `emterm image` / `emterm json` / `emterm yaml` を実行すると、ローカル側 eMterm が制御シーケンスを受け取ってリッチ表示します。

```bash
make cli-build   # cargo build --release --no-default-features
make cli-dpkg    # build/emterm-cli_<ver>_<arch>.deb（libc6 にのみ依存）
```

`gui` feature フラグがデフォルトで有効です。`--no-default-features` を指定すると winit / wgpu / wry / swash などのGUI依存をすべて除外し、CLI サブコマンドのみのバイナリを生成します。

### Windowsクロスコンパイル（Linuxから）

[cargo-xwin](https://github.com/rust-cross/cargo-xwin) を使用してLinuxからWindows向けにクロスコンパイルします：

```bash
make win-build
```

`cargo xwin build --release --target x86_64-pc-windows-msvc` を実行し、`src-tauri/target-win/x86_64-pc-windows-msvc/release/emterm.exe` を生成します。wry 0.53 が WebView2 ローダーを exe に埋め込み、WebView2 ランタイム本体は Windows 10/11 の Edge ランタイムが提供するため、配布に追加 DLL は不要です。

**前提条件:**

```bash
# cargo-xwinのインストール
cargo install cargo-xwin

# システム依存パッケージのインストール (Ubuntu/Debian)
sudo apt install clang lld llvm librsvg2-bin
```

- `clang`, `lld` — C/C++クロスコンパイラおよびリンカー（`clang-cl`, `lld-link`）
- `llvm` — リソースコンパイラ（`llvm-rc`）
- `librsvg2-bin` — SVGからPNGへのアイコン変換（`rsvg-convert`）

## CLIコマンド

eMtermは制御シーケンスを出力するためのCLIコマンドを提供します：

```bash
# ターミナルでMarkdownを表示
emterm markdown <file.md>

# ターミナルで画像を表示
emterm image <image.png>
```

## 既知の問題

### Linux Waylandでファイルのドラッグ&ドロップが動作しない

LinuxではeMtermはデフォルトでWaylandネイティブクライアントとして動作します。同梱のwinit（`0.31.0-beta.2`）にはWayland向けのドラッグ&ドロップ実装がまだ含まれていないため、Wayland上ではターミナルウィンドウへのファイルドロップ（SFTPアップロード / パスのペースト）が反応しません。実装はwinitのmasterブランチには取り込み済みで、次のリリース公開後にwinitを更新することで解消される見込みです。

回避策: ドラッグ&ドロップが必要な場合はX11バックエンドで起動してください：

```bash
EMTERM_BACKEND=x11 emterm
```

## tmux利用時の注意事項

### tmux内でのCLIコマンド

tmux内では、CLIコマンド（`emterm markdown`、`emterm image`）が制御シーケンスを自動的にDCSパススルーでラップします。tmux設定で`allow-passthrough`を有効にしてください：

```bash
set -g allow-passthrough on
```

### tmux内でのSFTPアップロード先ディレクトリ

SSHタブへのドラッグ&ドロップによるファイルアップロード時、eMtermは[OSC 7](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h3-Operating-System-Commands)（作業ディレクトリ通知）を使用してリモートのアップロード先を決定します。しかし、tmuxは内部ペインのOSC 7をインターセプトし、外側のターミナルに転送しません。そのため、アップロード先が常にホームディレクトリになります。

tmux内で正しい作業ディレクトリを取得するには、リモートサーバーのシェル設定に以下を追加してください：

**bash** (`~/.bashrc`):
```bash
if [ -n "$TMUX" ]; then
  _osc7_dcs() {
    printf '\ePtmux;\e\e]7;%s\e\e\\\e\\' "$PWD"
  }
  PROMPT_COMMAND="_osc7_dcs${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi
```

**zsh** (`~/.zshrc`):
```zsh
if [[ -n "$TMUX" ]]; then
  _osc7_dcs() {
    printf '\ePtmux;\e\e]7;%s\e\e\\\e\\' "$PWD"
  }
  precmd_functions+=(_osc7_dcs)
fi
```

OSC 7をDCSパススルーでラップすることで、tmuxがeMtermに転送するようになります。

### tmux内でのOSCシーケンス

tmux 3.4以降はOSC 8（ハイパーリンク）、OSC 52（クリップボード）などの標準OSCシーケンスをネイティブサポートしています。これらの機能を有効にするには、`hyperlinks`ターミナルフィーチャーを追加してください：

```bash
set -ga terminal-features ",xterm-256color:hyperlinks"
```

> **注意:** `terminal-features`はクライアント接続時に評価されます。設定変更後はデタッチ（`Ctrl+b d`）して再アタッチ（`tmux attach`）する必要があります。`tmux display -p '#{client_termfeatures}'`で確認でき、`hyperlinks`が含まれていれば有効です。

eMterm独自の拡張（OSC 777のMarkdown/ダウンロード、OSC 1337のiTerm2画像）については、上記の`allow-passthrough`設定を使用してください。`emterm markdown`と`emterm image`コマンドはDCSラップを自動的に行います。

#### tmux内でのOSC 133セマンティックプロンプト

tmux 3.4以降はOSC 133マーカーを内部で消費し（tmux自身の`next-prompt`/`previous-prompt`に使用）、外側のターミナルには転送しません。そのため、tmux内ではeMtermのCtrl+上/下プロンプトジャンプやコマンド出力の折りたたみがデフォルトでは動作しません。

DCSパススルーでOSC 133マーカーをeMtermに転送するには、シェル設定に以下を追加してください。シェルが通常発行するOSC 133はそのまま動作し、tmux自身のプロンプトナビゲーションにも影響しません。

**bash** (`~/.bashrc`):
```bash
if [ -n "$TMUX" ]; then
  _emterm_osc133() { printf '\ePtmux;\e\e]133;%s\e\e\\\e\\' "$1"; }
  _emterm_first=1
  _emterm_precmd() {
    local ec=$?
    if [ -z "$_emterm_first" ]; then
      _emterm_osc133 "D;$ec"
    fi
    _emterm_first=
    _emterm_osc133 "A"
  }
  PROMPT_COMMAND="_emterm_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  _emterm_b=$'\ePtmux;\e\e]133;B\e\e\\\e\\'
  PS1="${PS1}\[${_emterm_b}\]"
  _emterm_c=$'\ePtmux;\e\e]133;C\e\e\\\e\\'
  PS0="${PS0}${_emterm_c}"
fi
```

**zsh** (`~/.zshrc`):
```zsh
if [[ -n "$TMUX" ]]; then
  _emterm_osc133() { printf '\ePtmux;\e\e]133;%s\e\e\\\e\\' "$1" }
  _emterm_first=1
  _emterm_precmd() {
    local ec=$?
    if [[ -z "$_emterm_first" ]]; then
      _emterm_osc133 "D;$ec"
    fi
    _emterm_first=
    _emterm_osc133 "A"
  }
  _emterm_preexec() { _emterm_osc133 "C" }
  precmd_functions+=(_emterm_precmd)
  preexec_functions+=(_emterm_preexec)
  PS1="${PS1}%{$(printf '\ePtmux;\e\e]133;B\e\e\\\\\e\\\\')%}"
fi
```

tmux設定で`allow-passthrough on`が必要です。

## OSCシーケンス対応状況

eMtermがサポートするOSC（Operating System Command）シーケンス一覧：

| OSC | 名称 | 説明 |
|-----|------|------|
| 0 | SetTitleAndIcon | ウィンドウタイトルとアイコン名を設定 |
| 1 | SetIconName | アイコン名を設定 |
| 2 | SetTitle | ウィンドウタイトルを設定 |
| 4 | SetColorPalette | カラーパレットの照会/設定 |
| 7 | SetWorkingDirectory | 作業ディレクトリを設定（SFTPアップロード先の決定に使用） |
| 8 | Hyperlink | クリック可能なハイパーリンク（`Ctrl+クリック`で開く） |
| 9 | Notification / Progress | デスクトップ通知とプログレスインジケーター（ConEmu互換） |
| 10 | SetForegroundColor | デフォルト前景色の照会/設定 |
| 11 | SetBackgroundColor | デフォルト背景色の照会/設定 |
| 12 | SetCursorColor | カーソル色の照会/設定 |
| 22 | CursorShape | カーソル形状スタックのpush/pop |
| 52 | Clipboard | システムクリップボードへの書き込み・クリア（ターゲットでCLIPBOARD/PRIMARYを選択）。読み取り照会には応答しない |
| 104 | ResetColorPalette | カラーパレットをデフォルトにリセット |
| 110 | ResetForegroundColor | デフォルト前景色をリセット |
| 111 | ResetBackgroundColor | デフォルト背景色をリセット |
| 112 | ResetCursorColor | カーソル色をリセット |
| 133 | SemanticPrompt | プロンプト/コマンド/出力のゾーンマーカー（Ctrl+上/下ジャンプ、出力折りたたみに使用） |
| 777 | eMterm拡張 | インラインMarkdown描画、ファイルダウンロード、出力折りたたみ、ステータスバー制御 |
| 1337 | iTerm2プロトコル | インライン画像表示、ユーザー変数 |
| 7501 | Program Status | エージェント状態の報告（idle/working/blocked/done/error/clear）。タブのバッジ、通知、ステータスバーに表示 |

## プロジェクト構成

```
emterm/
├── src-tauri/                  # emterm Rust クレート
│   ├── src/                    # Rust ソース
│   │   ├── main.rs             # entry: CLI / --viewer / --settings / terminal
│   │   ├── lib.rs              # モジュール宣言（GUI は #[cfg(feature = "gui")]）
│   │   ├── cli/                # markdown / json / yaml / image サブコマンド
│   │   ├── settings_core.rs    # CLI 共有（Language enum + settings_path）
│   │   ├── settings.rs         # GUI 設定ランタイム
│   │   └── ...                 # render/, ui/, tabs/, mux/, viewer/, window_host.rs ...
│   ├── viewer/web/             # Markdown / image / data ビューア TS エントリ
│   ├── settings/web/           # 設定パネル TS エントリ
│   ├── web-shared/             # 子WebView 間で共有する TS モジュール
│   ├── assets/fonts/           # 同梱 Noto フォント
│   ├── build.rs                # gui 有効時に viewer/dist + settings/dist を埋め込み
│   ├── Cargo.toml              # features: default=["gui"]、--no-default-features = CLI のみ
│   └── tests/                  # cli_subcommands.rs（統合テスト）
├── crates/
│   ├── app_settings/           # settings.json スキーマ（serde）
│   ├── term_core/              # ANSI パーサ + グリッド + Unicode 幅
│   ├── term_images/            # Kitty / SIXEL デコーダ
│   └── mux_ipc/                # mux プロトコル型定義
├── scripts/
│   ├── build-dpkg.sh           # deb パッケージャ（GUI / EMTERM_CLI_ONLY=1）
│   ├── generate-icons.sh       # SVG → PNG アイコン生成
│   └── measure-hidden-rss.sh   # RSS サンプラ
├── package.json                # bun: build:viewer / build:settings / test / typecheck
└── Makefile                    # make dev / build / cli-build / win-build / dpkg / cli-dpkg
```

## スクリプト

| コマンド | 説明 |
|---------|------|
| `bun run build:viewer` | Markdown ビューアをバンドル（`src-tauri/viewer/dist`） |
| `bun run build:settings` | 設定パネルをバンドル（`src-tauri/settings/dist`） |
| `bun run typecheck` | TypeScript 型チェック |
| `bun test` | TypeScript テスト |
| `make dev` | eMterm を起動（debug, GUI） |
| `make build` | リリースビルド（GUI） |
| `make cli-build` | リリースビルド（CLI のみ） |
| `make win-build` | cargo-xwin で Windows クロスビルド |
| `make dpkg` | GUI deb を生成 |
| `make cli-dpkg` | CLI deb を生成 |

