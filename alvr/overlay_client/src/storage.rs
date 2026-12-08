use crate::ui_widgets::{GlobalOverlayPrefs, PanelUiExtras};
use alvr_common::{error, info};
use alvr_overlay_protocol::{OverlayId, OverlayPanelConfig};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::Path};

const LAYOUT_FILENAME: &str = "overlay_layout.json";
const PREFS_FILENAME: &str = "overlay_prefs.json";
pub const LAYOUT_SLOT_COUNT: usize = 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedPanelEntry {
    #[serde(flatten)]
    pub config: OverlayPanelConfig,
    #[serde(default)]
    pub extras: PanelUiExtras,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutStore {
    pub active_slot: usize,
    pub slots: [Vec<SavedPanelEntry>; LAYOUT_SLOT_COUNT],
}

impl Default for LayoutStore {
    fn default() -> Self {
        Self {
            active_slot: 0,
            slots: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl LayoutStore {
    pub fn slot_panel_counts(&self) -> [usize; LAYOUT_SLOT_COUNT] {
        std::array::from_fn(|i| self.slots[i].len())
    }

    pub fn set_slot(
        &mut self,
        slot: usize,
        panels: &[OverlayPanelConfig],
        extras: &HashMap<OverlayId, PanelUiExtras>,
    ) {
        if slot >= LAYOUT_SLOT_COUNT {
            return;
        }
        self.slots[slot] = panels
            .iter()
            .map(|p| SavedPanelEntry {
                config: p.clone(),
                extras: extras.get(&p.id).copied().unwrap_or_else(PanelUiExtras::new),
            })
            .collect();
        self.active_slot = slot;
    }

    pub fn clear_slot(&mut self, slot: usize) {
        if slot >= LAYOUT_SLOT_COUNT {
            return;
        }
        self.slots[slot].clear();
    }

    pub fn get_slot(
        &self,
        slot: usize,
    ) -> Option<(Vec<OverlayPanelConfig>, HashMap<OverlayId, PanelUiExtras>)> {
        let entries = self.slots.get(slot)?;
        if entries.is_empty() {
            return None;
        }
        let mut panels = Vec::with_capacity(entries.len());
        let mut extras = HashMap::with_capacity(entries.len());
        for entry in entries {
            extras.insert(entry.config.id, entry.extras);
            panels.push(entry.config.clone());
        }
        Some((panels, extras))
    }
}

/// Persists multi-slot layout presets (panel transforms, shapes, sizes, opacities, and extras) to
/// `dir/overlay_layout.json`.
pub fn save_layout_store(dir: &Path, store: &LayoutStore) -> Result<(), String> {
    if let Err(e) = fs::create_dir_all(dir) {
        let msg = format!("Failed to create overlay layout dir: {e}");
        error!("{msg}");
        return Err(msg);
    }
    let path = dir.join(LAYOUT_FILENAME);
    let json = serde_json::to_string_pretty(store).map_err(|e| {
        let msg = format!("Failed to serialize overlay layouts: {e}");
        error!("{msg}");
        msg
    })?;
    fs::write(&path, json).map_err(|e| {
        let msg = format!("Failed to write overlay layouts to {}: {e}", path.display());
        error!("{msg}");
        msg
    })?;
    info!(
        "Saved overlay layouts (active slot #{}) to {}",
        store.active_slot + 1,
        path.display()
    );
    Ok(())
}

pub fn load_layout_store(dir: &Path) -> LayoutStore {
    let path = dir.join(LAYOUT_FILENAME);
    let Ok(content) = fs::read_to_string(&path) else {
        return LayoutStore::default();
    };
    match serde_json::from_str::<LayoutStore>(&content) {
        Ok(mut store) => {
            if store.active_slot >= LAYOUT_SLOT_COUNT {
                store.active_slot = 0;
            }
            store
        }
        Err(e) => {
            error!("Failed to parse overlay layouts {}: {e}", path.display());
            LayoutStore::default()
        }
    }
}

/// Persists Quest-side overlay preferences to `dir/overlay_prefs.json`.
pub fn save_prefs(dir: &Path, prefs: &GlobalOverlayPrefs) -> Result<(), String> {
    if let Err(e) = fs::create_dir_all(dir) {
        let msg = format!("Failed to create overlay prefs dir: {e}");
        error!("{msg}");
        return Err(msg);
    }
    let path = dir.join(PREFS_FILENAME);
    let json = serde_json::to_string_pretty(prefs).map_err(|e| {
        let msg = format!("Failed to serialize overlay prefs: {e}");
        error!("{msg}");
        msg
    })?;
    fs::write(&path, json).map_err(|e| {
        let msg = format!("Failed to write overlay prefs to {}: {e}", path.display());
        error!("{msg}");
        msg
    })?;
    Ok(())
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
