use crate::{
    geometry::{
        HitResult, Ray, intersect_ray_panel, panel_size_meters, resolve_panel_world_pose,
        spawn_pose_in_front_of_head,
    },
    input_mask::{HandSide, InputMaskState},
};
use alvr_common::{
    Pose,
    glam::{UVec2, Vec2, Vec3},
};
use alvr_overlay_protocol::{
    AtlasLayout, AtlasRect, CaptureSourceInfo, HostNotification, HostSystemStatus,
    ImeCandidateState, MouseButton, OverlayAnchor, OverlayClientPacket, OverlayId,
    OverlayPanelConfig, OverlayPointerEvent, OverlayServerPacket, OverlayShape,
};
use alvr_packets::ButtonEntry;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const MAX_NOTIFICATIONS: usize = 4;
const NOTIFICATION_LIFETIME: Duration = Duration::from_secs(6);
const WRIST_LOOK_HOLD_DURATION: Duration = Duration::from_millis(350);
const WRIST_TOGGLE_COOLDOWN: Duration = Duration::from_secs(1);
const PINCH_PRESS_THRESHOLD_M: f32 = 0.022;
const PINCH_RELEASE_THRESHOLD_M: f32 = 0.032;

/// Input snapshot for one hand (controller or hand tracking) provided by OpenXR.
#[derive(Clone, Copy, Debug, Default)]
pub struct HandOverlayInput {
    pub aim_pose: Option<Pose>,
    pub wrist_pose: Option<Pose>,
    /// Trigger value (0..1) or hand-tracking pinch state.
    pub primary_click: bool,
    /// Secondary button (B/Y or grip-click) for right-click.
    pub secondary_click: bool,
    /// Grip held to grab/move/resize the targeted panel.
    pub grab_held: bool,
    /// Thumbstick `(x, y)` in `[-1, 1]`.
    pub stick: Vec2,
    /// Menu / toggle shortcut button state.
    pub toggle_button: bool,
    /// Optional hand-tracking thumb/index tip positions in STAGE space for pinch interaction.
    pub hand_pinch_distance_m: Option<f32>,
}

/// Resolved overlay panel ready for OpenXR composition layer submission.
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

/// Laser ray visual state for rendering pointer feedback in front of overlays.
#[derive(Clone, Copy, Debug)]
pub struct LaserVisual {
    pub origin: Vec3,
    pub target: Vec3,
    pub pressing: bool,
}

struct GrabState {
    overlay_id: OverlayId,
    hand: HandSide,
    /// Panel pose relative to the grabbing hand's aim pose.
    panel_in_hand: Pose,
}

/// Platform-independent client overlay controller.
///
/// Handles layout state, World/Wrist/Head anchoring, flat & curved raycasting, drag-to-move,
/// resize/curvature adjustment, hand-tracking pinch, wrist-look toggle, and SteamVR input masking.
pub struct OverlayManager {
    visible: bool,
    supports_cylinder: bool,
    max_atlas_resolution: UVec2,
    max_fps: u32,
    panels: Vec<OverlayPanelConfig>,
    atlas_layout: Option<AtlasLayout>,
    available_sources: Vec<CaptureSourceInfo>,
    system_status: HostSystemStatus,
    ime_state: ImeCandidateState,
    notifications: VecDeque<(HostNotification, Instant)>,
    input_mask: InputMaskState,
    prev_primary: [bool; 2],
    prev_secondary: [bool; 2],
    prev_toggle_btn: bool,
    hand_pinching: [bool; 2],
    grab: Option<GrabState>,
    wrist_look_since: Option<Instant>,
    last_wrist_toggle: Option<Instant>,
    active_lasers: [Option<LaserVisual>; 2],
    hovered_panel: [Option<(OverlayId, HitResult)>; 2],
    pending_packets: Vec<OverlayClientPacket>,
    last_error: Option<String>,
}

impl OverlayManager {
    pub fn new(supports_cylinder: bool, max_atlas_resolution: UVec2, max_fps: u32) -> Self {
        Self {
            visible: false,
            supports_cylinder,
            max_atlas_resolution,
            max_fps,
            panels: Vec::new(),
            atlas_layout: None,
            available_sources: Vec::new(),
            system_status: HostSystemStatus::default(),
            ime_state: ImeCandidateState::default(),
            notifications: VecDeque::new(),
            input_mask: InputMaskState::new(),
            prev_primary: [false; 2],
            prev_secondary: [false; 2],
            prev_toggle_btn: false,
            hand_pinching: [false; 2],
            grab: None,
            wrist_look_since: None,
            last_wrist_toggle: None,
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

    pub fn system_status(&self) -> &HostSystemStatus {
        &self.system_status
    }

    pub fn ime_state(&self) -> &ImeCandidateState {
        &self.ime_state
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn active_lasers(&self) -> [Option<LaserVisual>; 2] {
        self.active_lasers
    }

    pub fn active_notifications(&self, now: Instant) -> Vec<&HostNotification> {
        self.notifications
            .iter()
            .filter(|(_, ts)| now.saturating_duration_since(*ts) < NOTIFICATION_LIFETIME)
            .map(|(n, _)| n)
            .collect()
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
                    let panel = OverlayPanelConfig {
                        id: OverlayId(1),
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
                    };
                    self.panels.push(panel);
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
            OverlayServerPacket::DecoderConfig(_) => {
                // Handled directly by ClientCore / StreamContext decoder lifecycle.
            }
        }
    }

    pub fn toggle_visibility(&mut self, head_pose: Pose) {
        self.visible = !self.visible;
        if self.visible {
            // Re-place world-anchored panels comfortably in front of the user when opening.
            for panel in &mut self.panels {
                if panel.anchor == OverlayAnchor::World {
                    panel.local_pose = spawn_pose_in_front_of_head(head_pose, 1.35);
                }
            }
            self.sync_active_tiles();
            self.pending_packets
                .push(OverlayClientPacket::SetStreamingActive(true));
        } else {
            self.grab = None;
            self.hovered_panel = [None; 2];
            self.active_lasers = [None; 2];
            self.pending_packets
                .push(OverlayClientPacket::SetStreamingActive(false));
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
        // 1. Toggle check: button shortcut OR left-wrist look gesture (XSOverlay-style).
        let toggle_btn = hands[0].toggle_button;
        if toggle_btn && !self.prev_toggle_btn {
            self.toggle_visibility(head_pose);
        }
        self.prev_toggle_btn = toggle_btn;

        if let Some(left_wrist) = hands[0].wrist_pose {
            let wrist_to_head = (head_pose.position - left_wrist.position).normalize_or_zero();
            let head_forward = (head_pose.orientation * Vec3::NEG_Z).normalize_or_zero();
            let wrist_up = (left_wrist.orientation * Vec3::Y).normalize_or_zero();
            let looking_at_wrist =
                head_forward.dot(-wrist_to_head) > 0.85 && wrist_up.dot(wrist_to_head) > 0.65;
            let distance = head_pose.position.distance(left_wrist.position);

            if looking_at_wrist && (0.18..=0.55).contains(&distance) {
                let since = *self.wrist_look_since.get_or_insert(now);
                let cooldown_ok = self
                    .last_wrist_toggle
                    .is_none_or(|t| now.saturating_duration_since(t) >= WRIST_TOGGLE_COOLDOWN);
                if cooldown_ok && now.saturating_duration_since(since) >= WRIST_LOOK_HOLD_DURATION {
                    self.toggle_visibility(head_pose);
                    self.last_wrist_toggle = Some(now);
                    self.wrist_look_since = None;
                }
            } else {
                self.wrist_look_since = None;
            }
        } else {
            self.wrist_look_since = None;
        }

        // 2. When hidden, forward all inputs unmodified and clear capture state.
        if !self.visible {
            let (filtered, capture_changed) =
                self.input_mask
                    .filter_buttons(raw_buttons, false, false, classify_hand);
            if let Some((left, right)) = capture_changed {
                self.pending_packets
                    .push(OverlayClientPacket::SetHandOverlayCapture { left, right });
            }
            return (filtered, std::mem::take(&mut self.pending_packets));
        }

        // 3. Process grab/move/resize if a panel is currently grabbed.
        if let Some(grab) = &self.grab {
            let hand_idx = grab.hand as usize;
            let hand = hands[hand_idx];
            if hand.grab_held
                && let Some(aim_pose) = hand.aim_pose
            {
                let new_world_pose = Pose {
                    orientation: (aim_pose.orientation * grab.panel_in_hand.orientation).normalize(),
                    position: aim_pose.position + aim_pose.orientation * grab.panel_in_hand.position,
                };
                if let Some(panel) = self.panels.iter_mut().find(|p| p.id == grab.overlay_id) {
                    if panel.anchor == OverlayAnchor::World {
                        panel.local_pose = new_world_pose;
                    }
                    // Stick Y resizes width while grabbed; stick X adjusts curvature.
                    if hand.stick.y.abs() > 0.2 {
                        panel.width_meters =
                            (panel.width_meters + hand.stick.y * 0.015).clamp(0.35, 3.5);
                    }
                    if hand.stick.x.abs() > 0.2 && self.supports_cylinder {
                        let cur_radius = match panel.shape {
                            OverlayShape::Cylinder { radius } => radius,
                            OverlayShape::Quad => 4.0,
                        };
                        let next = (cur_radius - hand.stick.x * 0.04).clamp(0.7, 5.0);
                        panel.shape = if next >= 4.8 {
                            OverlayShape::Quad
                        } else {
                            OverlayShape::Cylinder { radius: next }
                        };
                    }
                }
            } else {
                self.grab = None;
            }
        }

        // 4. Raycast each hand against visible interactive panels.
        let mut captured = [false; 2];
        let left_wrist = hands[0].wrist_pose;
        let right_wrist = hands[1].wrist_pose;

        for (hand_idx, hand) in hands.iter().enumerate() {
            let side = if hand_idx == 0 {
                HandSide::Left
            } else {
                HandSide::Right
            };

            // Update hand-tracking pinch hysteresis.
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
            let secondary_now = hand.secondary_click;

            let Some(aim_pose) = hand.aim_pose else {
                self.hovered_panel[hand_idx] = None;
                self.active_lasers[hand_idx] = None;
                self.prev_primary[hand_idx] = primary_now;
                self.prev_secondary[hand_idx] = secondary_now;
                continue;
            };

            let ray = Ray::from_openxr_pose(aim_pose);
            let mut best_hit: Option<(OverlayId, Pose, HitResult)> = None;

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
                if let Some(hit) =
                    intersect_ray_panel(ray, world_pose, size, panel.shape, self.supports_cylinder)
                    && best_hit.as_ref().is_none_or(|b| hit.distance < b.2.distance)
                {
                    best_hit = Some((panel.id, world_pose, hit));
                }
            }

            if let Some((overlay_id, world_pose, hit)) = best_hit {
                captured[hand_idx] = true;
                self.hovered_panel[hand_idx] = Some((overlay_id, hit));
                self.active_lasers[hand_idx] = Some(LaserVisual {
                    origin: ray.origin,
                    target: hit.world_point,
                    pressing: primary_now,
                });

                // Start grabbing if grip pressed and not already grabbing.
                if hand.grab_held && self.grab.is_none() {
                    let inv_hand_rot = aim_pose.orientation.inverse();
                    let panel_in_hand = Pose {
                        orientation: (inv_hand_rot * world_pose.orientation).normalize(),
                        position: inv_hand_rot * (world_pose.position - aim_pose.position),
                    };
                    self.grab = Some(GrabState {
                        overlay_id,
                        hand: side,
                        panel_in_hand,
                    });
                } else if self.grab.as_ref().is_none_or(|g| g.hand != side) {
                    // Pointer move / click / scroll.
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
            } else {
                // Release held mouse buttons cleanly if ray leaves panel while pressed.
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
                self.active_lasers[hand_idx] = None;
            }

            if self.grab.as_ref().is_some_and(|g| g.hand == side) {
                captured[hand_idx] = true;
            }

            self.prev_primary[hand_idx] = primary_now;
            self.prev_secondary[hand_idx] = secondary_now;
        }

        let (filtered, capture_changed) = self.input_mask.filter_buttons(
            raw_buttons,
            captured[0],
            captured[1],
            classify_hand,
        );
        if let Some((left, right)) = capture_changed {
            self.pending_packets
                .push(OverlayClientPacket::SetHandOverlayCapture { left, right });
        }

        (filtered, std::mem::take(&mut self.pending_packets))
    }

    /// Produces resolved panel geometry for the current frame's `xrEndFrame` composition layers.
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

    fn source_resolution_for(&self, id: OverlayId) -> UVec2 {
        if let Some(layout) = &self.atlas_layout
            && let Some(tile) = layout.tiles.iter().find(|t| t.overlay_id == id)
        {
            return tile.source_resolution;
        }
        UVec2::new(1920, 1080)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_common::glam::Quat;
    use alvr_overlay_protocol::{AtlasTileLayout, CaptureSourceId};

    #[test]
    fn toggle_and_pointer_click_emit_expected_packets_and_mask_steamvr() {
        let mut mgr = OverlayManager::new(true, UVec2::new(2560, 1440), 60);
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

        // Right-hand button was masked from SteamVR!
        assert!(filtered.is_empty());
        // Overlay emitted SetStreamingActive(true), Pointer::Move, Pointer::Button(Left, true),
        // and SetHandOverlayCapture { left: false, right: true }.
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
