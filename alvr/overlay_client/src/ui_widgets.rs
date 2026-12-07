use crate::ui_canvas::{Rgba, UiCanvas};
use alvr_common::glam::Vec2;
use alvr_overlay_protocol::{
    CaptureSourceId, CaptureSourceInfo, HostNotification, HostSystemStatus, ImeCandidateState,
    OverlayAnchor, OverlayId, OverlayPanelConfig, OverlayShape,
};

pub const TOOLBAR_TEX_W: u32 = 768;
pub const TOOLBAR_TEX_H: u32 = 88;
pub const WRIST_TEX_W: u32 = 560;
pub const WRIST_TEX_H: u32 = 380;
pub const PICKER_TEX_W: u32 = 640;
pub const PICKER_TEX_H: u32 = 520;
pub const KEYBOARD_TEX_W: u32 = 1024;
pub const KEYBOARD_TEX_H: u32 = 448;
pub const NOTIF_TEX_W: u32 = 560;
pub const NOTIF_TEX_H: u32 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Normal,
    Active,
    Danger,
    Subtle,
}

#[derive(Clone, Debug)]
pub struct UiButton<A: Clone> {
    /// Normalized `(u0, v0, u1, v1)` where `(0, 0)` is top-left and `(1, 1)` is bottom-right.
    pub rect_uv: [f32; 4],
    pub label: String,
    pub style: ButtonStyle,
    pub action: A,
}

impl<A: Clone> UiButton<A> {
    pub fn contains_uv(&self, uv: Vec2) -> bool {
        uv.x >= self.rect_uv[0]
            && uv.x <= self.rect_uv[2]
            && uv.y >= self.rect_uv[1]
            && uv.y <= self.rect_uv[3]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    CycleAnchor(OverlayId),
    ToggleCurve(OverlayId),
    ResizeDelta(OverlayId, i8),
    CycleOpacity(OverlayId),
    ToggleLock(OverlayId),
    OpenSourcePicker(OverlayId),
    ToggleKeyboard,
    ClosePanel(OverlayId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WristAction {
    ToggleMasterVisible,
    OpenAddPanelPicker,
    ToggleKeyboard,
    RecenterWorldPanels,
    ToggleMute,
    VolumeDelta(i8),
    FocusPanel(OverlayId),
    SaveLayout,
    RefreshSources,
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
    ToggleShift,
    ToggleCtrl,
    ToggleAlt,
    ToggleIme,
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

fn draw_button_list<A: Clone>(
    canvas: &mut UiCanvas,
    buttons: &[UiButton<A>],
    hovered_idx: Option<usize>,
    font_size: f32,
) {
    let w = canvas.width as f32;
    let h = canvas.height as f32;
    for (idx, btn) in buttons.iter().enumerate() {
        let x = btn.rect_uv[0] * w;
        let y = btn.rect_uv[1] * h;
        let bw = (btn.rect_uv[2] - btn.rect_uv[0]) * w;
        let bh = (btn.rect_uv[3] - btn.rect_uv[1]) * h;
        let is_hovered = hovered_idx == Some(idx);

        let bg = match (btn.style, is_hovered) {
            (ButtonStyle::Danger, true) => Rgba::BTN_DANGER_HOVER,
            (ButtonStyle::Danger, false) => Rgba::BTN_DANGER,
            (_, true) => Rgba::BTN_HOVER,
            (ButtonStyle::Active, false) => Rgba::BTN_ACTIVE,
            (ButtonStyle::Subtle, false) => Rgba::CARD_BG,
            (ButtonStyle::Normal, false) => Rgba::BTN_NORMAL,
        };

        canvas.fill_rounded_rect(x, y, bw, bh, 12.0, bg);
        if is_hovered {
            canvas.stroke_rounded_rect(x, y, bw, bh, 12.0, 2.0, Rgba::TEXT_PRIMARY);
        }
        let text_y = y + (bh - font_size) * 0.42;
        canvas.draw_text(
            &btn.label,
            x + 6.0,
            text_y,
            (bw - 12.0).max(8.0),
            font_size,
            Rgba::TEXT_PRIMARY,
            true,
        );
    }
}

pub fn build_toolbar_buttons(panel: &OverlayPanelConfig) -> Vec<UiButton<ToolbarAction>> {
    let anchor_label = match panel.anchor {
        OverlayAnchor::World => "World",
        OverlayAnchor::Head => "Head",
        OverlayAnchor::LeftWrist => "L-Wrist",
        OverlayAnchor::RightWrist => "R-Wrist",
    };
    let curve_label = match panel.shape {
        OverlayShape::Cylinder { .. } => "Curved",
        OverlayShape::Quad => "Flat",
    };
    let opac_label = format!("{}%", (panel.opacity * 100.0).round() as u32);
    let lock_label = if panel.interactive { "Lock" } else { "Locked" };

    let specs: [(&str, ButtonStyle, ToolbarAction, f32); 9] = [
        (anchor_label, ButtonStyle::Normal, ToolbarAction::CycleAnchor(panel.id), 1.15),
        (
            curve_label,
            if matches!(panel.shape, OverlayShape::Cylinder { .. }) {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            ToolbarAction::ToggleCurve(panel.id),
            1.05,
        ),
        ("-", ButtonStyle::Normal, ToolbarAction::ResizeDelta(panel.id, -1), 0.65),
        ("+", ButtonStyle::Normal, ToolbarAction::ResizeDelta(panel.id, 1), 0.65),
        (&opac_label, ButtonStyle::Normal, ToolbarAction::CycleOpacity(panel.id), 0.9),
        (
            lock_label,
            if panel.interactive {
                ButtonStyle::Normal
            } else {
                ButtonStyle::Active
            },
            ToolbarAction::ToggleLock(panel.id),
            0.95,
        ),
        ("Source", ButtonStyle::Normal, ToolbarAction::OpenSourcePicker(panel.id), 1.1),
        ("KB", ButtonStyle::Normal, ToolbarAction::ToggleKeyboard, 0.75),
        ("X", ButtonStyle::Danger, ToolbarAction::ClosePanel(panel.id), 0.65),
    ];

    let total_weight: f32 = specs.iter().map(|s| s.3).sum();
    let pad_x = 0.014;
    let gap = 0.010;
    let usable_w = 1.0 - pad_x * 2.0 - gap * (specs.len() as f32 - 1.0);
    let mut cursor = pad_x;

    specs
        .into_iter()
        .map(|(label, style, action, weight)| {
            let bw = usable_w * (weight / total_weight);
            let rect = [cursor, 0.16, cursor + bw, 0.84];
            cursor += bw + gap;
            UiButton {
                rect_uv: rect,
                label: label.to_owned(),
                style,
                action,
            }
        })
        .collect()
}

pub fn render_toolbar(
    panel: &OverlayPanelConfig,
    buttons: &[UiButton<ToolbarAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(TOOLBAR_TEX_W, TOOLBAR_TEX_H);
    canvas.fill_rounded_rect(
        2.0,
        2.0,
        TOOLBAR_TEX_W as f32 - 4.0,
        TOOLBAR_TEX_H as f32 - 4.0,
        24.0,
        Rgba::PANEL_BG,
    );
    canvas.stroke_rounded_rect(
        2.0,
        2.0,
        TOOLBAR_TEX_W as f32 - 4.0,
        TOOLBAR_TEX_H as f32 - 4.0,
        24.0,
        2.0,
        Rgba::PANEL_BORDER,
    );
    let _ = panel;
    draw_button_list(&mut canvas, buttons, hovered_idx, 24.0);
    canvas.pixels
}

pub fn build_wrist_buttons(
    visible_master: bool,
    keyboard_open: bool,
    muted: bool,
    panels: &[OverlayPanelConfig],
) -> Vec<UiButton<WristAction>> {
    let mut buttons = vec![
        // Row 1: Quick Actions
        UiButton {
            rect_uv: [0.04, 0.24, 0.26, 0.41],
            label: if visible_master { "Hide All" } else { "Show All" }.into(),
            style: if visible_master {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            action: WristAction::ToggleMasterVisible,
        },
        UiButton {
            rect_uv: [0.28, 0.24, 0.50, 0.41],
            label: "+ Panel".into(),
            style: ButtonStyle::Normal,
            action: WristAction::OpenAddPanelPicker,
        },
        UiButton {
            rect_uv: [0.52, 0.24, 0.74, 0.41],
            label: "Keyboard".into(),
            style: if keyboard_open {
                ButtonStyle::Active
            } else {
                ButtonStyle::Normal
            },
            action: WristAction::ToggleKeyboard,
        },
        UiButton {
            rect_uv: [0.76, 0.24, 0.96, 0.41],
            label: "Recenter".into(),
            style: ButtonStyle::Normal,
            action: WristAction::RecenterWorldPanels,
        },
        // Row 2: Volume Controls
        UiButton {
            rect_uv: [0.04, 0.46, 0.22, 0.61],
            label: if muted { "Muted" } else { "Mute" }.into(),
            style: if muted {
                ButtonStyle::Danger
            } else {
                ButtonStyle::Normal
            },
            action: WristAction::ToggleMute,
        },
        UiButton {
            rect_uv: [0.24, 0.46, 0.36, 0.61],
            label: "Vol -".into(),
            style: ButtonStyle::Normal,
            action: WristAction::VolumeDelta(-1),
        },
        UiButton {
            rect_uv: [0.84, 0.46, 0.96, 0.61],
            label: "Vol +".into(),
            style: ButtonStyle::Normal,
            action: WristAction::VolumeDelta(1),
        },
    ];

    // Row 3: Active panel quick chips (up to 4)
    let count = panels.len().min(4);
    if count > 0 {
        let gap = 0.02;
        let usable = 0.92 - gap * (count as f32 - 1.0);
        let cw = usable / count as f32;
        for (i, p) in panels.iter().take(4).enumerate() {
            let x0 = 0.04 + i as f32 * (cw + gap);
            buttons.push(UiButton {
                rect_uv: [x0, 0.66, x0 + cw, 0.79],
                label: format!("#{}", p.id.0),
                style: if p.visible {
                    ButtonStyle::Active
                } else {
                    ButtonStyle::Subtle
                },
                action: WristAction::FocusPanel(p.id),
            });
        }
    }

    // Row 4: Persistence & Refresh
    buttons.push(UiButton {
        rect_uv: [0.04, 0.83, 0.49, 0.95],
        label: "Save Layout".into(),
        style: ButtonStyle::Subtle,
        action: WristAction::SaveLayout,
    });
    buttons.push(UiButton {
        rect_uv: [0.51, 0.83, 0.96, 0.95],
        label: "Refresh Sources".into(),
        style: ButtonStyle::Subtle,
        action: WristAction::RefreshSources,
    });

    buttons
}

pub fn render_wrist_watch(
    status: &HostSystemStatus,
    hmd_battery_percent: Option<u8>,
    buttons: &[UiButton<WristAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(WRIST_TEX_W, WRIST_TEX_H);
    canvas.fill_rounded_rect(
        4.0,
        4.0,
        WRIST_TEX_W as f32 - 8.0,
        WRIST_TEX_H as f32 - 8.0,
        28.0,
        Rgba::PANEL_BG,
    );
    canvas.stroke_rounded_rect(
        4.0,
        4.0,
        WRIST_TEX_W as f32 - 8.0,
        WRIST_TEX_H as f32 - 8.0,
        28.0,
        2.0,
        Rgba::PANEL_BORDER,
    );

    // Header: Time + Battery badges
    let time_str = if status.local_time_hhmm.is_empty() {
        "--:--"
    } else {
        &status.local_time_hhmm
    };
    canvas.draw_text(time_str, 24.0, 18.0, 180.0, 44.0, Rgba::TEXT_PRIMARY, false);

    let mut badges = String::new();
    if let Some(hmd) = hmd_battery_percent {
        badges.push_str(&format!("HMD {hmd}%"));
    }
    if let Some(pc) = status.pc_battery_percent {
        if !badges.is_empty() {
            badges.push_str("  |  ");
        }
        badges.push_str(&format!("PC {pc}%"));
    }
    if badges.is_empty() {
        badges.push_str("ALVR Overlay");
    }
    canvas.draw_text(&badges, 210.0, 28.0, 326.0, 22.0, Rgba::TEXT_MUTED, false);

    // Volume bar between Vol - (0.36) and Vol + (0.84)
    let bar_x = WRIST_TEX_W as f32 * 0.38;
    let bar_y = WRIST_TEX_H as f32 * 0.50;
    let bar_w = WRIST_TEX_W as f32 * 0.44;
    let bar_h = 26.0;
    canvas.fill_rounded_rect(bar_x, bar_y, bar_w, bar_h, 13.0, Rgba::CARD_BG);
    let vol_frac = if status.audio.muted {
        0.0
    } else {
        status.audio.master_volume.clamp(0.0, 1.0)
    };
    if vol_frac > 0.01 {
        canvas.fill_rounded_rect(bar_x, bar_y, (bar_w * vol_frac).max(18.0), bar_h, 13.0, Rgba::ACCENT);
    }
    let vol_text = format!("{}%", (status.audio.master_volume * 100.0).round() as u32);
    canvas.draw_text(&vol_text, bar_x, bar_y + 2.0, bar_w, 20.0, Rgba::TEXT_PRIMARY, true);

    draw_button_list(&mut canvas, buttons, hovered_idx, 22.0);
    canvas.pixels
}

pub fn build_picker_buttons(
    sources: &[CaptureSourceInfo],
    page: usize,
) -> Vec<UiButton<PickerAction>> {
    const PER_PAGE: usize = 6;
    let start = page * PER_PAGE;
    let mut buttons = Vec::new();

    for (slot, src) in sources.iter().skip(start).take(PER_PAGE).enumerate() {
        let y0 = 0.14 + slot as f32 * 0.115;
        let prefix = match src.id {
            CaptureSourceId::Monitor { .. } => "[MON] ",
            CaptureSourceId::Window { .. } => "[WIN] ",
        };
        buttons.push(UiButton {
            rect_uv: [0.04, y0, 0.96, y0 + 0.095],
            label: format!("{prefix}{}", src.title),
            style: ButtonStyle::Normal,
            action: PickerAction::SelectSource(src.id.clone()),
        });
    }

    buttons.push(UiButton {
        rect_uv: [0.04, 0.86, 0.24, 0.96],
        label: "< Prev".into(),
        style: ButtonStyle::Subtle,
        action: PickerAction::PrevPage,
    });
    buttons.push(UiButton {
        rect_uv: [0.26, 0.86, 0.46, 0.96],
        label: "Next >".into(),
        style: ButtonStyle::Subtle,
        action: PickerAction::NextPage,
    });
    buttons.push(UiButton {
        rect_uv: [0.48, 0.86, 0.72, 0.96],
        label: "Refresh".into(),
        style: ButtonStyle::Normal,
        action: PickerAction::Refresh,
    });
    buttons.push(UiButton {
        rect_uv: [0.74, 0.86, 0.96, 0.96],
        label: "Close".into(),
        style: ButtonStyle::Danger,
        action: PickerAction::Close,
    });

    buttons
}

pub fn render_source_picker(
    title: &str,
    buttons: &[UiButton<PickerAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(PICKER_TEX_W, PICKER_TEX_H);
    canvas.fill_rounded_rect(
        4.0,
        4.0,
        PICKER_TEX_W as f32 - 8.0,
        PICKER_TEX_H as f32 - 8.0,
        24.0,
        Rgba::PANEL_BG,
    );
    canvas.stroke_rounded_rect(
        4.0,
        4.0,
        PICKER_TEX_W as f32 - 8.0,
        PICKER_TEX_H as f32 - 8.0,
        24.0,
        2.0,
        Rgba::PANEL_BORDER,
    );
    canvas.draw_text(title, 26.0, 20.0, PICKER_TEX_W as f32 - 52.0, 28.0, Rgba::TEXT_PRIMARY, false);
    draw_button_list(&mut canvas, buttons, hovered_idx, 22.0);
    canvas.pixels
}

pub fn build_keyboard_buttons(
    shift: bool,
    ctrl: bool,
    alt: bool,
    ime_state: &ImeCandidateState,
) -> Vec<UiButton<KeyboardAction>> {
    let mut buttons = Vec::new();

    // Top row (0.04..0.17): Japanese IME candidates + Commit/Cancel
    if ime_state.is_open {
        let cand_count = ime_state.candidates.len().min(5);
        for (i, cand) in ime_state.candidates.iter().take(cand_count).enumerate() {
            let x0 = 0.28 + i as f32 * 0.11;
            buttons.push(UiButton {
                rect_uv: [x0, 0.04, x0 + 0.102, 0.16],
                label: format!("{}:{}", i + 1, cand),
                style: if i as u32 == ime_state.selected_index {
                    ButtonStyle::Active
                } else {
                    ButtonStyle::Subtle
                },
                action: KeyboardAction::SelectImeCandidate(i as u32),
            });
        }
        buttons.push(UiButton {
            rect_uv: [0.84, 0.04, 0.915, 0.16],
            label: "OK".into(),
            style: ButtonStyle::Active,
            action: KeyboardAction::CommitIme,
        });
        buttons.push(UiButton {
            rect_uv: [0.922, 0.04, 0.985, 0.16],
            label: "ESC".into(),
            style: ButtonStyle::Danger,
            action: KeyboardAction::CancelIme,
        });
    } else {
        buttons.push(UiButton {
            rect_uv: [0.89, 0.04, 0.985, 0.16],
            label: "Close".into(),
            style: ButtonStyle::Danger,
            action: KeyboardAction::Close,
        });
    }

    // 5 QWERTY + JP IME rows (y = 0.19..0.97)
    let rows: [&[(&str, f32, KeyboardAction)]; 5] = [
        &[
            ("IME", 1.2, KeyboardAction::ToggleIme),
            ("1", 1.0, KeyboardAction::VirtualKey(0x31)),
            ("2", 1.0, KeyboardAction::VirtualKey(0x32)),
            ("3", 1.0, KeyboardAction::VirtualKey(0x33)),
            ("4", 1.0, KeyboardAction::VirtualKey(0x34)),
            ("5", 1.0, KeyboardAction::VirtualKey(0x35)),
            ("6", 1.0, KeyboardAction::VirtualKey(0x36)),
            ("7", 1.0, KeyboardAction::VirtualKey(0x37)),
            ("8", 1.0, KeyboardAction::VirtualKey(0x38)),
            ("9", 1.0, KeyboardAction::VirtualKey(0x39)),
            ("0", 1.0, KeyboardAction::VirtualKey(0x30)),
            ("-", 1.0, KeyboardAction::VirtualKey(0xBD)),
            ("Bksp", 1.8, KeyboardAction::VirtualKey(0x08)),
        ],
        &[
            ("Tab", 1.4, KeyboardAction::VirtualKey(0x09)),
            ("Q", 1.0, KeyboardAction::VirtualKey(0x51)),
            ("W", 1.0, KeyboardAction::VirtualKey(0x57)),
            ("E", 1.0, KeyboardAction::VirtualKey(0x45)),
            ("R", 1.0, KeyboardAction::VirtualKey(0x52)),
            ("T", 1.0, KeyboardAction::VirtualKey(0x54)),
            ("Y", 1.0, KeyboardAction::VirtualKey(0x59)),
            ("U", 1.0, KeyboardAction::VirtualKey(0x55)),
            ("I", 1.0, KeyboardAction::VirtualKey(0x49)),
            ("O", 1.0, KeyboardAction::VirtualKey(0x4F)),
            ("P", 1.0, KeyboardAction::VirtualKey(0x50)),
            ("[", 1.0, KeyboardAction::VirtualKey(0xDB)),
            ("]", 1.0, KeyboardAction::VirtualKey(0xDD)),
        ],
        &[
            ("Caps", 1.6, KeyboardAction::VirtualKey(0x14)),
            ("A", 1.0, KeyboardAction::VirtualKey(0x41)),
            ("S", 1.0, KeyboardAction::VirtualKey(0x53)),
            ("D", 1.0, KeyboardAction::VirtualKey(0x44)),
            ("F", 1.0, KeyboardAction::VirtualKey(0x46)),
            ("G", 1.0, KeyboardAction::VirtualKey(0x47)),
            ("H", 1.0, KeyboardAction::VirtualKey(0x48)),
            ("J", 1.0, KeyboardAction::VirtualKey(0x4A)),
            ("K", 1.0, KeyboardAction::VirtualKey(0x4B)),
            ("L", 1.0, KeyboardAction::VirtualKey(0x4C)),
            (";", 1.0, KeyboardAction::VirtualKey(0xBA)),
            ("Enter", 2.0, KeyboardAction::VirtualKey(0x0D)),
        ],
        &[
            ("Shift", 1.8, KeyboardAction::ToggleShift),
            ("Z", 1.0, KeyboardAction::VirtualKey(0x5A)),
            ("X", 1.0, KeyboardAction::VirtualKey(0x58)),
            ("C", 1.0, KeyboardAction::VirtualKey(0x43)),
            ("V", 1.0, KeyboardAction::VirtualKey(0x56)),
            ("B", 1.0, KeyboardAction::VirtualKey(0x42)),
            ("N", 1.0, KeyboardAction::VirtualKey(0x4E)),
            ("M", 1.0, KeyboardAction::VirtualKey(0x4D)),
            (",", 1.0, KeyboardAction::VirtualKey(0xBC)),
            (".", 1.0, KeyboardAction::VirtualKey(0xBE)),
            ("/", 1.0, KeyboardAction::VirtualKey(0xBF)),
            ("^", 1.0, KeyboardAction::VirtualKey(0x26)),
            ("Del", 1.2, KeyboardAction::VirtualKey(0x2E)),
        ],
        &[
            ("Ctrl", 1.5, KeyboardAction::ToggleCtrl),
            ("Alt", 1.5, KeyboardAction::ToggleAlt),
            ("Space", 5.5, KeyboardAction::VirtualKey(0x20)),
            ("<", 1.1, KeyboardAction::VirtualKey(0x25)),
            ("v", 1.1, KeyboardAction::VirtualKey(0x28)),
            (">", 1.1, KeyboardAction::VirtualKey(0x27)),
        ],
    ];

    let row_h = 0.135;
    let row_gap = 0.018;
    let start_y = 0.195;

    for (r_idx, row) in rows.iter().enumerate() {
        let y0 = start_y + r_idx as f32 * (row_h + row_gap);
        let y1 = y0 + row_h;
        let total_w: f32 = row.iter().map(|k| k.1).sum();
        let pad_x = 0.015;
        let gap = 0.007;
        let usable = 1.0 - pad_x * 2.0 - gap * (row.len() as f32 - 1.0);
        let mut cx = pad_x;

        for (label, weight, action) in *row {
            let kw = usable * (weight / total_w);
            let style = match action {
                KeyboardAction::ToggleShift if shift => ButtonStyle::Active,
                KeyboardAction::ToggleCtrl if ctrl => ButtonStyle::Active,
                KeyboardAction::ToggleAlt if alt => ButtonStyle::Active,
                KeyboardAction::ToggleIme if ime_state.is_open => ButtonStyle::Active,
                _ => ButtonStyle::Normal,
            };
            buttons.push(UiButton {
                rect_uv: [cx, y0, cx + kw, y1],
                label: (*label).to_owned(),
                style,
                action: action.clone(),
            });
            cx += kw + gap;
        }
    }

    buttons
}

pub fn render_keyboard(
    ime_state: &ImeCandidateState,
    buttons: &[UiButton<KeyboardAction>],
    hovered_idx: Option<usize>,
) -> Vec<u8> {
    let mut canvas = UiCanvas::new(KEYBOARD_TEX_W, KEYBOARD_TEX_H);
    canvas.fill_rounded_rect(
        4.0,
        4.0,
        KEYBOARD_TEX_W as f32 - 8.0,
        KEYBOARD_TEX_H as f32 - 8.0,
        24.0,
        Rgba::PANEL_BG,
    );
    canvas.stroke_rounded_rect(
        4.0,
        4.0,
        KEYBOARD_TEX_W as f32 - 8.0,
        KEYBOARD_TEX_H as f32 - 8.0,
        24.0,
        2.0,
        Rgba::PANEL_BORDER,
    );

    // Composition preview box on top-left
    canvas.fill_rounded_rect(18.0, 16.0, 260.0, 56.0, 12.0, Rgba::CARD_BG);
    let comp_text = if ime_state.composition.is_empty() {
        "JP/EN Keyboard"
    } else {
        &ime_state.composition
    };
    canvas.draw_text(
        comp_text,
        28.0,
        28.0,
        240.0,
        24.0,
        if ime_state.composition.is_empty() {
            Rgba::TEXT_MUTED
        } else {
            Rgba::TEXT_PRIMARY
        },
        false,
    );

    draw_button_list(&mut canvas, buttons, hovered_idx, 24.0);
    canvas.pixels
}

pub fn render_notification(notif: &HostNotification) -> Vec<u8> {
    let mut canvas = UiCanvas::new(NOTIF_TEX_W, NOTIF_TEX_H);
    canvas.fill_rounded_rect(
        4.0,
        4.0,
        NOTIF_TEX_W as f32 - 8.0,
        NOTIF_TEX_H as f32 - 8.0,
        22.0,
        Rgba::PANEL_BG,
    );
    canvas.stroke_rounded_rect(
        4.0,
        4.0,
        NOTIF_TEX_W as f32 - 8.0,
        NOTIF_TEX_H as f32 - 8.0,
        22.0,
        2.0,
        Rgba::PANEL_BORDER,
    );
    // Cobalt accent stripe on left edge
    canvas.fill_rounded_rect(14.0, 18.0, 6.0, NOTIF_TEX_H as f32 - 36.0, 3.0, Rgba::ACCENT);

    canvas.draw_text(&notif.app_name, 34.0, 14.0, 500.0, 18.0, Rgba::ACCENT, false);
    canvas.draw_text(&notif.title, 34.0, 38.0, 500.0, 24.0, Rgba::TEXT_PRIMARY, false);
    canvas.draw_text(&notif.body, 34.0, 74.0, 500.0, 20.0, Rgba::TEXT_MUTED, false);
    canvas.pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_common::Pose;

    #[test]
    fn toolbar_buttons_hit_test_cleanly_without_overlap() {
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
            shape: OverlayShape::Cylinder { radius: 1.8 },
            opacity: 1.0,
            interactive: true,
        };
        let buttons = build_toolbar_buttons(&panel);
        assert_eq!(buttons.len(), 9);

        for (i, b) in buttons.iter().enumerate() {
            let center = Vec2::new(
                (b.rect_uv[0] + b.rect_uv[2]) * 0.5,
                (b.rect_uv[1] + b.rect_uv[3]) * 0.5,
            );
            let (hit_idx, _) = hit_test_buttons(&buttons, center).unwrap();
            assert_eq!(hit_idx, i);
        }

        let pixels = render_toolbar(&panel, &buttons, Some(0));
        assert_eq!(pixels.len(), (TOOLBAR_TEX_W * TOOLBAR_TEX_H * 4) as usize);
    }

    #[test]
    fn keyboard_ime_candidates_and_keys_render_and_hit_test() {
        let ime = ImeCandidateState {
            composition: "にほんご".into(),
            cursor_pos: 4,
            candidates: vec!["日本語".into(), "日本後".into()],
            selected_index: 0,
            is_open: true,
        };
        let buttons = build_keyboard_buttons(false, false, false, &ime);
        assert!(buttons.iter().any(|b| b.action == KeyboardAction::SelectImeCandidate(0)));
        assert!(buttons.iter().any(|b| b.action == KeyboardAction::ToggleIme));
        let pixels = render_keyboard(&ime, &buttons, Some(0));
        assert_eq!(pixels.len(), (KEYBOARD_TEX_W * KEYBOARD_TEX_H * 4) as usize);
    }
}
