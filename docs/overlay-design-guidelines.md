# ALVR OpenXR Overlay デザインガイドライン — 「Optical Slate」

本ドキュメントは、ALVR OpenXR ネイティブオーバーレイ UI（`alvr/overlay_client` / `alvr/graphics` / `alvr/client_openxr`）のデザインテーマ・意思決定方針・カラートークン・空間寸法・モーション設計・視線トリガー仕様を定義する永続リファレンスです。  
今後 UI サーフェス・設定項目・操作系を追加／改修する際は、本ガイドラインに準拠してください。

---

## 1. デザインテーマ：Optical Slate（光学スレート）

**コンセプト**: *Precision Spatial Instrument — VR 空間の照明と世界観に干渉しない、静謐な光学ガラス計器*

VR 空間（ゲーム・ソーシャル VR 等）は背景の明度や彩度が激しく変化します。オーバーレイ UI が強い彩度・ネオン発光・過剰なクローム装飾を持つと、没入感を阻害し視認性も低下します。**Optical Slate** は以下の 3 つの造形原則に基づきます。

1. **ニュートラルな暗色光学面（Warm Obsidian）**: 純黒（`#000000`）ではなくわずかに青みを含んだ深いスレート暗色（`#111318`）を基調とし、明所でも暗所でも背景と自然に分離する。
2. **極細フロスト境界（Frost Hairlines）**: 強いドロップシャドウや太い枠線ではなく、`1.5 px` 以下の微細な半透明白リム（`rgba(255, 255, 255, 12.5%)`）で輪郭と奥行きを定義する。
3. **意味のある 1 色アクセント + 信号色**: 通常状態はほぼ無彩色に抑え、選択・アクティブ状態のみ **Indigo-Sky（`#72AEFF`）** を使用。状態診断（バッテリー・遅延・警告）のみ **Mint / Amber / Coral** の 3 色に限定する。

---

## 2. 意思決定方針（Design Decision Principles）

UI 設計・機能追加で判断に迷った場合は、以下の優先順位で意思決定を行います。

| 原則 | 判断基準 | 避けるべき設計（アンチパターン） |
| :--- | :--- | :--- |
| **1. 段階的開示（Progressive Disclosure）** | 初期表示は最小限の情報と 3〜4 個の主要アクションのみ。詳細操作はトリガー基準のポップオーバーに分離する。 | 手首やパネル下部に多数のボタン・スライダーを常時並べる。 |
| **2. 視界の保護（Zero Unwanted Intrusion）** | 必要な瞬間にだけ現れ、意識が逸れたら即座に消える。手首 UI は「視線を向けた時のみ」表示する。 | 通常プレイ中に視野隅で常時浮遊・点滅する UI。 |
| **3. 実装裏付けの厳守（Zero Fake Controls）** | UI に配置する設定・トグル・メトリクスは、必ずバックエンド／ランタイム動作と 1:1 で接続されていること。 | 未実装や効果のないプレースホルダ設定項目。 |
| **4. ネイティブ合成の徹底（Hardware First）** | フェード・不透明度・輝度・曲面・シャープニングは CPU 再描画ではなく OpenXR コンポジタレイヤー機能で処理する。 | アニメーション毎フレームでの CPU テクスチャ再ラスタライズ。 |
| **5. 高頻度操作の無遅延（Zero-Latency Input）** | タイピング・ポインティング・直接ドラッグにはトランジションを入れず、フレーム追従性を最優先する。 | カーソルやキー入力に対する演出遅延・過度なスプリング振動。 |

---

## 3. ビジュアルトークン（Color & Typography）

正本ソース: [`alvr/overlay_client/src/ui_canvas.rs`](../alvr/overlay_client/src/ui_canvas.rs)

### カラーパレット（sRGB / `GL_SRGB8_ALPHA8` 前提）

| トークン名 | RGBA | Hex (RGB) | 用途 |
| :--- | :--- | :--- | :--- |
| `PANEL_BG` | `(17, 19, 24, 232)` | `#111318` (91%) | サーフェス外殻ベース（Obsidian Glass） |
| `PANEL_BORDER` | `(255, 255, 255, 32)` | `#FFFFFF` (13%) | 外周ヘアラインリム・セクション区切り線 |
| `CARD_BG` | `(26, 29, 36, 236)` | `#1A1D24` (93%) | 内側グループカード・グラフ背景 |
| `BTN_NORMAL` | `(35, 39, 48, 238)` | `#232730` (93%) | 通常ボタン面 |
| `BTN_HOVER` | `(50, 56, 68, 246)` | `#323844` (96%) | ホバー時ボタン面 |
| `HOVER_RIM` | `(236, 240, 248, 210)` | `#ECF0F8` (82%) | ホバー時ハイライト枠（視認性担保） |
| `BTN_ACTIVE` | `(42, 66, 108, 244)` | `#2A426C` (96%) | トグル ON / 選択中タブ面 |
| `ACCENT` | `(114, 174, 255, 255)` | `#72AEFF` | アクティブ枠・スライダーフィル・主要指標 |
| `ACCENT_DIM` | `(76, 124, 196, 220)` | `#4C7CC4` (86%) | 補助グラフ・セカンダリ指標 |
| `SLIDER_TRACK` | `(14, 16, 20, 255)` | `#0E1014` | スライダー／マイクロゲージ溝 |
| `TEXT_PRIMARY` | `(244, 247, 252, 255)` | `#F4F7FC` | 見出し・時刻・数値 KPI |
| `TEXT_MUTED` | `(144, 154, 170, 255)` | `#909AAA` | 補助ラベル・単位・非選択タブ |
| `MINT` | `(74, 212, 152, 255)` | `#4AD498` | 正常状態（バッテリー ≥ 45% / 低遅延 / FPS 良好） |
| `AMBER` | `(244, 174, 62, 255)` | `#F4AE3E` | 注意状態（バッテリー 20–44% / 中遅延 / Pin 状態） |
| `DANGER_BORDER` | `(238, 96, 108, 255)` | `#EE606C` | 危険／閉じる・削除アクション枠・低バッテリー |
| `BTN_DANGER` | `(64, 34, 39, 238)` | `#402227` (93%) | 危険アクション通常面 |
| `BTN_DANGER_HOVER` | `(138, 48, 58, 248)` | `#8A303A` (97%) | 危険アクションホバー面 |

### タイポグラフィ & アイコン
- **欧文・数値フォント**: 組み込み `Ubuntu-Medium.ttf`（`ab_glyph`）。時刻・遅延・FPS などの重要 KPI は大きく明確に配置し、補助ラベルとのコントラスト差を確保する。
- **CJK フォールバック**: システムフォント（Android: `NotoSansCJK-Regular.ttc` / `NotoSansJP-Regular.otf`、Windows: `YuGothM.ttc` / `meiryo.ttc`）を遅延ロードし、ウィンドウタイトル・IME 候補・Windows 通知を APK 肥大化なしで鮮明に描画する。
- **アイコン**: 絵文字やビットマップではなく、`UiCanvas` の SDF ベクター描画（`IconKind`）で解像度独立のシャープな線画を生成する。
- **ガンマ整合**: すべての UI スワップチェーンは `GL_SRGB8_ALPHA8` を使用し、`OverlayUiRenderer`（`wgpu` FBO パス）で sRGB → Linear 変換して書き込む（Adreno UBWC 安全設計）。

---

## 4. 空間レイアウト・寸法設計（Spatial Proportions）

正本ソース: [`alvr/overlay_client/src/state.rs`](../alvr/overlay_client/src/state.rs) / [`alvr/overlay_client/src/ui_widgets.rs`](../alvr/overlay_client/src/ui_widgets.rs)

| サーフェス (`UiSurfaceKind`) | 物理寸法（既定） | テクスチャ解像度 | 役割・配置ルール |
| :--- | :--- | :--- | :--- |
| **Wrist Watch** | `11.2 × 4.1 cm` | `420 × 152 px` | 非利き手首上方に配置する超小型単一ピル。時刻・バッテリー極小ゲージ・経過時間 + 3 アイコン（`Layers` / `Keyboard` / `•••`）のみ。 |
| **Wrist Quick Menu** | `17.2 × 9.2 cm` | `520 × 276 px` | `•••` 押下でウォッチ直上（`+1.2 cm` ギャップ）に展開するポップオーバー。`Add / Center / Stats / Prefs / Save / Clear`・音量スライダー・パネル切替を集約。 |
| **Control Rail** (`Toolbar`) | `33.0 × 4.8 cm` | `500 × 72 px` | フォーカス中パネル下端の `-3.6 cm` 下・`+2.8 cm` 手前に配置するスリムバー（`[ソース名 ▾] [⚙] [✕]`）。 |
| **Panel Inspector** (`PanelSettings`) | `42.0 × 24.2 cm` | `660 × 380 px` | `⚙` 押下でレール直上に展開する 2 カラム設定シート（左: アンカー・トグル群、右: ドラッグ対応 4 スライダー）。 |
| **Source Picker** | `42.0 × 31.0 cm` | `600 × 440 px` | モニター／ウィンドウ一覧選択シート。切替時はレール直上、新規追加時はユーザー前方に生成。 |
| **ALVR Live Telemetry** (`Metrics`) | `40.0 × 28.0 cm` | `600 × 420 px` | FPS / 総遅延 / ビットレート KPI、`Game / Enc / Net / Dec / Client` 積層遅延バー、直近 20 秒（40 サンプル）スパークライン。ピン留め常駐に対応。 |
| **Global Settings** (`GlobalSettings`) | `42.0 × 27.8 cm` | `620 × 410 px` | 4 タブ（`General` / `Display` / `Keyboard` / `Alerts`）構成。`overlay_prefs.json` へ即時永続化。 |
| **Virtual Keyboard** | `66.0 × 26.2 cm` | `1160 × 460 px` | 視線下方に `-24 cm`・チルト `-0.28 rad` で配置するフル 6 段配列 + IME 変換候補バー。 |
| **Toast Notification** | `33.0 × 7.2 cm` | `500 × 110 px` | 視界周辺（`TopRight` / `TopCenter` / `BottomCenter`、距離 `0.95 m`）に 6 秒間表示。 |
| **Laser Beam & Reticle** | 幅 `1.8 → 2.7 mm` / 点 `12.5 → 9.0 mm` | `16×16` / `64×64 px` | 光学フロスト白ビーム + 暗色ハロー付き白コアレティクル。押下時のみ収縮してクリック感を伝える。 |

---

## 5. UI サーフェス実例ギャラリー（Actual Rendered UI）

以下は `alvr/overlay_client` の実描画パイプライン（`UiCanvas` + `ui_widgets.rs`）から 1:1 ネイティブ解像度で出力した各 UI サーフェスの実例です。

### Wrist Watch & Wrist Quick Menu（視線連動・段階的開示）

| Ultra-Compact Wrist Watch (`420×152`) | Wrist Quick Menu Popover (`520×276`) |
| :---: | :---: |
| <img src="images/ui-wrist-watch.png" width="320" alt="Optical Slate Wrist Watch"/> | <img src="images/ui-wrist-menu.png" width="400" alt="Optical Slate Wrist Quick Menu"/> |
| 視線を向けた時のみ表示される単一ピル（時刻・極小バッテリーゲージ・3 アクション） | `•••` 押下でウォッチ直上に展開するクイック操作・音量・パネル切替シート |

### Panel Control Rail & 2-Column Panel Inspector

<p align="center">
  <img src="images/ui-control-rail.png" width="440" alt="Optical Slate Panel Control Rail"/><br/>
  <sub>Control Rail (<code>500×72</code>) — フォーカス中パネル下端に配置するスリムバー</sub>
</p>

<p align="center">
  <img src="images/ui-panel-inspector.png" width="520" alt="Optical Slate Panel Inspector"/><br/>
  <sub>2-Column Panel Inspector (<code>660×380</code>) — アンカー・挙動トグル・光学／サイズスライダー</sub>
</p>

### ALVR Live Telemetry & Global Overlay Settings

| ALVR Live Telemetry (`600×420`) | Global Settings — General (`620×410`) |
| :---: | :---: |
| <img src="images/ui-metrics.png" width="420" alt="ALVR Live Telemetry Panel"/> | <img src="images/ui-settings-general.png" width="420" alt="Overlay Global Settings - General"/> |

<p align="center">
  <img src="images/ui-settings-display.png" width="460" alt="Overlay Global Settings - Wrist & Panels"/><br/>
  <sub>Global Settings — Wrist &amp; Panels タブ（視線コーン感度・既定形状・上限 FPS・スケール設定）</sub>
</p>

### Virtual Keyboard (Japanese IME) & Toast Notification

<p align="center">
  <img src="images/ui-keyboard.png" width="760" alt="Optical Slate Virtual Keyboard with Japanese IME"/><br/>
  <sub>Virtual Keyboard (<code>1160×460</code>) — フル 6 段配列＋Windows IMM32 日本語変換候補バー</sub>
</p>

<p align="center">
  <img src="images/ui-notification.png" width="420" alt="Optical Slate Toast Notification"/><br/>
  <sub>Toast Notification (<code>500×110</code>) — 左端アクセントバー付き周辺トースト通知</sub>
</p>

---

## 6. モーション設計（Motion Engineering）

正本ソース: [`alvr/overlay_client/src/motion.rs`](../alvr/overlay_client/src/motion.rs)  
UI モーション原則（[aiforui.dev/skills](https://aiforui.dev/skills)）を VR OpenXR コンポジタ空間へ適用しています。

### 5 つの不変ルール
1. **頻度ゲート（Frequency Gate）**: 1 セッション中に何百回も行われる操作（キー入力・ポインター追従・パネル掴み移動）には **0 ms（無アニメーション）** とし、応答遅延を生まない。
2. **強いイーズアウト（Strong Ease-Out）**: すべての UI 出現・退場に **`cubic-bezier(0.23, 1.0, 0.32, 1.0)`**（`ease_out_quintic`）を使用。初動を速くして即時反応を感じさせ、バウンスやオーバーシュートなしで静かに静止させる。UI 出現に `ease-in` は禁止。
3. **300 ms 未満の上限と非対称退場**: すべての UI トランジションを **220 ms 以下** に収め、退場（Exit）は入場（Enter）より **約 25% 高速** にして操作の邪魔をしない。
4. **スケール下限（`≥ 0.94`）とオリジン固定**: `scale(0)` からの出現は禁止。**`0.94〜0.96 → 1.0`** の微小スケール変化をトリガー辺（例: ポップオーバーは下辺 `origin_anchor = (0, -0.5)`）にアンカー固定して適用し（`apply_origin_motion`）、操作ボタンから生えるように展開する。
5. **完全割り込み可能 & Reduced Motion**: `MotionChannel` は線形進捗を保持し、開閉の途中反転でもスナップせず現在位置から滑らかに折り返す。`Prefs → Animations: Instant`（`reduced_motion = true`）で全アニメーションを即時スナップへ切替可能。フェードは OpenXR `XR_KHR_composition_layer_color_scale_bias` による GPU 合成で行い、CPU 再描画は一切発生させない。

### サーフェス別モーション仕様表

| `MotionSpec` | 対象サーフェス | Enter | Exit | `scale_from` | `origin_anchor` | ローカル移動量 (`m`) |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| `WRIST_WATCH` | Wrist Watch | `180 ms` | `135 ms` | `0.94` | `(0.0, -0.5)` 下辺 | `(0, -0.008, -0.006)` |
| `POPOVER` | Wrist Menu / Inspector / Picker / Stats / Prefs | `190 ms` | `140 ms` | `0.94` | `(0.0, -0.5)` 下辺 | `(0, -0.012, -0.008)` |
| `CONTROL_RAIL` | Panel Control Rail | `165 ms` | `125 ms` | `0.95` | `(0.0, +0.5)` 上辺 | `(0, +0.008, -0.006)` |
| `DESKTOP_PANEL` | Desktop / Window Panel | `210 ms` | `150 ms` | `0.96` | `(0.0, 0.0)` 中央 | `(0, -0.012, -0.018)` |
| `KEYBOARD` | Virtual Keyboard | `210 ms` | `150 ms` | `0.95` | `(0.0, -0.35)` 下寄り | `(0, -0.016, -0.010)` |
| `TOAST` | Notification Toast | `220 ms` | `155 ms` | `0.95` | `(+0.5, 0.0)` 右辺 | `(+0.016, 0, -0.008)` |
| `TactilePress` | Laser Reticle / Beam | `95 ms` | `120 ms` | — | — | Reticle `12.5 → 9.0 mm` |

---

## 7. 手首オーバーレイの視線トリガー設計（Gaze-Only Wrist Reveal）

正本ソース: [`alvr/overlay_client/src/state.rs`](../alvr/overlay_client/src/state.rs) / [`alvr/overlay_client/src/ui_widgets.rs`](../alvr/overlay_client/src/ui_widgets.rs)

通常のゲームプレイや着席時に両手が胸元〜膝前にあるだけでリストウォッチが誤表示されないよう、以下の 4 段階の視線ゲートで厳密に制御します。

1. **ターゲット座標**: コントローラー中心ではなく、ウォッチの実表示中心（`watch_pose.position`）に対する HMD 正面ベクトル（`head_forward`）の内積を判定する。有効距離は **`0.14 〜 0.68 m`**。
2. **出現ドウェル（Dwell = `90 ms`）**: 非表示状態から出現コーン内に **`90 ms` 連続滞在** した場合のみ表示を開始する。視線を素早く横切った際や腕を振った際の誤点滅を防止する。
3. **角度ヒステリシス（Enter / Maintain Cone）**: 出現時は狭いコーンで意図的な視線のみを受け入れ、表示後はわずかに広い維持コーンに切り替えて読み取り中のちらつきを防ぐ。クイックメニュー展開中は「ウォッチ中心」または「クイックメニュー中心」のどちらを見ていても維持される。

| `GlanceSensitivity` | 出現コーン半角（Enter `dot`） | 維持コーン半角（Maintain `dot`） |
| :--- | :---: | :---: |
| **`Tight`** | `~14°` (`0.970`) | `~21°` (`0.934`) |
| **`Normal`**（既定） | `~18°` (`0.951`) | `~26°` (`0.899`) |
| **`Wide`** | `~24°` (`0.914`) | `~32°` (`0.848`) |

4. **視線離脱時の即座な退場**: 維持コーン外へ視線を外すと **`180 ms`** の極小グレース後に非表示状態へ移行し、`135 ms` のイーズアウト退場アニメーションで静かに消える（他方の手のレーザーがウォッチまたはクイックメニューをホバー中のみ **`320 ms`** 維持して操作中の途切れを防ぐ）。

---

## 8. インタラクションと入力分離（Interaction & Safety）

- **VR ゲームへの誤入力防止**: オーバーレイまたは UI サーフェスへレーザーがヒットした瞬間、`InputMaskState` が該当手のコントローラー入力を SteamVR ストリームから遮断し、ヒット開始フレームで合成リリースを送信してボタン固着を防ぐ。
- **右クリック操作**: 既定は `Touch A/X + Trigger`（Quest Touch 静電容量タッチ修飾）。`Prefs` から `Click A/X + Trigger` または `Direct B/Y` へ切替可能。押下開始時のマウスボタン種別（`active_mouse_btn`）を保持し、修飾キーを先に離しても必ず対応するボタンのリリースを送信する。
- **パネル拡大縮小**: 片手（`Grip + Trigger` で前後移動）と両手（`Both Grips` でスプレッド／ピンチ）の双方をサポートし、終了時にアンカーを再計算して位置ジャンプを起こさない。
- **描画負荷の最小化**: 各 UI サーフェスは状態のハッシュ署名（`last_*_sig`）が変化したフレームのみ CPU ラスタライズと GPU アップロードを実行し、静止時のオーバーヘッドをゼロに保つ。
