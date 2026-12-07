use ab_glyph::{Font, FontArc, FontRef, PxScale, ScaleFont};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub const PANEL_BG: Self = Self(15, 18, 26, 236);
    pub const PANEL_BORDER: Self = Self(255, 255, 255, 38);
    pub const CARD_BG: Self = Self(26, 31, 43, 230);
    pub const BTN_NORMAL: Self = Self(39, 46, 62, 235);
    pub const BTN_HOVER: Self = Self(58, 126, 242, 245);
    pub const BTN_ACTIVE: Self = Self(42, 168, 134, 242);
    pub const BTN_DANGER: Self = Self(196, 60, 74, 238);
    pub const BTN_DANGER_HOVER: Self = Self(230, 74, 88, 250);
    pub const ACCENT: Self = Self(74, 152, 255, 255);
    pub const TEXT_PRIMARY: Self = Self(242, 245, 252, 255);
    pub const TEXT_MUTED: Self = Self(156, 166, 188, 255);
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

/// Lightweight CPU RGBA8 canvas with smooth SDF rounded rectangles and dual-font text rendering.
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
        let x0 = (x.floor() as i32 - 2).max(0);
        let y0 = (y.floor() as i32 - 2).max(0);
        let x1 = ((x + w).ceil() as i32 + 2).min(self.width as i32);
        let y1 = ((y + h).ceil() as i32 + 2).min(self.height as i32);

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
        let ellipsis_w = self.measure_text_width("...", size_px);
        let target = (max_width - ellipsis_w).max(0.0);
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if self.measure_text_width(&out, size_px) > target {
                out.pop();
                break;
            }
        }
        out.push_str("...");
        out
    }
}
