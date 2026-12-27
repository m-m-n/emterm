# Feature: mux-alt-screen-input-mode-restore

## Overview

mux のウィンドウ切替・再アタッチ・非表示からの復帰・ホットアップグレードのあとも、代替画面（alt-screen）のアプリが有効にした入力モードを復元します。daemon の shadow parser が返す代替画面のダンプの末尾に、入力モードの制御列を加えます。

## Objectives

- 代替画面のアプリに戻ったとき、マウスホイールがマウス通知としてアプリに届く。
- 入力モードを有効にしていないペインに、他のペインのモードが残らない。
- 入力モードの消失が再発したとき、自動テストが失敗する。

## User Stories

### US1: 復元後も同じ入力モードで操作できる

mux の利用者として、ウィンドウを切り替えて代替画面のアプリに戻ったあとも、切替前と同じようにマウスホイールとキーを使いたい。

**Acceptance Criteria:**
- [ ] AC-1: マウス通知モード（1003 と 1006）、application cursor、application keypad、bracketed paste を有効にした代替画面のペインで、ウィンドウ切替のスナップショットを流すと、同じモードがすべて有効になる。マウス通知モードと bracketed paste は `term_core` のモードで、application cursor は `term_core` が返すモードアクションで、application keypad はスナップショットの制御列を解釈する端末（テストでは `vt100` パーサー）で確かめる。（FR1, FR5）
- [ ] AC-2: 再アタッチのスナップショットでも AC-1 が、同じ確かめ方で成り立つ。（FR2, FR5）
- [ ] AC-3: 非表示からの復帰で送る置き換えデータでも AC-1 が、同じ確かめ方で成り立つ。（FR3, FR5）
- [ ] AC-4: ホットアップグレードの取り込みと復元を経たペインのスナップショットでも AC-1 が、同じ確かめ方で成り立つ。（FR4, FR5）
- [ ] AC-6: 1000、1002、1003 をそれぞれ単独で有効にしたとき、復元後に有効なマウス通知モードはその 1 つだけになる。（FR5）

### US2: 他のペインと表示に影響しない

mux の利用者として、入力モードの復元によって、他のペインの操作や画面の表示が変わらないようにしたい。

**Acceptance Criteria:**
- [ ] AC-5: AC-1 のスナップショットを流した `term_core` と `vt100` パーサーに、入力モードを有効にしていない代替画面のペインのスナップショットを続けて流すと、AC-1 の入力モードがすべて無効になる。確かめ方は AC-1 と同じとする。（FR6）
- [ ] AC-7: 代替画面のダンプは、現状のダンプの末尾に入力モードの制御列を加えたものと一致し、通常画面のダンプは現状のダンプと一致する。（FR7）

## Technical Requirements

### Functional Requirements

- **FR1 ウィンドウ切替後の入力モード復元:** ペインのスナップショット要求に対する応答で、代替画面のダンプに入力モードを含めます。
- **FR2 再アタッチ後の入力モード復元:** 再アタッチで送るスナップショットで、代替画面のダンプに入力モードを含めます。対象は `reattach.rs` にある 2 か所のダンプです。
- **FR3 非表示からの復帰後の入力モード復元:** 非表示の間に送らなかった出力の代わりに送る置き換えデータで、代替画面のダンプに入力モードを含めます。
- **FR4 ホットアップグレード後の入力モード復元:** 引き継ぎ文書の代替画面ダンプに入力モードを含め、復元側の shadow parser がそのダンプから入力モードを取り込みます。引き継ぎ文書の形式は変えません。
- **FR5 復元する入力モード:** shadow parser が保持する次の状態を復元します。application keypad、application cursor（1）、bracketed paste（2004）、マウス通知モード（1000 / 1002 / 1003 のうち最後に有効にした 1 つ）、マウス座標の符号化（1006）。application keypad は `term_core` が扱わないモードのため、スナップショットに含まれる制御列で復元します。
- **FR6 他のペインのモードを残さない:** 入力モードを有効にしていないペインのスナップショットをクライアントが適用したあと、直前に表示していたペインの入力モードは残りません。
- **FR7 表示内容と通常画面の不変:** 代替画面のダンプに加えるのは末尾の入力モードの制御列だけで、その前の部分は現状とバイト単位で一致します。通常画面のダンプは現状とバイト単位で一致します。

### Non-Functional Requirements

- **NFR1 既存の試験と対象環境:** 既存のテストに新しい失敗を出しません。`--no-default-features` の確認が通ります。検証では CPU に意図的な負荷をかけません。

## Implementation Approach

### Architecture

`ShadowParser::screen_dump` は、代替画面のダンプを作る 5 か所（FR1 の 1 か所、FR2 の 2 か所、FR3 の 1 か所、FR4 の 1 か所）が共通で使う関数です。shadow parser が代替画面を表示しているとき、この関数の戻り値の末尾に、`vt100` の `Screen::input_mode_formatted()` の出力を加えます。

```
shadow parser（vt100）─┬─> 画面のダンプ（OSC 8 リンクを含む）─┐
                       └─> input_mode_formatted() ──────────────┴─> 代替画面のダンプ
```

クライアントは、スナップショットを適用する前に端末コアのモードを初期値へ戻します。この動作は変えません。

### Data Flow

```
FR1: スナップショット要求 -> screen_dump -> snapshot_bytes -> term_core
FR2: 再アタッチ           -> screen_dump -> snapshot_bytes -> term_core
FR3: 非表示からの復帰     -> 置き換えデータの組み立て（screen_dump） -> term_core
FR4: capture_alt_state（screen_dump） -> 引き継ぎ文書 -> from_restored -> shadow parser
```

### API Design

該当しません。mux のプロトコルと引き継ぎ文書の形式は変わりません。

### Database Schema

該当しません。

### Dependencies

**Internal Dependencies:**
- `src-tauri/src/mux/session/pane/handles.rs`: `ShadowParser`
- `src-tauri/src/mux/snapshot_bytes.rs`: ダンプをそのまま運ぶ組み立て処理（変更しません）
- `crates/term_core`: 復元結果を確かめるテストで使います（変更しません）

**External Dependencies:**
- `vt100` 0.16: 既存の依存です。application keypad の復元を確かめるテストでも使います。追加する依存はありません。

### File Structure

```
src-tauri/src/mux/
├── session/pane/
│   ├── handles.rs               # ShadowParser::screen_dump
│   ├── link_shadow.rs           # テスト用の補助
│   ├── link_shadow/tests.rs     # TS-6, TS-7
│   └── tests.rs                 # TS-3, TS-4
└── ipc/
    ├── handlers/tests.rs        # TS-1, TS-5
    └── reattach/tests.rs        # TS-2
```

## Declared Change Set

create-plan が `workflow.yaml` の各タスクの `files` から導く一覧を、この機能の変更対象とします（`references/phases/create-plan-phase.md`）。

次の 2 つは、ワークフローが生成するファイルとして常に含みます。

- `feature-docs/mux-alt-screen-input-mode-restore/**`
- `test-docs/mux-alt-screen-input-mode-restore/**`

実際の変更は、この宣言に含まれている必要があります。宣言したパスに変更が無くても違反にはなりません。

## Test Scenarios

### Unit Tests

- [ ] TS-6: 1000、1002、1003 をそれぞれ単独で有効にした代替画面のダンプを `term_core` に流す - 有効なマウス通知モードがその 1 つだけになる。（AC-6）
- [ ] TS-7: OSC 8 リンクの有無と入力モードの有無を組み合わせた代替画面、および通常画面のダンプを作る - 代替画面では末尾の入力モードの制御列を除いた部分が、通常画面では全体が、現状のダンプと一致する。（AC-7）

### Integration Tests

- [ ] TS-1: AC-1 の状態のペインで、ウィンドウ切替のスナップショットを取り、`term_core` と `vt100` パーサーに流す - AC-1 の確かめ方で、入力モードがすべて有効になっている。（AC-1）
- [ ] TS-2: 同じ状態で、再アタッチの 2 か所のスナップショットを取り、`term_core` と `vt100` パーサーに流す - AC-1 の確かめ方で、入力モードがすべて有効になっている。（AC-2）
- [ ] TS-3: 同じ状態で、非表示からの復帰の置き換えデータを取り、`term_core` と `vt100` パーサーに流す - AC-1 の確かめ方で、入力モードがすべて有効になっている。（AC-3）
- [ ] TS-4: 同じ状態で、`capture_alt_state` の結果から `from_restored` でペインを作り、置き換えデータを `term_core` と `vt100` パーサーに流す - AC-1 の確かめ方で、入力モードがすべて有効になっている。（AC-4）
- [ ] TS-5: 入力モードを有効にしたペインと、有効にしていないペインのスナップショットを、同じ `term_core` と `vt100` パーサーに順に流す - 2 つ目を流したあと、AC-1 の確かめ方で、入力モードがすべて無効になっている。（AC-5）
- [ ] TS-8: `--lib` のテスト全体と `--no-default-features` の確認をそれぞれ 1 回実行する - 基点のコミットと比べて新しい失敗が無い。（NFR1）

### E2E Tests

**Existing E2E tests**: None
**Run command**: Not detected
- [ ] Existing E2E tests pass without regression

### Performance Tests

- 負荷をかけるテストは行いません（NFR1）。

## Security Considerations

- **入力の検証:** ダンプに加える制御列は、`vt100` が自身の状態から組み立てる固定の制御列だけです。ペインの出力に含まれる文字列は加えません。

## Error Handling

- 新しいエラーの経路はありません。shadow parser の panic の扱いは変わりません。

## Success Criteria

- [ ] All functional requirements are implemented and tested
- [ ] All test scenarios pass
- [ ] AC-1 through AC-7 are satisfied

## Open Questions

- None.

## Assumptions

- A1: 入力モードは `ShadowParser::screen_dump` で加え、5 か所の呼び出し元で共通にします（batch-codex-consultation）。
- A2: 通常画面で有効にしたマウス通知モードを、代替画面の中で解除した場合に、スクロールバックに残る古いモードが復元される条件は対象外です（batch-codex-consultation）。
- A3: shadow parser が保持しない 1004 と 1007、および重ねて有効にした 1000 / 1002 / 1003 の個別の復元は対象外です（batch-codex-consultation）。
- A4: 通常画面のペインのダンプには入力モードを加えません（batch-codex-consultation）。
- A5: 画面の見た目を変えないため、design step は行いません（batch-decision-table）。
- A6: `term_core` は application keypad を扱わず、application cursor をモードとして保持せずにモードアクションで返します。このため、確かめ方をモードごとに分けます。`term_core` は変更しません（batch-classification-gate）。
