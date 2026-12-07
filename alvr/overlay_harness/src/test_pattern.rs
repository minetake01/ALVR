//! Synthetic "desktop" atlas: each tile gets a labeled grid so a screenshot shows which source a
//! panel displays and where pointer events landed (the last click is drawn as a marker).

use alvr_common::glam::Vec2;
use alvr_overlay_client::ui_canvas::{Rgba, UiCanvas};
use alvr_overlay_protocol::{AtlasLayout, OverlayId};
use std::collections::HashMap;

const TILE_COLORS: [Rgba; 4] = [
    Rgba(32, 62, 110, 255),
    Rgba(30, 92, 70, 255),
    Rgba(104, 58, 34, 255),
    Rgba(78, 40, 104, 255),
];

/// Hover is not drawn: the laser reticle already shows it, and redrawing the atlas on every
/// pointer move would make each frame CPU-bound.
pub struct PointerMarks {
    /// Last button press per panel: UV and button label.
    pub click: HashMap<OverlayId, (Vec2, String)>,
    /// Text typed on the virtual keyboard (shown on the focused tile).
    pub typed: String,
}

impl PointerMarks {
    pub fn new() -> Self {
        Self {
            click: HashMap::new(),
            typed: String::new(),
        }
    }
}

pub fn render_atlas(layout: &AtlasLayout, marks: &PointerMarks) -> UiCanvas {
    let mut canvas = UiCanvas::new(layout.atlas_resolution.x, layout.atlas_resolution.y);
    canvas.clear(Rgba(0, 0, 0, 255));

    for (i, tile) in layout.tiles.iter().enumerate() {
        let r = tile.atlas_rect;
        let (x0, y0, w, h) = (r.x as f32, r.y as f32, r.width as f32, r.height as f32);
        canvas.fill_rounded_rect(x0, y0, w, h, 0.0, TILE_COLORS[i % TILE_COLORS.len()]);

        // 10x10 grid with UV labels on the major lines
        for step in 1..10 {
            let t = step as f32 / 10.0;
            let color = if step == 5 {
                Rgba(255, 255, 255, 120)
            } else {
                Rgba(255, 255, 255, 40)
            };
            canvas.draw_line(x0 + w * t, y0, x0 + w * t, y0 + h, 2.0, color);
            canvas.draw_line(x0, y0 + h * t, x0 + w, y0 + h * t, 2.0, color);
        }
        canvas.stroke_rounded_rect(x0 + 2.0, y0 + 2.0, w - 4.0, h - 4.0, 0.0, 4.0, Rgba::ACCENT);

        let title = crate::fake_server::source_info(&tile.source_id)
            .map_or_else(|| format!("{:?}", tile.source_id), |s| s.title);
        let font = (h / 14.0).clamp(18.0, 64.0);
        canvas.draw_text(
            &format!("Overlay {} : {title}", tile.overlay_id.0),
            x0 + 24.0,
            y0 + 20.0,
            w - 48.0,
            font,
            Rgba::TEXT_PRIMARY,
            false,
        );
        canvas.draw_text(
            &format!("{}x{}", tile.source_resolution.x, tile.source_resolution.y),
            x0 + 24.0,
            y0 + 20.0 + font * 1.3,
            w - 48.0,
            font * 0.7,
            Rgba::TEXT_MUTED,
            false,
        );

        if !marks.typed.is_empty() && i == 0 {
            canvas.draw_text(
                &format!("Typed: {}", marks.typed),
                x0 + 24.0,
                y0 + h - font * 2.0,
                w - 48.0,
                font * 0.8,
                Rgba::MINT,
                false,
            );
        }

        let to_px = |uv: Vec2| (x0 + uv.x * w, y0 + uv.y * h);

        if let Some((uv, label)) = marks.click.get(&tile.overlay_id) {
            let (px, py) = to_px(*uv);
            canvas.fill_circle(px, py, font * 0.35, Rgba::DANGER_BORDER);
            canvas.draw_text(
                &format!("{label} ({:.2}, {:.2})", uv.x, uv.y),
                px + font * 0.6,
                py - font * 0.5,
                w * 0.5,
                font * 0.6,
                Rgba::TEXT_PRIMARY,
                false,
            );
        }
    }

    canvas
}
