//! Stand-in for the PC streamer: answers the overlay protocol with fixed capture sources, a
//! packed atlas layout and synthetic status/metrics, so the client UI runs without a connection.

use alvr_common::glam::UVec2;
use alvr_overlay_protocol::{
    AtlasLayout, AtlasRect, AtlasTileLayout, AudioDeviceVolume, CaptureSourceId, CaptureSourceInfo,
    HostNotification, HostSystemStatus, OverlayClientPacket, OverlayServerPacket,
    StreamMetricsSnapshot,
};

pub const ATLAS_PADDING: u32 = 16;

pub fn sources() -> Vec<CaptureSourceInfo> {
    vec![
        CaptureSourceInfo {
            id: CaptureSourceId::Monitor {
                index: 0,
                device_name: r"\\.\DISPLAY1".into(),
            },
            title: "Display 1".into(),
            resolution: UVec2::new(1920, 1080),
            is_primary: true,
            monitor_resolution: None,
        },
        CaptureSourceInfo {
            id: CaptureSourceId::Monitor {
                index: 1,
                device_name: r"\\.\DISPLAY2".into(),
            },
            title: "Display 2".into(),
            resolution: UVec2::new(1280, 1024),
            is_primary: false,
            monitor_resolution: None,
        },
        CaptureSourceInfo {
            id: CaptureSourceId::Window { hwnd: 0x1001 },
            title: "メモ帳 - Notepad".into(),
            resolution: UVec2::new(960, 720),
            is_primary: false,
            monitor_resolution: None,
        },
        CaptureSourceInfo {
            id: CaptureSourceId::Window { hwnd: 0x1002 },
            title: "Visual Studio Code".into(),
            resolution: UVec2::new(1600, 900),
            is_primary: false,
            monitor_resolution: None,
        },
    ]
}

pub fn source_info(id: &CaptureSourceId) -> Option<CaptureSourceInfo> {
    sources().into_iter().find(|s| &s.id == id)
}

/// Pointer, key and other client packets seen by the server, kept for the agent to inspect.
#[derive(Default)]
pub struct FakeServer {
    layout_version: u64,
    pub atlas: Option<AtlasLayout>,
    pub streaming: bool,
    pub volume: AudioDeviceVolume,
    pub received: Vec<OverlayClientPacket>,
    pub metrics_interval: std::time::Duration,
    next_notification_id: u64,
}

impl FakeServer {
    pub fn new() -> Self {
        Self {
            volume: AudioDeviceVolume {
                master_volume: 0.6,
                muted: false,
            },
            metrics_interval: std::time::Duration::from_millis(500),
            ..Default::default()
        }
    }

    /// Packets the real server sends right after the overlay channel opens.
    pub fn initial_packets(&self) -> Vec<OverlayServerPacket> {
        vec![
            OverlayServerPacket::AvailableSources(sources()),
            OverlayServerPacket::SystemStatus(self.system_status()),
        ]
    }

    pub fn system_status(&self) -> HostSystemStatus {
        HostSystemStatus {
            pc_battery_percent: Some(76),
            audio: self.volume,
            local_time_hhmm: "12:34".into(),
            local_time_hhmmss: "12:34:56".into(),
            local_date: "12/09 Wed".into(),
        }
    }

    pub fn metrics(&self) -> StreamMetricsSnapshot {
        StreamMetricsSnapshot {
            client_fps: 72.0,
            server_fps: 72.0,
            total_latency_ms: 42.5,
            game_latency_ms: 11.0,
            encode_latency_ms: 4.3,
            network_latency_ms: 6.8,
            decode_latency_ms: 8.2,
            client_compositor_ms: 3.0,
            video_bitrate_mbps: 120.0,
            throughput_mbps: 118.0,
            video_packets_per_sec: 1400,
        }
    }

    pub fn notification(&mut self, app_name: &str, title: &str, body: &str) -> OverlayServerPacket {
        self.next_notification_id += 1;
        OverlayServerPacket::Notification(HostNotification {
            id: self.next_notification_id,
            app_name: app_name.into(),
            title: title.into(),
            body: body.into(),
        })
    }

    pub fn handle(&mut self, packet: OverlayClientPacket) -> Vec<OverlayServerPacket> {
        let mut replies = vec![];
        match &packet {
            OverlayClientPacket::RequestSources => {
                replies.push(OverlayServerPacket::AvailableSources(sources()));
            }
            OverlayClientPacket::SetActiveTiles { tiles, .. } => {
                self.layout_version += 1;
                let layout = pack_atlas(self.layout_version, tiles);
                self.atlas = Some(layout.clone());
                replies.push(OverlayServerPacket::AtlasLayout(layout));
            }
            OverlayClientPacket::SetStreamingActive(active) => self.streaming = *active,
            OverlayClientPacket::SetMasterVolume { volume, muted } => {
                self.volume = AudioDeviceVolume {
                    master_volume: *volume,
                    muted: *muted,
                };
                replies.push(OverlayServerPacket::SystemStatus(self.system_status()));
            }
            OverlayClientPacket::SetMetricsIntervalMs(ms) => {
                self.metrics_interval =
                    std::time::Duration::from_millis(u64::from((*ms).clamp(100, 5000)));
            }
            _ => (),
        }
        self.received.push(packet);
        replies
    }
}

/// Packs tiles left to right in one row, like the server's atlas packer does for small counts.
pub fn pack_atlas(
    layout_version: u64,
    tiles: &[(alvr_overlay_protocol::OverlayId, CaptureSourceId)],
) -> AtlasLayout {
    let mut x = 0;
    let mut height = 0;
    let mut out = vec![];
    for (overlay_id, source_id) in tiles {
        let resolution = source_info(source_id).map_or(UVec2::new(1280, 720), |s| s.resolution);
        out.push(AtlasTileLayout {
            overlay_id: *overlay_id,
            source_id: source_id.clone(),
            atlas_rect: AtlasRect {
                x,
                y: 0,
                width: resolution.x,
                height: resolution.y,
            },
            source_resolution: resolution,
        });
        x += resolution.x + ATLAS_PADDING;
        height = height.max(resolution.y);
    }

    AtlasLayout {
        layout_version,
        atlas_resolution: UVec2::new(x.saturating_sub(ATLAS_PADDING).max(16), height.max(16)),
        tiles: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_overlay_protocol::OverlayId;

    #[test]
    fn atlas_tiles_do_not_overlap() {
        let tiles: Vec<_> = sources()
            .into_iter()
            .enumerate()
            .map(|(i, s)| (OverlayId(i as u32 + 1), s.id))
            .collect();
        let layout = pack_atlas(1, &tiles);
        for pair in layout.tiles.windows(2) {
            assert!(pair[0].atlas_rect.x + pair[0].atlas_rect.width <= pair[1].atlas_rect.x);
        }
        let last = layout.tiles.last().unwrap().atlas_rect;
        assert_eq!(last.x + last.width, layout.atlas_resolution.x);
    }

    #[test]
    fn active_tiles_produce_layout_reply() {
        let mut server = FakeServer::new();
        let replies = server.handle(OverlayClientPacket::SetActiveTiles {
            tiles: vec![(OverlayId(1), sources()[0].id.clone())],
            max_atlas_resolution: UVec2::new(2560, 1440),
            max_fps: 60,
        });
        assert!(matches!(replies[0], OverlayServerPacket::AtlasLayout(_)));
        assert_eq!(server.atlas.as_ref().unwrap().tiles.len(), 1);
    }
}
