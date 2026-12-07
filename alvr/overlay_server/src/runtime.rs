use crate::{
    atlas::{AtlasPacker, FramePacer},
    host_config::{host_config_modified_time, load_host_config, save_host_config},
    traits::{
        CaptureBackend, EncoderBackend, InputInjector, NotificationBackend, SystemStatusBackend,
    },
    voice::VoiceSessionController,
};
use alvr_common::{
    anyhow::Result,
    error,
    glam::UVec2,
    info,
    parking_lot::{Condvar, Mutex},
};
use alvr_overlay_protocol::{
    AtlasLayout, AudioDeviceVolume, CaptureSourceId, OverlayClientPacket, OverlayDecoderConfig,
    OverlayId, OverlayKeyEvent, OverlayPointerEvent, OverlayServerPacket, OverlayVideoPacketHeader,
};
use alvr_session::CodecType;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const DEFAULT_OVERLAY_BITRATE_BPS: u32 = 25_000_000;
const DEFAULT_MAX_FPS: u32 = 60;
const DEFAULT_MAX_ATLAS_RES: UVec2 = UVec2::new(2560, 1440);
const SYSTEM_STATUS_INTERVAL: Duration = Duration::from_secs(2);
const HOST_CONFIG_POLL_INTERVAL: Duration = Duration::from_secs(1);

pub struct OverlayServerCallbacks {
    pub send_control: Arc<dyn Fn(OverlayServerPacket) + Send + Sync>,
    pub send_video: Arc<dyn Fn(OverlayVideoPacketHeader, Vec<u8>) + Send + Sync>,
    pub on_hand_overlay_capture: Arc<dyn Fn(bool, bool) + Send + Sync>,
}

struct SharedCommandQueue {
    commands: VecDeque<OverlayClientPacket>,
    shutdown: bool,
}

/// Manages PC-side overlay capture, atlas compositing, hardware encoding, and OS input injection
/// on a dedicated worker thread isolated from SteamVR's VR compositor loop.
pub struct OverlayServerRuntime {
    queue: Arc<(Mutex<SharedCommandQueue>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl OverlayServerRuntime {
    pub fn start(
        codec: CodecType,
        config_dir: PathBuf,
        callbacks: OverlayServerCallbacks,
        backend_factory: impl FnOnce() -> Result<PlatformBackends> + Send + 'static,
    ) -> Self {
        let queue = Arc::new((
            Mutex::new(SharedCommandQueue {
                commands: VecDeque::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));

        let worker_queue = Arc::clone(&queue);
        let worker = thread::Builder::new()
            .name("alvr-overlay-server".into())
            .spawn(move || {
                match backend_factory() {
                    Ok(backends) => {
                        run_worker(codec, config_dir, callbacks, backends, worker_queue)
                    }
                    Err(e) => {
                        let msg = format!("Overlay server initialization failed: {e:#}");
                        error!("{msg}");
                        (callbacks.send_control)(OverlayServerPacket::Error(msg));
                    }
                }
            })
            .expect("failed to spawn overlay server thread");

        Self {
            queue,
            worker: Some(worker),
        }
    }

    pub fn handle_client_packet(&self, packet: OverlayClientPacket) {
        let (lock, cvar) = &*self.queue;
        let mut q = lock.lock();
        if !q.shutdown {
            q.commands.push_back(packet);
            cvar.notify_one();
        }
    }
}

impl Drop for OverlayServerRuntime {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        {
            let mut q = lock.lock();
            q.shutdown = true;
            cvar.notify_all();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct PlatformBackends {
    pub capture: Box<dyn CaptureBackend>,
    pub encoder: Box<dyn EncoderBackend>,
    pub input: Box<dyn InputInjector>,
    pub system: Box<dyn SystemStatusBackend>,
    pub notifications: Box<dyn NotificationBackend>,
}

fn run_worker(
    codec: CodecType,
    config_dir: PathBuf,
    callbacks: OverlayServerCallbacks,
    mut backends: PlatformBackends,
    queue: Arc<(Mutex<SharedCommandQueue>, Condvar)>,
) {
    let mut packer = AtlasPacker::default();
    let mut pacer = FramePacer::new(DEFAULT_MAX_FPS);
    let mut active_layout: Option<AtlasLayout> = None;
    let mut streaming_active = false;
    let mut has_captured_frame = false;
    let mut last_csd: Option<Vec<u8>> = None;
    let mut max_fps = DEFAULT_MAX_FPS;
    let mut max_atlas_res = DEFAULT_MAX_ATLAS_RES;
    let mut last_status_sent = Instant::now() - SYSTEM_STATUS_INTERVAL;
    let mut last_cfg_poll = Instant::now();
    let mut host_cfg = load_host_config(&config_dir);
    let mut last_cfg_mtime = host_config_modified_time(&config_dir);
    let mut voice_ctrl = VoiceSessionController::new();
    let mut last_voice_status = voice_ctrl.current_status(&config_dir, &host_cfg);
    let epoch = Instant::now();

    // Sync initial host config & voice state to VR client (opt-in voice defaults to Disabled)
    (callbacks.send_control)(OverlayServerPacket::HostConfig(host_cfg.clone()));
    (callbacks.send_control)(OverlayServerPacket::VoiceStatus(last_voice_status.clone()));

    // Proactively send initial available monitors so client can open immediately.
    match backends.capture.enumerate_sources() {
        Ok(sources) => {
            (callbacks.send_control)(OverlayServerPacket::AvailableSources(sources));
        }
        Err(e) => {
            let msg = format!("Overlay source enumeration failed: {e:#}");
            error!("{msg}");
            (callbacks.send_control)(OverlayServerPacket::Error(msg));
        }
    }

    let (lock, cvar) = &*queue;

    loop {
        // Drain pending client commands. When hidden/idle, park until a command arrives so
        // hidden overlays consume 0% GPU/CPU/network.
        let mut pending = Vec::new();
        {
            let mut q = lock.lock();
            if !streaming_active && q.commands.is_empty() && !q.shutdown {
                cvar.wait_for(&mut q, Duration::from_millis(250));
            }
            if q.shutdown {
                break;
            }
            while let Some(cmd) = q.commands.pop_front() {
                pending.push(cmd);
            }
        }

        for cmd in pending {
            match cmd {
                OverlayClientPacket::RequestSources => match backends.capture.enumerate_sources() {
                    Ok(sources) => {
                        (callbacks.send_control)(OverlayServerPacket::AvailableSources(sources));
                    }
                    Err(e) => {
                        let msg = format!("Overlay source enumeration failed: {e:#}");
                        error!("{msg}");
                        (callbacks.send_control)(OverlayServerPacket::Error(msg));
                    }
                },
                OverlayClientPacket::RequestIdr => {
                    pacer.request_idr();
                }
                OverlayClientPacket::SetStreamingActive(active) => {
                    streaming_active = active;
                    if active {
                        pacer.request_idr();
                        // If client turned overlay on without explicitly picking tiles yet,
                        // default to the primary monitor so single-click toggle works immediately.
                        if active_layout.is_none()
                            && let Ok(sources) = backends.capture.enumerate_sources()
                            && let Some(primary) =
                                sources.iter().find(|s| s.is_primary).or_else(|| sources.first())
                        {
                            let requested = vec![(OverlayId(1), primary.id.clone())];
                            if let Err(e) = reconfigure_pipeline(
                                &requested,
                                max_atlas_res,
                                max_fps,
                                codec,
                                &mut packer,
                                &mut pacer,
                                &mut backends,
                                &mut active_layout,
                                &mut last_csd,
                                &callbacks,
                            ) {
                                let msg = format!("Overlay pipeline init failed: {e:#}");
                                error!("{msg}");
                                (callbacks.send_control)(OverlayServerPacket::Error(msg));
                                streaming_active = false;
                            } else {
                                has_captured_frame = false;
                            }
                        }
                    }
                }
                OverlayClientPacket::SetActiveTiles {
                    tiles,
                    max_atlas_resolution,
                    max_fps: requested_fps,
                } => {
                    max_atlas_res = max_atlas_resolution;
                    max_fps = requested_fps.clamp(1, 120);
                    if tiles.is_empty() {
                        active_layout = None;
                        streaming_active = false;
                    } else if let Err(e) = reconfigure_pipeline(
                        &tiles,
                        max_atlas_res,
                        max_fps,
                        codec,
                        &mut packer,
                        &mut pacer,
                        &mut backends,
                        &mut active_layout,
                        &mut last_csd,
                        &callbacks,
                    ) {
                        let msg = format!("Overlay tile reconfigure failed: {e:#}");
                        error!("{msg}");
                        (callbacks.send_control)(OverlayServerPacket::Error(msg));
                        streaming_active = false;
                    } else {
                        has_captured_frame = false;
                    }
                }
                OverlayClientPacket::Pointer(event) => {
                    let overlay_id = match event {
                        OverlayPointerEvent::Move { overlay_id, .. }
                        | OverlayPointerEvent::Button { overlay_id, .. }
                        | OverlayPointerEvent::Scroll { overlay_id, .. } => overlay_id,
                    };
                    if let Some(layout) = &active_layout
                        && let Some(tile) = layout.tiles.iter().find(|t| t.overlay_id == overlay_id)
                        && let Some(rect) = backends.capture.source_desktop_rect(&tile.source_id)
                        && let Err(e) = backends.input.inject_pointer(event, rect)
                    {
                        error!("Overlay pointer injection failed: {e:#}");
                    }
                }
                OverlayClientPacket::Key(event) => {
                    if let Err(e) = backends.input.inject_key(event) {
                        error!("Overlay key injection failed: {e:#}");
                    }
                }
                OverlayClientPacket::UpdateHostConfig(new_cfg) => {
                    host_cfg = new_cfg;
                    if let Err(e) = save_host_config(&config_dir, &host_cfg) {
                        error!("Failed to save overlay host config: {e:#}");
                    }
                    last_cfg_mtime = host_config_modified_time(&config_dir);
                    let vs = voice_ctrl.current_status(&config_dir, &host_cfg);
                    if vs != last_voice_status {
                        last_voice_status = vs.clone();
                        (callbacks.send_control)(OverlayServerPacket::VoiceStatus(vs));
                    }
                }
                OverlayClientPacket::VoiceToggle => {
                    let send_control = Arc::clone(&callbacks.send_control);
                    let q_text = Arc::clone(&queue);
                    voice_ctrl.toggle(
                        config_dir.clone(),
                        &host_cfg,
                        Arc::new(move |status| {
                            (send_control)(OverlayServerPacket::VoiceStatus(status));
                        }),
                        Arc::new(move |text| {
                            let (lock, cvar) = &*q_text;
                            let mut q = lock.lock();
                            if !q.shutdown {
                                q.commands
                                    .push_back(OverlayClientPacket::Key(OverlayKeyEvent::Text(text)));
                                cvar.notify_one();
                            }
                        }),
                    );
                    last_voice_status = voice_ctrl.current_status(&config_dir, &host_cfg);
                }
                OverlayClientPacket::SetMasterVolume { volume, muted } => {
                    if let Err(e) = backends.system.set_master_volume(AudioDeviceVolume {
                        master_volume: volume,
                        muted,
                    }) {
                        error!("Overlay volume update failed: {e:#}");
                    } else {
                        let status = backends.system.query_status();
                        (callbacks.send_control)(OverlayServerPacket::SystemStatus(status));
                        last_status_sent = Instant::now();
                    }
                }
                OverlayClientPacket::SetHandOverlayCapture { left, right } => {
                    (callbacks.on_hand_overlay_capture)(left, right);
                }
            }
        }

        let now = Instant::now();

        // Periodically publish host status (clock, battery, volume) and notifications.
        if now.saturating_duration_since(last_status_sent) >= SYSTEM_STATUS_INTERVAL {
            let status = backends.system.query_status();
            (callbacks.send_control)(OverlayServerPacket::SystemStatus(status));
            last_status_sent = now;
        }
        for notif in backends.notifications.drain_notifications() {
            (callbacks.send_control)(OverlayServerPacket::Notification(notif));
        }

        // Watch for ALVR Dashboard edits to overlay_host_config.json or completed model downloads.
        if now.saturating_duration_since(last_cfg_poll) >= HOST_CONFIG_POLL_INTERVAL {
            last_cfg_poll = now;
            let mtime = host_config_modified_time(&config_dir);
            if mtime != last_cfg_mtime {
                last_cfg_mtime = mtime;
                let updated = load_host_config(&config_dir);
                if updated != host_cfg {
                    host_cfg = updated;
                    (callbacks.send_control)(OverlayServerPacket::HostConfig(host_cfg.clone()));
                }
            }
            if !voice_ctrl.is_busy() {
                let vs = voice_ctrl.current_status(&config_dir, &host_cfg);
                if vs != last_voice_status {
                    last_voice_status = vs.clone();
                    (callbacks.send_control)(OverlayServerPacket::VoiceStatus(vs));
                }
            }
        }

        if !streaming_active {
            continue;
        }

        let Some(layout) = &active_layout else {
            continue;
        };

        // Acquire & composite updated desktop frames (short timeout keeps control loop responsive).
        match backends.capture.acquire_and_composite(8) {
            Ok(true) => {
                has_captured_frame = true;
                pacer.mark_dirty();
            }
            Ok(false) => {}
            Err(e) => {
                let msg = format!("Overlay capture failed: {e:#}");
                error!("{msg}");
                (callbacks.send_control)(OverlayServerPacket::Error(msg));
                streaming_active = false;
                continue;
            }
        }

        if !has_captured_frame {
            continue;
        }

        if let Some(force_idr) = pacer.should_encode(Instant::now()) {
            let tex = backends.capture.atlas_native_texture();
            if tex.is_null() {
                continue;
            }
            match backends.encoder.encode(tex, force_idr) {
                Ok(Some(frame)) => {
                    if let Some(csd) = frame.csd_0
                        && last_csd.as_ref() != Some(&csd)
                    {
                        (callbacks.send_control)(OverlayServerPacket::DecoderConfig(
                            OverlayDecoderConfig {
                                codec: frame.codec,
                                atlas_resolution: layout.atlas_resolution,
                                config_buffer: csd.clone(),
                            },
                        ));
                        last_csd = Some(csd);
                    }

                    let header = OverlayVideoPacketHeader {
                        timestamp: Instant::now().saturating_duration_since(epoch),
                        layout_version: layout.layout_version,
                        is_idr: frame.is_idr,
                    };
                    (callbacks.send_video)(header, frame.payload);
                }
                Ok(None) => {}
                Err(e) => {
                    let msg = format!("Overlay encode failed: {e:#}");
                    error!("{msg}");
                    (callbacks.send_control)(OverlayServerPacket::Error(msg));
                    streaming_active = false;
                }
            }
        }
    }

    info!("Overlay server worker stopped");
}

#[expect(clippy::too_many_arguments)]
fn reconfigure_pipeline(
    requested_tiles: &[(OverlayId, CaptureSourceId)],
    max_atlas_res: UVec2,
    max_fps: u32,
    codec: CodecType,
    packer: &mut AtlasPacker,
    pacer: &mut FramePacer,
    backends: &mut PlatformBackends,
    active_layout: &mut Option<AtlasLayout>,
    last_csd: &mut Option<Vec<u8>>,
    callbacks: &OverlayServerCallbacks,
) -> Result<()> {
    let available = backends.capture.enumerate_sources()?;
    let mut tile_inputs = Vec::with_capacity(requested_tiles.len());
    for (overlay_id, src_id) in requested_tiles {
        let info = available
            .iter()
            .find(|s| &s.id == src_id)
            .ok_or_else(|| alvr_common::anyhow::anyhow!("Capture source {src_id:?} not found"))?;
        tile_inputs.push((*overlay_id, src_id.clone(), info.resolution));
    }

    let layout = packer.pack(&tile_inputs, max_atlas_res)?;
    backends.capture.configure_atlas(&layout)?;

    // Choose bitrate proportionally to atlas resolution (clamped to sensible desktop range).
    let pixels = (layout.atlas_resolution.x as u64) * (layout.atlas_resolution.y as u64);
    let bitrate_bps = if pixels > 1920 * 1080 {
        DEFAULT_OVERLAY_BITRATE_BPS
    } else {
        18_000_000
    };

    backends.encoder.reconfigure(
        backends.capture.native_device(),
        layout.atlas_resolution,
        codec,
        max_fps,
        bitrate_bps,
    )?;

    pacer.set_max_fps(max_fps);
    pacer.request_idr();
    *last_csd = None;

    info!(
        "Configured overlay atlas v{}: {}x{} ({} tiles, {} fps cap, {} Mbps)",
        layout.layout_version,
        layout.atlas_resolution.x,
        layout.atlas_resolution.y,
        layout.tiles.len(),
        max_fps,
        bitrate_bps / 1_000_000
    );

    (callbacks.send_control)(OverlayServerPacket::AtlasLayout(layout.clone()));
    *active_layout = Some(layout);
    Ok(())
}
