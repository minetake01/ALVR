<p align="center"> <img width="500" src="resources/ALVR-Grey.svg"/> </p>

<p align="center">
  <b>English</b> | <a href="README.ja.md">日本語</a>
</p>

# ALVR — High-Clarity OpenXR Desktop Overlay Fork

Stream PC VR games to standalone headsets over Wi-Fi / USB, with a built-in **native-resolution desktop and window overlay** rendered directly as OpenXR hardware composition layers.

> This repository is an independent fork of [alvr-org/ALVR](https://github.com/alvr-org/ALVR) (originally forked from [polygraphene/ALVR](https://github.com/polygraphene/ALVR)).  
> Please report overlay-related issues on this fork's issue tracker rather than upstream ALVR.

---

## Why This Fork?

Traditional SteamVR desktop overlays are rasterized into the game's distorted eye render target and then compressed together with the VR game stream (often with Fixed Foveated Rendering), making small desktop text blurry. Conversely, standalone desktop streamers offer sharp text via compositor quad layers, but cannot be used as an in-game overlay while playing SteamVR titles such as VRChat.

This fork combines both approaches inside ALVR:

- **Native-Resolution Clarity**: Desktop monitors and application windows are captured on the PC into a dedicated D3D11 texture atlas, encoded on a separate NVENC session, decoded by a dedicated second `MediaCodec` decoder on the headset, and presented directly through OpenXR `XrCompositionLayerQuad` / `XrCompositionLayerCylinderKHR` hardware layers (with `GL_SRGB8_ALPHA8`, mipmaps, and `XR_FB_composition_layer_settings` supersampling & sharpening), bypassing SteamVR eye-buffer resampling and FFR.
- **In-Game Overlay UX**: Usable inside SteamVR games (including VRChat) with client-side input masking and server-side hand gesture suppression so clicking, dragging, or scrolling an overlay never leaks into the VR game.
- **Zero Idle Overhead**: Capture and encoding are event-driven and paused when overlays are hidden or static.

---

## Overlay Features

### Display & Capture
- **Multi-Monitor & Window Capture**: Captures monitors via `DXGI Desktop Duplication` (including hybrid iGPU + NVIDIA dGPU setups) and individual windows via `Windows.Graphics.Capture` (WGC).
- **Single-Atlas / Single-Decoder Pipeline**: Packs up to **4 simultaneous panels** into one D3D11 texture atlas encoded by **1 NVENC session** (`HEVC` / `H.264`) and decoded by **1 dedicated overlay decoder** (2 hardware decoders total including the main VR stream, preserving VPU headroom on Quest 2).
- **Hardware Compositor Layers**: Flat (`Quad`) and curved (`CylinderKHR`) panels, sRGB color pipeline (`GL_SRGB8_ALPHA8`), mipmap generation, per-panel opacity (`XR_KHR_composition_layer_color_scale_bias`), and `XR_FB_composition_layer_settings` quality flags.

### Interaction & UI
- **Left-Wrist Watch HUD**: Glance at your left wrist (`0.15–0.65 m`) to view time, HMD/PC battery, Windows master volume & mute controls, Show/Hide All, `+ Panel`, `Keyboard`, `Recenter`, and active panel chips.
- **Per-Panel Floating Toolbar**: Cycle anchor (`World` / `Head` / `LeftWrist` / `RightWrist`), toggle Flat/Curved, resize (`-` / `+`), cycle opacity (`100%` / `85%` / `65%`), toggle interaction lock, switch capture source, toggle keyboard, or close panel.
- **Horizon Auto-Leveling Grab & 3D Laser**: Glowing 3D laser beam + reticle, roll-free horizon-leveled panel placement, thumbstick depth/curvature adjustment while grabbing.
- **Virtual Keyboard & Japanese IME**: On-screen VR keyboard with `Alt+Grave` IME toggle, live Windows IMM32 composition & candidate bar, and system CJK font fallback.
- **Windows Toast Notifications**: Forwards Windows notifications (`UserNotificationListener`) as non-intrusive head-up toasts.
- **Hand Tracking**: Ergonomic index-finger pointing ray and thumb-index pinch click with hysteresis.
- **Persistent Layout**: Saves panel positions, sizes, curvature, anchors, and opacity to `overlay_layout.json`.

---

## Controls

| Action | Controller / Hand Input |
| :--- | :--- |
| **Toggle Overlay Show / Hide** | **Left Grip (Squeeze) + Left Thumbstick Click** (or Wrist Watch `Show All` / `Hide All`) |
| **Open Left-Wrist Watch HUD** | Look toward your left wrist within `0.15–0.65 m` |
| **Left Click / Drag** | **Trigger** (or Hand Tracking thumb-index pinch) |
| **Right Click** | **Left Y** or **Right B** |
| **Scroll** | **Thumbstick** while aiming at a desktop/window panel |
| **Move Panel / Keyboard / Picker** | Hold **Grip (Squeeze)** while aiming |
| **Adjust Distance (while grabbing)** | **Thumbstick Up / Down** |
| **Adjust Curvature (while grabbing)** | **Thumbstick Left / Right** (flat ↔ curved cylinder) |

---

## Compatibility & Requirements

### Headsets
All ALVR-supported OpenXR Android headsets are supported:

| VR Headset | Support | Default Overlay Atlas Cap |
| :---: | :---: | :---: |
| **Quest 2** (Primary test target) | :heavy_check_mark: | `2560×1440 @ 45 fps` |
| **Quest 3 / 3S / Pro** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Pico Neo 3** | :heavy_check_mark: | `2560×1440 @ 45 fps` |
| **Pico 4 / 4 Ultra** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **VIVE Focus 3 / Vision / XR Elite** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Play For Dream YVR 1 / 2 / MR** | :heavy_check_mark: | `2560×1440 @ 60 fps` |
| **Quest 1** | :heavy_check_mark: | `1920×1080 @ 30 fps` |

### PC Host
- **OS**: Windows 10 / 11 (required for the overlay server backend).
- **GPU**: NVIDIA GPU with NVENC support (GTX 1000 series or newer). Hybrid iGPU + NVIDIA dGPU systems are supported.
- **SteamVR**: Required as in upstream ALVR.
- **Extensibility**: Overlay server subsystems are abstracted behind traits (`CaptureBackend`, `EncoderBackend`, `InputInjector`, `SystemStatusBackend`, `NotificationBackend`) in `alvr/overlay_server` so Linux / AMD / Intel backends can be plugged in later.

---

## Architecture

To keep diffs against upstream ALVR minimal, overlay functionality is isolated into three dedicated workspace crates:

| Crate / File | Responsibility |
| :--- | :--- |
| `alvr/overlay_protocol` | Wire protocol (`OverlayClientPacket`, `OverlayServerPacket`), panel/atlas/IME/system-status/notification types |
| `alvr/overlay_server` | Backend traits, `AtlasPacker`, `FramePacer`, Annex-B NAL parser, Win32 DXGI DD + WGC capture, NVENC FFI, Win32 input & IMM32 IME, WASAPI volume/battery, WinRT notifications |
| `alvr/overlay_client` | Quad/Cylinder raycasting, `InputMaskState`, `OverlayManager`, SDF UI canvas (`ui_canvas.rs`) & widgets (`ui_widgets.rs`), layout persistence |
| `alvr/graphics/src/overlay.rs` | `OverlayAtlasRenderer` (OES → sRGB mipmapped swapchain) and `OverlayUiRenderer` (`wgpu` staging → FBO render pass, UBWC-safe on Adreno) |
| `alvr/client_openxr/src/overlay.rs` | Dedicated 2nd `MediaCodec` decoder, OpenXR `Quad` / `CylinderKHR` + `XR_FB_composition_layer_settings` + `XR_KHR_composition_layer_color_scale_bias` submission |

---

## Build from Source

### Prerequisites (Windows Host + Android Client)
- Rust toolchain (managed via `rust-toolchain.toml`)
- Visual Studio Build Tools / C++ toolchain, `cmake`, `pkg-config`, `unzip`
- JDK 21 (`JAVA_HOME`), Android SDK (`ANDROID_HOME`), Android NDK r26 (`ANDROID_NDK_HOME`), `cargo-apk`

### 1. Clone & Initialize Submodules
```bash
git clone --recursive https://github.com/minetake01/ALVR.git
cd ALVR
```
(If already cloned without `--recursive`, run `git submodule update --init --recursive`.)

### 2. Prepare Dependencies
```powershell
cargo xtask prepare-deps --platform windows --ci
cargo xtask prepare-deps --platform android --ci
```

### 3. Build Windows Streamer
```powershell
cargo xtask build-streamer --release
```
Output is placed in `build/alvr_streamer_windows/`. Launch `ALVR Dashboard.exe` (or `ALVR Launcher.exe`) and register the driver in SteamVR.

### 4. Build & Install Android OpenXR Client APK
```powershell
cargo xtask build-client --release
adb install -r build/alvr_client_android/alvr_client_android.apk
```

### 5. Run Overlay Tests
```powershell
# Unit tests (protocol, atlas packer, frame pacer, NAL parser, raycast, input mask, UI widgets)
cargo test -p alvr_overlay_protocol -p alvr_overlay_server -p alvr_overlay_client -p alvr_packets

# Optional live hardware smoke tests (requires interactive Windows session + NVIDIA GPU)
cargo test -p alvr_overlay_server -- --ignored --nocapture
```

---

## Upstream ALVR Documentation

For general ALVR setup, networking, and SteamVR troubleshooting, see the upstream wiki:
- [Installation Guide](https://github.com/alvr-org/ALVR/wiki/Installation-guide)
- [Troubleshooting](https://github.com/alvr-org/ALVR/wiki/Troubleshooting)
- [Building From Source](https://github.com/alvr-org/ALVR/wiki/Building-From-Source)

## License

This project is licensed under the [MIT License](LICENSE), retaining all original ALVR copyright notices (`polygraphene`, `alvr-org`).
