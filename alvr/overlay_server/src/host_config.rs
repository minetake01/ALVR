use alvr_common::anyhow::{Context, Result};
use alvr_overlay_protocol::OverlayHostConfig;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const HOST_CONFIG_FILE: &str = "overlay_host_config.json";

pub fn host_config_path(config_dir: &Path) -> PathBuf {
    config_dir.join(HOST_CONFIG_FILE)
}

pub fn load_host_config(config_dir: &Path) -> OverlayHostConfig {
    let path = host_config_path(config_dir);
    let Ok(text) = fs::read_to_string(&path) else {
        return OverlayHostConfig::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_host_config(config_dir: &Path, cfg: &OverlayHostConfig) -> Result<()> {
    fs::create_dir_all(config_dir)
        .with_context(|| format!("failed to create config dir {}", config_dir.display()))?;
    let path = host_config_path(config_dir);
    let tmp = config_dir.join(format!("{HOST_CONFIG_FILE}.tmp"));
    let json = serde_json::to_string_pretty(cfg)?;
    fs::write(&tmp, json).with_context(|| format!("failed to write {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(())
}

pub fn host_config_modified_time(config_dir: &Path) -> Option<SystemTime> {
    fs::metadata(host_config_path(config_dir))
        .ok()
        .and_then(|m| m.modified().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alvr_overlay_protocol::{KeyboardLayout, KeyboardMode};

    #[test]
    fn host_config_roundtrip_preserves_opt_in_voice_default() {
        let dir = std::env::temp_dir().join(format!(
            "alvr_overlay_host_cfg_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let default_cfg = load_host_config(&dir);
        assert!(!default_cfg.voice_enabled);
        assert!(default_cfg.voice_model.is_none());

        let mut custom = default_cfg;
        custom.keyboard_mode = KeyboardMode::FullSize;
        custom.keyboard_layout = KeyboardLayout::Jis;
        save_host_config(&dir, &custom).unwrap();

        let reloaded = load_host_config(&dir);
        assert_eq!(reloaded, custom);
        let _ = fs::remove_dir_all(&dir);
    }
}
