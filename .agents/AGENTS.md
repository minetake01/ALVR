# ALVR overlay fork — AI test environment

Scope: overlay UI interaction and visual checks (`alvr/overlay_client`, `alvr/client_openxr/src/overlay.rs`, `alvr/overlay_server`). Target headset: Meta Quest 2 (Horizon OS v210; proximity sensor is taped, it can run off-face).

## Tools

- `metavr` (Meta VR CLI, installed to `%USERPROFILE%\.metavr\bin` and on the user PATH) — the workspace MCP server in `.agents/mcp_config.json`. Install with `iwr -useb https://developers.meta.com/vr/install-cli/windows/ | iex`, then `metavr tools install xrsim` and `metavr tools install xroperator`. It federates the Meta XR Operator tools (`xr_openxr_*`) and the harness's own tools (`xr_overlay_*`), so no other server is needed.
- Meta XR Operator standalone bundle: `%APPDATA%\metavr\tools\meta-xr-operator\<version>\` (`metavr tools update xroperator`).
- Meta XR Simulator: `%APPDATA%\metavr\tools\xrsim\` (`metavr xrsim ...`). Only the overlay harness runs on it; the real ALVR client is GLES/Android-only.
- Skills in `.agents/skills/` (from meta-quest/agentic-tools): `metavr-cli`, `hz-vr-debug`, `hz-xr-simulator-control`, `hz-quest-verify-first`, `hz-perfetto-debug`.

## Test loop

Work from the cheapest level up. Most overlay UI changes are fully covered by levels 1–2.

### 1. Headless (no device)

`cargo test -p alvr_overlay_client -p alvr_overlay_harness`

### 2. Overlay harness on Meta XR Simulator (no headset)

`alvr/overlay_harness` runs the real `OverlayManager` (all UI surfaces, laser, hit testing, animations) as a desktop OpenXR D3D11 app with a fake PC server. Desktop panels show a labeled test pattern; the last click on each panel is drawn with its UV, and typed keys are echoed on the first panel.

```powershell
.\tools\ai-test\overlay-harness.ps1        # build (release) + launch simulator + harness in background
.\tools\ai-test\overlay-harness.ps1 -Stop  # stop both
```

- The script selects the simulator runtime and operator layer for the harness process only (`XR_RUNTIME_JSON`, `XR_API_LAYER_PATH`); the system OpenXR runtime stays SteamVR. Do not run `metavr xrsim runtime activate`.
- It stops the simulator's synthetic room renderer (`synth_env_server`), which otherwise drops the harness to ~5–20 fps and makes short button presses get lost. Check the log (`target\overlay_harness.log`, line `NN fps`) if inputs seem ignored.
- Each run starts from a fresh state (no saved layout). Use `-Persist <dir>` to test layout persistence.

Harness MCP tools (all prefixed `xr_` by federation):

- `xr_overlay_get_state` — visibility, panels and UI surfaces with stage-space poses, and the controller input the harness currently sees.
- `xr_overlay_list_buttons {surface}` — button labels/icons and UV rects on a surface (Toolbar, PanelSettings, WristWatch, WristMenu, SourcePicker, Keyboard, Metrics, GlobalSettings).
- `xr_overlay_aim_pose {surface, u, v[, panel_id]}` — an aim pose (stage space) pointing at a point; `surface: "Panel"` for desktop panels. Feed it to `xr_openxr_set_controller_pose` with `pose_type: "aim"`, `base_space: "stage"`.
- `xr_overlay_server_log` — packets the fake server received since the last call (clicks with UV, keys, volume, tiles).
- `xr_overlay_push_notification {title, body}` — simulate a Windows toast.

Interaction recipes (simulator):

- Show/hide overlay: left `X` twice within 360 ms (`xr_openxr_set_controller_input` with `auto_release`, ~0.25 s apart), or hold left `Grip` and press left `ThumbstickClick`.
- Click: set the aim pose, wait ~0.3 s, `Trigger` 1, wait ~0.3 s, `Trigger` 0. Inputs are sampled once per frame, so a press shorter than a frame can be missed.
- Wrist watch: put the left grip pose near the head, e.g. `[-0.05, 1.45, -0.32]` in stage space (head is at `[0, 1.7, 0]`).
- Screenshot: `xr_openxr_capture_composited_image`.
- Scripted shortcuts: `python tools\ai-test\overlay_click.py <Surface|Panel> <label|icon|u,v> [--shot]` and `python tools\ai-test\mcp_call.py call <tool> '<json>' [sleep <s>] ...` (images go to `target\mcp_images\`).

Simulator limitations: no `XR_KHR_composition_layer_color_scale_bias` or `XR_FB_composition_layer_settings`, so panel opacity/brightness sliders and sharpening have no visible effect. No video decoding: panels show the test pattern, not a captured desktop. Check those on the headset.

### 3. Quest 2 with the real client

```powershell
$env:ANDROID_NDK_ROOT = "$env:ANDROID_HOME\ndk\26.1.10909125"
$env:JAVA_HOME = "C:\Program Files\Java\jdk-21.0.10"
cargo xtask build-client --xr-operator   # -> build\alvr_client_android\alvr_client_android_xr_operator.apk
.\tools\ai-test\quest-setup.ps1 -Install -Launch
```

- `--xr-operator` is debug-only (refused for `--release`); it temporarily edits `alvr/client_openxr/Cargo.toml` and restores it afterwards. Never commit that file in a modified state.
- `quest-setup.ps1` sets `debug.oculus.experimentalEnabled`, the capture-permission prompt, the prox override and `adb forward tcp:8720`. Re-run after a headset reboot; revert with `quest-teardown.ps1`. If an emulator is also attached to adb, pass `-s <serial>` to manual adb commands.
- The overlay needs the PC side: build/run the streamer (`cargo xtask build-streamer`, SteamVR as the active OpenXR runtime) and connect the headset. The harness tools (`xr_overlay_*`) do not exist here; use `xr_openxr_*`, `device_logcat` (filter `ALVR`) and `device_screenshot`.
- `xr_openxr_set_head_pose` does not work on a real headset; move the controllers instead.
- After calling `set_*` tools, call `xr_openxr_release_input_devices` to give control back to the physical controllers.
- Only one app can own host port 8720: stop the harness before forwarding the Quest port.

## Safety

- Do not change the system OpenXR runtime (`metavr xrsim runtime activate`) while SteamVR-based tests are running; the harness script never needs it.
- Do not ship or upload `*_xr_operator.apk`; it opens an automation endpoint on port 8720.
- Ask before `adb uninstall`, factory resets, or store commands.
