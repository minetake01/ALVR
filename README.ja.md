<p align="center"> <img width="500" src="resources/ALVR-Grey.svg"/> </p>

<p align="center">
  <a href="README.md">English</a> | <b>日本語</b>
</p>

# ALVR — 高精細 OpenXR デスクトップオーバーレイ フォーク

PC VR ゲームを Wi-Fi / USB 経由でスタンドアロン VR ヘッドセットへストリーミングする [ALVR](https://github.com/alvr-org/ALVR) に、**OpenXR ハードウェアコンポジタレイヤーによるネイティブ解像度のデスクトップ／ウィンドウオーバーレイ**を統合したフォークです。

> 本リポジトリは [alvr-org/ALVR](https://github.com/alvr-org/ALVR)（元リポジトリ: [polygraphene/ALVR](https://github.com/polygraphene/ALVR)）の独自フォークです。  
> オーバーレイ機能に関する不具合報告や質問は、本家 ALVR ではなく本リポジトリの Issue にお願いします。

---

## 目的・背景

従来の SteamVR デスクトップオーバーレイアプリは、VR ゲームの歪み補正前アイバッファへ描画されたあとゲーム映像とまとめて圧縮（かつ中心窩レンダリング FFR の影響）を受けるため、デスクトップ上の細かい文字が滲みやすい課題がありました。一方、単体のデスクトップストリーマーはコンポジタレイヤーにより非常に鮮明に表示できますが、VRChat 等のゲームプレイ中にオーバーレイとして重ねて操作できません。

本フォークでは ALVR 内部に専用パイプラインを統合することで、両者の利点を両立しています。

- **ネイティブ解像度の鮮明さ**: PC 画面や個別ウィンドウを専用の D3D11 テクスチャアトラスにキャプチャし、VR 本編とは独立した NVENC セッションでエンコード、HMD 側では専用の 2 本目の `MediaCodec` デコーダで復号して OpenXR の `XrCompositionLayerQuad` / `XrCompositionLayerCylinderKHR`（`GL_SRGB8_ALPHA8` + ミップマップ + `XR_FB_composition_layer_settings` スーパーサンプリング／シャープニング）として直接合成します。SteamVR のリサンプリングや FFR を一切通さないため、小さい文字もくっきり表示されます。
- **ゲーム内オーバーレイとしての利便性**: VRChat 等の SteamVR ゲームをプレイしながら表示・操作でき、オーバーレイ操作中はクライアント側のコントローラー入力マスク（ホバー開始時の合成リリース含む）およびサーバー側のハンドジェスチャー抑制によりゲーム側への誤入力を防ぎます。
- **待機時オーバーヘッド 0%**: 非表示時や画面に変化がない静止時はイベント駆動でエンコードを停止します。

---

## 主なオーバーレイ機能

### キャプチャ・描画
- **マルチモニター & ウィンドウ単位キャプチャ**: `DXGI Desktop Duplication` による全モニターキャプチャ（iGPU + NVIDIA dGPU のハイブリッド構成対応）に加え、`Windows.Graphics.Capture`（WGC）による個別ウィンドウキャプチャに対応。
- **単一アトラス・単一デコーダ設計**: 最大 **4 パネル** を 1 枚の D3D11 アトラスにパックし、**1 本の NVENC セッション**（`HEVC` / `H.264`）と HMD 側の **1 本のオーバーレイ専用デコーダ**（VR 本編と合わせて計 2 本）で処理するため、Quest 2 の VPU 負荷を抑えつつ高画質を維持します。
- **ハードウェア合成レイヤー**: 平面（`Quad`）／曲面（`CylinderKHR`）切替、sRGB 色空間（`GL_SRGB8_ALPHA8`）、ミップマップ生成、パネル別透過（`XR_KHR_composition_layer_color_scale_bias`）、`XR_FB_composition_layer_settings` 品質フラグに対応。

### 操作・UI
- **左手リストウォッチ HUD**: 左手首付近を見る（`0.15〜0.65 m`）と表示され、時刻・HMD/PC バッテリー残量・Windows マスター音量／ミュート・全表示／非表示・`+ Panel`・`Keyboard`・`Recenter`・パネル切替チップにアクセスできます。
- **パネル下部フローティングツールバー**: アンカー切替（`World` / `Head` / `LeftWrist` / `RightWrist`）、平面／曲面切替、サイズ変更（`-` / `+`）、不透明度切替（`100%` / `85%` / `65%`）、操作ロック、ソース切替、キーボード開閉、パネル削除。
- **水平オートレベル掴み移動 & 3D レーザー**: 3D レーザービーム＆レティクル表示、傾きを自動補正する掴み移動、掴み中のスティックによる距離・曲率調整。
- **仮想キーボード & 日本語 IME 対応**: `Alt+半角/全角（Grave）` による IME 切替、Windows IMM32 変換候補バーのリアルタイム表示、HMD 側システム CJK フォントフォールバック対応。
- **Windows トースト通知転送**: `UserNotificationListener` 経由で Windows の通知を VR 内にトースト表示。
- **ハンドトラッキング操作**: 人差し指レイによるポインティングと親指・人差し指ピンチによるクリック操作（ヒステリシス付き）。
- **レイアウト永続化**: パネルの配置・サイズ・曲率・アンカー・不透明度を `overlay_layout.json` に自動保存。

---

## 操作方法

| 操作 | コントローラー / ハンド入力 |
| :--- | :--- |
| **オーバーレイ表示 / 非表示切替** | **左グリップ（握り）＋ 左スティック押し込み**（またはリストウォッチの `Show All` / `Hide All`） |
| **左手リストウォッチ表示** | 左手首を顔の方向（`0.15〜0.65 m`）に向ける |
| **左クリック / ドラッグ** | **トリガー**（またはハンドトラッキングで親指・人差し指ピンチ） |
| **右クリック** | **左 Y ボタン** または **右 B ボタン** |
| **スクロール** | パネルにポインターを合わせた状態で **スティック操作** |
| **パネル / キーボード / ピッカー移動** | 対象にポインターを合わせて **グリップ（握り）長押し** |
| **奥行き（距離）調整（掴み中）** | **スティック上下** |
| **曲率調整（掴み中）** | **スティック左右**（平面 ↔ 曲面シリンダー） |

---

## 対応環境・要件

### 対応 VR ヘッドセット
ALVR が対応する OpenXR Android ヘッドセット全般で動作します。

| VR ヘッドセット | 対応状況 | オーバーレイ既定アトラス上限 |
| :---: | :---: | :---: |
| **Quest 2**（実機検証済み） | :heavy_check_mark: | `2560×1440 @ 45 fps` |
| **Quest 3 / 3S / Pro** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Pico Neo 3** | :heavy_check_mark: | `2560×1440 @ 45 fps` |
| **Pico 4 / 4 Ultra** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **VIVE Focus 3 / Vision / XR Elite** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Play For Dream YVR 1 / 2 / MR** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Quest 1** | :heavy_check_mark: | `1920×1080 @ 30 fps` |

### PC ホスト側
- **OS**: Windows 10 / 11（オーバーレイサーバー機能）
- **GPU**: NVENC 対応 NVIDIA GPU（GTX 1000 シリーズ以降）。ノート PC やデスクトップの iGPU + NVIDIA dGPU ハイブリッド環境にも対応。
- **SteamVR**: 本家 ALVR と同様に必須。
- **拡張性**: `alvr/overlay_server` は `CaptureBackend` / `EncoderBackend` / `InputInjector` / `SystemStatusBackend` / `NotificationBackend` のトレイトで抽象化されており、将来的な Linux・AMD・Intel バックエンド追加を想定した構造になっています。

---

## アーキテクチャ概要

本家 ALVR への差分を最小限に抑えるため、オーバーレイ機能は専用のワークスペースクレートに分離しています。

| クレート / ファイル | 役割 |
| :--- | :--- |
| `alvr/overlay_protocol` | 通信プロトコル（`OverlayClientPacket` / `OverlayServerPacket`）、パネル・アトラス・IME・システム状態・通知の型定義 |
| `alvr/overlay_server` | バックエンドトレイト、`AtlasPacker`、`FramePacer`、Annex-B NAL パーサ、Win32 DXGI DD + WGC キャプチャ、NVENC FFI、Win32 入力／IMM32 IME、WASAPI 音量／バッテリー、WinRT 通知 |
| `alvr/overlay_client` | Quad/Cylinder レイキャスト、`InputMaskState`、`OverlayManager`、SDF UI キャンバス（`ui_canvas.rs`）＆ウィジェット（`ui_widgets.rs`）、レイアウト永続化 |
| `alvr/graphics/src/overlay.rs` | `OverlayAtlasRenderer`（OES → sRGB ミップマップ付きスワップチェーン）および `OverlayUiRenderer`（`wgpu` ステージング → FBO 描画、Adreno UBWC 安全設計） |
| `alvr/client_openxr/src/overlay.rs` | 専用 2 本目 `MediaCodec` デコーダ管理、OpenXR `Quad` / `CylinderKHR` + `XR_FB_composition_layer_settings` + `XR_KHR_composition_layer_color_scale_bias` 提出 |

---

## ソースからのビルド手順

### 必要なツール（Windows ホスト + Android クライアント）
- Rust ツールチェーン（`rust-toolchain.toml` で自動選択）
- Visual Studio Build Tools（C++ ビルドツール）、`cmake`、`pkg-config`、`unzip`
- JDK 21（`JAVA_HOME`）、Android SDK（`ANDROID_HOME`）、Android NDK r26（`ANDROID_NDK_HOME`）、`cargo-apk`

### 1. クローンとサブモジュール初期化
```bash
git clone --recursive https://github.com/minetake01/ALVR.git
cd ALVR
```
（`--recursive` なしでクローンした場合は `git submodule update --init --recursive` を実行してください。）

### 2. 依存ライブラリの準備
```powershell
cargo xtask prepare-deps --platform windows --ci
cargo xtask prepare-deps --platform android --ci
```

### 3. Windows ストリーマーのビルド
```powershell
cargo xtask build-streamer --release
```
生成物は `build/alvr_streamer_windows/` に出力されます。`ALVR Dashboard.exe` を起動して SteamVR にドライバーを登録してください。

### 4. Android OpenXR クライアント APK のビルド・インストール
```powershell
cargo xtask build-client --release
adb install -r build/alvr_client_android/alvr_client_android.apk
```

### 5. テストの実行
```powershell
# ユニットテスト（プロトコル、アトラス配置、フレームペーサー、NAL パーサ、レイキャスト、入力マスク、UI ウィジェット）
cargo test -p alvr_overlay_protocol -p alvr_overlay_server -p alvr_overlay_client -p alvr_packets

# 実機ハードウェアスモークテスト（要 Windows デスクトップセッション + NVIDIA GPU）
cargo test -p alvr_overlay_server -- --ignored --nocapture
```

---

## 本家 ALVR ドキュメント

一般的な ALVR のセットアップ・ネットワーク設定・トラブルシューティングについては、本家 ALVR の Wiki を参照してください。
- [Installation Guide](https://github.com/alvr-org/ALVR/wiki/Installation-guide)
- [Troubleshooting](https://github.com/alvr-org/ALVR/wiki/Troubleshooting)
- [Building From Source](https://github.com/alvr-org/ALVR/wiki/Building-From-Source)

## ライセンス

本プロジェクトは [MIT License](LICENSE) の下で公開されています（オリジナル ALVR の著作権表示 `polygraphene`・`alvr-org` を継承）。
