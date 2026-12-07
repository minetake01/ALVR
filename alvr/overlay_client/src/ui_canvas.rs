use ab_glyph::{Font, FontArc, FontRef, PxScale, ScaleFont};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    // "Optical Slate" — Warm Obsidian + Frost Hairlines + Precision Indigo-Sky Accent
    pub const PANEL_BG: Self = Self(17, 19, 24, 232);
    pub const PANEL_BORDER: Self = Self(255, 255, 255, 32);
    pub const CARD_BG: Self = Self(26, 29, 36, 236);
    pub const BTN_NORMAL: Self = Self(35, 39, 48, 238);
    pub const BTN_HOVER: Self = Self(50, 56, 68, 246);
    pub const BTN_ACTIVE: Self = Self(42, 66, 108, 244);
    pub const BTN_DANGER: Self = Self(64, 34, 39, 238);
    pub const BTN_DANGER_HOVER: Self = Self(138, 48, 58, 248);
    pub const DANGER_BORDER: Self = Self(238, 96, 108, 255);
    pub const ACCENT: Self = Self(114, 174, 255, 255);
    pub const ACCENT_DIM: Self = Self(76, 124, 196, 220);
    pub const HOVER_RIM: Self = Self(236, 240, 248, 210);
    pub const SLIDER_TRACK: Self = Self(14, 16, 20, 255);
    pub const TEXT_PRIMARY: Self = Self(244, 247, 252, 255);
    pub const TEXT_MUTED: Self = Self(144, 154, 170, 255);
    pub const MINT: Self = Self(74, 212, 152, 255);
    pub const AMBER: Self = Self(244, 174, 62, 255);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconKind {
    Monitor,
    Window,
    Gear,
    Close,
    Plus,
    Recenter,
    Keyboard,
    Layers,
    Audio,
    AudioMuted,
    MoreDots,
    ChevronDown,
    Save,
    Chart,
    Pin,
    Lock,
    BlockInput,
    Curve,
    Globe,
    Headset,
    Hand,
    Sun,
    Droplet,
    Resize,
    Trash,
    Copy,
    Paste,
}

static PRIMARY_FONT: OnceLock<FontRef<'static>> = OnceLock::new();
static CJK_FALLBACK_FONT: OnceLock<Option<FontArc>> = OnceLock::new();

fn primary_font() -> &'static FontRef<'static> {
    PRIMARY_FONT.get_or_init(|| {
        FontRef::try_from_slice(include_bytes!("../../graphics/resources/Ubuntu-Medium.ttf"))
            .expect("embedded Ubuntu-Medium.ttf is valid")
    })
}

/// Lazily loads a system CJK font so Japanese IME candidates, window titles, and Windows toast
/// notifications render crisply on Quest / Pico / VIVE without bloating APK size.
fn cjk_fallback_font() -> Option<&'static FontArc> {
    CJK_FALLBACK_FONT
        .get_or_init(|| {
            let candidates: &[&str] = &[
                "/system/fonts/NotoSansCJK-Regular.ttc",
                "/system/fonts/NotoSansJP-Regular.otf",
                "/system/fonts/DroidSansFallback.ttf",
                r"C:\Windows\Fonts\YuGothM.ttc",
                r"C:\Windows\Fonts\meiryo.ttc",
            ];
            for path in candidates {
                if let Ok(bytes) = std::fs::read(path)
                    && let Ok(font) = FontArc::try_from_vec(bytes)
                {
                    return Some(font);
                }
            }
            None
        })
        .as_ref()
}

/// Lightweight CPU RGBA8 canvas with smooth SDF rounded shapes, procedural vector icons,
/// interactive sliders, tooltips, and dual-font text rendering.
pub struct UiCanvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl UiCanvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; (width * height * 4) as usize],
        }
    }

    pub fn clear(&mut self, color: Rgba) {
        for px in self.pixels.chunks_exact_mut(4) {
            px[0] = color.0;
            px[1] = color.1;
            px[2] = color.2;
            px[3] = color.3;
        }
    }

    #[inline]
    fn blend_pixel(&mut self, x: i32, y: i32, color: Rgba, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || coverage <= 0.0 {
            return;
        }
        let sa = (color.3 as f32 / 255.0) * coverage.clamp(0.0, 1.0);
        if sa <= 0.001 {
            return;
        }
        let idx = ((y as u32 * self.width + x as u32) * 4) as usize;
        let da = self.pixels[idx + 3] as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.001 {
            return;
        }

        let inv_out = 1.0 / out_a;
        for c in 0..3 {
            let sc = match c {
                0 => color.0 as f32,
                1 => color.1 as f32,
                _ => color.2 as f32,
            };
            let dc = self.pixels[idx + c] as f32;
            let blended = (sc * sa + dc * da * (1.0 - sa)) * inv_out;
            self.pixels[idx + c] = blended.round().clamp(0.0, 255.0) as u8;
        }
        self.pixels[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    pub fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba) {
        let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
        let x0 = (x.floor() as i32 - 1).max(0);
        let y0 = (y.floor() as i32 - 1).max(0);
        let x1 = ((x + w).ceil() as i32 + 1).min(self.width as i32);
        let y1 = ((y + h).ceil() as i32 + 1).min(self.height as i32);

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hx = w * 0.5 - r;
        let hy = h * 0.5 - r;

        for py in y0..y1 {
            let dy = ((py as f32 + 0.5) - cy).abs() - hy;
            for px in x0..x1 {
                let dx = ((px as f32 + 0.5) - cx).abs() - hx;
                let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
                if dist < 1.0 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel(px, py, color, cov);
                }
            }
        }
    }

    pub fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        thickness: f32,
        color: Rgba,
    ) {
        let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
        let pad = thickness.ceil() as i32 + 2;
        let x0 = (x.floor() as i32 - pad).max(0);
        let y0 = (y.floor() as i32 - pad).max(0);
        let x1 = ((x + w).ceil() as i32 + pad).min(self.width as i32);
        let y1 = ((y + h).ceil() as i32 + pad).min(self.height as i32);

        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let hx = w * 0.5 - r;
        let hy = h * 0.5 - r;
        let half_t = thickness * 0.5;

        for py in y0..y1 {
            let dy = ((py as f32 + 0.5) - cy).abs() - hy;
            for px in x0..x1 {
                let dx = ((px as f32 + 0.5) - cx).abs() - hx;
                let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r).abs() - half_t;
                if dist < 1.0 {
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    self.blend_pixel(px, py, color, cov);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        let x0 = ((cx - radius).floor() as i32 - 1).max(0);
        let y0 = ((cy - radius).floor() as i32 - 1).max(0);
        let x1 = ((cx + radius).ceil() as i32 + 1).min(self.width as i32);
        let y1 = ((cy + radius).ceil() as i32 + 1).min(self.height as i32);
        for py in y0..y1 {
            let dy = (py as f32 + 0.5) - cy;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5) - cx;
                let dist = dx.hypot(dy) - radius;
                if dist < 1.0 {
                    self.blend_pixel(px, py, color, (0.5 - dist).clamp(0.0, 1.0));
                }
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Rgba) {
        let half_t = thickness * 0.5;
        let outer = radius + half_t + 2.0;
        let x0 = ((cx - outer).floor() as i32).max(0);
        let y0 = ((cy - outer).floor() as i32).max(0);
        let x1 = ((cx + outer).ceil() as i32).min(self.width as i32);
        let y1 = ((cy + outer).ceil() as i32).min(self.height as i32);
        for py in y0..y1 {
            let dy = (py as f32 + 0.5) - cy;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5) - cx;
                let dist = (dx.hypot(dy) - radius).abs() - half_t;
                if dist < 1.0 {
                    self.blend_pixel(px, py, color, (0.5 - dist).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Anti-aliased rounded-cap line segment (capsule SDF).
    pub fn draw_line(
        &mut self,
        x0_f: f32,
        y0_f: f32,
        x1_f: f32,
        y1_f: f32,
        thickness: f32,
        color: Rgba,
    ) {
        let half_t = thickness * 0.5;
        let pad = half_t + 2.0;
        let min_x = (x0_f.min(x1_f) - pad).floor() as i32;
        let max_x = (x0_f.max(x1_f) + pad).ceil() as i32;
        let min_y = (y0_f.min(y1_f) - pad).floor() as i32;
        let max_y = (y0_f.max(y1_f) + pad).ceil() as i32;

        let bx = x1_f - x0_f;
        let by = y1_f - y0_f;
        let len_sq = (bx * bx + by * by).max(1e-5);

        for py in min_y.max(0)..max_y.min(self.height as i32) {
            let p_y = py as f32 + 0.5 - y0_f;
            for px in min_x.max(0)..max_x.min(self.width as i32) {
                let p_x = px as f32 + 0.5 - x0_f;
                let h = ((p_x * bx + p_y * by) / len_sq).clamp(0.0, 1.0);
                let dist = (p_x - bx * h).hypot(p_y - by * h) - half_t;
                if dist < 1.0 {
                    self.blend_pixel(px, py, color, (0.5 - dist).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Draws a precision hairline horizontal slider with Indigo-Sky fill and optical white knob.
    pub fn draw_slider(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fraction: f32,
        hovered: bool,
    ) {
        let frac = fraction.clamp(0.0, 1.0);
        let track_h = (h * 0.22).clamp(4.0, 6.0);
        let track_y = y + (h - track_h) * 0.5;
        let track_pad = 10.0;
        let inner_w = (w - track_pad * 2.0).max(12.0);
        let tx = x + track_pad;

        self.fill_rounded_rect(tx, track_y, inner_w, track_h, track_h * 0.5, Rgba::SLIDER_TRACK);
        let fill_w = (inner_w * frac).max(track_h);
        self.fill_rounded_rect(tx, track_y, fill_w, track_h, track_h * 0.5, Rgba::ACCENT);

        let knob_x = tx + inner_w * frac;
        let knob_y = y + h * 0.5;
        let knob_r = if hovered { 8.5 } else { 7.0 };
        self.fill_circle(knob_x, knob_y, knob_r + 2.0, Rgba(10, 12, 16, 215));
        self.fill_circle(knob_x, knob_y, knob_r, Rgba::TEXT_PRIMARY);
    }

    /// Draws crisp procedural SDF vector icons centered at `(cx, cy)`.
    pub fn draw_icon(&mut self, icon: IconKind, cx: f32, cy: f32, size: f32, color: Rgba) {
        let r = size * 0.5;
        let t = (size * 0.11).clamp(1.8, 3.2);
        match icon {
            IconKind::Monitor => {
                self.stroke_rounded_rect(cx - r * 0.9, cy - r * 0.72, r * 1.8, r * 1.15, 3.0, t, color);
                self.draw_line(cx, cy + r * 0.45, cx, cy + r * 0.78, t, color);
                self.draw_line(cx - r * 0.45, cy + r * 0.80, cx + r * 0.45, cy + r * 0.80, t, color);
            }
            IconKind::Window => {
                self.stroke_rounded_rect(cx - r * 0.85, cy - r * 0.72, r * 1.7, r * 1.44, 3.0, t, color);
                self.draw_line(cx - r * 0.82, cy - r * 0.30, cx + r * 0.82, cy - r * 0.30, t * 0.9, color);
            }
            IconKind::Gear => {
                self.stroke_circle(cx, cy, r * 0.42, t * 1.1, color);
                for i in 0..8 {
                    let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let (s, c) = ang.sin_cos();
                    self.draw_line(
                        cx + c * r * 0.55,
                        cy + s * r * 0.55,
                        cx + c * r * 0.86,
                        cy + s * r * 0.86,
                        t * 1.2,
                        color,
                    );
                }
            }
            IconKind::Close => {
                let d = r * 0.56;
                self.draw_line(cx - d, cy - d, cx + d, cy + d, t * 1.15, color);
                self.draw_line(cx + d, cy - d, cx - d, cy + d, t * 1.15, color);
            }
            IconKind::Plus => {
                self.stroke_circle(cx, cy, r * 0.84, t, color);
                let d = r * 0.42;
                self.draw_line(cx - d, cy, cx + d, cy, t, color);
                self.draw_line(cx, cy - d, cx, cy + d, t, color);
            }
            IconKind::Recenter => {
                self.stroke_circle(cx, cy, r * 0.68, t, color);
                self.fill_circle(cx, cy, r * 0.22, color);
                // Arrow notch on top-right
                self.draw_line(cx + r * 0.45, cy - r * 0.72, cx + r * 0.78, cy - r * 0.42, t, color);
            }
            IconKind::Keyboard => {
                self.stroke_rounded_rect(cx - r * 0.92, cy - r * 0.58, r * 1.84, r * 1.16, 3.5, t, color);
                for row in 0..2 {
                    let ky = cy - r * 0.22 + row as f32 * r * 0.34;
                    for col in 0..4 {
                        let kx = cx - r * 0.56 + col as f32 * r * 0.37;
                        self.fill_rounded_rect(kx - 2.0, ky - 2.0, 4.5, 4.0, 1.0, color);
                    }
                }
                self.draw_line(cx - r * 0.42, cy + r * 0.36, cx + r * 0.42, cy + r * 0.36, t * 0.9, color);
            }
            IconKind::Layers => {
                self.stroke_rounded_rect(cx - r * 0.75, cy - r * 0.75, r * 1.15, r * 1.05, 3.0, t, color);
                self.fill_rounded_rect(cx - r * 0.25, cy - r * 0.25, r * 1.05, r * 0.98, 3.0, color);
            }
            IconKind::Audio => {
                self.fill_rounded_rect(cx - r * 0.72, cy - r * 0.28, r * 0.42, r * 0.56, 2.0, color);
                self.draw_line(cx - r * 0.32, cy - r * 0.26, cx + r * 0.12, cy - r * 0.62, t, color);
                self.draw_line(cx - r * 0.32, cy + r * 0.26, cx + r * 0.12, cy + r * 0.62, t, color);
                self.draw_line(cx + r * 0.12, cy - r * 0.62, cx + r * 0.12, cy + r * 0.62, t, color);
                self.draw_line(cx + r * 0.46, cy - r * 0.32, cx + r * 0.46, cy + r * 0.32, t, color);
                self.draw_line(cx + r * 0.76, cy - r * 0.54, cx + r * 0.76, cy + r * 0.54, t, color);
            }
            IconKind::AudioMuted => {
                self.fill_rounded_rect(cx - r * 0.72, cy - r * 0.28, r * 0.42, r * 0.56, 2.0, color);
                self.draw_line(cx - r * 0.32, cy - r * 0.26, cx + r * 0.10, cy - r * 0.58, t, color);
                self.draw_line(cx - r * 0.32, cy + r * 0.26, cx + r * 0.10, cy + r * 0.58, t, color);
                self.draw_line(cx + r * 0.10, cy - r * 0.58, cx + r * 0.10, cy + r * 0.58, t, color);
                self.draw_line(cx + r * 0.36, cy - r * 0.30, cx + r * 0.82, cy + r * 0.30, t, Rgba::DANGER_BORDER);
                self.draw_line(cx + r * 0.82, cy - r * 0.30, cx + r * 0.36, cy + r * 0.30, t, Rgba::DANGER_BORDER);
            }
            IconKind::MoreDots => {
                let dr = (size * 0.11).clamp(2.0, 3.4);
                self.fill_circle(cx - r * 0.56, cy, dr, color);
                self.fill_circle(cx, cy, dr, color);
                self.fill_circle(cx + r * 0.56, cy, dr, color);
            }
            IconKind::ChevronDown => {
                self.draw_line(cx - r * 0.52, cy - r * 0.22, cx, cy + r * 0.32, t, color);
                self.draw_line(cx + r * 0.52, cy - r * 0.22, cx, cy + r * 0.32, t, color);
            }
            IconKind::Save => {
                self.stroke_rounded_rect(cx - r * 0.66, cy - r * 0.66, r * 1.32, r * 1.32, 3.0, t, color);
                self.fill_rounded_rect(cx - r * 0.34, cy - r * 0.64, r * 0.68, r * 0.44, 1.5, color);
                self.draw_line(cx - r * 0.34, cy + r * 0.30, cx + r * 0.34, cy + r * 0.30, t, color);
            }
            IconKind::Chart => {
                self.fill_rounded_rect(cx - r * 0.70, cy - r * 0.05, r * 0.34, r * 0.72, 2.0, color);
                self.fill_rounded_rect(cx - r * 0.17, cy - r * 0.60, r * 0.34, r * 1.27, 2.0, color);
                self.fill_rounded_rect(cx + r * 0.36, cy - r * 0.32, r * 0.34, r * 0.99, 2.0, color);
            }
            IconKind::Pin => {
                self.draw_line(cx - r * 0.38, cy - r * 0.58, cx + r * 0.38, cy - r * 0.58, t * 1.1, color);
                self.draw_line(cx, cy - r * 0.58, cx, cy + r * 0.16, t * 1.3, color);
                self.draw_line(cx - r * 0.52, cy + r * 0.16, cx + r * 0.52, cy + r * 0.16, t * 1.1, color);
                self.draw_line(cx, cy + r * 0.16, cx, cy + r * 0.78, t, color);
            }
            IconKind::Lock => {
                self.stroke_rounded_rect(cx - r * 0.38, cy - r * 0.78, r * 0.76, r * 0.76, r * 0.38, t, color);
                self.fill_rounded_rect(cx - r * 0.60, cy - r * 0.16, r * 1.20, r * 0.92, 4.0, color);
            }
            IconKind::BlockInput => {
                self.stroke_circle(cx, cy, r * 0.72, t, color);
                let d = r * 0.50;
                self.draw_line(cx - d, cy - d, cx + d, cy + d, t, color);
            }
            IconKind::Curve => {
                self.draw_line(cx - r * 0.80, cy + r * 0.30, cx - r * 0.28, cy - r * 0.24, t * 1.1, color);
                self.draw_line(cx - r * 0.28, cy - r * 0.24, cx + r * 0.28, cy - r * 0.24, t * 1.1, color);
                self.draw_line(cx + r * 0.28, cy - r * 0.24, cx + r * 0.80, cy + r * 0.30, t * 1.1, color);
            }
            IconKind::Globe => {
                self.stroke_circle(cx, cy, r * 0.74, t, color);
                self.draw_line(cx - r * 0.72, cy, cx + r * 0.72, cy, t * 0.8, color);
                self.draw_line(cx, cy - r * 0.72, cx, cy + r * 0.72, t * 0.8, color);
            }
            IconKind::Headset => {
                self.stroke_rounded_rect(cx - r * 0.84, cy - r * 0.44, r * 1.68, r * 0.88, r * 0.34, t, color);
                self.fill_circle(cx - r * 0.30, cy, r * 0.15, color);
                self.fill_circle(cx + r * 0.30, cy, r * 0.15, color);
            }
            IconKind::Hand => {
                self.stroke_circle(cx, cy - r * 0.35, r * 0.36, t, color);
                self.draw_line(cx, cy, cx, cy + r * 0.76, t * 1.2, color);
            }
            IconKind::Sun => {
                self.fill_circle(cx, cy, r * 0.34, color);
                for i in 0..8 {
                    let ang = (i as f32) * std::f32::consts::FRAC_PI_4;
                    let (s, c) = ang.sin_cos();
                    self.draw_line(
                        cx + c * r * 0.56,
                        cy + s * r * 0.56,
                        cx + c * r * 0.82,
                        cy + s * r * 0.82,
                        t * 0.9,
                        color,
                    );
                }
            }
            IconKind::Droplet => {
                self.fill_circle(cx, cy + r * 0.24, r * 0.44, color);
                self.draw_line(cx, cy - r * 0.68, cx - r * 0.34, cy + r * 0.12, t * 1.2, color);
                self.draw_line(cx, cy - r * 0.68, cx + r * 0.34, cy + r * 0.12, t * 1.2, color);
            }
            IconKind::Resize => {
                let d = r * 0.64;
                self.draw_line(cx - d, cy + d, cx + d, cy - d, t, color);
                self.draw_line(cx + d, cy - d, cx + d * 0.35, cy - d, t, color);
                self.draw_line(cx + d, cy - d, cx + d, cy - d * 0.35, t, color);
                self.draw_line(cx - d, cy + d, cx - d * 0.35, cy + d, t, color);
                self.draw_line(cx - d, cy + d, cx - d, cy + d * 0.35, t, color);
            }
            IconKind::Trash => {
                self.draw_line(cx - r * 0.68, cy - r * 0.50, cx + r * 0.68, cy - r * 0.50, t, color);
                self.draw_line(cx - r * 0.26, cy - r * 0.72, cx + r * 0.26, cy - r * 0.72, t, color);
                self.stroke_rounded_rect(cx - r * 0.52, cy - r * 0.42, r * 1.04, r * 1.14, 2.5, t, color);
            }
            IconKind::Copy => {
                self.stroke_rounded_rect(cx - r * 0.66, cy - r * 0.66, r * 0.96, r * 1.02, 2.5, t * 0.9, color);
                self.stroke_rounded_rect(cx - r * 0.26, cy - r * 0.26, r * 0.96, r * 1.02, 2.5, t * 0.9, color);
            }
            IconKind::Paste => {
                self.stroke_rounded_rect(cx - r * 0.58, cy - r * 0.52, r * 1.16, r * 1.26, 3.0, t * 0.9, color);
                self.fill_rounded_rect(cx - r * 0.28, cy - r * 0.74, r * 0.56, r * 0.32, 2.0, color);
            }
        }
    }

    pub fn measure_text_width(&self, text: &str, size_px: f32) -> f32 {
        let primary = primary_font().as_scaled(PxScale::from(size_px));
        let fallback = cjk_fallback_font().map(|f| f.as_scaled(PxScale::from(size_px)));
        let mut width = 0.0f32;
        for ch in text.chars() {
            let gid = primary.glyph_id(ch);
            if gid.0 != 0 {
                width += primary.h_advance(gid);
            } else if let Some(fb) = &fallback {
                width += fb.h_advance(fb.glyph_id(ch));
            } else {
                width += size_px * 0.5;
            }
        }
        width
    }

    /// Draws single-line text aligned left or centered inside `max_width`, truncating with `...`.
    pub fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        max_width: f32,
        size_px: f32,
        color: Rgba,
        centered: bool,
    ) {
        let primary = primary_font().as_scaled(PxScale::from(size_px));
        let fallback = cjk_fallback_font().map(|f| f.as_scaled(PxScale::from(size_px)));

        let truncated = self.truncate_to_width(text, max_width, size_px);
        let text_w = self.measure_text_width(&truncated, size_px);
        let mut pen_x = if centered {
            x + ((max_width - text_w) * 0.5).max(0.0)
        } else {
            x
        };
        let baseline_y = y + primary.ascent();

        for ch in truncated.chars() {
            let gid = primary.glyph_id(ch);
            if gid.0 != 0 {
                let glyph = gid.with_scale_and_position(
                    PxScale::from(size_px),
                    ab_glyph::point(pen_x, baseline_y),
                );
                if let Some(outlined) = primary.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    outlined.draw(|gx, gy, cov| {
                        self.blend_pixel(
                            bounds.min.x as i32 + gx as i32,
                            bounds.min.y as i32 + gy as i32,
                            color,
                            cov,
                        );
                    });
                }
                pen_x += primary.h_advance(gid);
            } else if let Some(fb) = &fallback {
                let fgid = fb.glyph_id(ch);
                let glyph = fgid.with_scale_and_position(
                    PxScale::from(size_px),
                    ab_glyph::point(pen_x, baseline_y),
                );
                if let Some(outlined) = fb.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    outlined.draw(|gx, gy, cov| {
                        self.blend_pixel(
                            bounds.min.x as i32 + gx as i32,
                            bounds.min.y as i32 + gy as i32,
                            color,
                            cov,
                        );
                    });
                }
                pen_x += fb.h_advance(fgid);
            } else {
                pen_x += size_px * 0.5;
            }
        }
    }

    fn truncate_to_width(&self, text: &str, max_width: f32, size_px: f32) -> String {
        if self.measure_text_width(text, size_px) <= max_width {
            return text.to_owned();
        }
        let ellipsis = "...";
        let ellipsis_w = self.measure_text_width(ellipsis, size_px);
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if self.measure_text_width(&out, size_px) + ellipsis_w > max_width {
                out.pop();
                break;
            }
        }
        out.push_str(ellipsis);
        out
    }
}
