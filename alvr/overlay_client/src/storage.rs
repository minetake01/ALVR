use crate::ui_widgets::GlobalOverlayPrefs;
use alvr_common::{error, info};
use alvr_overlay_protocol::OverlayPanelConfig;
use std::{fs, path::Path};

const LAYOUT_FILENAME: &str = "overlay_layout.json";
const PREFS_FILENAME: &str = "overlay_prefs.json";

/// Persists panel transforms, anchors, shapes, sizes, and opacities to `dir/overlay_layout.json`.
pub fn save_layout(dir: &Path, panels: &[OverlayPanelConfig]) {
    if let Err(e) = fs::create_dir_all(dir) {
        error!("Failed to create overlay layout dir: {e}");
        return;
    }
    let path = dir.join(LAYOUT_FILENAME);
    match serde_json::to_string_pretty(panels) {
        Ok(json) => {
            if let Err(e) = fs::write(&path, json) {
                error!("Failed to write overlay layout to {}: {e}", path.display());
            } else {
                info!("Saved overlay layout ({} panels) to {}", panels.len(), path.display());
            }
        }
        Err(e) => error!("Failed to serialize overlay layout: {e}"),
    }
}

pub fn load_layout(dir: &Path) -> Option<Vec<OverlayPanelConfig>> {
    let path = dir.join(LAYOUT_FILENAME);
    let content = fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<Vec<OverlayPanelConfig>>(&content) {
        Ok(panels) if !panels.is_empty() => Some(panels),
        Ok(_) => None,
        Err(e) => {
            error!("Failed to parse overlay layout {}: {e}", path.display());
            None
        }
    }
}

/// Persists global overlay preferences to `dir/overlay_prefs.json`.
pub fn save_prefs(dir: &Path, prefs: &GlobalOverlayPrefs) {
    if let Err(e) = fs::create_dir_all(dir) {
        error!("Failed to create overlay prefs dir: {e}");
        return;
    }
    let path = dir.join(PREFS_FILENAME);
    match serde_json::to_string_pretty(prefs) {
        Ok(json) => {
            if let Err(e) = fs::write(&path, json) {
                error!("Failed to write overlay prefs to {}: {e}", path.display());
            }
        }
        Err(e) => error!("Failed to serialize overlay prefs: {e}"),
    }
}

pub fn load_prefs(dir: &Path) -> Option<GlobalOverlayPrefs> {
    let path = dir.join(PREFS_FILENAME);
    let content = fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<GlobalOverlayPrefs>(&content) {
        Ok(prefs) => Some(prefs),
        Err(e) => {
            error!("Failed to parse overlay prefs {}: {e}", path.display());
            None
        }
    }
}
