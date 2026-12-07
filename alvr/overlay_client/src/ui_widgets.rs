use crate::ui_canvas::{IconKind, Rgba, UiCanvas};
use alvr_common::glam::Vec2;
use alvr_overlay_protocol::{
    CaptureSourceId, CaptureSourceInfo, HostNotification, HostSystemStatus, ImeCandidateState,
    OverlayAnchor, OverlayId, OverlayPanelConfig, OverlayShape, StreamMetricsSnapshot,
};
use serde::{Deserialize, Serialize};

pub const TOOLBAR_TEX_W: u32 = 500;
pub const TOOLBAR_TEX_H: u32 = 72;
pub const SETTINGS_TEX_W: u32 = 660;
pub const SETTINGS_TEX_H: u32 = 380;
pub const WRIST_TEX_W: u32 = 420;
pub const WRIST_TEX_H: u32 = 152;
pub const WRIST_MENU_TEX_W: u32 = 520;
pub const WRIST_MENU_TEX_H: u32 = 276;
pub const PICKER_TEX_W: u32 = 600;
pub const PICKER_TEX_H: u32 = 440;
pub const KEYBOARD_TEX_W: u32 = 1160;
pub const KEYBOARD_TEX_H: u32 = 460;
pub const METRICS_TEX_W: u32 = 600;
pub const METRICS_TEX_H: u32 = 420;
pub const GLOBAL_SETTINGS_TEX_W: u32 = 620;
pub const GLOBAL_SETTINGS_TEX_H: u32 = 410;
pub const NOTIF_TEX_W: u32 = 500;
pub const NOTIF_TEX_H: u32 = 110;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Normal,
    Active,
    WarmActive,
    Danger,
    Subtle,
    Slider,
}

#[derive(Clone, Debug)]
pub struct UiButton<A: Clone> {
    /// Normalized `(u0, v0, u1, v1)` where `(0, 0)` is top-left and `(1, 1)` is bottom-right.
    pub rect_uv: [f32; 4],
    pub label: String,
    pub value_text: Option<String>,
    pub icon: Option<IconKind>,
    pub style: ButtonStyle,
    /// Present for slider widgets (`0.0..=1.0`).
    pub slider_value: Option<f32>,
    pub action: A,
}

impl<A: Clone> UiButton<A> {
    pub fn simple(rect_uv: [f32; 4], label: impl Into<String>, style: ButtonStyle, action: A) -> Self {
        Self {
            rect_uv,
            label: label.into(),
            value_text: None,
            icon: None,
            style,
            slider_value: None,
            action,
        }
    }

    pub fn icon_btn(
        rect_uv: [f32; 4],
        icon: IconKind,
        style: ButtonStyle,
        action: A,
    ) -> Self {
        Self {
            rect_uv,
            label: String::new(),
            value_text: None,
            icon: Some(icon),
            style,
            slider_value: None,
            action,
        }
    }

    pub fn contains_uv(&self, uv: Vec2) -> bool {
        uv.x >= self.rect_uv[0]
            && uv.x <= self.rect_uv[2]
            && uv.y >= self.rect_uv[1]
            && uv.y <= self.rect_uv[3]
    }

    pub fn slider_fraction_from_uv(&self, uv: Vec2) -> f32 {
        let pad = (self.rect_uv[2] - self.rect_uv[0]) * 0.04;
        let x0 = self.rect_uv[0] + pad;
        let x1 = (self.rect_uv[2] - pad).max(x0 + 1e-4);
        ((uv.x - x0) / (x1 - x0)).clamp(0.0, 1.0)
    }
}

/// Client-only ergonomic flags layered on top of `OverlayPanelConfig`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelUiExtras {
    pub pinned: bool,
    pub move_locked: bool,
    pub brightness: f32,
}

impl PanelUiExtras {
    pub fn new() -> Self {
        Self {
            pinned: false,
            move_locked: false,
            brightness: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    OpenSourcePicker(OverlayId),
    ToggleSettings(OverlayId),
    ClosePanel(OverlayId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelSliderKind {
    Size,
    Opacity,
    Brightness,
    Curvature,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    TogglePin(OverlayId),
    ToggleMoveLock(OverlayId),
    ToggleCurve(OverlayId),
    ToggleBlockInput(OverlayId),
    SetAnchor(OverlayId, OverlayAnchor),
    DragSlider(OverlayId, PanelSliderKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WristWatchAction {
    ToggleMasterVisible,
    ToggleKeyboard,
    ToggleQuickMenu,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightClickMode {
    /// Touch A/X + Pull Trigger (standard Quest Touch modifier) or direct B/Y.
    TouchModTrigger,
    /// Press A/X + Pull Trigger (avoids accidental capacitive touch) or direct B/Y.
    ClickModTrigger,
    /// Direct B/Y button only.
    DirectSecondary,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum DominantHand {
    /// Right-handed: Wrist Watch sits on the Left wrist.
    Right,
    /// Left-handed: Wrist Watch sits on the Right wrist.
    Left,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlanceSensitivity {
    Tight,
    Normal,
    Wide,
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

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifPosition {
    TopRight,
    TopCenter,
    BottomCenter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Display,
    Keyboard,
    Alerts,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct GlobalOverlayPrefs {
    pub dominant_hand: DominantHand,
    pub right_click_mode: RightClickMode,
    pub reduced_motion: bool,
    pub pointer_smoothing: f32,
    pub scroll_speed: f32,
    pub glance_sensitivity: GlanceSensitivity,
    pub wrist_scale: f32,
    pub default_curved: bool,
    pub default_width_m: f32,
    pub max_fps: u32,
    pub keyboard_scale: f32,
    pub keyboard_auto_hide: bool,
    pub notifications_enabled: bool,
    pub notification_scale: f32,
    pub notification_pos: NotifPosition,
    pub low_battery_warn_pct: u8,
}

impl Default for GlobalOverlayPrefs {
    fn default() -> Self {
        Self::new(45, true)
    }
}

impl GlobalOverlayPrefs {
    pub fn new(default_max_fps: u32, supports_cylinder: bool) -> Self {
        Self {
            dominant_hand: DominantHand::Right,
            right_click_mode: RightClickMode::TouchModTrigger,
            reduced_motion: false,
            pointer_smoothing: 0.25,
            scroll_speed: 0.28,
            glance_sensitivity: GlanceSensitivity::Normal,
            wrist_scale: 1.0,
            default_curved: supports_cylinder,
            default_width_m: 1.35,
            max_fps: default_max_fps,
            keyboard_scale: 1.0,
            keyboard_auto_hide: true,
            notifications_enabled: true,
            notification_scale: 1.0,
            notification_pos: NotifPosition::TopRight,
            low_battery_warn_pct: 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WristMenuAction {
    OpenAddPanelPicker,
    RecenterWorldPanels,
    ToggleMetrics,
    ToggleGlobalSettings,
    SaveLayout,
    CloseAllPanels,
    ToggleMute,
    DragVolume,
    FocusPanel(OverlayId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetricsAction {
    TogglePin,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalSliderKind {
    PointerSmoothing,
    ScrollSpeed,
    WristScale,
    DefaultWidth,
    KeyboardScale,
    NotificationScale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlobalSettingsAction {
    SelectTab(SettingsTab),
    SetDominantHand(DominantHand),
    SetRightClickMode(RightClickMode),
    SetReducedMotion(bool),
    SetGlanceSensitivity(GlanceSensitivity),
    SetDefaultCurved(bool),
    SetMaxFps(u32),
    SetKeyboardAutoHide(bool),
    ToggleKeyboardNow,
    SetNotificationsEnabled(bool),
    SetNotificationPos(NotifPosition),
    SetLowBatteryWarn(u8),
    SendTestNotification,
    DragSlider(GlobalSliderKind),
    SaveNow,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    SelectSource(CaptureSourceId),
    Refresh,
    PrevPage,
    NextPage,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyboardAction {
    VirtualKey(u16),
    ShortcutCopy,
    ShortcutPaste,
    ToggleShift,
    ToggleCtrl,
    ToggleAlt,
    ToggleIme,
    ToggleMoveLock,
    SelectImeCandidate(u32),
    CommitIme,
    CancelIme,
    Close,
}

pub fn hit_test_buttons<A: Clone>(buttons: &[UiButton<A>], uv: Vec2) -> Option<(usize, A)> {
    buttons
        .iter()
        .enumerate()
        .find(|(_, b)| b.contains_uv(uv))
        .map(|(i, b)| (i, b.action.clone()))
}

fn button_colors(style: ButtonStyle, hovered: bool) -> (Rgba, Option<Rgba>, Rgba) {
    let bg = match (style, hovered) {
        (ButtonStyle::Danger, true) => Rgba::BTN_DANGER_HOVER,
        (ButtonStyle::Danger, false) => Rgba::BTN_DANGER,
        (ButtonStyle::Active, true) => Rgba(54, 82, 130, 248),
        (ButtonStyle::Active, false) => Rgba::BTN_ACTIVE,
        (ButtonStyle::WarmActive, true) => Rgba(92, 68, 30, 248),
        (ButtonStyle::WarmActive, false) => Rgba(74, 54, 24, 242),
        (_, true) => Rgba::BTN_HOVER,
        (ButtonStyle::Subtle, false) => Rgba::CARD_BG,
        _ => Rgba::BTN_NORMAL,
    };
    let border = if hovered {
        Some(if style == ButtonStyle::Danger {
            Rgba::DANGER_BORDER
        } else {
            Rgba::HOVER_RIM
        })
    } else {
        match style {
            ButtonStyle::Active => Some(Rgba::ACCENT),
            ButtonStyle::WarmActive => Some(Rgba::AMBER),
            _ => None,
        }
    };
    let fg = match style {
        ButtonStyle::Active => Rgba::ACCENT,
        ButtonStyle::WarmActive => Rgba::AMBER,
        _ => Rgba::TEXT_PRIMARY,
    };
    (bg, border, fg)
}

// ---------------------------------------------------------------------------
// 1. Whisper-Quiet Panel Control Rail
// ---------------------------------------------------------------------------

pub fn build_toolbar_buttons(
    panel: &OverlayPanelConfig,
    source_title: &str,
    source_tag: &str,
    pinned: bool,
    settings_open: bool,
) -> Vec<UiButton<ToolbarAction>> {
    vec![
        UiButton {
            rect_uv: [0.02, 0.14, 0.72, 0.86],
            label: source_title.to_owned(),
            value_text: Some(if pinned { format!("Pinned  •  {source_tag}") } else { source_tag.to_owned() }),
            icon: Some(IconKind::ChevronDown),
            style: ButtonStyle::Subtle,
            slider_value: None,
            action: ToolbarAction::OpenSourcePicker(panel.id),
        },
        UiButton::icon_btn(
            [0.74, 0.14, 0.855, 0.86],
            IconKind::Gear,
            if settings_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            ToolbarAction::ToggleSettings(panel.id),
        ),
        UiButton::icon_btn(
            [0.87, 0.14, 0.98, 0.86],
            IconKind::Close,
            ButtonStyle::Danger,
            ToolbarAction::ClosePanel(panel.id),
        ),
    ]
}

pub fn render_toolbar(
    buttons: &[UiButton<ToolbarAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(TOOLBAR_TEX_W, TOOLBAR_TEX_H);
    let w = TOOLBAR_TEX_W as f32;
    let h = TOOLBAR_TEX_H as f32;

    canvas.fill_rounded_rect(2.0, 2.0, w - 4.0, h - 4.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(2.0, 2.0, w - 4.0, h - 4.0, 20.0, 1.2, Rgba::PANEL_BORDER);

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);
        let (bg, border, fg) = button_colors(btn.style, hovered);

        canvas.fill_rounded_rect(x, y, bw, bh, 13.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 13.0, 1.5, b);
        }

        if let Some(tag) = &btn.value_text {
            // Left status dot (Amber if pinned, Indigo-Sky otherwise)
            let dot_color = if tag.starts_with("Pinned") {
                Rgba::AMBER
            } else {
                Rgba::ACCENT
            };
            canvas.fill_circle(x + 18.0, y + bh * 0.5, 4.5, dot_color);
            let tw = canvas.measure_text_width(tag, 15.0);
            let title_w = (bw - tw - 76.0).max(50.0);
            canvas.draw_text(
                &btn.label,
                x + 32.0,
                y + (bh - 20.0) * 0.42,
                title_w,
                20.0,
                Rgba::TEXT_PRIMARY,
                false,
            );
            canvas.draw_text(
                tag,
                x + bw - tw - 36.0,
                y + (bh - 15.0) * 0.44,
                tw + 4.0,
                15.0,
                if tag.starts_with("Pinned") { Rgba::AMBER } else { Rgba::TEXT_MUTED },
                false,
            );
            if let Some(icon) = btn.icon {
                canvas.draw_icon(icon, x + bw - 20.0, y + bh * 0.5, 14.0, Rgba::TEXT_MUTED);
            }
        } else if let Some(icon) = btn.icon {
            canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 21.0, fg);
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 2. Two-Column Optical Slate Panel Inspector
// ---------------------------------------------------------------------------

pub fn build_settings_buttons(
    panel: &OverlayPanelConfig,
    extras: PanelUiExtras,
) -> Vec<UiButton<SettingsAction>> {
    let is_curved = matches!(panel.shape, OverlayShape::Cylinder { .. });
    let size_frac = ((panel.width_meters - 0.4) / 2.6).clamp(0.0, 1.0);
    let opac_frac = ((panel.opacity - 0.25) / 0.75).clamp(0.0, 1.0);
    let bright_frac = ((extras.brightness - 0.4) / 0.6).clamp(0.0, 1.0);
    let curve_frac = match panel.shape {
        OverlayShape::Quad => 0.0,
        OverlayShape::Cylinder { radius } => ((4.5 - radius) / 3.7).clamp(0.05, 1.0),
    };

    let mut out = Vec::with_capacity(12);

    // Left column top: 2x2 Anchor selector
    let anchors = [
        (OverlayAnchor::World, "World", IconKind::Globe, [0.03, 0.13, 0.21, 0.26]),
        (OverlayAnchor::Head, "HMD", IconKind::Headset, [0.225, 0.13, 0.405, 0.26]),
        (OverlayAnchor::LeftWrist, "Left", IconKind::Hand, [0.03, 0.285, 0.21, 0.415]),
        (OverlayAnchor::RightWrist, "Right", IconKind::Hand, [0.225, 0.285, 0.405, 0.415]),
    ];
    for (anchor, label, icon, rect) in anchors {
        out.push(UiButton {
            rect_uv: rect,
            label: label.into(),
            value_text: None,
            icon: Some(icon),
            style: if panel.anchor == anchor {
                ButtonStyle::Active
            } else {
                ButtonStyle::Subtle
            },
            slider_value: None,
            action: SettingsAction::SetAnchor(panel.id, anchor),
        });
    }

    // Left column bottom: 4 behavior switches
    let toggles = [
        (
            [0.03, 0.52, 0.405, 0.62],
            "Pin Always",
            if extras.pinned { "ON" } else { "OFF" },
            IconKind::Pin,
            if extras.pinned {
                ButtonStyle::WarmActive
            } else {
                ButtonStyle::Normal
            },
            SettingsAction::TogglePin(panel.id),
        ),
        (
            [0.03, 0.638, 0.405, 0.738],
            "Lock Position",
            if extras.move_locked { "ON" } else { "OFF" },
            IconKind::Lock,
            if extras.move_locked {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            SettingsAction::ToggleMoveLock(panel.id),
        ),
        (
            [0.03, 0.756, 0.405, 0.856],
            "Curved Glass",
            if is_curved { "ON" } else { "FLAT" },
            IconKind::Curve,
            if is_curved {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            SettingsAction::ToggleCurve(panel.id),
        ),
        (
            [0.03, 0.874, 0.405, 0.968],
            "View Only",
            if !panel.interactive { "ON" } else { "OFF" },
            IconKind::BlockInput,
            if !panel.interactive {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            SettingsAction::ToggleBlockInput(panel.id),
        ),
    ];
    for (rect, label, state_txt, icon, style, action) in toggles {
        out.push(UiButton {
            rect_uv: rect,
            label: label.into(),
            value_text: Some(state_txt.into()),
            icon: Some(icon),
            style,
            slider_value: None,
            action,
        });
    }

    // Right column: 4 precision hairline sliders
    let sliders = [
        (
            [0.44, 0.13, 0.97, 0.315],
            "Size",
            format!("{:.2} m", panel.width_meters),
            IconKind::Resize,
            size_frac,
            PanelSliderKind::Size,
        ),
        (
            [0.44, 0.34, 0.97, 0.525],
            "Opacity",
            format!("{}%", (panel.opacity * 100.0).round() as u32),
            IconKind::Droplet,
            opac_frac,
            PanelSliderKind::Opacity,
        ),
        (
            [0.44, 0.55, 0.97, 0.735],
            "Brightness",
            format!("{}%", (extras.brightness * 100.0).round() as u32),
            IconKind::Sun,
            bright_frac,
            PanelSliderKind::Brightness,
        ),
        (
            [0.44, 0.76, 0.97, 0.968],
            "Curvature",
            if is_curved {
                format!("{}%", (curve_frac * 100.0).round() as u32)
            } else {
                "Flat".into()
            },
            IconKind::Curve,
            curve_frac,
            PanelSliderKind::Curvature,
        ),
    ];
    for (rect, label, val_txt, icon, frac, kind) in sliders {
        out.push(UiButton {
            rect_uv: rect,
            label: label.into(),
            value_text: Some(val_txt),
            icon: Some(icon),
            style: ButtonStyle::Slider,
            slider_value: Some(frac),
            action: SettingsAction::DragSlider(panel.id, kind),
        });
    }

    out
}

pub fn render_panel_settings(
    buttons: &[UiButton<SettingsAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(SETTINGS_TEX_W, SETTINGS_TEX_H);
    let w = SETTINGS_TEX_W as f32;
    let h = SETTINGS_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, 1.3, Rgba::PANEL_BORDER);

    // Architectural vertical divider between columns
    canvas.draw_line(0.422 * w, 24.0, 0.422 * w, h - 24.0, 1.2, Rgba::PANEL_BORDER);

    // Quiet uppercase micro-headers
    canvas.draw_text("ANCHOR", 0.036 * w, 0.055 * h, 160.0, 15.0, Rgba::TEXT_MUTED, false);
    canvas.draw_text("BEHAVIOR", 0.036 * w, 0.455 * h, 160.0, 15.0, Rgba::TEXT_MUTED, false);
    canvas.draw_text("OPTICS & SCALE", 0.448 * w, 0.055 * h, 240.0, 15.0, Rgba::TEXT_MUTED, false);

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);

        if btn.style == ButtonStyle::Slider {
            canvas.fill_rounded_rect(x, y, bw, bh, 12.0, Rgba::CARD_BG);
            if hovered {
                canvas.stroke_rounded_rect(x, y, bw, bh, 12.0, 1.4, Rgba::HOVER_RIM);
            }
            if let Some(icon) = btn.icon {
                canvas.draw_icon(icon, x + 20.0, y + 20.0, 16.0, Rgba::TEXT_MUTED);
            }
            canvas.draw_text(&btn.label, x + 36.0, y + 10.0, 160.0, 18.0, Rgba::TEXT_PRIMARY, false);
            if let Some(val) = &btn.value_text {
                let vw = canvas.measure_text_width(val, 17.0);
                canvas.draw_text(
                    val,
                    x + bw - vw - 14.0,
                    y + 11.0,
                    vw + 4.0,
                    17.0,
                    Rgba::ACCENT,
                    false,
                );
            }
            canvas.draw_slider(
                x + 6.0,
                y + bh * 0.48,
                bw - 12.0,
                bh * 0.46,
                btn.slider_value.unwrap_or(0.0),
                hovered,
            );
            continue;
        }

        let (bg, border, fg) = button_colors(btn.style, hovered);
        canvas.fill_rounded_rect(x, y, bw, bh, 10.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 10.0, 1.5, b);
        }

        if let Some(state_txt) = &btn.value_text {
            if let Some(icon) = btn.icon {
                canvas.draw_icon(icon, x + 20.0, y + bh * 0.5, 16.0, fg);
            }
            canvas.draw_text(
                &btn.label,
                x + 36.0,
                y + (bh - 17.0) * 0.42,
                bw - 94.0,
                17.0,
                Rgba::TEXT_PRIMARY,
                false,
            );
            let sw = canvas.measure_text_width(state_txt, 14.0);
            canvas.draw_text(
                state_txt,
                x + bw - sw - 12.0,
                y + (bh - 14.0) * 0.44,
                sw + 4.0,
                14.0,
                if matches!(btn.style, ButtonStyle::Active | ButtonStyle::WarmActive) {
                    fg
                } else {
                    Rgba::TEXT_MUTED
                },
                false,
            );
        } else {
            if let Some(icon) = btn.icon {
                canvas.draw_icon(icon, x + 20.0, y + bh * 0.5, 16.0, fg);
                canvas.draw_text(
                    &btn.label,
                    x + 34.0,
                    y + (bh - 17.0) * 0.42,
                    (bw - 40.0).max(20.0),
                    17.0,
                    Rgba::TEXT_PRIMARY,
                    false,
                );
            } else {
                canvas.draw_text(
                    &btn.label,
                    x + 6.0,
                    y + (bh - 17.0) * 0.42,
                    bw - 12.0,
                    17.0,
                    Rgba::TEXT_PRIMARY,
                    true,
                );
            }
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 3. Ultra-Compact Single-Pill Wrist Watch (0.112 m x 0.041 m)
// ---------------------------------------------------------------------------

pub fn build_wrist_watch_buttons(
    visible_master: bool,
    keyboard_open: bool,
    quick_menu_open: bool,
) -> Vec<UiButton<WristWatchAction>> {
    vec![
        UiButton::icon_btn(
            [0.47, 0.17, 0.625, 0.83],
            IconKind::Layers,
            if visible_master {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            WristWatchAction::ToggleMasterVisible,
        ),
        UiButton::icon_btn(
            [0.642, 0.17, 0.797, 0.83],
            IconKind::Keyboard,
            if keyboard_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            WristWatchAction::ToggleKeyboard,
        ),
        UiButton::icon_btn(
            [0.814, 0.17, 0.965, 0.83],
            IconKind::MoreDots,
            if quick_menu_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            WristWatchAction::ToggleQuickMenu,
        ),
    ]
}

pub fn render_wrist_watch(
    status: &HostSystemStatus,
    hmd_battery: Option<u8>,
    session_secs: u64,
    buttons: &[UiButton<WristWatchAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(WRIST_TEX_W, WRIST_TEX_H);
    let w = WRIST_TEX_W as f32;
    let h = WRIST_TEX_H as f32;

    // Single razor-slim horological obsidian pill
    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 32.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 32.0, 1.5, Rgba::PANEL_BORDER);

    // Left: Bold HH:MM + hairline micro-battery bar & % + subtle session minutes
    let time_str = if status.local_time_hhmm.is_empty() {
        "--:--"
    } else {
        &status.local_time_hhmm
    };
    canvas.draw_text(time_str, 24.0, 22.0, 160.0, 44.0, Rgba::TEXT_PRIMARY, false);

    let hmd_pct = hmd_battery.unwrap_or(0);
    let bat_col = if hmd_pct >= 45 {
        Rgba::MINT
    } else if hmd_pct >= 20 {
        Rgba::AMBER
    } else {
        Rgba::DANGER_BORDER
    };
    // Tiny inline micro-gauge (38 x 7 px)
    let gx = 26.0;
    let gy = 104.0;
    canvas.fill_rounded_rect(gx, gy, 38.0, 8.0, 4.0, Rgba::SLIDER_TRACK);
    let fill = (38.0 * (hmd_pct as f32 / 100.0)).max(5.0);
    canvas.fill_rounded_rect(gx, gy, fill, 8.0, 4.0, bat_col);

    let mins = session_secs / 60;
    let sub_line = match hmd_battery {
        Some(p) => format!("{p}%  •  {mins}m"),
        None => format!("--%  •  {mins}m"),
    };
    canvas.draw_text(&sub_line, 72.0, 96.0, 118.0, 18.0, Rgba::TEXT_MUTED, false);

    // Subtle vertical divider before action cluster
    canvas.draw_line(0.445 * w, 24.0, 0.445 * w, h - 24.0, 1.2, Rgba::PANEL_BORDER);

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);
        let (bg, border, fg) = button_colors(btn.style, hovered);

        canvas.fill_rounded_rect(x, y, bw, bh, 20.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 20.0, 1.6, b);
        }
        if let Some(icon) = btn.icon {
            canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 24.0, fg);
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 4. Origin-Aware Wrist Quick Menu Popover (opens above watch on `...`)
// ---------------------------------------------------------------------------

pub fn build_wrist_menu_buttons(
    muted: bool,
    master_volume: f32,
    metrics_open: bool,
    global_settings_open: bool,
    panels: &[OverlayPanelConfig],
) -> Vec<UiButton<WristMenuAction>> {
    let mut buttons = vec![
        // Row 1: 6 crisp compact actions
        UiButton {
            rect_uv: [0.03, 0.06, 0.178, 0.34],
            label: "Add".into(),
            value_text: None,
            icon: Some(IconKind::Plus),
            style: ButtonStyle::Normal,
            slider_value: None,
            action: WristMenuAction::OpenAddPanelPicker,
        },
        UiButton {
            rect_uv: [0.188, 0.06, 0.336, 0.34],
            label: "Center".into(),
            value_text: None,
            icon: Some(IconKind::Recenter),
            style: ButtonStyle::Normal,
            slider_value: None,
            action: WristMenuAction::RecenterWorldPanels,
        },
        UiButton {
            rect_uv: [0.346, 0.06, 0.494, 0.34],
            label: "Stats".into(),
            value_text: None,
            icon: Some(IconKind::Chart),
            style: if metrics_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            slider_value: None,
            action: WristMenuAction::ToggleMetrics,
        },
        UiButton {
            rect_uv: [0.504, 0.06, 0.652, 0.34],
            label: "Prefs".into(),
            value_text: None,
            icon: Some(IconKind::Gear),
            style: if global_settings_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            slider_value: None,
            action: WristMenuAction::ToggleGlobalSettings,
        },
        UiButton {
            rect_uv: [0.662, 0.06, 0.810, 0.34],
            label: "Save".into(),
            value_text: None,
            icon: Some(IconKind::Save),
            style: ButtonStyle::Normal,
            slider_value: None,
            action: WristMenuAction::SaveLayout,
        },
        UiButton {
            rect_uv: [0.820, 0.06, 0.970, 0.34],
            label: "Clear".into(),
            value_text: None,
            icon: Some(IconKind::Trash),
            style: ButtonStyle::Danger,
            slider_value: None,
            action: WristMenuAction::CloseAllPanels,
        },
        // Row 2: Mute + precision volume slider
        UiButton::icon_btn(
            [0.03, 0.40, 0.165, 0.66],
            if muted {
                IconKind::AudioMuted
            } else {
                IconKind::Audio
            },
            if muted {
                ButtonStyle::Danger
            } else {
                ButtonStyle::Normal
            },
            WristMenuAction::ToggleMute,
        ),
        UiButton {
            rect_uv: [0.182, 0.40, 0.970, 0.66],
            label: "Volume".into(),
            value_text: Some(if muted {
                "Muted".into()
            } else {
                format!("{}%", (master_volume * 100.0).round() as u32)
            }),
            icon: None,
            style: ButtonStyle::Slider,
            slider_value: Some(if muted { 0.0 } else { master_volume }),
            action: WristMenuAction::DragVolume,
        },
    ];

    // Row 3: Active panel switcher chips (up to 4)
    let count = panels.len().min(4);
    if count > 0 {
        let right = 0.74;
        let gap = 0.015;
        let usable = (right - 0.03) - gap * (count as f32 - 1.0);
        let cw = usable / count as f32;
        for (i, p) in panels.iter().take(4).enumerate() {
            let x0 = 0.03 + i as f32 * (cw + gap);
            buttons.push(UiButton::simple(
                [x0, 0.72, x0 + cw, 0.93],
                format!("#{}", p.id.0),
                if p.visible {
                    ButtonStyle::Active
                } else {
                    ButtonStyle::Subtle
                },
                WristMenuAction::FocusPanel(p.id),
            ));
        }
    }

    buttons
}

pub fn render_wrist_menu(
    status: &HostSystemStatus,
    buttons: &[UiButton<WristMenuAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(WRIST_MENU_TEX_W, WRIST_MENU_TEX_H);
    let w = WRIST_MENU_TEX_W as f32;
    let h = WRIST_MENU_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, 1.3, Rgba::PANEL_BORDER);

    // PC battery pill on bottom-right
    let pc_label = status
        .pc_battery_percent
        .map_or_else(|| "PC AC".into(), |p| format!("PC {p}%"));
    canvas.fill_rounded_rect(0.75 * w, 0.72 * h, 0.215 * w, 0.21 * h, 10.0, Rgba::CARD_BG);
    canvas.draw_text(
        &pc_label,
        0.75 * w + 4.0,
        0.72 * h + 15.0,
        0.215 * w - 8.0,
        16.0,
        Rgba::TEXT_MUTED,
        true,
    );

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);

        if btn.style == ButtonStyle::Slider {
            canvas.fill_rounded_rect(x, y, bw, bh, 12.0, Rgba::CARD_BG);
            if hovered {
                canvas.stroke_rounded_rect(x, y, bw, bh, 12.0, 1.4, Rgba::HOVER_RIM);
            }
            canvas.draw_text(&btn.label, x + 14.0, y + 7.0, 120.0, 16.0, Rgba::TEXT_MUTED, false);
            if let Some(val) = &btn.value_text {
                let vw = canvas.measure_text_width(val, 16.0);
                canvas.draw_text(val, x + bw - vw - 14.0, y + 7.0, vw + 4.0, 16.0, Rgba::ACCENT, false);
            }
            canvas.draw_slider(
                x + 6.0,
                y + bh * 0.44,
                bw - 12.0,
                bh * 0.50,
                btn.slider_value.unwrap_or(0.0),
                hovered,
            );
            continue;
        }

        let (bg, border, fg) = button_colors(btn.style, hovered);
        canvas.fill_rounded_rect(x, y, bw, bh, 12.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 12.0, 1.5, b);
        }

        if let Some(icon) = btn.icon {
            if btn.label.is_empty() {
                canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 22.0, fg);
            } else {
                canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.36, 20.0, fg);
                canvas.draw_text(
                    &btn.label,
                    x + 4.0,
                    y + bh * 0.62,
                    bw - 8.0,
                    16.0,
                    Rgba::TEXT_PRIMARY,
                    true,
                );
            }
        } else {
            canvas.draw_text(
                &btn.label,
                x + 4.0,
                y + (bh - 16.0) * 0.40,
                bw - 8.0,
                16.0,
                Rgba::TEXT_PRIMARY,
                true,
            );
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 5. Source Picker Popover (Monitors + WGC Windows)
// ---------------------------------------------------------------------------

const SOURCES_PER_PAGE: usize = 6;

pub fn build_picker_buttons(
    sources: &[CaptureSourceInfo],
    page: usize,
) -> Vec<UiButton<PickerAction>> {
    let mut buttons = vec![
        UiButton::simple([0.62, 0.045, 0.81, 0.135], "Refresh", ButtonStyle::Normal, PickerAction::Refresh),
        UiButton::icon_btn([0.83, 0.045, 0.96, 0.135], IconKind::Close, ButtonStyle::Danger, PickerAction::Close),
    ];

    let start = page * SOURCES_PER_PAGE;
    for (row, src) in sources.iter().skip(start).take(SOURCES_PER_PAGE).enumerate() {
        let y0 = 0.175 + row as f32 * 0.112;
        let y1 = y0 + 0.095;
        let (icon, tag) = match &src.id {
            CaptureSourceId::Monitor { .. } => (
                IconKind::Monitor,
                format!(
                    "{}×{}{}",
                    src.resolution.x,
                    src.resolution.y,
                    if src.is_primary { "  Primary" } else { "" }
                ),
            ),
            CaptureSourceId::Window { .. } => (
                IconKind::Window,
                format!("Window  {}×{}", src.resolution.x, src.resolution.y),
            ),
        };
        buttons.push(UiButton {
            rect_uv: [0.04, y0, 0.96, y1],
            label: src.title.clone(),
            value_text: Some(tag),
            icon: Some(icon),
            style: ButtonStyle::Normal,
            slider_value: None,
            action: PickerAction::SelectSource(src.id.clone()),
        });
    }

    if page > 0 {
        buttons.push(UiButton::simple(
            [0.04, 0.875, 0.30, 0.955],
            "Prev",
            ButtonStyle::Subtle,
            PickerAction::PrevPage,
        ));
    }
    if start + SOURCES_PER_PAGE < sources.len() {
        buttons.push(UiButton::simple(
            [0.70, 0.875, 0.96, 0.955],
            "Next",
            ButtonStyle::Subtle,
            PickerAction::NextPage,
        ));
    }

    buttons
}

pub fn render_source_picker(
    title: &str,
    buttons: &[UiButton<PickerAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(PICKER_TEX_W, PICKER_TEX_H);
    let w = PICKER_TEX_W as f32;
    let h = PICKER_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, 1.3, Rgba::PANEL_BORDER);
    canvas.draw_text(title, 26.0, 24.0, 330.0, 22.0, Rgba::TEXT_PRIMARY, false);

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);
        let (bg, border, fg) = button_colors(btn.style, hovered);

        canvas.fill_rounded_rect(x, y, bw, bh, 11.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 11.0, 1.5, b);
        }

        if let Some(tag) = &btn.value_text {
            if let Some(icon) = btn.icon {
                canvas.draw_icon(icon, x + 24.0, y + bh * 0.5, 20.0, Rgba::ACCENT);
            }
            let tw = canvas.measure_text_width(tag, 15.0);
            let title_w = (bw - tw - 72.0).max(80.0);
            canvas.draw_text(&btn.label, x + 46.0, y + (bh - 19.0) * 0.42, title_w, 19.0, Rgba::TEXT_PRIMARY, false);
            canvas.draw_text(tag, x + bw - tw - 14.0, y + (bh - 15.0) * 0.44, tw + 4.0, 15.0, Rgba::TEXT_MUTED, false);
        } else if let Some(icon) = btn.icon {
            canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 19.0, fg);
        } else {
            canvas.draw_text(
                &btn.label,
                x + 6.0,
                y + (bh - 18.0) * 0.42,
                bw - 12.0,
                18.0,
                Rgba::TEXT_PRIMARY,
                true,
            );
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 6. Full-Layout Optical Slate Virtual Keyboard + Japanese IME Header
// ---------------------------------------------------------------------------

pub fn build_keyboard_buttons(
    shift: bool,
    ctrl: bool,
    alt: bool,
    move_locked: bool,
    ime: &ImeCandidateState,
) -> Vec<UiButton<KeyboardAction>> {
    let mut buttons = Vec::with_capacity(96);

    buttons.push(UiButton::simple(
        [0.015, 0.025, 0.078, 0.135],
        if ime.is_open { "あ" } else { "あ/A" },
        if ime.is_open {
            ButtonStyle::Active
        } else {
            ButtonStyle::Normal
        },
        KeyboardAction::ToggleIme,
    ));

    if ime.is_open && (!ime.candidates.is_empty() || !ime.composition.is_empty()) {
        let cand_count = ime.candidates.len().min(6);
        let cand_area_x0 = 0.28;
        let cand_area_x1 = 0.78;
        if cand_count > 0 {
            let gap = 0.006;
            let cw = ((cand_area_x1 - cand_area_x0) - gap * (cand_count as f32 - 1.0))
                / cand_count as f32;
            for (i, cand) in ime.candidates.iter().take(6).enumerate() {
                let x0 = cand_area_x0 + i as f32 * (cw + gap);
                buttons.push(UiButton::simple(
                    [x0, 0.025, x0 + cw, 0.135],
                    format!("{}.{}", i + 1, cand),
                    if ime.selected_index == i as u32 {
                        ButtonStyle::Active
                    } else {
                        ButtonStyle::Subtle
                    },
                    KeyboardAction::SelectImeCandidate(i as u32),
                ));
            }
        }
        buttons.push(UiButton::simple(
            [0.79, 0.025, 0.85, 0.135],
            "確定",
            ButtonStyle::Active,
            KeyboardAction::CommitIme,
        ));
        buttons.push(UiButton::simple(
            [0.856, 0.025, 0.896, 0.135],
            "戻",
            ButtonStyle::Subtle,
            KeyboardAction::CancelIme,
        ));
    }

    buttons.push(UiButton::icon_btn(
        [0.905, 0.025, 0.945, 0.135],
        IconKind::Lock,
        if move_locked {
            ButtonStyle::Active
        } else {
            ButtonStyle::Normal
        },
        KeyboardAction::ToggleMoveLock,
    ));
    buttons.push(UiButton::icon_btn(
        [0.950, 0.025, 0.986, 0.135],
        IconKind::Close,
        ButtonStyle::Danger,
        KeyboardAction::Close,
    ));

    let rows: [&[(&str, f32, KeyboardAction)]; 6] = [
        &[
            ("Esc", 1.25, KeyboardAction::VirtualKey(0x1B)),
            ("F1", 1.0, KeyboardAction::VirtualKey(0x70)),
            ("F2", 1.0, KeyboardAction::VirtualKey(0x71)),
            ("F3", 1.0, KeyboardAction::VirtualKey(0x72)),
            ("F4", 1.0, KeyboardAction::VirtualKey(0x73)),
            ("F5", 1.0, KeyboardAction::VirtualKey(0x74)),
            ("F6", 1.0, KeyboardAction::VirtualKey(0x75)),
            ("F7", 1.0, KeyboardAction::VirtualKey(0x76)),
            ("F8", 1.0, KeyboardAction::VirtualKey(0x77)),
            ("F9", 1.0, KeyboardAction::VirtualKey(0x78)),
            ("F10", 1.0, KeyboardAction::VirtualKey(0x79)),
            ("F11", 1.0, KeyboardAction::VirtualKey(0x7A)),
            ("F12", 1.0, KeyboardAction::VirtualKey(0x7B)),
            ("Prt", 1.15, KeyboardAction::VirtualKey(0x2C)),
            ("Ins", 1.15, KeyboardAction::VirtualKey(0x2D)),
        ],
        &[
            ("`", 1.0, KeyboardAction::VirtualKey(0xC0)),
            ("1", 1.0, KeyboardAction::VirtualKey(b'1' as u16)),
            ("2", 1.0, KeyboardAction::VirtualKey(b'2' as u16)),
            ("3", 1.0, KeyboardAction::VirtualKey(b'3' as u16)),
            ("4", 1.0, KeyboardAction::VirtualKey(b'4' as u16)),
            ("5", 1.0, KeyboardAction::VirtualKey(b'5' as u16)),
            ("6", 1.0, KeyboardAction::VirtualKey(b'6' as u16)),
            ("7", 1.0, KeyboardAction::VirtualKey(b'7' as u16)),
            ("8", 1.0, KeyboardAction::VirtualKey(b'8' as u16)),
            ("9", 1.0, KeyboardAction::VirtualKey(b'9' as u16)),
            ("0", 1.0, KeyboardAction::VirtualKey(b'0' as u16)),
            ("-", 1.0, KeyboardAction::VirtualKey(0xBD)),
            ("=", 1.0, KeyboardAction::VirtualKey(0xBB)),
            ("Bksp", 1.85, KeyboardAction::VirtualKey(0x08)),
            ("<", 0.95, KeyboardAction::VirtualKey(0x25)),
            ("Del", 1.15, KeyboardAction::VirtualKey(0x2E)),
        ],
        &[
            ("Tab", 1.45, KeyboardAction::VirtualKey(0x09)),
            ("Q", 1.0, KeyboardAction::VirtualKey(b'Q' as u16)),
            ("W", 1.0, KeyboardAction::VirtualKey(b'W' as u16)),
            ("E", 1.0, KeyboardAction::VirtualKey(b'E' as u16)),
            ("R", 1.0, KeyboardAction::VirtualKey(b'R' as u16)),
            ("T", 1.0, KeyboardAction::VirtualKey(b'T' as u16)),
            ("Y", 1.0, KeyboardAction::VirtualKey(b'Y' as u16)),
            ("U", 1.0, KeyboardAction::VirtualKey(b'U' as u16)),
            ("I", 1.0, KeyboardAction::VirtualKey(b'I' as u16)),
            ("O", 1.0, KeyboardAction::VirtualKey(b'O' as u16)),
            ("P", 1.0, KeyboardAction::VirtualKey(b'P' as u16)),
            ("[", 1.0, KeyboardAction::VirtualKey(0xDB)),
            ("]", 1.0, KeyboardAction::VirtualKey(0xDD)),
            ("\\", 1.40, KeyboardAction::VirtualKey(0xDC)),
            (">", 0.95, KeyboardAction::VirtualKey(0x27)),
            ("Home", 1.15, KeyboardAction::VirtualKey(0x24)),
        ],
        &[
            ("Caps", 1.65, KeyboardAction::VirtualKey(0x14)),
            ("A", 1.0, KeyboardAction::VirtualKey(b'A' as u16)),
            ("S", 1.0, KeyboardAction::VirtualKey(b'S' as u16)),
            ("D", 1.0, KeyboardAction::VirtualKey(b'D' as u16)),
            ("F", 1.0, KeyboardAction::VirtualKey(b'F' as u16)),
            ("G", 1.0, KeyboardAction::VirtualKey(b'G' as u16)),
            ("H", 1.0, KeyboardAction::VirtualKey(b'H' as u16)),
            ("J", 1.0, KeyboardAction::VirtualKey(b'J' as u16)),
            ("K", 1.0, KeyboardAction::VirtualKey(b'K' as u16)),
            ("L", 1.0, KeyboardAction::VirtualKey(b'L' as u16)),
            (";", 1.0, KeyboardAction::VirtualKey(0xBA)),
            ("'", 1.0, KeyboardAction::VirtualKey(0xDE)),
            ("Enter", 2.20, KeyboardAction::VirtualKey(0x0D)),
            ("^", 0.95, KeyboardAction::VirtualKey(0x26)),
            ("PgUp", 1.15, KeyboardAction::VirtualKey(0x21)),
        ],
        &[
            ("Shift", 2.15, KeyboardAction::ToggleShift),
            ("Z", 1.0, KeyboardAction::VirtualKey(b'Z' as u16)),
            ("X", 1.0, KeyboardAction::VirtualKey(b'X' as u16)),
            ("C", 1.0, KeyboardAction::VirtualKey(b'C' as u16)),
            ("V", 1.0, KeyboardAction::VirtualKey(b'V' as u16)),
            ("B", 1.0, KeyboardAction::VirtualKey(b'B' as u16)),
            ("N", 1.0, KeyboardAction::VirtualKey(b'N' as u16)),
            ("M", 1.0, KeyboardAction::VirtualKey(b'M' as u16)),
            (",", 1.0, KeyboardAction::VirtualKey(0xBC)),
            (".", 1.0, KeyboardAction::VirtualKey(0xBE)),
            ("/", 1.0, KeyboardAction::VirtualKey(0xBF)),
            ("Shift", 2.70, KeyboardAction::ToggleShift),
            ("v", 0.95, KeyboardAction::VirtualKey(0x28)),
            ("PgDn", 1.15, KeyboardAction::VirtualKey(0x22)),
        ],
        &[
            ("Ctrl", 1.35, KeyboardAction::ToggleCtrl),
            ("Win", 1.20, KeyboardAction::VirtualKey(0x5B)),
            ("Alt", 1.25, KeyboardAction::ToggleAlt),
            ("Space", 6.90, KeyboardAction::VirtualKey(0x20)),
            ("Alt", 1.25, KeyboardAction::ToggleAlt),
            ("Ctrl", 1.45, KeyboardAction::ToggleCtrl),
            ("Copy", 1.05, KeyboardAction::ShortcutCopy),
            ("Paste", 1.15, KeyboardAction::ShortcutPaste),
        ],
    ];

    let pad_x = 0.015;
    let gap_x = 0.0045;
    let row_h = 0.118;
    let row_gap = 0.012;
    let start_y = 0.18;

    for (r_idx, row) in rows.iter().enumerate() {
        let total_w: f32 = row.iter().map(|k| k.1).sum();
        let usable = 1.0 - pad_x * 2.0 - gap_x * (row.len() as f32 - 1.0);
        let y0 = start_y + r_idx as f32 * (row_h + row_gap);
        let y1 = y0 + row_h;
        let mut cursor = pad_x;

        for (label, weight, action) in *row {
            let kw = usable * (*weight / total_w);
            let style = match action {
                KeyboardAction::ToggleShift if shift => ButtonStyle::Active,
                KeyboardAction::ToggleCtrl if ctrl => ButtonStyle::Active,
                KeyboardAction::ToggleAlt if alt => ButtonStyle::Active,
                _ => ButtonStyle::Normal,
            };
            let display_label = if !shift && label.len() == 1 && label.chars().all(|c| c.is_ascii_uppercase()) {
                label.to_ascii_lowercase()
            } else {
                (*label).to_owned()
            };
            let icon = match action {
                KeyboardAction::ShortcutCopy => Some(IconKind::Copy),
                KeyboardAction::ShortcutPaste => Some(IconKind::Paste),
                _ => None,
            };
            buttons.push(UiButton {
                rect_uv: [cursor, y0, cursor + kw, y1],
                label: if icon.is_some() { String::new() } else { display_label },
                value_text: None,
                icon,
                style,
                slider_value: None,
                action: action.clone(),
            });
            cursor += kw + gap_x;
        }
    }

    buttons
}

pub fn render_keyboard(
    ime: &ImeCandidateState,
    buttons: &[UiButton<KeyboardAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(KEYBOARD_TEX_W, KEYBOARD_TEX_H);
    let w = KEYBOARD_TEX_W as f32;
    let h = KEYBOARD_TEX_H as f32;

    canvas.fill_rounded_rect(5.0, 4.0, w - 10.0, 0.142 * h, 14.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(5.0, 4.0, w - 10.0, 0.142 * h, 14.0, 1.3, Rgba::PANEL_BORDER);

    let deck_y = 0.16 * h;
    canvas.fill_rounded_rect(5.0, deck_y, w - 10.0, h - deck_y - 4.0, 16.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(5.0, deck_y, w - 10.0, h - deck_y - 4.0, 16.0, 1.3, Rgba::PANEL_BORDER);

    let comp_x = 0.088 * w;
    let comp_w = if ime.is_open && (!ime.candidates.is_empty() || !ime.composition.is_empty()) {
        0.185 * w
    } else {
        0.808 * w
    };
    canvas.fill_rounded_rect(comp_x, 0.025 * h, comp_w, 0.11 * h, 10.0, Rgba::CARD_BG);
    let comp_text = if ime.is_open && !ime.composition.is_empty() {
        ime.composition.as_str()
    } else if ime.is_open {
        "日本語 IME ON"
    } else {
        "Hold Grip to reposition  •  あ/A toggles Japanese IME"
    };
    canvas.draw_text(
        comp_text,
        comp_x + 14.0,
        0.048 * h,
        comp_w - 24.0,
        19.0,
        if ime.is_open {
            Rgba::ACCENT
        } else {
            Rgba::TEXT_MUTED
        },
        false,
    );

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);
        let (bg, border, fg) = button_colors(btn.style, hovered);

        canvas.fill_rounded_rect(x, y, bw, bh, 8.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 8.0, 1.5, b);
        }

        if let Some(icon) = btn.icon {
            canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 19.0, fg);
        } else {
            let font_size = if btn.label.len() > 3 { 17.0 } else { 20.0 };
            canvas.draw_text(
                &btn.label,
                x + 3.0,
                y + (bh - font_size) * 0.40,
                (bw - 6.0).max(10.0),
                font_size,
                Rgba::TEXT_PRIMARY,
                true,
            );
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 7. ALVR Live Telemetry & Statistics Panel
// ---------------------------------------------------------------------------

pub fn build_metrics_buttons(pinned: bool) -> Vec<UiButton<MetricsAction>> {
    vec![
        UiButton {
            rect_uv: [0.71, 0.04, 0.87, 0.13],
            label: "Pin".into(),
            value_text: None,
            icon: Some(IconKind::Pin),
            style: if pinned {
                ButtonStyle::WarmActive
            } else {
                ButtonStyle::Normal
            },
            slider_value: None,
            action: MetricsAction::TogglePin,
        },
        UiButton::icon_btn(
            [0.885, 0.04, 0.965, 0.13],
            IconKind::Close,
            ButtonStyle::Danger,
            MetricsAction::Close,
        ),
    ]
}

fn draw_sparkline(
    canvas: &mut UiCanvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    unit: &str,
    samples: &[f32],
    min_bound: f32,
    color: Rgba,
) {
    canvas.fill_rounded_rect(x, y, w, h, 12.0, Rgba::CARD_BG);
    canvas.draw_text(title, x + 12.0, y + 8.0, w - 90.0, 14.0, Rgba::TEXT_MUTED, false);

    let latest = samples.last().copied().unwrap_or(0.0);
    let max_val = samples
        .iter()
        .copied()
        .fold(min_bound, f32::max)
        .max(min_bound);
    let val_txt = format!("{latest:.1}{unit}");
    let vw = canvas.measure_text_width(&val_txt, 15.0);
    canvas.draw_text(&val_txt, x + w - vw - 12.0, y + 7.0, vw + 4.0, 15.0, color, false);

    let gx0 = x + 12.0;
    let gy0 = y + 32.0;
    let gw = w - 24.0;
    let gh = h - 42.0;
    // Subtle baseline grid
    canvas.draw_line(gx0, gy0 + gh * 0.5, gx0 + gw, gy0 + gh * 0.5, 1.0, Rgba(255, 255, 255, 14));
    canvas.draw_line(gx0, gy0 + gh, gx0 + gw, gy0 + gh, 1.0, Rgba(255, 255, 255, 20));

    if samples.len() >= 2 {
        let denom = (samples.len() - 1) as f32;
        for i in 0..(samples.len() - 1) {
            let x0 = gx0 + (i as f32 / denom) * gw;
            let x1 = gx0 + ((i + 1) as f32 / denom) * gw;
            let y0 = gy0 + gh * (1.0 - (samples[i] / max_val).clamp(0.0, 1.0));
            let y1 = gy0 + gh * (1.0 - (samples[i + 1] / max_val).clamp(0.0, 1.0));
            canvas.draw_line(x0, y0, x1, y1, 2.2, color);
        }
    }
}

pub fn render_metrics_panel(
    latest: &StreamMetricsSnapshot,
    latency_history: &[f32],
    fps_history: &[f32],
    hmd_battery: Option<u8>,
    pc_battery: Option<u8>,
    atlas_res: alvr_common::glam::UVec2,
    active_panels: usize,
    buttons: &[UiButton<MetricsAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(METRICS_TEX_W, METRICS_TEX_H);
    let w = METRICS_TEX_W as f32;
    let h = METRICS_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, 1.3, Rgba::PANEL_BORDER);

    // Header
    canvas.draw_icon(IconKind::Chart, 32.0, 36.0, 20.0, Rgba::ACCENT);
    canvas.draw_text("ALVR TELEMETRY", 52.0, 25.0, 260.0, 20.0, Rgba::TEXT_PRIMARY, false);

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);
        let (bg, border, fg) = button_colors(btn.style, hovered);
        canvas.fill_rounded_rect(x, y, bw, bh, 10.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 10.0, 1.5, b);
        }
        if let Some(icon) = btn.icon {
            if btn.label.is_empty() {
                canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 18.0, fg);
            } else {
                canvas.draw_icon(icon, x + 22.0, y + bh * 0.5, 16.0, fg);
                canvas.draw_text(&btn.label, x + 36.0, y + (bh - 16.0) * 0.40, bw - 42.0, 16.0, Rgba::TEXT_PRIMARY, false);
            }
        }
    }

    // Top KPI Row (3 cards)
    let kpi_y = 0.16 * h;
    let kpi_h = 0.20 * h;
    let lat_col = if latest.total_latency_ms <= 45.0 {
        Rgba::MINT
    } else if latest.total_latency_ms <= 65.0 {
        Rgba::AMBER
    } else {
        Rgba::DANGER_BORDER
    };
    let fps_col = if latest.client_fps >= 68.0 {
        Rgba::MINT
    } else if latest.client_fps >= 45.0 {
        Rgba::AMBER
    } else {
        Rgba::TEXT_PRIMARY
    };
    let kpis = [
        (
            0.035 * w,
            0.295 * w,
            "FPS (HMD / PC)",
            format!("{:.0} / {:.0}", latest.client_fps, latest.server_fps),
            fps_col,
        ),
        (
            0.352 * w,
            0.295 * w,
            "TOTAL LATENCY",
            format!("{:.1} ms", latest.total_latency_ms),
            lat_col,
        ),
        (
            0.669 * w,
            0.296 * w,
            "BITRATE",
            format!("{:.1} Mbps", latest.video_bitrate_mbps),
            Rgba::ACCENT,
        ),
    ];
    for (kx, kw, label, val, col) in kpis {
        canvas.fill_rounded_rect(kx, kpi_y, kw, kpi_h, 12.0, Rgba::CARD_BG);
        canvas.draw_text(label, kx + 12.0, kpi_y + 10.0, kw - 24.0, 13.0, Rgba::TEXT_MUTED, false);
        canvas.draw_text(&val, kx + 12.0, kpi_y + 36.0, kw - 24.0, 26.0, col, false);
    }

    // Middle Stacked Pipeline Latency Bar
    let bar_card_y = 0.39 * h;
    let bar_card_h = 0.21 * h;
    let bx = 0.035 * w;
    let bw = 0.93 * w;
    canvas.fill_rounded_rect(bx, bar_card_y, bw, bar_card_h, 12.0, Rgba::CARD_BG);
    canvas.draw_text(
        "PIPELINE BREAKDOWN",
        bx + 14.0,
        bar_card_y + 9.0,
        240.0,
        13.0,
        Rgba::TEXT_MUTED,
        false,
    );
    let pkt_txt = format!("{} pkt/s  •  Throughput {:.0} Mbps", latest.video_packets_per_sec, latest.throughput_mbps);
    let pw = canvas.measure_text_width(&pkt_txt, 13.0);
    canvas.draw_text(&pkt_txt, bx + bw - pw - 14.0, bar_card_y + 9.0, pw + 4.0, 13.0, Rgba::TEXT_MUTED, false);

    let segs = [
        ("Game", latest.game_latency_ms.max(0.0), Rgba::ACCENT),
        ("Enc", latest.encode_latency_ms.max(0.0), Rgba::AMBER),
        ("Net", latest.network_latency_ms.max(0.0), Rgba::MINT),
        ("Dec", latest.decode_latency_ms.max(0.0), Rgba(178, 136, 255, 255)),
        ("Client", latest.client_compositor_ms.max(0.0), Rgba::TEXT_MUTED),
    ];
    let sum_ms = segs.iter().map(|s| s.1).sum::<f32>().max(1.0);
    let track_x = bx + 14.0;
    let track_y = bar_card_y + 32.0;
    let track_w = bw - 28.0;
    canvas.fill_rounded_rect(track_x, track_y, track_w, 12.0, 6.0, Rgba::SLIDER_TRACK);
    let mut sx = track_x;
    for (_, ms, col) in &segs {
        let sw = (track_w * (*ms / sum_ms)).max(if *ms > 0.1 { 4.0 } else { 0.0 });
        if sw > 0.5 {
            canvas.fill_rounded_rect(sx, track_y, sw.min(track_x + track_w - sx), 12.0, 4.0, *col);
            sx += sw;
        }
    }

    // Legend under stacked bar
    let leg_y = bar_card_y + 54.0;
    let col_w = track_w / 5.0;
    for (i, (name, ms, col)) in segs.iter().enumerate() {
        let lx = track_x + i as f32 * col_w;
        canvas.fill_circle(lx + 5.0, leg_y + 9.0, 4.5, *col);
        let txt = format!("{name} {ms:.1}");
        canvas.draw_text(&txt, lx + 14.0, leg_y + 1.0, col_w - 16.0, 14.0, Rgba::TEXT_PRIMARY, false);
    }

    // Bottom Rolling Sparklines (Latency & FPS)
    let chart_y = 0.63 * h;
    let chart_h = 0.26 * h;
    draw_sparkline(
        &mut canvas,
        0.035 * w,
        chart_y,
        0.452 * w,
        chart_h,
        "LATENCY HISTORY",
        " ms",
        latency_history,
        60.0,
        lat_col,
    );
    draw_sparkline(
        &mut canvas,
        0.513 * w,
        chart_y,
        0.452 * w,
        chart_h,
        "FPS HISTORY",
        " fps",
        fps_history,
        90.0,
        Rgba::ACCENT,
    );

    // Footer status strip
    let hmd_s = hmd_battery.map_or_else(|| "--%".into(), |b| format!("{b}%"));
    let pc_s = pc_battery.map_or_else(|| "AC".into(), |b| format!("{b}%"));
    let atlas_s = if atlas_res.x > 0 {
        format!("{}×{}", atlas_res.x, atlas_res.y)
    } else {
        "Idle".into()
    };
    let footer = format!("HMD {hmd_s}   •   PC {pc_s}   •   Overlay Atlas {atlas_s}   •   {active_panels} Panel(s)");
    canvas.draw_text(&footer, 0.04 * w, 0.92 * h, 0.92 * w, 15.0, Rgba::TEXT_MUTED, true);

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 8. Tabbed Global Overlay Settings UI (General | Display | Keyboard | Alerts)
// ---------------------------------------------------------------------------

pub fn build_global_settings_buttons(
    tab: SettingsTab,
    prefs: GlobalOverlayPrefs,
) -> Vec<UiButton<GlobalSettingsAction>> {
    let mut buttons = vec![
        // Header actions
        UiButton::simple([0.70, 0.04, 0.86, 0.13], "Save", ButtonStyle::Normal, GlobalSettingsAction::SaveNow),
        UiButton::icon_btn([0.88, 0.04, 0.965, 0.13], IconKind::Close, ButtonStyle::Danger, GlobalSettingsAction::Close),
        // Top 4-tab segmented bar
        UiButton::simple(
            [0.035, 0.16, 0.258, 0.255],
            "General",
            if tab == SettingsTab::General { ButtonStyle::Active } else { ButtonStyle::Subtle },
            GlobalSettingsAction::SelectTab(SettingsTab::General),
        ),
        UiButton::simple(
            [0.270, 0.16, 0.493, 0.255],
            "Wrist & Panels",
            if tab == SettingsTab::Display { ButtonStyle::Active } else { ButtonStyle::Subtle },
            GlobalSettingsAction::SelectTab(SettingsTab::Display),
        ),
        UiButton::simple(
            [0.505, 0.16, 0.728, 0.255],
            "Keyboard",
            if tab == SettingsTab::Keyboard { ButtonStyle::Active } else { ButtonStyle::Subtle },
            GlobalSettingsAction::SelectTab(SettingsTab::Keyboard),
        ),
        UiButton::simple(
            [0.740, 0.16, 0.965, 0.255],
            "Alerts",
            if tab == SettingsTab::Alerts { ButtonStyle::Active } else { ButtonStyle::Subtle },
            GlobalSettingsAction::SelectTab(SettingsTab::Alerts),
        ),
    ];

    match tab {
        SettingsTab::General => {
            let smooth_frac = (prefs.pointer_smoothing / 0.80).clamp(0.0, 1.0);
            let scroll_frac = ((prefs.scroll_speed - 0.10) / 0.50).clamp(0.0, 1.0);
            buttons.extend([
                // Left Col: Dominant Hand
                UiButton::simple(
                    [0.035, 0.35, 0.255, 0.46],
                    "Right (Watch L)",
                    if prefs.dominant_hand == DominantHand::Right { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetDominantHand(DominantHand::Right),
                ),
                UiButton::simple(
                    [0.268, 0.35, 0.485, 0.46],
                    "Left (Watch R)",
                    if prefs.dominant_hand == DominantHand::Left { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetDominantHand(DominantHand::Left),
                ),
                // Left Col: Right-Click Mode
                UiButton::simple(
                    [0.035, 0.56, 0.195, 0.67],
                    "Touch+Trig",
                    if prefs.right_click_mode == RightClickMode::TouchModTrigger { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetRightClickMode(RightClickMode::TouchModTrigger),
                ),
                UiButton::simple(
                    [0.205, 0.56, 0.365, 0.67],
                    "Click+Trig",
                    if prefs.right_click_mode == RightClickMode::ClickModTrigger { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetRightClickMode(RightClickMode::ClickModTrigger),
                ),
                UiButton::simple(
                    [0.375, 0.56, 0.485, 0.67],
                    "B / Y",
                    if prefs.right_click_mode == RightClickMode::DirectSecondary { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetRightClickMode(RightClickMode::DirectSecondary),
                ),
                // Left Col: Animations
                UiButton::simple(
                    [0.035, 0.77, 0.255, 0.88],
                    "Smooth",
                    if !prefs.reduced_motion { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetReducedMotion(false),
                ),
                UiButton::simple(
                    [0.268, 0.77, 0.485, 0.88],
                    "Instant",
                    if prefs.reduced_motion { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetReducedMotion(true),
                ),
                // Right Col: Pointer Smoothing + Scroll Speed
                UiButton {
                    rect_uv: [0.525, 0.35, 0.965, 0.57],
                    label: "Pointer Smoothing".into(),
                    value_text: Some(format!("{:.0}%", smooth_frac * 100.0)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(smooth_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::PointerSmoothing),
                },
                UiButton {
                    rect_uv: [0.525, 0.61, 0.965, 0.83],
                    label: "Scroll Speed".into(),
                    value_text: Some(format!("{:.0}%", scroll_frac * 100.0)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(scroll_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::ScrollSpeed),
                },
            ]);
        }
        SettingsTab::Display => {
            let wrist_frac = ((prefs.wrist_scale - 0.80) / 0.50).clamp(0.0, 1.0);
            let width_frac = ((prefs.default_width_m - 0.80) / 1.40).clamp(0.0, 1.0);
            buttons.extend([
                // Left Col: Wrist Glance Angle
                UiButton::simple(
                    [0.035, 0.35, 0.178, 0.46],
                    "Tight",
                    if prefs.glance_sensitivity == GlanceSensitivity::Tight { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetGlanceSensitivity(GlanceSensitivity::Tight),
                ),
                UiButton::simple(
                    [0.188, 0.35, 0.332, 0.46],
                    "Normal",
                    if prefs.glance_sensitivity == GlanceSensitivity::Normal { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetGlanceSensitivity(GlanceSensitivity::Normal),
                ),
                UiButton::simple(
                    [0.342, 0.35, 0.485, 0.46],
                    "Wide",
                    if prefs.glance_sensitivity == GlanceSensitivity::Wide { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetGlanceSensitivity(GlanceSensitivity::Wide),
                ),
                // Left Col: New Panel Shape
                UiButton::simple(
                    [0.035, 0.56, 0.255, 0.67],
                    "Curved",
                    if prefs.default_curved { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetDefaultCurved(true),
                ),
                UiButton::simple(
                    [0.268, 0.56, 0.485, 0.67],
                    "Flat",
                    if !prefs.default_curved { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetDefaultCurved(false),
                ),
                // Left Col: Overlay Stream Max FPS
                UiButton::simple(
                    [0.035, 0.77, 0.178, 0.88],
                    "30 fps",
                    if prefs.max_fps <= 30 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetMaxFps(30),
                ),
                UiButton::simple(
                    [0.188, 0.77, 0.332, 0.88],
                    "45 fps",
                    if prefs.max_fps > 30 && prefs.max_fps <= 45 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetMaxFps(45),
                ),
                UiButton::simple(
                    [0.342, 0.77, 0.485, 0.88],
                    "60 fps",
                    if prefs.max_fps > 45 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetMaxFps(60),
                ),
                // Right Col: Wrist Watch Scale + Default Panel Width
                UiButton {
                    rect_uv: [0.525, 0.35, 0.965, 0.57],
                    label: "Wrist Watch Scale".into(),
                    value_text: Some(format!("{:.2}×", prefs.wrist_scale)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(wrist_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::WristScale),
                },
                UiButton {
                    rect_uv: [0.525, 0.61, 0.965, 0.83],
                    label: "Default Panel Width".into(),
                    value_text: Some(format!("{:.2} m", prefs.default_width_m)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(width_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::DefaultWidth),
                },
            ]);
        }
        SettingsTab::Keyboard => {
            let kb_frac = ((prefs.keyboard_scale - 0.75) / 0.55).clamp(0.0, 1.0);
            buttons.extend([
                UiButton {
                    rect_uv: [0.035, 0.35, 0.485, 0.57],
                    label: "Keyboard Scale".into(),
                    value_text: Some(format!("{:.2}×", prefs.keyboard_scale)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(kb_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::KeyboardScale),
                },
                UiButton::simple(
                    [0.035, 0.68, 0.255, 0.80],
                    "Hide w/ Overlays",
                    if prefs.keyboard_auto_hide { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetKeyboardAutoHide(true),
                ),
                UiButton::simple(
                    [0.268, 0.68, 0.485, 0.80],
                    "Keep Open",
                    if !prefs.keyboard_auto_hide { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetKeyboardAutoHide(false),
                ),
                UiButton::simple(
                    [0.525, 0.35, 0.965, 0.50],
                    "Open / Close Keyboard Preview",
                    ButtonStyle::Normal,
                    GlobalSettingsAction::ToggleKeyboardNow,
                ),
            ]);
        }
        SettingsTab::Alerts => {
            let n_frac = ((prefs.notification_scale - 0.75) / 0.55).clamp(0.0, 1.0);
            buttons.extend([
                // Left Col: Windows Notifications ON/OFF
                UiButton::simple(
                    [0.035, 0.35, 0.255, 0.46],
                    "Enabled",
                    if prefs.notifications_enabled { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetNotificationsEnabled(true),
                ),
                UiButton::simple(
                    [0.268, 0.35, 0.485, 0.46],
                    "Muted",
                    if !prefs.notifications_enabled { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetNotificationsEnabled(false),
                ),
                // Left Col: Toast Position
                UiButton::simple(
                    [0.035, 0.56, 0.178, 0.67],
                    "Top-R",
                    if prefs.notification_pos == NotifPosition::TopRight { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetNotificationPos(NotifPosition::TopRight),
                ),
                UiButton::simple(
                    [0.188, 0.56, 0.332, 0.67],
                    "Top-C",
                    if prefs.notification_pos == NotifPosition::TopCenter { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetNotificationPos(NotifPosition::TopCenter),
                ),
                UiButton::simple(
                    [0.342, 0.56, 0.485, 0.67],
                    "Bot-C",
                    if prefs.notification_pos == NotifPosition::BottomCenter { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetNotificationPos(NotifPosition::BottomCenter),
                ),
                // Left Col: Low Battery Warning Threshold
                UiButton::simple(
                    [0.035, 0.77, 0.140, 0.88],
                    "Off",
                    if prefs.low_battery_warn_pct == 0 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetLowBatteryWarn(0),
                ),
                UiButton::simple(
                    [0.150, 0.77, 0.255, 0.88],
                    "15%",
                    if prefs.low_battery_warn_pct == 15 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetLowBatteryWarn(15),
                ),
                UiButton::simple(
                    [0.265, 0.77, 0.370, 0.88],
                    "20%",
                    if prefs.low_battery_warn_pct == 20 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetLowBatteryWarn(20),
                ),
                UiButton::simple(
                    [0.380, 0.77, 0.485, 0.88],
                    "30%",
                    if prefs.low_battery_warn_pct == 30 { ButtonStyle::Active } else { ButtonStyle::Subtle },
                    GlobalSettingsAction::SetLowBatteryWarn(30),
                ),
                // Right Col: Notification Scale + Test Notification button
                UiButton {
                    rect_uv: [0.525, 0.35, 0.965, 0.57],
                    label: "Notification Scale".into(),
                    value_text: Some(format!("{:.2}×", prefs.notification_scale)),
                    icon: None,
                    style: ButtonStyle::Slider,
                    slider_value: Some(n_frac),
                    action: GlobalSettingsAction::DragSlider(GlobalSliderKind::NotificationScale),
                },
                UiButton::simple(
                    [0.525, 0.63, 0.965, 0.77],
                    "Send Test Notification",
                    ButtonStyle::Normal,
                    GlobalSettingsAction::SendTestNotification,
                ),
            ]);
        }
    }

    buttons
}

pub fn render_global_settings(
    tab: SettingsTab,
    buttons: &[UiButton<GlobalSettingsAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(GLOBAL_SETTINGS_TEX_W, GLOBAL_SETTINGS_TEX_H);
    let w = GLOBAL_SETTINGS_TEX_W as f32;
    let h = GLOBAL_SETTINGS_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 20.0, 1.3, Rgba::PANEL_BORDER);

    canvas.draw_icon(IconKind::Gear, 32.0, 35.0, 20.0, Rgba::ACCENT);
    canvas.draw_text("OVERLAY SETTINGS", 52.0, 24.0, 280.0, 20.0, Rgba::TEXT_PRIMARY, false);
    canvas.draw_line(22.0, 0.28 * h, w - 22.0, 0.28 * h, 1.1, Rgba::PANEL_BORDER);
    canvas.draw_line(0.505 * w, 0.30 * h, 0.505 * w, h - 22.0, 1.1, Rgba::PANEL_BORDER);

    match tab {
        SettingsTab::General => {
            canvas.draw_text("DOMINANT HAND", 0.038 * w, 0.302 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("RIGHT-CLICK (A/X + TRIGGER)", 0.038 * w, 0.512 * h, 270.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("MOTION & ANIMATIONS", 0.038 * w, 0.722 * h, 250.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.fill_rounded_rect(0.525 * w, 0.865 * h, 0.44 * w, 0.095 * h, 10.0, Rgba::CARD_BG);
            canvas.draw_text(
                "Grip+Trig: Scale  •  2x Left X: Toggle",
                0.53 * w,
                0.893 * h,
                0.43 * w,
                13.5,
                Rgba::TEXT_MUTED,
                true,
            );
        }
        SettingsTab::Display => {
            canvas.draw_text("WRIST GLANCE ANGLE", 0.038 * w, 0.302 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("DEFAULT PANEL SHAPE", 0.038 * w, 0.512 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("OVERLAY STREAM MAX FPS", 0.038 * w, 0.722 * h, 260.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.fill_rounded_rect(0.525 * w, 0.865 * h, 0.44 * w, 0.095 * h, 10.0, Rgba::CARD_BG);
            canvas.draw_text(
                "Zero GPU/VPU load when overlays hidden",
                0.53 * w,
                0.893 * h,
                0.43 * w,
                13.5,
                Rgba::TEXT_MUTED,
                true,
            );
        }
        SettingsTab::Keyboard => {
            canvas.draw_text("SIZE & BEHAVIOR", 0.038 * w, 0.302 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("ON OVERLAY HIDE", 0.038 * w, 0.628 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("INPUT NOTES", 0.528 * w, 0.302 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.fill_rounded_rect(0.525 * w, 0.55 * h, 0.44 * w, 0.35 * h, 12.0, Rgba::CARD_BG);
            canvas.draw_text("• あ/A sends Alt+Grave for JP IME", 0.545 * w, 0.60 * h, 0.40 * w, 15.0, Rgba::TEXT_PRIMARY, false);
            canvas.draw_text("• Live Windows IMM32 candidates", 0.545 * w, 0.68 * h, 0.40 * w, 15.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("• Hold Grip on deck to reposition", 0.545 * w, 0.76 * h, 0.40 * w, 15.0, Rgba::TEXT_MUTED, false);
        }
        SettingsTab::Alerts => {
            canvas.draw_text("WINDOWS TOAST NOTIFICATIONS", 0.038 * w, 0.302 * h, 270.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("NOTIFICATION PLACEMENT", 0.038 * w, 0.512 * h, 250.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("HMD LOW BATTERY WARNING", 0.038 * w, 0.722 * h, 260.0, 13.0, Rgba::TEXT_MUTED, false);
            canvas.draw_text("PREVIEW", 0.528 * w, 0.302 * h, 240.0, 13.0, Rgba::TEXT_MUTED, false);
        }
    }

    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let hovered = hovered_idx == Some(idx);

        if btn.style == ButtonStyle::Slider {
            canvas.fill_rounded_rect(x, y, bw, bh, 12.0, Rgba::CARD_BG);
            if hovered {
                canvas.stroke_rounded_rect(x, y, bw, bh, 12.0, 1.4, Rgba::HOVER_RIM);
            }
            canvas.draw_text(&btn.label, x + 14.0, y + 10.0, 175.0, 17.0, Rgba::TEXT_PRIMARY, false);
            if let Some(val) = &btn.value_text {
                let vw = canvas.measure_text_width(val, 16.0);
                canvas.draw_text(val, x + bw - vw - 14.0, y + 11.0, vw + 4.0, 16.0, Rgba::ACCENT, false);
            }
            canvas.draw_slider(
                x + 6.0,
                y + bh * 0.48,
                bw - 12.0,
                bh * 0.46,
                btn.slider_value.unwrap_or(0.0),
                hovered,
            );
            continue;
        }

        let (bg, border, fg) = button_colors(btn.style, hovered);
        canvas.fill_rounded_rect(x, y, bw, bh, 10.0, bg);
        if let Some(b) = border {
            canvas.stroke_rounded_rect(x, y, bw, bh, 10.0, 1.5, b);
        }
        if let Some(icon) = btn.icon {
            canvas.draw_icon(icon, x + bw * 0.5, y + bh * 0.5, 18.0, fg);
        } else {
            let fs = if btn.label.len() > 13 {
                13.5
            } else if btn.label.len() > 8 {
                14.5
            } else {
                16.0
            };
            canvas.draw_text(&btn.label, x + 4.0, y + (bh - fs) * 0.42, bw - 8.0, fs, Rgba::TEXT_PRIMARY, true);
        }
    }

    canvas.pixels
}

// ---------------------------------------------------------------------------
// 9. Optical Slate Toast Notification
// ---------------------------------------------------------------------------

pub fn render_notification(notif: &HostNotification) -> Vec<u8> {
    let mut canvas = UiCanvas::new(NOTIF_TEX_W, NOTIF_TEX_H);
    let w = NOTIF_TEX_W as f32;
    let h = NOTIF_TEX_H as f32;

    canvas.fill_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 18.0, Rgba::PANEL_BG);
    canvas.stroke_rounded_rect(3.0, 3.0, w - 6.0, h - 6.0, 18.0, 1.3, Rgba::PANEL_BORDER);
    canvas.fill_rounded_rect(14.0, 18.0, 4.0, h - 36.0, 2.0, Rgba::ACCENT);

    let header = if notif.app_name.is_empty() {
        notif.title.clone()
    } else {
        format!("{} — {}", notif.app_name, notif.title)
    };
    canvas.draw_text(&header, 28.0, 18.0, w - 44.0, 21.0, Rgba::TEXT_PRIMARY, false);
    canvas.draw_text(&notif.body, 28.0, 52.0, w - 44.0, 18.0, Rgba::TEXT_MUTED, false);

    canvas.pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_common::Pose;

    #[test]
    fn rail_inspector_and_watch_buttons_hit_test_cleanly_without_overlap() {
        let panel = OverlayPanelConfig {
            id: OverlayId(1),
            source_id: CaptureSourceId::Monitor {
                index: 0,
                device_name: r"\\.\DISPLAY1".into(),
            },
            visible: true,
            anchor: OverlayAnchor::World,
            local_pose: Pose::IDENTITY,
            width_meters: 1.4,
            shape: OverlayShape::Quad,
            opacity: 1.0,
            interactive: true,
        };

        let rail = build_toolbar_buttons(&panel, "Display 1", "Primary", false, false);
        assert_eq!(rail.len(), 3);
        for (i, b) in rail.iter().enumerate() {
            let center = Vec2::new((b.rect_uv[0] + b.rect_uv[2]) * 0.5, (b.rect_uv[1] + b.rect_uv[3]) * 0.5);
            assert_eq!(hit_test_buttons(&rail, center).map(|(idx, _)| idx), Some(i));
        }

        let inspector = build_settings_buttons(&panel, PanelUiExtras::new());
        for (i, b) in inspector.iter().enumerate() {
            let center = Vec2::new((b.rect_uv[0] + b.rect_uv[2]) * 0.5, (b.rect_uv[1] + b.rect_uv[3]) * 0.5);
            assert_eq!(hit_test_buttons(&inspector, center).map(|(idx, _)| idx), Some(i));
        }

        let watch = build_wrist_watch_buttons(true, false, true);
        assert_eq!(watch.len(), 3);
        for (i, b) in watch.iter().enumerate() {
            let center = Vec2::new((b.rect_uv[0] + b.rect_uv[2]) * 0.5, (b.rect_uv[1] + b.rect_uv[3]) * 0.5);
            assert_eq!(hit_test_buttons(&watch, center).map(|(idx, _)| idx), Some(i));
        }

        let menu = build_wrist_menu_buttons(false, 0.72, false, false, &[panel.clone()]);
        for (i, b) in menu.iter().enumerate() {
            let center = Vec2::new((b.rect_uv[0] + b.rect_uv[2]) * 0.5, (b.rect_uv[1] + b.rect_uv[3]) * 0.5);
            assert_eq!(hit_test_buttons(&menu, center).map(|(idx, _)| idx), Some(i));
        }

        let metrics_btns = build_metrics_buttons(false);
        assert_eq!(
            render_metrics_panel(
                &StreamMetricsSnapshot::default(),
                &[32.0, 34.0, 31.5],
                &[72.0, 72.0, 71.8],
                Some(82),
                Some(94),
                alvr_common::glam::UVec2::new(2560, 1440),
                1,
                &metrics_btns,
                None,
            )
            .len(),
            (METRICS_TEX_W * METRICS_TEX_H * 4) as usize
        );

        for tab in [
            SettingsTab::General,
            SettingsTab::Display,
            SettingsTab::Keyboard,
            SettingsTab::Alerts,
        ] {
            let gs_btns = build_global_settings_buttons(tab, GlobalOverlayPrefs::new(45, true));
            for (i, b) in gs_btns.iter().enumerate() {
                let center = Vec2::new((b.rect_uv[0] + b.rect_uv[2]) * 0.5, (b.rect_uv[1] + b.rect_uv[3]) * 0.5);
                assert_eq!(hit_test_buttons(&gs_btns, center).map(|(idx, _)| idx), Some(i));
            }
            assert_eq!(
                render_global_settings(tab, &gs_btns, Some(2)).len(),
                (GLOBAL_SETTINGS_TEX_W * GLOBAL_SETTINGS_TEX_H * 4) as usize
            );
        }

        assert_eq!(render_toolbar(&rail, Some(0)).len(), (TOOLBAR_TEX_W * TOOLBAR_TEX_H * 4) as usize);
        assert_eq!(render_panel_settings(&inspector, Some(8)).len(), (SETTINGS_TEX_W * SETTINGS_TEX_H * 4) as usize);
    }

    #[test]
    fn keyboard_ime_candidates_and_keys_render_and_hit_test() {
        let ime = ImeCandidateState {
            is_open: true,
            composition: "にほんご".into(),
            cursor_pos: 4,
            candidates: vec!["日本語".into(), "二本語".into()],
            selected_index: 0,
        };
        let buttons = build_keyboard_buttons(false, false, false, false, &ime);
        assert!(buttons.iter().any(|b| b.action == KeyboardAction::SelectImeCandidate(0)));
        assert!(buttons.iter().any(|b| b.action == KeyboardAction::ShortcutCopy));
        let rgba = render_keyboard(&ime, &buttons, Some(0));
        assert_eq!(rgba.len(), (KEYBOARD_TEX_W * KEYBOARD_TEX_H * 4) as usize);
    }
}
