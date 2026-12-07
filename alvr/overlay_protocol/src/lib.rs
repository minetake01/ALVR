use alvr_common::{
    Pose,
    glam::{UVec2, Vec2},
};
use alvr_session::CodecType;
use serde::{Deserialize, Serialize};
use std::time::Duration;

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

/// Metadata describing an available PC capture source.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CaptureSourceInfo {
    pub id: CaptureSourceId,
    pub title: String,
    pub resolution: UVec2,
    pub is_primary: bool,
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
    /// Curved cylindrical screen. Runtimes without `XR_KHR_composition_layer_cylinder`
    /// render this panel as a flat Quad using the same width/height.
    Cylinder { radius: f32 },
}

/// Per-panel spatial and visual configuration (persisted on client/session).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OverlayPanelConfig {
    pub id: OverlayId,
    pub source_id: CaptureSourceId,
    pub visible: bool,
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

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeCandidateState {
    pub composition: String,
    pub cursor_pos: u32,
    pub candidates: Vec<String>,
    pub selected_index: u32,
    pub is_open: bool,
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
    pub pc_plugged_in: Option<bool>,
    pub audio: AudioDeviceVolume,
    pub local_time_hhmm: String,
}

/// Live ALVR pipeline metrics (mirrors ALVR Dashboard Statistics).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamMetricsSnapshot {
    pub client_fps: f32,
    pub server_fps: f32,
    pub total_latency_ms: f32,
    pub game_latency_ms: f32,
    pub server_compositor_ms: f32,
    pub encode_latency_ms: f32,
    pub network_latency_ms: f32,
    pub decode_latency_ms: f32,
    pub client_compositor_ms: f32,
    pub video_bitrate_mbps: f32,
    pub throughput_mbps: f32,
    pub video_packets_per_sec: u32,
}

/// Overlay control packets sent reliably from PC server to VR client.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum OverlayServerPacket {
    DecoderConfig(OverlayDecoderConfig),
    AtlasLayout(AtlasLayout),
    AvailableSources(Vec<CaptureSourceInfo>),
    ImeState(ImeCandidateState),
    SystemStatus(HostSystemStatus),
    StreamMetrics(StreamMetricsSnapshot),
    Notification(HostNotification),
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
    ImeAction {
        select_candidate: Option<u32>,
        commit: bool,
        cancel: bool,
    },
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
                        x: 1936,
                        y: 0,
                        width: 624,
                        height: 720,
                    },
                    source_resolution: UVec2::new(1248, 1440),
                },
            ],
        });

        let json = serde_json::to_string(&packet).unwrap();
        let decoded: OverlayServerPacket = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, packet);
    }

    #[test]
    fn client_packet_roundtrip() {
        let packet = OverlayClientPacket::Pointer(OverlayPointerEvent::Button {
            overlay_id: OverlayId(1),
            uv: Vec2::new(0.25, 0.75),
            button: MouseButton::Left,
            pressed: true,
        });

        let json = serde_json::to_string(&packet).unwrap();
        let decoded: OverlayClientPacket = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, packet);
    }
}
