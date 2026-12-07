use crate::{
    geometry::{
        HitResult, Ray, face_viewer_horizon_level, intersect_ray_panel, intersect_ray_quad,
        panel_size_meters, resolve_panel_world_pose, spawn_pose_in_front_of_head,
    },
    input_mask::{HandSide, InputMaskState},
    storage,
    ui_widgets::{
        KEYBOARD_TEX_H, KEYBOARD_TEX_W, KeyboardAction, NOTIF_TEX_H, NOTIF_TEX_W, PICKER_TEX_H,
        PICKER_TEX_W, PickerAction, TOOLBAR_TEX_H, TOOLBAR_TEX_W, ToolbarAction, WRIST_TEX_H,
        WRIST_TEX_W, WristAction, build_keyboard_buttons, build_picker_buttons,
        build_toolbar_buttons, build_wrist_buttons, hit_test_buttons, render_keyboard,
        render_notification, render_source_picker, render_toolbar, render_wrist_watch,
    },
};
use alvr_common::{
    Pose,
    glam::{Quat, UVec2, Vec2, Vec3},
};
use alvr_overlay_protocol::{
    AtlasLayout, AtlasRect, CaptureSourceInfo, HostNotification, HostSystemStatus,
    ImeCandidateState, MouseButton, OverlayAnchor, OverlayClientPacket, OverlayId, OverlayKeyEvent,
    OverlayPanelConfig, OverlayPointerEvent, OverlayServerPacket, OverlayShape,
};
use alvr_packets::ButtonEntry;
use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, Instant},
};

const MAX_PANELS: usize = 4;
const MAX_NOTIFICATIONS: usize = 4;
const NOTIFICATION_LIFETIME: Duration = Duration::from_secs(6);
const WRIST_HOLD_VISIBLE: Duration = Duration::from_millis(1400);
const PINCH_PRESS_THRESHOLD_M: f32 = 0.022;
const PINCH_RELEASE_THRESHOLD_M: f32 = 0.032;

const TOOLBAR_SIZE_M: Vec2 = Vec2::new(0.56, 0.064);
const WRIST_SIZE_M: Vec2 = Vec2::new(0.22, 0.15);
const PICKER_SIZE_M: Vec2 = Vec2::new(0.52, 0.42);
const KEYBOARD_SIZE_M: Vec2 = Vec2::new(0.64, 0.28);
const NOTIF_SIZE_M: Vec2 = Vec2::new(0.36, 0.082);

/// Input snapshot for one hand (controller or hand tracking) provided by OpenXR.
#[derive(Clone, Copy, Debug, Default)]
pub struct HandOverlayInput {
    pub aim_pose: Option<Pose>,
    pub wrist_pose: Option<Pose>,
    pub primary_click: bool,
    pub secondary_click: bool,
    pub grab_held: bool,
    pub stick: Vec2,
    pub toggle_button: bool,
    pub hand_pinch_distance_m: Option<f32>,
}

/// Resolved desktop/window overlay panel ready for OpenXR composition layer submission.
#[derive(Clone, Debug)]
pub struct RenderOverlayPanel {
    pub id: OverlayId,
    pub screen_center_pose: Pose,
    pub size_meters: Vec2,
    pub shape: OverlayShape,
    pub opacity: f32,
    pub atlas_rect: AtlasRect,
    pub hovered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSurfaceKind {
    Toolbar,
    WristWatch,
    SourcePicker,
    Keyboard,
    Notification,
}

/// Resolved client-rendered overlay UI surface ready for OpenXR Quad submission.
pub struct RenderUiSurface {
    pub kind: UiSurfaceKind,
    pub pose: Pose,
    pub size_meters: Vec2,
    pub texture_size: UVec2,
    /// Present only when the surface visuals changed and need re-upload to its GL swapchain.
    pub updated_rgba: Option<Vec<u8>>,
}

/// Laser ray visual state for rendering 3D glowing laser beam + reticle in front of overlays.
#[derive(Clone, Copy, Debug)]
pub struct LaserVisual {
    pub origin: Vec3,
    pub target: Vec3,
    pub pressing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GrabTarget {
    Panel(OverlayId),
    Keyboard,
    SourcePicker,
}

struct GrabState {
    target: GrabTarget,
    hand: HandSide,
    distance: f32,
    offset_in_world: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerMode {
    AddNewPanel,
    SwitchPanelSource(OverlayId),
}

#[derive(Clone, Copy, Debug)]
enum RayTarget {
    Panel(OverlayId, Pose, HitResult),
    Ui(UiSurfaceKind, HitResult),
}

/// Client-side overlay manager.
///
/// Manages 1..=4 simultaneous monitor/window panels in the single Quest-2-friendly atlas,
/// horizon-leveled 3D grabbing, World/Head/Wrist anchoring, floating per-panel toolbar,
/// left-wrist watch HUD, source picker (monitors + WGC windows), virtual keyboard with Japanese
/// IME candidate bar, Windows toast notifications, hand-tracking pinch, layout persistence, and
/// SteamVR input masking.
pub struct OverlayManager {
    visible: bool,
    supports_cylinder: bool,
    max_atlas_resolution: UVec2,
    max_fps: u32,
    storage_dir: Option<PathBuf>,
    next_overlay_id: u32,
    panels: Vec<OverlayPanelConfig>,
    focused_panel: Option<OverlayId>,
    atlas_layout: Option<AtlasLayout>,
    available_sources: Vec<CaptureSourceInfo>,
    system_status: HostSystemStatus,
    hmd_battery_percent: Option<u8>,
    ime_state: ImeCandidateState,
    notifications: VecDeque<(HostNotification, Instant)>,

    // Client overlay UI states
    wrist_visible_until: Option<Instant>,
    picker_mode: Option<PickerMode>,
    picker_pose: Pose,
    picker_page: usize,
    keyboard_open: bool,
    keyboard_pose: Pose,
    kb_shift: bool,
    kb_ctrl: bool,
    kb_alt: bool,

    // Dirty tracking for zero-cost idle UI Quad textures
    hovered_ui: [Option<(UiSurfaceKind, Option<usize>)>; 2],
    last_toolbar_sig: u64,
    last_wrist_sig: u64,
    last_picker_sig: u64,
    last_keyboard_sig: u64,
    last_notif_id: Option<u64>,

    // Interaction state
    input_mask: InputMaskState,
    prev_primary: [bool; 2],
    prev_secondary: [bool; 2],
    prev_toggle_btn: bool,
    hand_pinching: [bool; 2],
    grab: Option<GrabState>,
    active_lasers: [Option<LaserVisual>; 2],
    hovered_panel: [Option<(OverlayId, HitResult)>; 2],
    pending_packets: Vec<OverlayClientPacket>,
    last_error: Option<String>,
}

impl OverlayManager {
    pub fn new(
        supports_cylinder: bool,
        max_atlas_resolution: UVec2,
        max_fps: u32,
        storage_dir: Option<PathBuf>,
    ) -> Self {
        let saved_panels = storage_dir
            .as_deref()
            .and_then(storage::load_layout)
            .unwrap_or_default();
        let next_overlay_id = saved_panels
            .iter()
            .map(|p| p.id.0)
            .max()
            .unwrap_or(0)
            + 1;
        let focused_panel = saved_panels.first().map(|p| p.id);

        Self {
            visible: false,
            supports_cylinder,
            max_atlas_resolution,
            max_fps,
            storage_dir,
            next_overlay_id,
            panels: saved_panels,
            focused_panel,
            atlas_layout: None,
            available_sources: Vec::new(),
            system_status: HostSystemStatus::default(),
            hmd_battery_percent: None,
            ime_state: ImeCandidateState::default(),
            notifications: VecDeque::new(),
            wrist_visible_until: None,
            picker_mode: None,
            picker_pose: Pose::IDENTITY,
            picker_page: 0,
            keyboard_open: false,
            keyboard_pose: Pose::IDENTITY,
            kb_shift: false,
            kb_ctrl: false,
            kb_alt: false,
            hovered_ui: [None; 2],
            last_toolbar_sig: 0,
            last_wrist_sig: 0,
            last_picker_sig: 0,
            last_keyboard_sig: 0,
            last_notif_id: None,
            input_mask: InputMaskState::new(),
            prev_primary: [false; 2],
            prev_secondary: [false; 2],
            prev_toggle_btn: false,
            hand_pinching: [false; 2],
            grab: None,
            active_lasers: [None; 2],
            hovered_panel: [None; 2],
            pending_packets: vec![OverlayClientPacket::RequestSources],
            last_error: None,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn atlas_layout(&self) -> Option<&AtlasLayout> {
        self.atlas_layout.as_ref()
    }

    pub fn set_hmd_battery(&mut self, percent: u8) {
        self.hmd_battery_percent = Some(percent.min(100));
    }

    pub fn active_lasers(&self) -> [Option<LaserVisual>; 2] {
        self.active_lasers
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn handle_server_packet(&mut self, packet: OverlayServerPacket, head_pose: Pose) {
        match packet {
            OverlayServerPacket::AvailableSources(sources) => {
                self.available_sources = sources;
                if self.panels.is_empty()
                    && let Some(primary) = self
                        .available_sources
                        .iter()
                        .find(|s| s.is_primary)
                        .or_else(|| self.available_sources.first())
                {
                    let id = OverlayId(self.next_overlay_id);
                    self.next_overlay_id += 1;
                    self.panels.push(OverlayPanelConfig {
                        id,
                        source_id: primary.id.clone(),
                        visible: true,
                        anchor: OverlayAnchor::World,
                        local_pose: spawn_pose_in_front_of_head(head_pose, 1.35),
                        width_meters: 1.4,
                        shape: if self.supports_cylinder {
                            OverlayShape::Cylinder { radius: 1.8 }
                        } else {
                            OverlayShape::Quad
                        },
                        opacity: 1.0,
                        interactive: true,
                    });
                    self.focused_panel = Some(id);
                }
            }
            OverlayServerPacket::AtlasLayout(layout) => {
                self.atlas_layout = Some(layout);
            }
            OverlayServerPacket::ImeState(ime) => {
                self.ime_state = ime;
            }
            OverlayServerPacket::SystemStatus(status) => {
                self.system_status = status;
            }
            OverlayServerPacket::Notification(notif) => {
                self.notifications.push_back((notif, Instant::now()));
                while self.notifications.len() > MAX_NOTIFICATIONS {
                    self.notifications.pop_front();
                }
            }
            OverlayServerPacket::Error(msg) => {
                self.last_error = Some(msg);
            }
            OverlayServerPacket::DecoderConfig(_) => {}
        }
    }

    pub fn toggle_visibility(&mut self, head_pose: Pose) {
        self.visible = !self.visible;
        if self.visible {
            self.recenter_world_panels(head_pose);
            self.sync_active_tiles();
            self.pending_packets
                .push(OverlayClientPacket::SetStreamingActive(true));
        } else {
            self.grab = None;
            self.picker_mode = None;
            self.keyboard_open = false;
            self.hovered_panel = [None; 2];
            self.active_lasers = [None; 2];
            self.pending_packets
                .push(OverlayClientPacket::SetStreamingActive(false));
        }
    }

    fn recenter_world_panels(&mut self, head_pose: Pose) {
        let world_indices: Vec<usize> = self
            .panels
            .iter()
            .enumerate()
            .filter(|(_, p)| p.anchor == OverlayAnchor::World)
            .map(|(i, _)| i)
            .collect();
        let count = world_indices.len();
        let base = spawn_pose_in_front_of_head(head_pose, 1.35);
        for (slot, panel_idx) in world_indices.into_iter().enumerate() {
            let offset_angle = if count <= 1 {
                0.0
            } else {
                (slot as f32 - (count as f32 - 1.0) * 0.5) * 0.52
            };
            let rot = Quat::from_rotation_y(-offset_angle);
            let dir = rot * (base.position - head_pose.position);
            let pos = head_pose.position + dir;
            self.panels[panel_idx].local_pose = Pose {
                orientation: face_viewer_horizon_level(pos, head_pose.position),
                position: pos,
            };
        }
    }

    pub fn sync_active_tiles(&mut self) {
        let tiles: Vec<_> = self
            .panels
            .iter()
            .filter(|p| p.visible)
            .map(|p| (p.id, p.source_id.clone()))
            .collect();
        self.pending_packets
            .push(OverlayClientPacket::SetActiveTiles {
                tiles,
                max_atlas_resolution: self.max_atlas_resolution,
                max_fps: self.max_fps,
            });
    }

    fn wrist_watch_pose(&self, head_pose: Pose, left_wrist: Option<Pose>) -> Option<Pose> {
        let wrist = left_wrist?;
        let pos = wrist.position + wrist.orientation * Vec3::new(0.0, 0.085, 0.02);
        Some(Pose {
            orientation: face_viewer_horizon_level(pos, head_pose.position),
            position: pos,
        })
    }

    fn toolbar_pose_for_focused(
        &self,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Option<(OverlayId, Pose)> {
        if !self.visible {
            return None;
        }
        let panel_id = self
            .focused_panel
            .or_else(|| self.panels.iter().find(|p| p.visible).map(|p| p.id))?;
        let panel = self.panels.iter().find(|p| p.id == panel_id && p.visible)?;
        let world_pose = resolve_panel_world_pose(
            panel.anchor,
            panel.local_pose,
            head_pose,
            left_wrist,
            right_wrist,
        )?;
        let src_res = self.source_resolution_for(panel.id);
        let size = panel_size_meters(panel.width_meters, src_res);
        let offset = world_pose.orientation * Vec3::new(0.0, -(size.y * 0.5 + 0.055), 0.025);
        Some((
            panel.id,
            Pose {
                orientation: world_pose.orientation,
                position: world_pose.position + offset,
            },
        ))
    }

    fn notification_pose(&self, head_pose: Pose) -> Pose {
        Pose {
            orientation: head_pose.orientation,
            position: head_pose.position + head_pose.orientation * Vec3::new(0.24, 0.16, -0.95),
        }
    }

    fn wrist_watch_visible(&self, now: Instant) -> bool {
        self.wrist_visible_until.is_some_and(|until| now <= until)
    }

    /// Updates interaction state at `stream_input_loop` cadence and returns:
    /// `(filtered_buttons_for_steamvr, outgoing_overlay_packets)`.
    pub fn update_interaction(
        &mut self,
        now: Instant,
        head_pose: Pose,
        hands: [HandOverlayInput; 2],
        raw_buttons: Vec<ButtonEntry>,
        classify_hand: impl Fn(u64) -> Option<HandSide>,
    ) -> (Vec<ButtonEntry>, Vec<OverlayClientPacket>) {
        // 1. Instant toggle shortcut (Left Squeeze + Left Stick Click)
        let toggle_btn = hands[0].toggle_button;
        if toggle_btn && !self.prev_toggle_btn {
            self.toggle_visibility(head_pose);
        }
        self.prev_toggle_btn = toggle_btn;

        // 2. Wrist Watch reveal when glancing at left wrist
        let left_wrist = hands[0].wrist_pose;
        let right_wrist = hands[1].wrist_pose;
        if let Some(lw) = left_wrist {
            let wrist_to_head = (head_pose.position - lw.position).normalize_or_zero();
            let head_forward = (head_pose.orientation * Vec3::NEG_Z).normalize_or_zero();
            let dist = head_pose.position.distance(lw.position);
            if head_forward.dot(-wrist_to_head) > 0.78 && (0.15..=0.65).contains(&dist) {
                self.wrist_visible_until = Some(now + WRIST_HOLD_VISIBLE);
            }
        }

        // 3. Process active grab (with horizon auto-leveling)
        if let Some(grab) = &mut self.grab {
            let hand_idx = grab.hand as usize;
            let hand = hands[hand_idx];
            if hand.grab_held
                && let Some(aim_pose) = hand.aim_pose
            {
                let ray = Ray::from_openxr_pose(aim_pose);
                // Stick Y pushes/pulls distance smoothly while grabbed
                if hand.stick.y.abs() > 0.25 {
                    grab.distance = (grab.distance + hand.stick.y * 0.02).clamp(0.45, 3.5);
                }
                let new_pos = ray.origin + ray.dir * grab.distance + grab.offset_in_world;
                let leveled_ori = face_viewer_horizon_level(new_pos, head_pose.position);

                match grab.target {
                    GrabTarget::Panel(overlay_id) => {
                        if let Some(panel) = self.panels.iter_mut().find(|p| p.id == overlay_id) {
                            if panel.anchor == OverlayAnchor::World {
                                panel.local_pose = Pose {
                                    orientation: leveled_ori,
                                    position: new_pos,
                                };
                            }
                            if hand.stick.x.abs() > 0.25 && self.supports_cylinder {
                                let cur_radius = match panel.shape {
                                    OverlayShape::Cylinder { radius } => radius,
                                    OverlayShape::Quad => 4.8,
                                };
                                let next = (cur_radius - hand.stick.x * 0.04).clamp(0.7, 5.0);
                                panel.shape = if next >= 4.8 {
                                    OverlayShape::Quad
                                } else {
                                    OverlayShape::Cylinder { radius: next }
                                };
                            }
                        }
                    }
                    GrabTarget::Keyboard => {
                        let tilted = (leveled_ori * Quat::from_rotation_x(-0.28)).normalize();
                        self.keyboard_pose = Pose {
                            orientation: tilted,
                            position: new_pos,
                        };
                    }
                    GrabTarget::SourcePicker => {
                        self.picker_pose = Pose {
                            orientation: leveled_ori,
                            position: new_pos,
                        };
                    }
                }
            } else {
                self.grab = None;
            }
        }

        // 4. Raycast each hand against all interactive UI surfaces and desktop panels.
        let mut captured = [false; 2];
        let wrist_pose = self
            .wrist_watch_visible(now)
            .then(|| self.wrist_watch_pose(head_pose, left_wrist))
            .flatten();
        let toolbar_info = self.toolbar_pose_for_focused(head_pose, left_wrist, right_wrist);

        for (hand_idx, hand) in hands.iter().enumerate() {
            let side = if hand_idx == 0 {
                HandSide::Left
            } else {
                HandSide::Right
            };

            // Hand-tracking pinch hysteresis
            if let Some(dist) = hand.hand_pinch_distance_m {
                if !self.hand_pinching[hand_idx] && dist < PINCH_PRESS_THRESHOLD_M {
                    self.hand_pinching[hand_idx] = true;
                } else if self.hand_pinching[hand_idx] && dist > PINCH_RELEASE_THRESHOLD_M {
                    self.hand_pinching[hand_idx] = false;
                }
            } else {
                self.hand_pinching[hand_idx] = false;
            }

            let primary_now = hand.primary_click || self.hand_pinching[hand_idx];
            let primary_just_pressed = primary_now && !self.prev_primary[hand_idx];
            let secondary_now = hand.secondary_click;

            let Some(aim_pose) = hand.aim_pose else {
                self.hovered_panel[hand_idx] = None;
                self.hovered_ui[hand_idx] = None;
                self.active_lasers[hand_idx] = None;
                self.prev_primary[hand_idx] = primary_now;
                self.prev_secondary[hand_idx] = secondary_now;
                continue;
            };

            let ray = Ray::from_openxr_pose(aim_pose);
            let mut best: Option<RayTarget> = None;
            let mut consider = |candidate: RayTarget| {
                let cand_dist = match candidate {
                    RayTarget::Panel(_, _, h) | RayTarget::Ui(_, h) => h.distance,
                };
                let prev_dist = best.map(|b| match b {
                    RayTarget::Panel(_, _, h) | RayTarget::Ui(_, h) => h.distance,
                });
                if prev_dist.is_none_or(|d| cand_dist < d) {
                    best = Some(candidate);
                }
            };

            // Wrist Watch (right hand interacts with left wrist watch)
            if hand_idx == 1
                && let Some(wp) = wrist_pose
                && let Some(hit) = intersect_ray_quad(ray, wp, WRIST_SIZE_M)
            {
                consider(RayTarget::Ui(UiSurfaceKind::WristWatch, hit));
            }

            // Floating Toolbar
            if let Some((_, tp)) = toolbar_info
                && let Some(hit) = intersect_ray_quad(ray, tp, TOOLBAR_SIZE_M)
            {
                consider(RayTarget::Ui(UiSurfaceKind::Toolbar, hit));
            }

            // Source Picker
            if self.picker_mode.is_some()
                && let Some(hit) = intersect_ray_quad(ray, self.picker_pose, PICKER_SIZE_M)
            {
                consider(RayTarget::Ui(UiSurfaceKind::SourcePicker, hit));
            }

            // Virtual Keyboard
            if self.keyboard_open
                && let Some(hit) = intersect_ray_quad(ray, self.keyboard_pose, KEYBOARD_SIZE_M)
            {
                consider(RayTarget::Ui(UiSurfaceKind::Keyboard, hit));
            }

            // Desktop / Window panels
            if self.visible {
                for panel in self.panels.iter().filter(|p| p.visible && p.interactive) {
                    let Some(world_pose) = resolve_panel_world_pose(
                        panel.anchor,
                        panel.local_pose,
                        head_pose,
                        left_wrist,
                        right_wrist,
                    ) else {
                        continue;
                    };
                    let src_res = self.source_resolution_for(panel.id);
                    let size = panel_size_meters(panel.width_meters, src_res);
                    if let Some(hit) = intersect_ray_panel(
                        ray,
                        world_pose,
                        size,
                        panel.shape,
                        self.supports_cylinder,
                    ) {
                        consider(RayTarget::Panel(panel.id, world_pose, hit));
                    }
                }
            }

            match best {
                Some(RayTarget::Ui(kind, hit)) => {
                    captured[hand_idx] = true;
                    self.hovered_panel[hand_idx] = None;
                    self.active_lasers[hand_idx] = Some(LaserVisual {
                        origin: ray.origin,
                        target: hit.world_point,
                        pressing: primary_now,
                    });

                    if kind == UiSurfaceKind::WristWatch {
                        self.wrist_visible_until = Some(now + WRIST_HOLD_VISIBLE);
                    }

                    // Allow grabbing Keyboard or SourcePicker with Grip
                    if hand.grab_held && self.grab.is_none() {
                        match kind {
                            UiSurfaceKind::Keyboard => {
                                self.grab = Some(GrabState {
                                    target: GrabTarget::Keyboard,
                                    hand: side,
                                    distance: hit.distance,
                                    offset_in_world: self.keyboard_pose.position - hit.world_point,
                                });
                            }
                            UiSurfaceKind::SourcePicker => {
                                self.grab = Some(GrabState {
                                    target: GrabTarget::SourcePicker,
                                    hand: side,
                                    distance: hit.distance,
                                    offset_in_world: self.picker_pose.position - hit.world_point,
                                });
                            }
                            _ => {}
                        }
                    }

                    let btn_idx = self.handle_ui_interaction(
                        kind,
                        hit.uv,
                        primary_just_pressed,
                        head_pose,
                        left_wrist,
                        right_wrist,
                    );
                    self.hovered_ui[hand_idx] = Some((kind, btn_idx));
                }
                Some(RayTarget::Panel(overlay_id, world_pose, hit)) => {
                    captured[hand_idx] = true;
                    self.focused_panel = Some(overlay_id);
                    self.hovered_ui[hand_idx] = None;
                    self.hovered_panel[hand_idx] = Some((overlay_id, hit));
                    self.active_lasers[hand_idx] = Some(LaserVisual {
                        origin: ray.origin,
                        target: hit.world_point,
                        pressing: primary_now,
                    });

                    if hand.grab_held && self.grab.is_none() {
                        self.grab = Some(GrabState {
                            target: GrabTarget::Panel(overlay_id),
                            hand: side,
                            distance: hit.distance,
                            offset_in_world: world_pose.position - hit.world_point,
                        });
                    } else if self.grab.as_ref().is_none_or(|g| g.hand != side) {
                        self.pending_packets
                            .push(OverlayClientPacket::Pointer(OverlayPointerEvent::Move {
                                overlay_id,
                                uv: hit.uv,
                            }));

                        if primary_now != self.prev_primary[hand_idx] {
                            self.pending_packets.push(OverlayClientPacket::Pointer(
                                OverlayPointerEvent::Button {
                                    overlay_id,
                                    uv: hit.uv,
                                    button: MouseButton::Left,
                                    pressed: primary_now,
                                },
                            ));
                        }
                        if secondary_now != self.prev_secondary[hand_idx] {
                            self.pending_packets.push(OverlayClientPacket::Pointer(
                                OverlayPointerEvent::Button {
                                    overlay_id,
                                    uv: hit.uv,
                                    button: MouseButton::Right,
                                    pressed: secondary_now,
                                },
                            ));
                        }
                        if hand.stick.length_squared() > 0.04 {
                            self.pending_packets.push(OverlayClientPacket::Pointer(
                                OverlayPointerEvent::Scroll {
                                    overlay_id,
                                    uv: hit.uv,
                                    delta_x: hand.stick.x * 0.25,
                                    delta_y: hand.stick.y * 0.25,
                                },
                            ));
                        }
                    }
                }
                None => {
                    if self.prev_primary[hand_idx]
                        && let Some((prev_id, prev_hit)) = self.hovered_panel[hand_idx]
                    {
                        self.pending_packets.push(OverlayClientPacket::Pointer(
                            OverlayPointerEvent::Button {
                                overlay_id: prev_id,
                                uv: prev_hit.uv,
                                button: MouseButton::Left,
                                pressed: false,
                            },
                        ));
                    }
                    self.hovered_panel[hand_idx] = None;
                    self.hovered_ui[hand_idx] = None;
                    self.active_lasers[hand_idx] = None;
                }
            }

            if self.grab.as_ref().is_some_and(|g| g.hand == side) {
                captured[hand_idx] = true;
            }

            self.prev_primary[hand_idx] = primary_now;
            self.prev_secondary[hand_idx] = secondary_now;
        }

        let (filtered, capture_changed) =
            self.input_mask
                .filter_buttons(raw_buttons, captured[0], captured[1], classify_hand);
        if let Some((left, right)) = capture_changed {
            self.pending_packets
                .push(OverlayClientPacket::SetHandOverlayCapture { left, right });
        }

        (filtered, std::mem::take(&mut self.pending_packets))
    }

    fn handle_ui_interaction(
        &mut self,
        kind: UiSurfaceKind,
        uv: Vec2,
        clicked: bool,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Option<usize> {
        match kind {
            UiSurfaceKind::Toolbar => {
                let panel_id = self
                    .focused_panel
                    .or_else(|| self.panels.iter().find(|p| p.visible).map(|p| p.id))?;
                let panel = self.panels.iter().find(|p| p.id == panel_id)?.clone();
                let buttons = build_toolbar_buttons(&panel);
                let (idx, action) = hit_test_buttons(&buttons, uv)?;
                if clicked {
                    self.execute_toolbar_action(action, head_pose, left_wrist, right_wrist);
                }
                Some(idx)
            }
            UiSurfaceKind::WristWatch => {
                let buttons = build_wrist_buttons(
                    self.visible,
                    self.keyboard_open,
                    self.system_status.audio.muted,
                    &self.panels,
                );
                let (idx, action) = hit_test_buttons(&buttons, uv)?;
                if clicked {
                    self.execute_wrist_action(action, head_pose);
                }
                Some(idx)
            }
            UiSurfaceKind::SourcePicker => {
                let buttons = build_picker_buttons(&self.available_sources, self.picker_page);
                let (idx, action) = hit_test_buttons(&buttons, uv)?;
                if clicked {
                    self.execute_picker_action(action, head_pose);
                }
                Some(idx)
            }
            UiSurfaceKind::Keyboard => {
                let buttons =
                    build_keyboard_buttons(self.kb_shift, self.kb_ctrl, self.kb_alt, &self.ime_state);
                let (idx, action) = hit_test_buttons(&buttons, uv)?;
                if clicked {
                    self.execute_keyboard_action(action);
                }
                Some(idx)
            }
            UiSurfaceKind::Notification => None,
        }
    }

    fn execute_toolbar_action(
        &mut self,
        action: ToolbarAction,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) {
        match action {
            ToolbarAction::CycleAnchor(id) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == id) {
                    panel.anchor = match panel.anchor {
                        OverlayAnchor::World => OverlayAnchor::Head,
                        OverlayAnchor::Head => OverlayAnchor::LeftWrist,
                        OverlayAnchor::LeftWrist => OverlayAnchor::RightWrist,
                        OverlayAnchor::RightWrist => OverlayAnchor::World,
                    };
                    panel.local_pose = match panel.anchor {
                        OverlayAnchor::World => spawn_pose_in_front_of_head(head_pose, 1.35),
                        OverlayAnchor::Head => Pose {
                            orientation: Quat::IDENTITY,
                            position: Vec3::new(0.0, -0.05, -1.1),
                        },
                        OverlayAnchor::LeftWrist => {
                            let _ = left_wrist;
                            Pose {
                                orientation: Quat::from_rotation_x(-0.6),
                                position: Vec3::new(0.0, 0.16, -0.08),
                            }
                        }
                        OverlayAnchor::RightWrist => {
                            let _ = right_wrist;
                            Pose {
                                orientation: Quat::from_rotation_x(-0.6),
                                position: Vec3::new(0.0, 0.16, -0.08),
                            }
                        }
                    };
                }
            }
            ToolbarAction::ToggleCurve(id) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == id) {
                    panel.shape = match panel.shape {
                        OverlayShape::Cylinder { .. } => OverlayShape::Quad,
                        OverlayShape::Quad if self.supports_cylinder => {
                            OverlayShape::Cylinder { radius: 1.8 }
                        }
                        OverlayShape::Quad => OverlayShape::Quad,
                    };
                }
            }
            ToolbarAction::ResizeDelta(id, delta) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == id) {
                    panel.width_meters =
                        (panel.width_meters + delta as f32 * 0.18).clamp(0.35, 3.5);
                }
            }
            ToolbarAction::CycleOpacity(id) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == id) {
                    panel.opacity = if panel.opacity > 0.92 {
                        0.85
                    } else if panel.opacity > 0.72 {
                        0.65
                    } else {
                        1.0
                    };
                }
            }
            ToolbarAction::ToggleLock(id) => {
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == id) {
                    panel.interactive = !panel.interactive;
                }
            }
            ToolbarAction::OpenSourcePicker(id) => {
                self.picker_mode = Some(PickerMode::SwitchPanelSource(id));
                self.picker_page = 0;
                self.picker_pose = spawn_pose_in_front_of_head(head_pose, 0.95);
                self.pending_packets
                    .push(OverlayClientPacket::RequestSources);
            }
            ToolbarAction::ToggleKeyboard => {
                self.toggle_keyboard(head_pose);
            }
            ToolbarAction::ClosePanel(id) => {
                self.panels.retain(|p| p.id != id);
                if self.focused_panel == Some(id) {
                    self.focused_panel = self.panels.first().map(|p| p.id);
                }
                if self.panels.is_empty() {
                    self.visible = false;
                    self.pending_packets
                        .push(OverlayClientPacket::SetStreamingActive(false));
                } else {
                    self.sync_active_tiles();
                }
            }
        }
    }

    fn execute_wrist_action(&mut self, action: WristAction, head_pose: Pose) {
        match action {
            WristAction::ToggleMasterVisible => self.toggle_visibility(head_pose),
            WristAction::OpenAddPanelPicker => {
                self.picker_mode = Some(PickerMode::AddNewPanel);
                self.picker_page = 0;
                self.picker_pose = spawn_pose_in_front_of_head(head_pose, 0.95);
                self.pending_packets
                    .push(OverlayClientPacket::RequestSources);
            }
            WristAction::ToggleKeyboard => self.toggle_keyboard(head_pose),
            WristAction::RecenterWorldPanels => {
                if !self.visible {
                    self.toggle_visibility(head_pose);
                } else {
                    self.recenter_world_panels(head_pose);
                }
            }
            WristAction::ToggleMute => {
                let muted = !self.system_status.audio.muted;
                self.system_status.audio.muted = muted;
                self.pending_packets
                    .push(OverlayClientPacket::SetMasterVolume {
                        volume: self.system_status.audio.master_volume,
                        muted,
                    });
            }
            WristAction::VolumeDelta(step) => {
                let vol = (self.system_status.audio.master_volume + step as f32 * 0.1).clamp(0.0, 1.0);
                self.system_status.audio.master_volume = vol;
                self.system_status.audio.muted = false;
                self.pending_packets
                    .push(OverlayClientPacket::SetMasterVolume {
                        volume: vol,
                        muted: false,
                    });
            }
            WristAction::FocusPanel(id) => {
                self.focused_panel = Some(id);
                if let Some(p) = self.panels.iter_mut().find(|p| p.id == id) {
                    p.visible = true;
                }
                if !self.visible {
                    self.visible = true;
                    self.pending_packets
                        .push(OverlayClientPacket::SetStreamingActive(true));
                }
                self.sync_active_tiles();
            }
            WristAction::SaveLayout => {
                if let Some(dir) = &self.storage_dir {
                    storage::save_layout(dir, &self.panels);
                }
            }
            WristAction::RefreshSources => {
                self.pending_packets
                    .push(OverlayClientPacket::RequestSources);
            }
        }
    }

    fn execute_picker_action(&mut self, action: PickerAction, head_pose: Pose) {
        match action {
            PickerAction::SelectSource(source_id) => {
                match self.picker_mode {
                    Some(PickerMode::AddNewPanel) => {
                        if self.panels.len() < MAX_PANELS {
                            let id = OverlayId(self.next_overlay_id);
                            self.next_overlay_id += 1;
                            let mut pose = spawn_pose_in_front_of_head(head_pose, 1.35);
                            let shift = (self.panels.len() as f32) * 0.45;
                            pose.position += pose.orientation * Vec3::new(shift, 0.0, 0.0);
                            pose.orientation =
                                face_viewer_horizon_level(pose.position, head_pose.position);

                            self.panels.push(OverlayPanelConfig {
                                id,
                                source_id,
                                visible: true,
                                anchor: OverlayAnchor::World,
                                local_pose: pose,
                                width_meters: 1.15,
                                shape: if self.supports_cylinder {
                                    OverlayShape::Cylinder { radius: 1.8 }
                                } else {
                                    OverlayShape::Quad
                                },
                                opacity: 1.0,
                                interactive: true,
                            });
                            self.focused_panel = Some(id);
                        }
                    }
                    Some(PickerMode::SwitchPanelSource(panel_id)) => {
                        if let Some(panel) = self.panels.iter_mut().find(|p| p.id == panel_id) {
                            panel.source_id = source_id;
                            panel.visible = true;
                        }
                    }
                    None => {}
                }
                self.picker_mode = None;
                self.visible = true;
                self.sync_active_tiles();
                self.pending_packets
                    .push(OverlayClientPacket::SetStreamingActive(true));
            }
            PickerAction::Refresh => {
                self.pending_packets
                    .push(OverlayClientPacket::RequestSources);
            }
            PickerAction::PrevPage => {
                self.picker_page = self.picker_page.saturating_sub(1);
            }
            PickerAction::NextPage => {
                let max_page = self.available_sources.len().saturating_sub(1) / 6;
                self.picker_page = (self.picker_page + 1).min(max_page);
            }
            PickerAction::Close => {
                self.picker_mode = None;
            }
        }
    }

    fn execute_keyboard_action(&mut self, action: KeyboardAction) {
        match action {
            KeyboardAction::VirtualKey(vk) => {
                if self.kb_ctrl {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x11,
                            pressed: true,
                        }));
                }
                if self.kb_alt {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x12,
                            pressed: true,
                        }));
                }
                if self.kb_shift {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x10,
                            pressed: true,
                        }));
                }

                self.pending_packets
                    .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                        vk,
                        pressed: true,
                    }));
                self.pending_packets
                    .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                        vk,
                        pressed: false,
                    }));

                if self.kb_shift {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x10,
                            pressed: false,
                        }));
                    self.kb_shift = false;
                }
                if self.kb_alt {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x12,
                            pressed: false,
                        }));
                    self.kb_alt = false;
                }
                if self.kb_ctrl {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk: 0x11,
                            pressed: false,
                        }));
                    self.kb_ctrl = false;
                }
            }
            KeyboardAction::ToggleShift => self.kb_shift = !self.kb_shift,
            KeyboardAction::ToggleCtrl => self.kb_ctrl = !self.kb_ctrl,
            KeyboardAction::ToggleAlt => self.kb_alt = !self.kb_alt,
            KeyboardAction::ToggleIme => {
                // Alt + Grave (`VK_OEM_3 = 0xC0`) toggles Microsoft IME / Google Japanese Input
                // reliably across both JIS 106/109 and ANSI 101/104 Windows keyboard layouts.
                for (vk, pressed) in [(0x12, true), (0xC0, true), (0xC0, false), (0x12, false)] {
                    self.pending_packets
                        .push(OverlayClientPacket::Key(OverlayKeyEvent::VirtualKey {
                            vk,
                            pressed,
                        }));
                }
            }
            KeyboardAction::SelectImeCandidate(idx) => {
                self.pending_packets.push(OverlayClientPacket::ImeAction {
                    select_candidate: Some(idx),
                    commit: true,
                    cancel: false,
                });
            }
            KeyboardAction::CommitIme => {
                self.pending_packets.push(OverlayClientPacket::ImeAction {
                    select_candidate: None,
                    commit: true,
                    cancel: false,
                });
            }
            KeyboardAction::CancelIme => {
                self.pending_packets.push(OverlayClientPacket::ImeAction {
                    select_candidate: None,
                    commit: false,
                    cancel: true,
                });
            }
            KeyboardAction::Close => self.keyboard_open = false,
        }
    }

    fn toggle_keyboard(&mut self, head_pose: Pose) {
        self.keyboard_open = !self.keyboard_open;
        if self.keyboard_open {
            let mut base = spawn_pose_in_front_of_head(head_pose, 0.82);
            base.position.y -= 0.24;
            base.orientation =
                (face_viewer_horizon_level(base.position, head_pose.position) * Quat::from_rotation_x(-0.28))
                    .normalize();
            self.keyboard_pose = base;
        }
    }

    pub fn render_panels(
        &self,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Vec<RenderOverlayPanel> {
        if !self.visible {
            return Vec::new();
        }
        let Some(layout) = &self.atlas_layout else {
            return Vec::new();
        };

        let mut out = Vec::with_capacity(self.panels.len());
        for panel in self.panels.iter().filter(|p| p.visible) {
            let Some(tile) = layout.tiles.iter().find(|t| t.overlay_id == panel.id) else {
                continue;
            };
            let Some(screen_center_pose) = resolve_panel_world_pose(
                panel.anchor,
                panel.local_pose,
                head_pose,
                left_wrist,
                right_wrist,
            ) else {
                continue;
            };
            let size_meters = panel_size_meters(panel.width_meters, tile.source_resolution);
            let hovered = self
                .hovered_panel
                .iter()
                .any(|h| h.is_some_and(|(id, _)| id == panel.id));

            out.push(RenderOverlayPanel {
                id: panel.id,
                screen_center_pose,
                size_meters,
                shape: panel.shape,
                opacity: panel.opacity.clamp(0.0, 1.0),
                atlas_rect: tile.atlas_rect,
                hovered,
            });
        }
        out
    }

    /// Produces active overlay UI Quad surfaces, rasterizing RGBA pixels ONLY when dirty.
    pub fn render_ui_surfaces(
        &mut self,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Vec<RenderUiSurface> {
        let now = Instant::now();
        let mut surfaces = Vec::new();

        let hover_for = |kind: UiSurfaceKind| -> Option<usize> {
            self.hovered_ui
                .iter()
                .flatten()
                .find(|(k, _)| *k == kind)
                .and_then(|(_, idx)| *idx)
        };

        // 1. Per-panel floating toolbar
        if let Some((panel_id, pose)) = self.toolbar_pose_for_focused(head_pose, left_wrist, right_wrist)
            && let Some(panel) = self.panels.iter().find(|p| p.id == panel_id)
        {
            let hovered = hover_for(UiSurfaceKind::Toolbar);
            let sig = hash_values(&[
                panel.id.0 as u64,
                panel.anchor as u64,
                matches!(panel.shape, OverlayShape::Cylinder { .. }) as u64,
                (panel.opacity * 100.0) as u64,
                panel.interactive as u64,
                hovered.map_or(999, |i| i as u64),
            ]);
            let updated_rgba = if sig != self.last_toolbar_sig {
                self.last_toolbar_sig = sig;
                let buttons = build_toolbar_buttons(panel);
                Some(render_toolbar(panel, &buttons, hovered))
            } else {
                None
            };
            surfaces.push(RenderUiSurface {
                kind: UiSurfaceKind::Toolbar,
                pose,
                size_meters: TOOLBAR_SIZE_M,
                texture_size: UVec2::new(TOOLBAR_TEX_W, TOOLBAR_TEX_H),
                updated_rgba,
            });
        }

        // 2. Left-Wrist Watch & Quick Menu
        if self.wrist_watch_visible(now)
            && let Some(pose) = self.wrist_watch_pose(head_pose, left_wrist)
        {
            let hovered = hover_for(UiSurfaceKind::WristWatch);
            let sig = hash_values(&[
                self.visible as u64,
                self.keyboard_open as u64,
                self.system_status.audio.muted as u64,
                (self.system_status.audio.master_volume * 100.0) as u64,
                self.hmd_battery_percent.unwrap_or(255) as u64,
                self.system_status.pc_battery_percent.unwrap_or(255) as u64,
                self.panels.len() as u64,
                hash_str(&self.system_status.local_time_hhmm),
                hovered.map_or(999, |i| i as u64),
            ]);
            let updated_rgba = if sig != self.last_wrist_sig {
                self.last_wrist_sig = sig;
                let buttons = build_wrist_buttons(
                    self.visible,
                    self.keyboard_open,
                    self.system_status.audio.muted,
                    &self.panels,
                );
                Some(render_wrist_watch(
                    &self.system_status,
                    self.hmd_battery_percent,
                    &buttons,
                    hovered,
                ))
            } else {
                None
            };
            surfaces.push(RenderUiSurface {
                kind: UiSurfaceKind::WristWatch,
                pose,
                size_meters: WRIST_SIZE_M,
                texture_size: UVec2::new(WRIST_TEX_W, WRIST_TEX_H),
                updated_rgba,
            });
        }

        // 3. Source Picker (Monitors + WGC Windows)
        if let Some(mode) = self.picker_mode {
            let hovered = hover_for(UiSurfaceKind::SourcePicker);
            let title = match mode {
                PickerMode::AddNewPanel => "Add Monitor / Window Panel",
                PickerMode::SwitchPanelSource(_) => "Switch Panel Source",
            };
            let sig = hash_values(&[
                self.picker_page as u64,
                self.available_sources.len() as u64,
                hash_str(title),
                hovered.map_or(999, |i| i as u64),
            ]);
            let updated_rgba = if sig != self.last_picker_sig {
                self.last_picker_sig = sig;
                let buttons = build_picker_buttons(&self.available_sources, self.picker_page);
                Some(render_source_picker(title, &buttons, hovered))
            } else {
                None
            };
            surfaces.push(RenderUiSurface {
                kind: UiSurfaceKind::SourcePicker,
                pose: self.picker_pose,
                size_meters: PICKER_SIZE_M,
                texture_size: UVec2::new(PICKER_TEX_W, PICKER_TEX_H),
                updated_rgba,
            });
        }

        // 4. Virtual Keyboard + Japanese IME Candidate Bar
        if self.keyboard_open {
            let hovered = hover_for(UiSurfaceKind::Keyboard);
            let sig = hash_values(&[
                self.kb_shift as u64,
                self.kb_ctrl as u64,
                self.kb_alt as u64,
                self.ime_state.is_open as u64,
                self.ime_state.selected_index as u64,
                hash_str(&self.ime_state.composition),
                self.ime_state.candidates.len() as u64,
                hovered.map_or(999, |i| i as u64),
            ]);
            let updated_rgba = if sig != self.last_keyboard_sig {
                self.last_keyboard_sig = sig;
                let buttons = build_keyboard_buttons(
                    self.kb_shift,
                    self.kb_ctrl,
                    self.kb_alt,
                    &self.ime_state,
                );
                Some(render_keyboard(&self.ime_state, &buttons, hovered))
            } else {
                None
            };
            surfaces.push(RenderUiSurface {
                kind: UiSurfaceKind::Keyboard,
                pose: self.keyboard_pose,
                size_meters: KEYBOARD_SIZE_M,
                texture_size: UVec2::new(KEYBOARD_TEX_W, KEYBOARD_TEX_H),
                updated_rgba,
            });
        }

        // 5. Latest active Windows Toast Notification
        while let Some((_, ts)) = self.notifications.front() {
            if now.saturating_duration_since(*ts) >= NOTIFICATION_LIFETIME {
                self.notifications.pop_front();
            } else {
                break;
            }
        }
        if let Some((notif, _)) = self.notifications.back() {
            let updated_rgba = if self.last_notif_id != Some(notif.id) {
                self.last_notif_id = Some(notif.id);
                Some(render_notification(notif))
            } else {
                None
            };
            surfaces.push(RenderUiSurface {
                kind: UiSurfaceKind::Notification,
                pose: self.notification_pose(head_pose),
                size_meters: NOTIF_SIZE_M,
                texture_size: UVec2::new(NOTIF_TEX_W, NOTIF_TEX_H),
                updated_rgba,
            });
        }

        surfaces
    }

    fn source_resolution_for(&self, id: OverlayId) -> UVec2 {
        if let Some(layout) = &self.atlas_layout
            && let Some(tile) = layout.tiles.iter().find(|t| t.overlay_id == id)
        {
            return tile.source_resolution;
        }
        UVec2::new(1920, 1080)
    }
}

fn hash_values(vals: &[u64]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &v in vals {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_overlay_protocol::{AtlasTileLayout, CaptureSourceId};

    #[test]
    fn toggle_and_pointer_click_emit_expected_packets_and_mask_steamvr() {
        let mut mgr = OverlayManager::new(true, UVec2::new(2560, 1440), 60, None);
        let head = Pose {
            orientation: Quat::IDENTITY,
            position: Vec3::new(0.0, 1.6, 0.0),
        };
        let src = CaptureSourceId::Monitor {
            index: 0,
            device_name: r"\\.\DISPLAY1".into(),
        };
        mgr.handle_server_packet(
            OverlayServerPacket::AvailableSources(vec![CaptureSourceInfo {
                id: src.clone(),
                title: "Display 1".into(),
                resolution: UVec2::new(1920, 1080),
                is_primary: true,
            }]),
            head,
        );
        mgr.handle_server_packet(
            OverlayServerPacket::AtlasLayout(AtlasLayout {
                layout_version: 1,
                atlas_resolution: UVec2::new(1920, 1088),
                tiles: vec![AtlasTileLayout {
                    overlay_id: OverlayId(1),
                    source_id: src,
                    atlas_rect: AtlasRect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    source_resolution: UVec2::new(1920, 1080),
                }],
            }),
            head,
        );

        mgr.toggle_visibility(head);
        assert!(mgr.is_visible());

        let right_aim = Pose {
            orientation: Quat::IDENTITY,
            position: Vec3::new(0.0, 1.55, 0.0),
        };
        let hands = [
            HandOverlayInput::default(),
            HandOverlayInput {
                aim_pose: Some(right_aim),
                primary_click: true,
                ..Default::default()
            },
        ];

        let (filtered, pkts) = mgr.update_interaction(
            Instant::now(),
            head,
            hands,
            vec![ButtonEntry {
                path_id: 99,
                value: alvr_packets::ButtonValue::Binary(true),
            }],
            |id| (id == 99).then_some(HandSide::Right),
        );

        assert!(filtered.is_empty());
        assert!(pkts
            .iter()
            .any(|p| matches!(p, OverlayClientPacket::SetStreamingActive(true))));
        assert!(pkts.iter().any(|p| matches!(
            p,
            OverlayClientPacket::Pointer(OverlayPointerEvent::Button {
                button: MouseButton::Left,
                pressed: true,
                ..
            })
        )));
        assert!(pkts.iter().any(|p| matches!(
            p,
            OverlayClientPacket::SetHandOverlayCapture {
                left: false,
                right: true
            }
        )));
    }
}
