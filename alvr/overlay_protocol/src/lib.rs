use alvr_common::{
    Pose,
    glam::{UVec2, Vec2},
};
use alvr_session::CodecType;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

/// Multiplexed ALVR stream ID dedicated to overlay atlas video frames.
pub const OVERLAY_VIDEO: u16 = 6;

/// Unique identifier for a floating overlay panel in VR space.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OverlayId(pub u32);

/// Capture source backing an overlay panel.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CaptureSourceId {
    Monitor { index: u32, device_name: String },
    Window { hwnd: u64 },
}

/// Per-monitor resolution capability and baseline state reported by the PC host.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MonitorResolutionState {
    /// Original (baseline) monitor resolution before ALVR temporarily modified it.
    /// Equal to `CaptureSourceInfo::resolution` when unmodified.
    pub original_resolution: UVec2,
    /// Same-aspect supported resolutions at or above `original_resolution`, sorted ascending.
    pub available_resolutions: Vec<UVec2>,
}

/// Metadata describing an available PC capture source.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CaptureSourceInfo {
    pub id: CaptureSourceId,
    pub title: String,
    pub resolution: UVec2,
    pub is_primary: bool,
    /// Present for physical monitors whose display modes can be queried/adjusted on the host.
    #[serde(default)]
    pub monitor_resolution: Option<MonitorResolutionState>,
}

/// Pixel rectangle within the packed overlay video atlas.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Layout mapping one overlay panel to its region inside the encoded video atlas.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AtlasTileLayout {
    pub overlay_id: OverlayId,
    pub source_id: CaptureSourceId,
    pub atlas_rect: AtlasRect,
    pub source_resolution: UVec2,
}

/// Complete atlas layout matching a given `layout_version`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AtlasLayout {
    pub layout_version: u64,
    pub atlas_resolution: UVec2,
    pub tiles: Vec<AtlasTileLayout>,
}

/// Header prepended to every encoded overlay video packet on `OVERLAY_VIDEO`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OverlayVideoPacketHeader {
    pub timestamp: Duration,
    pub layout_version: u64,
    pub is_idr: bool,
}

/// Codec and CSD configuration for initializing the client's overlay video decoder.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct OverlayDecoderConfig {
    pub codec: CodecType,
    pub atlas_resolution: UVec2,
    pub config_buffer: Vec<u8>,
}

/// Reference frame to which an overlay panel is attached.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayAnchor {
    World,
    Head,
    LeftWrist,
    RightWrist,
}

/// Surface geometry of an overlay composition layer.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum OverlayShape {
    Quad,
    /// Curved cylindrical screen parameterized by its horizontal arc angle in radians.
    /// Runtimes without `XR_KHR_composition_layer_cylinder` render this panel as a flat Quad
    /// using the same width/height.
    Cylinder { central_angle: f32 },
}

/// Per-panel spatial and visual configuration (persisted on client/session).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OverlayPanelConfig {
    pub id: OverlayId,
    pub source_id: CaptureSourceId,
    pub anchor: OverlayAnchor,
    pub local_pose: Pose,
    pub width_meters: f32,
    pub shape: OverlayShape,
    pub opacity: f32,
    pub interactive: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum OverlayPointerEvent {
    Move {
        overlay_id: OverlayId,
        uv: Vec2,
    },
    Button {
        overlay_id: OverlayId,
        uv: Vec2,
        button: MouseButton,
        pressed: bool,
    },
    Scroll {
        overlay_id: OverlayId,
        uv: Vec2,
        delta_x: f32,
        delta_y: f32,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum OverlayKeyEvent {
    VirtualKey { vk: u16, pressed: bool },
    UnicodeChar(char),
    Text(String),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioDeviceVolume {
    pub master_volume: f32,
    pub muted: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HostNotification {
    pub id: u64,
    pub app_name: String,
    pub title: String,
    pub body: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct HostSystemStatus {
    pub pc_battery_percent: Option<u8>,
    pub audio: AudioDeviceVolume,
    pub local_time_hhmm: String,
    pub local_time_hhmmss: String,
    pub local_date: String,
}

/// Update frequency for the live ALVR Telemetry overlay panel.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TelemetryRefreshRate {
    /// 0.5 Hz (every 2000 ms)
    Hz05,
    /// 1 Hz (every 1000 ms)
    Hz1,
    /// 2 Hz (every 500 ms, default)
    #[default]
    Hz2,
    /// 4 Hz (every 250 ms)
    Hz4,
    /// 10 Hz (every 100 ms)
    Hz10,
}

impl TelemetryRefreshRate {
    pub fn interval_ms(self) -> u32 {
        match self {
            Self::Hz05 => 2000,
            Self::Hz1 => 1000,
            Self::Hz2 => 500,
            Self::Hz4 => 250,
            Self::Hz10 => 100,
        }
    }

    pub fn interval(self) -> std::time::Duration {
        std::time::Duration::from_millis(self.interval_ms() as u64)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hz05 => "0.5 Hz",
            Self::Hz1 => "1 Hz",
            Self::Hz2 => "2 Hz",
            Self::Hz4 => "4 Hz",
            Self::Hz10 => "10 Hz",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Hz05 => Self::Hz1,
            Self::Hz1 => Self::Hz2,
            Self::Hz2 => Self::Hz4,
            Self::Hz4 => Self::Hz10,
            Self::Hz10 => Self::Hz05,
        }
    }
}

/// Live ALVR pipeline metrics (mirrors ALVR Dashboard Statistics).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamMetricsSnapshot {
    pub client_fps: f32,
    pub server_fps: f32,
    pub total_latency_ms: f32,
    pub game_latency_ms: f32,
    pub encode_latency_ms: f32,
    pub network_latency_ms: f32,
    pub decode_latency_ms: f32,
    pub client_compositor_ms: f32,
    pub video_bitrate_mbps: f32,
    pub throughput_mbps: f32,
    pub video_packets_per_sec: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyboardMode {
    /// 75% compact keyboard with inverted-T arrows nestled in the bottom-right corner and optional
    /// standalone floating Numpad overlay.
    #[default]
    Compact,
    /// Full-size 100% keyboard with dedicated navigation/arrow cluster and integrated numpad.
    FullSize,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyboardLayout {
    #[default]
    Ansi,
    Jis,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RightClickMode {
    /// Touch A/X + Pull Trigger (standard Quest Touch modifier) or direct B/Y.
    #[default]
    TouchModTrigger,
    /// Press A/X + Pull Trigger (avoids accidental capacitive touch) or direct B/Y.
    ClickModTrigger,
    /// Direct B/Y button only.
    DirectSecondary,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DominantHand {
    /// Right-handed: Wrist Watch sits on the Left wrist.
    #[default]
    Right,
    /// Left-handed: Wrist Watch sits on the Right wrist.
    Left,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlanceSensitivity {
    Tight,
    #[default]
    Normal,
    Wide,
}

/// Controls how world-anchored overlays and floating UI orient relative to the horizon vs. head.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrientationMode {
    /// Horizon-leveled when upright; smoothly follows head pitch and roll when lying down
    /// (looking steeply up/down or tilting head sideways).
    #[default]
    Auto,
    /// Always leveled to world horizon (vertical up, no roll).
    Horizon,
    /// Always follows full 3D head orientation (gaze direction and roll).
    HeadAligned,
}

impl GlanceSensitivity {
    /// Cosine of the half-angle gaze cone required to reveal the wrist watch.
    pub fn enter_dot_threshold(self) -> f32 {
        match self {
            Self::Tight => 0.970,  // ~14° half-angle
            Self::Normal => 0.951, // ~18° half-angle
            Self::Wide => 0.914,   // ~24° half-angle
        }
    }

    /// Cosine of the wider hysteresis half-angle cone that keeps an already-visible watch open
    /// while reading or glancing up to its quick menu.
    pub fn maintain_dot_threshold(self) -> f32 {
        match self {
            Self::Tight => 0.934,  // ~21° half-angle
            Self::Normal => 0.899, // ~26° half-angle
            Self::Wide => 0.848,   // ~32° half-angle
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotifPosition {
    #[default]
    TopRight,
    TopCenter,
    BottomCenter,
}

/// Curated opt-in local speech-to-text models downloadable on demand on the PC host.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VoiceModelId {
    WhisperSmallQ5,
    WhisperLargeV3TurboQ5,
    KotobaWhisperV2,
    Phonon2En,
    Phonon25Multi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceModelEngine {
    WhisperCpp,
    Phonon,
}

impl VoiceModelId {
    pub const ALL: &'static [Self] = &[
        Self::WhisperSmallQ5,
        Self::WhisperLargeV3TurboQ5,
        Self::KotobaWhisperV2,
        Self::Phonon25Multi,
        Self::Phonon2En,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::WhisperSmallQ5 => "Whisper Small (Q5_1)",
            Self::WhisperLargeV3TurboQ5 => "Whisper Large-v3-Turbo (Q5_0)",
            Self::KotobaWhisperV2 => "Kotoba-Whisper v2.0 (Japanese)",
            Self::Phonon2En => "Phonon-2 (English)",
            Self::Phonon25Multi => "Phonon-2.5 (Multilingual)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::WhisperSmallQ5 => "Whisper Small",
            Self::WhisperLargeV3TurboQ5 => "Whisper Turbo",
            Self::KotobaWhisperV2 => "Kotoba-Whisper",
            Self::Phonon2En => "Phonon-2 EN",
            Self::Phonon25Multi => "Phonon-2.5",
        }
    }

    pub fn size_label(self) -> &'static str {
        match self {
            Self::WhisperSmallQ5 => "~190 MB",
            Self::WhisperLargeV3TurboQ5 => "~547 MB",
            Self::KotobaWhisperV2 => "~1.5 GB",
            Self::Phonon2En => "~164 MB",
            Self::Phonon25Multi => "~164 MB",
        }
    }

    pub fn languages_label(self) -> &'static str {
        match self {
            Self::WhisperSmallQ5 => "Multilingual (JP/EN)",
            Self::WhisperLargeV3TurboQ5 => "Multilingual (JP/EN)",
            Self::KotobaWhisperV2 => "Japanese",
            Self::Phonon2En => "English",
            Self::Phonon25Multi => "25 Languages (JP/EN)",
        }
    }

    pub fn engine(self) -> VoiceModelEngine {
        match self {
            Self::WhisperSmallQ5 | Self::WhisperLargeV3TurboQ5 | Self::KotobaWhisperV2 => {
                VoiceModelEngine::WhisperCpp
            }
            Self::Phonon2En | Self::Phonon25Multi => VoiceModelEngine::Phonon,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::WhisperSmallQ5 => "ggml-small-q5_1.bin",
            Self::WhisperLargeV3TurboQ5 => "ggml-large-v3-turbo-q5_0.bin",
            Self::KotobaWhisperV2 => "ggml-kotoba-whisper-v2.0.bin",
            Self::Phonon2En => "phonon-2",
            Self::Phonon25Multi => "phonon-2.5",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceLanguage {
    #[default]
    Auto,
    Japanese,
    English,
}

impl VoiceLanguage {
    pub fn whisper_code(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Japanese => "ja",
            Self::English => "en",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub enum VoiceStatus {
    /// Voice input is opted-out (default). Nothing is downloaded or loaded.
    #[default]
    Disabled,
    /// Voice input is enabled, but no model is downloaded/selected yet.
    NeedsModel,
    /// Model or runtime is currently downloading on the PC host.
    Downloading {
        model: VoiceModelId,
        /// `0.0..=1.0`, or negative when total content length is unknown.
        progress: f32,
    },
    /// Ready to record speech on demand.
    Idle { model: VoiceModelId },
    /// Actively capturing microphone audio.
    Listening,
    /// Running local STT inference and typing recognized text.
    Transcribing,
    /// Recoverable error surfaced clearly to VR and Dashboard.
    Error(String),
}

/// Default local offset (meters) of the wrist watch relative to the host wrist grip pose
/// (right-handed reference: left wrist; X is mirrored when left-handed).
pub const DEFAULT_WRIST_OFFSET: [f32; 3] = [-0.012, 0.082, 0.058];

/// Unified overlay configuration shared across ALVR Dashboard, PC Overlay Server, and VR Client.
///
/// Host-side overlay configuration stored on PC in `<config_dir>/overlay_host_config.json`.
///
/// Only PC streamer, Windows integration, and voice STT settings live here; Quest-only UI/input
/// preferences are persisted locally on the headset in `overlay_prefs.json`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct OverlayHostConfig {
    pub max_fps: u32,
    /// Target video bitrate for the overlay stream in Mbps (configurable from ALVR Dashboard).
    pub bitrate_mbps: u32,
    /// Maximum packed atlas resolution (1 single 1080p monitor still encodes at native 1920x1088;
    /// higher caps prevent downscaling when displaying 4K monitors or multiple panels).
    pub max_atlas_resolution: UVec2,
    /// Pre-encode Contrast Adaptive Sharpening (CAS) strength (`0.0..=1.0`).
    pub pre_encode_sharpening: f32,
    /// When enabled, re-applies `optimized_resolutions` to matching Windows monitors when a
    /// headset connects and restores their original modes on disconnect.
    pub auto_apply_optimized_resolution: bool,
    /// When enabled, temporarily adjusts each monitor's Windows DPI scaling (to the nearest 25%
    /// step) proportionally when ALVR changes its resolution, restoring it on disconnect.
    pub auto_adjust_dpi_scaling: bool,
    /// Per-monitor (`device_name`) resolution chosen by the VR toolbar "optimize resolution"
    /// button. Cleared per monitor when restored from VR or reset in the Dashboard.
    pub optimized_resolutions: BTreeMap<String, UVec2>,
    /// Overrides the headset's estimated pixels-per-degree used by the VR toolbar's
    /// "optimize resolution" suggestion. `None` uses the built-in per-device estimate.
    pub custom_ppd: Option<f32>,
    /// Forwards Windows toast notifications into VR.
    pub notifications_enabled: bool,
    /// Opt-in voice dictation switch. Defaults to `false`; nothing is ever downloaded until enabled
    /// and a model is explicitly downloaded by the user.
    pub voice_enabled: bool,
    pub voice_model: Option<VoiceModelId>,
    pub voice_language: VoiceLanguage,
    pub voice_mic_device: Option<String>,
}

impl Default for OverlayHostConfig {
    fn default() -> Self {
        Self::new(45)
    }
}

impl OverlayHostConfig {
    pub fn new(default_max_fps: u32) -> Self {
        Self {
            max_fps: default_max_fps.clamp(30, 60),
            bitrate_mbps: 40,
            max_atlas_resolution: UVec2::new(3840, 2160),
            pre_encode_sharpening: 0.50,
            auto_apply_optimized_resolution: true,
            auto_adjust_dpi_scaling: false,
            optimized_resolutions: BTreeMap::new(),
            custom_ppd: None,
            notifications_enabled: true,
            voice_enabled: false,
            voice_model: None,
            voice_language: VoiceLanguage::Auto,
            voice_mic_device: None,
        }
    }
}

/// Overlay control packets sent reliably from PC server to VR client.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum OverlayServerPacket {
    DecoderConfig(OverlayDecoderConfig),
    AtlasLayout(AtlasLayout),
    AvailableSources(Vec<CaptureSourceInfo>),
    SystemStatus(HostSystemStatus),
    StreamMetrics(StreamMetricsSnapshot),
    Notification(HostNotification),
    HostConfig(OverlayHostConfig),
    VoiceStatus(VoiceStatus),
    Error(String),
}

/// Overlay control packets sent reliably from VR client to PC server.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum OverlayClientPacket {
    RequestSources,
    RequestIdr,
    SetActiveTiles {
        tiles: Vec<(OverlayId, CaptureSourceId)>,
        max_atlas_resolution: UVec2,
        max_fps: u32,
    },
    SetStreamingActive(bool),
    Pointer(OverlayPointerEvent),
    Key(OverlayKeyEvent),
    SetMasterVolume {
        volume: f32,
        muted: bool,
    },
    /// Informs the server which hands are currently interacting with an overlay so server-side
    /// hand-tracking gesture synthesis does not leak clicks into SteamVR games.
    SetHandOverlayCapture {
        left: bool,
        right: bool,
    },
    /// Syncs VR preference edits back to PC `overlay_host_config.json`.
    UpdateHostConfig(OverlayHostConfig),
    /// Starts or stops push-to-toggle voice dictation on the PC host (only when opted in).
    VoiceToggle,
    /// Sets the target update interval (milliseconds) for server-pushed `StreamMetrics` snapshots.
    SetMetricsIntervalMs(u32),
    /// Asks the host to adjust a monitor to the best supported resolution for `target_width`
    /// (bounded below by the monitor's original resolution and above by `max_resolution`).
    /// The original resolution (and DPI scaling) is restored on disconnect.
    SetMonitorResolution {
        device_name: String,
        target_width: u32,
        max_resolution: UVec2,
    },
    /// Restores a monitor to its original resolution (and DPI scaling) and forgets its saved
    /// optimized resolution.
    RestoreMonitorResolution { device_name: String },
}

/// Estimated angular resolution (pixels per degree) of a headset, used to derive the desktop
/// resolution a panel can actually resolve.
pub fn headset_pixels_per_degree(platform_name: &str) -> f32 {
    // Quest 3: 2064 px / 110° hFOV per eye ≈ 25 PPD (Meta "Compare devices"). Others are
    // estimates from panel resolution and FOV, since clients cannot query PPD at runtime.
    match platform_name {
        "Quest 3" => 25.0,
        "Quest Pro" => 22.0,
        "Quest 2" | "Quest 3S" => 20.0,
        "Quest 1" => 15.0,
        _ => 20.0,
    }
}

/// Valid range for a user-provided PPD override.
pub const CUSTOM_PPD_RANGE: std::ops::RangeInclusive<f32> = 8.0..=60.0;

/// Multiplier above the bare PPD estimate so encoding/resampling losses don't blur text.
pub const OPTIMAL_RESOLUTION_HEADROOM: f32 = 1.25;

/// Horizontal angular span (degrees) subtended by a panel of arc/flat width `width_m` seen at
/// `distance_m` from its center.
pub fn panel_horizontal_fov_deg(width_m: f32, distance_m: f32, shape: OverlayShape) -> f32 {
    let width = width_m.max(0.0);
    let distance = distance_m.max(0.1);
    let half_angle_rad = match shape {
        OverlayShape::Quad => (width * 0.5 / distance).atan(),
        OverlayShape::Cylinder { central_angle } if central_angle > 1e-4 => {
            let radius = width / central_angle;
            let half = central_angle * 0.5;
            let edge_x = radius * half.sin();
            let edge_z = radius * (1.0 - half.cos());
            edge_x.atan2((distance - edge_z).max(0.05))
        }
        OverlayShape::Cylinder { .. } => (width * 0.5 / distance).atan(),
    };
    (2.0 * half_angle_rad).to_degrees()
}

/// Desktop width (pixels) needed for a panel of `width_m` meters seen at `distance_m` to use
/// the headset's full angular resolution.
pub fn optimal_desktop_width(
    ppd: f32,
    width_m: f32,
    distance_m: f32,
    shape: OverlayShape,
) -> u32 {
    let fov_deg = panel_horizontal_fov_deg(width_m, distance_m, shape);
    (ppd * fov_deg * OPTIMAL_RESOLUTION_HEADROOM).round() as u32
}

/// Returns true if two resolutions share the same aspect ratio within a 1% tolerance
/// (e.g. 1366x768 vs 16:9).
pub fn same_aspect_ratio(a: UVec2, b: UVec2) -> bool {
    if a.x == 0 || a.y == 0 || b.x == 0 || b.y == 0 {
        return false;
    }
    let lhs = a.x as u64 * b.y as u64;
    let rhs = a.y as u64 * b.x as u64;
    lhs.abs_diff(rhs) * 100 <= rhs
}

/// Chooses the best supported resolution for a monitor whose original (baseline) resolution is
/// `original`, targeting at least `target_width` desktop pixels without exceeding `max_resolution`
/// and never dropping below `original`.
pub fn pick_optimal_resolution(
    available: &[UVec2],
    original: UVec2,
    target_width: u32,
    max_resolution: UVec2,
) -> Option<UVec2> {
    if original.x == 0 || original.y == 0 {
        return None;
    }
    let mut candidates: Vec<UVec2> = available
        .iter()
        .copied()
        .filter(|r| same_aspect_ratio(*r, original))
        .filter(|r| r.x >= original.x && r.y >= original.y)
        .filter(|r| r.x <= max_resolution.x && r.y <= max_resolution.y)
        .collect();
    if original.x <= max_resolution.x
        && original.y <= max_resolution.y
        && !candidates.contains(&original)
    {
        candidates.push(original);
    }
    candidates.sort_by_key(|r| (r.x, r.y));
    candidates.dedup();
    candidates
        .iter()
        .copied()
        .find(|r| r.x >= target_width)
        .or_else(|| candidates.last().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimal_width_for_default_and_curved_panels() {
        // Default ALVR panel: 1.35 m wide at 1.35 m (≈53°).
        let q3 = optimal_desktop_width(
            headset_pixels_per_degree("Quest 3"),
            1.35,
            1.35,
            OverlayShape::Quad,
        );
        let q2 = optimal_desktop_width(
            headset_pixels_per_degree("Quest 2"),
            1.35,
            1.35,
            OverlayShape::Quad,
        );
        assert!((1600..1700).contains(&q3), "{q3}");
        assert!((1290..1350).contains(&q2), "{q2}");
        // Bigger panel at the same distance needs more pixels.
        assert!(optimal_desktop_width(25.0, 2.0, 1.35, OverlayShape::Quad) > q3);
        // Curving the panel around the viewer wraps edges closer, increasing angular width.
        let curved = optimal_desktop_width(
            25.0,
            1.35,
            1.35,
            OverlayShape::Cylinder {
                central_angle: 0.9,
            },
        );
        assert!(curved > q3, "curved={curved}, flat={q3}");
    }

    #[test]
    fn pick_optimal_resolution_scales_up_and_down_bounded_by_original() {
        let modes = [
            UVec2::new(1920, 1080),
            UVec2::new(2560, 1440),
            UVec2::new(3840, 2160),
        ];
        let orig = UVec2::new(1920, 1080);
        let cap = UVec2::new(3840, 2160);

        // Small target stays at original (never drops below original).
        assert_eq!(pick_optimal_resolution(&modes, orig, 1200, cap), Some(orig));
        // Mid target picks 1440p.
        assert_eq!(
            pick_optimal_resolution(&modes, orig, 2400, cap),
            Some(UVec2::new(2560, 1440))
        );
        // Large target picks 4K.
        assert_eq!(
            pick_optimal_resolution(&modes, orig, 3500, cap),
            Some(UVec2::new(3840, 2160))
        );
        // Capped by max_resolution.
        assert_eq!(
            pick_optimal_resolution(&modes, orig, 3500, UVec2::new(2560, 1440)),
            Some(UVec2::new(2560, 1440))
        );
    }

    #[test]
    fn server_packet_roundtrip() {
        let packet = OverlayServerPacket::AtlasLayout(AtlasLayout {
            layout_version: 7,
            atlas_resolution: UVec2::new(2560, 1440),
            tiles: vec![
                AtlasTileLayout {
                    overlay_id: OverlayId(1),
                    source_id: CaptureSourceId::Monitor {
                        index: 0,
                        device_name: r"\\.\DISPLAY1".to_owned(),
                    },
                    atlas_rect: AtlasRect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    source_resolution: UVec2::new(1920, 1080),
                },
                AtlasTileLayout {
                    overlay_id: OverlayId(2),
                    source_id: CaptureSourceId::Window { hwnd: 0x1234 },
                    atlas_rect: AtlasRect {
                        x: 1920,
                        y: 0,
                        width: 640,
                        height: 480,
                    },
                    source_resolution: UVec2::new(640, 480),
                },
            ],
        });
        let encoded = serde_json::to_vec(&packet).unwrap();
        let decoded: OverlayServerPacket = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, packet);
    }

    #[test]
    fn client_packet_roundtrip() {
        let packet = OverlayClientPacket::Pointer(OverlayPointerEvent::Scroll {
            overlay_id: OverlayId(3),
            uv: Vec2::new(0.25, 0.75),
            delta_x: 0.0,
            delta_y: -1.5,
        });
        let encoded = serde_json::to_vec(&packet).unwrap();
        let decoded: OverlayClientPacket = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, packet);
    }

    #[test]
    fn host_config_defaults_to_opt_in_voice_disabled() {
        let cfg = OverlayHostConfig::default();
        assert!(!cfg.voice_enabled);
        assert!(cfg.voice_model.is_none());
        assert_eq!(cfg.max_fps, 45);
        assert!(cfg.notifications_enabled);
    }
}
