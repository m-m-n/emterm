# Feature: mux-alt-screen-osc8-restore

## Overview

mux のウィンドウ切替・再アタッチ・非表示からの復帰・ホットアップグレードのあとも、代替画面（alt-screen）のペインに表示されている OSC 8 リンクを復元します。daemon の shadow parser が返す画面ダンプに、リンクの開始と終了を示す OSC 8 を差し込みます。

## Objectives

- 代替画面のアプリに戻ったとき、OSC 8 リンクがリンクのまま使える。
- 復元後の文字・色・カーソル位置は現状から変わらない。
- リンクの消失が再発したとき、自動テストが失敗する。

## User Stories

### US1: 復元後もリンクを使える

mux の利用者として、ウィンドウを切り替えて代替画面のアプリに戻ったあとも、OSC 8 リンクをクリックできるようにしたい。

**Acceptance Criteria:**
- [ ] AC-1: ウィンドウ切替のスナップショットをクライアントの端末コア（`term_core`）に流すと、元の画面でリンクだったセルが同じ URI と同じ `id` パラメータを持ち、リンクでなかったセルはリンクを持たない。（FR1, FR5）
- [ ] AC-2: 再アタッチのスナップショットでも AC-1 が成り立つ。（FR2, FR5）
- [ ] AC-3: 非表示からの復帰で送る置き換えデータでも AC-1 が成り立つ。（FR3, FR5）
- [ ] AC-4: ホットアップグレードの取り込みと復元を経たペインのスナップショットでも AC-1 が成り立つ。（FR4, FR5）

### US2: 表示が変わらない

mux の利用者として、リンクの復元によって画面の文字・色・カーソル位置が変わらないようにしたい。

**Acceptance Criteria:**
- [ ] AC-5: リンク付きのダンプから OSC 8 を取り除くと、`contents_formatted()` の出力とバイト単位で一致する。（FR6）
- [ ] AC-6: OSC 8 を一度も受け取っていないペインのダンプは、`contents_formatted()` の出力とバイト単位で一致する。（FR6）
- [ ] AC-7: 復元の直後に届く文字が、元の端末と同じリンクの開閉状態で表示される。（FR7）

### US3: 異常時も表示が続く

mux の利用者として、リンクを追跡できない状況でも、画面の復元そのものは続いてほしい。

**Acceptance Criteria:**
- [ ] AC-8: リンク追跡で panic が起きても、ペインの文字・色・カーソル・タイトルの追跡は続き、位置が揃うまでリンク無しのダンプを返す。（FR8, NFR2）
- [ ] AC-9: NFR1 の上限を超えたリンクやダンプは、リンク無しとして扱われる。（FR8, NFR1）

## Technical Requirements

### Functional Requirements

- **FR1 ウィンドウ切替後のリンク復元:** ペインのスナップショット要求に対する応答で、代替画面のダンプに OSC 8 リンクを含めます。
- **FR2 再アタッチ後のリンク復元:** 再アタッチで送るスナップショットで、代替画面のダンプに OSC 8 リンクを含めます。対象は `reattach.rs` にある 2 か所のダンプです。
- **FR3 非表示からの復帰後のリンク復元:** 非表示の間に送らなかった出力の代わりに送る置き換えデータで、代替画面のダンプに OSC 8 リンクを含めます。
- **FR4 ホットアップグレード後のリンク復元:** 引き継ぎ文書の代替画面ダンプに OSC 8 リンクを含め、復元側はそのダンプからリンクの位置を取り込みます。引き継ぎ文書の形式は変えません。
- **FR5 リンク位置の追跡:** daemon は代替画面の各セルのリンク（URI と OSC 8 のパラメータ）を追跡します。次の操作のあとも、文字とリンクの対応が保たれます。
    - 読み取りの単位がどのバイトで分かれた場合
    - 折り返し、スクロール、行と文字の挿入・削除、消去、上書き、全角文字
    - カーソルの保存と復元、RIS（`ESC c`）
    - `?1049` と `?47` による画面切替
    - ペインのリサイズ
- **FR6 文字・色・カーソルの不変:** ダンプの本文は `contents_formatted()` の出力を使い、加えるのは OSC 8 だけにします。OSC 8 を一度も受け取っていないペインでは何も加えません。
- **FR7 リンクの開閉状態の引き継ぎ:** リンク付きのダンプは、先頭で OSC 8 を閉じ、末尾でペインのその時点の開閉状態にします。リンクの開閉は OSC 8 だけで変わり、画面切替・RIS・カーソルの復元・SGR では変わりません。
- **FR8 追跡できないときの扱い:** 次のとき、代替画面のダンプは `contents_formatted()` の出力そのものにします。
    - リンク追跡で panic が起きたあと、`?1049h` または RIS を受け取るまで
    - リンク追跡と shadow parser の代替画面の状態またはサイズが食い違うとき
    - リンク付きのダンプが NFR1 の上限を超えるとき

### Non-Functional Requirements

- **NFR1 リンク追跡の上限:**
    - 1 つのリンクは、パラメータと URI の合計で 8 KiB までを追跡します。
    - URI またはパラメータに制御文字を含むリンク、UTF-8 として正しくないリンク、字句解析の項目数の上限に達して末尾が欠ける可能性があるリンクは追跡しません。
    - リンク付きのダンプは 8 MiB までにします。上限を超えた時点で組み立てをやめます。
    - どのセルからも参照されなくなったリンクは、記録から取り除きます。
- **NFR2 異常の隔離:** リンク追跡の panic は shadow parser の状態に影響しません。ログには URI を出しません。
- **NFR3 既存の試験と対象環境:** 既存のテストに新しい失敗を出しません。`--no-default-features` と Windows 向けの `cargo xwin check` が通ります。検証では CPU に意図的な負荷をかけません。

## Implementation Approach

### Architecture

shadow parser（`vt100`）は文字・色・カーソルの元データのままにします。その隣に、リンクだけを持つ同じサイズの `vt100` グリッドを置きます。

```
PTY の出力 ─┬─> shadow parser（vt100）────────────> contents_formatted()
            │                                              │
            └─> 字句解析（vte）─> リンク用グリッド（vt100）─> OSC 8 の差し込み ─> ダンプ
                 代替画面の出力・画面切替・RIS だけを渡す
                 SGR は渡さず、前景色の値にリンクの番号を入れる
```

- 2 つのグリッドは 1 つの型にまとめ、出力の処理・リサイズ・作り直しを常に一緒に行います。片方だけを変更する手段は公開しません。
- 差し込みでは、`contents_formatted()` の出力を同じサイズの作業用グリッドで再生し、文字が置かれるセルのリンクを調べます。リンクが変わる位置で、その文字の直前に OSC 8 を入れます。
- 代替画面のダンプを作る 5 か所（FR1 の 1 か所、FR2 の 2 か所、FR3 の 1 か所、FR4 の 1 か所）は、同じ関数を使います。

### Data Flow

```
FR1: スナップショット要求 -> captured_read -> ダンプ関数 -> snapshot_bytes
FR2: 再アタッチ           -> captured_read -> ダンプ関数 -> snapshot_bytes
FR3: 非表示からの復帰     -> 置き換えデータの組み立て -> ダンプ関数
FR4: capture_alt_state    -> ダンプ関数 -> 引き継ぎ文書 -> from_restored -> shadow parser とリンク用グリッド
```

### API Design

該当しません。mux のプロトコルと引き継ぎ文書の形式は変わりません。

### Database Schema

該当しません。

### Dependencies

**Internal Dependencies:**
- `src-tauri/src/mux/session/pane/`: shadow parser の型と生成
- `src-tauri/src/mux/snapshot_bytes.rs`: ダンプをそのまま運ぶ組み立て処理（変更しません）
- `crates/term_core`: 復元結果を確かめるテストで使います（変更しません）

**External Dependencies:**
- `vte` 0.15（Apache-2.0 OR MIT）: `vt100` 0.16 が既に使っている字句解析の crate を、直接の依存に加えます。`Cargo.lock` の版は変わりません。

### File Structure

```
src-tauri/
├── Cargo.toml                          # vte の追加
└── src/mux/
    ├── session/pane/
    │   ├── handles.rs                  # shadow parser の型
    │   ├── link_shadow.rs              # 新規: リンクの追跡と差し込み
    │   ├── mod.rs                      # リサイズ、capture_alt_state
    │   └── output_target.rs            # FR3
    └── ipc/
        ├── handlers/mod.rs             # FR1
        └── reattach.rs                 # FR2
```

## Declared Change Set

create-plan が `workflow.yaml` の各タスクの `files` から導く一覧を、この機能の変更対象とします（`references/phases/create-plan-phase.md`）。

次の 2 つは、ワークフローが生成するファイルとして常に含みます。

- `feature-docs/mux-alt-screen-osc8-restore/**`
- `test-docs/mux-alt-screen-osc8-restore/**`

実際の変更は、この宣言に含まれている必要があります。宣言したパスに変更が無くても違反にはなりません。

## Test Scenarios

### Unit Tests

- [ ] TS-5: 色・属性・全角文字・右端の折り返し待ち・さまざまなカーソル位置の画面でリンク付きのダンプを作り、OSC 8 を取り除く - `contents_formatted()` とバイト単位で一致する。（AC-5）
- [ ] TS-6: OSC 8 を受け取っていないペインのダンプを作る - `contents_formatted()` とバイト単位で一致する。（AC-6）
- [ ] TS-7: FR5 に挙げた各操作を含む出力を処理し、ダンプを `term_core` に流す - 各セルのリンクが、期待する URI と `id` に一致する。同じ出力をすべてのバイト位置で 2 つに分けて処理しても、結果が同じになる。（AC-1）
- [ ] TS-8: リンクを開いたまま、または閉じた状態でダンプを作り、`term_core` に流したあとで文字を書く - その文字のリンクの有無が、元の端末と一致する。（AC-7）
- [ ] TS-9: リンク追跡で panic を起こす - shadow parser の画面とタイトルは正しいまま、`?1049h` または RIS まではリンク無しのダンプになり、そのあとリンクが復元される。（AC-8）
- [ ] TS-10: NFR1 の各上限を超える入力を処理する - 該当するリンクまたはダンプがリンク無しになる。参照されなくなったリンクの記録が残らない。（AC-9）

### Integration Tests

- [ ] TS-1: リンクを表示した代替画面のペインで、ウィンドウ切替のスナップショットを取り、`term_core` に流す - リンクが復元される。（AC-1）
- [ ] TS-2: 同じ状態で、再アタッチのスナップショットを取り、`term_core` に流す - リンクが復元される。（AC-2）
- [ ] TS-3: 同じ状態で、非表示からの復帰の置き換えデータを取り、`term_core` に流す - リンクが復元される。（AC-3）
- [ ] TS-4: 同じ状態で、`capture_alt_state` の結果から `from_restored` でペインを作り、スナップショットを `term_core` に流す - リンクが復元される。（AC-4）
- [ ] TS-11: `--lib` のテスト全体、`--no-default-features` の確認、Windows 向けの確認をそれぞれ 1 回実行する - 基点のコミットと比べて新しい失敗が無い。（NFR3）

### E2E Tests

**Existing E2E tests**: None
**Run command**: Not detected
- [ ] Existing E2E tests pass without regression

### Performance Tests

- 負荷をかけるテストは行いません（NFR3）。

## Security Considerations

- **入力の検証:** リンクの内容はペインで動くプログラムが決めます。制御文字を含むものは追跡せず、ダンプに書き込みません（NFR1）。
- **資源の上限:** リンクの長さ・ダンプの大きさ・記録の数に上限を設けます（NFR1）。
- **情報の扱い:** URI はログに出しません（NFR2）。
- リンクを開くときのクライアント側の検査は変わりません。

## Error Handling

```
リンク追跡で panic                 -> リンク追跡だけを止め、警告ログを 1 行出す -> リンク無しのダンプ
?1049h または RIS を受け取る       -> 新しいリンク用グリッドで追跡を再開する
shadow parser で panic（既存の処理）-> 2 つのグリッドを一緒に作り直す
リンク付きのダンプが上限を超える   -> contents_formatted() の出力を返す
```

## Success Criteria

- [ ] All functional requirements are implemented and tested
- [ ] All test scenarios pass
- [ ] AC-1 through AC-9 are satisfied

## Open Questions

- None.

## Assumptions

- A1: リンクの位置は 2 つ目の `vt100` グリッドで追跡し、ダンプには OSC 8 だけを差し込みます（batch-codex-consultation）。
- A2: 通常画面の出力も字句解析し、リンク用グリッドには代替画面の出力と画面切替・RIS だけを渡します（batch-codex-consultation）。
- A3: 折り返し後の通常画面の復元（`dump_block.rs`）は対象外です（batch-codex-consultation）。
- A4: リンク追跡の異常後は、`?1049h` または RIS で位置が揃うまでリンク無しのダンプを返します（batch-codex-consultation）。
- A5: 国旗を構成する 2 つの文字の間でリンクが変わる表示は対象外です（batch-codex-consultation）。
- A6: 画面の見た目を変えないため、design step は行いません（batch-decision-table）。
