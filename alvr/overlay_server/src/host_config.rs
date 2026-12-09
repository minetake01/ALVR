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
    let mut cfg: OverlayHostConfig = serde_json::from_str(&text).unwrap_or_default();
    migrate_legacy_optimal_resolution(&text, &mut cfg);
    cfg
}

/// Carries over the resolution picked with the removed fixed "Use optimal resolution" setting
/// (`use_optimal_resolution` + `optimal_resolution`) as the remembered optimized resolution.
fn migrate_legacy_optimal_resolution(text: &str, cfg: &mut OverlayHostConfig) {
    if cfg.optimized_resolution.is_some() {
        return;
    }
    let Ok(raw) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    if raw.get("optimized_resolution").is_some()
        || raw.get("use_optimal_resolution").and_then(|v| v.as_bool()) != Some(true)
    {
        return;
    }
    if let Some([w, h]) = raw
        .get("optimal_resolution")
        .and_then(|v| serde_json::from_value::<[u32; 2]>(v.clone()).ok())
        && w >= 640
        && h >= 480
    {
        cfg.optimized_resolution = Some(alvr_common::glam::UVec2::new(w, h));
    }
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

    #[test]
    fn legacy_optimal_resolution_is_migrated_once() {
        let legacy = r#"{"use_optimal_resolution": true, "optimal_resolution": [2560, 1440]}"#;
        let mut cfg: OverlayHostConfig = serde_json::from_str(legacy).unwrap();
        migrate_legacy_optimal_resolution(legacy, &mut cfg);
        assert_eq!(
            cfg.optimized_resolution,
            Some(alvr_common::glam::UVec2::new(2560, 1440))
        );

        // Disabled legacy setting -> nothing remembered.
        let off = r#"{"use_optimal_resolution": false, "optimal_resolution": [2560, 1440]}"#;
        let mut cfg: OverlayHostConfig = serde_json::from_str(off).unwrap();
        migrate_legacy_optimal_resolution(off, &mut cfg);
        assert_eq!(cfg.optimized_resolution, None);

        // New key present (even if null after "Forget") wins over the legacy keys.
        let both = r#"{"use_optimal_resolution": true, "optimal_resolution": [2560, 1440], "optimized_resolution": null}"#;
        let mut cfg: OverlayHostConfig = serde_json::from_str(both).unwrap();
        migrate_legacy_optimal_resolution(both, &mut cfg);
        assert_eq!(cfg.optimized_resolution, None);
    }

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
        custom.max_fps = 60;
        custom.bitrate_mbps = 55;
        custom.notifications_enabled = false;
        save_host_config(&dir, &custom).unwrap();

        let reloaded = load_host_config(&dir);
        assert_eq!(reloaded, custom);
        let _ = fs::remove_dir_all(&dir);
    }
}
