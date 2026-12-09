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
    parse_host_config(&text)
}

/// Parses `overlay_host_config.json`, migrating the speech model ids of older releases so a
/// stale `voice_model` never causes every other setting to be reset.
fn parse_host_config(text: &str) -> OverlayHostConfig {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(text) else {
        return OverlayHostConfig::default();
    };
    if let Some(model) = value.get_mut("voice_model")
        && let Some(name) = model.as_str()
    {
        let migrated = match name {
            "WhisperSmallQ5" => "WhisperSmall",
            "WhisperLargeV3TurboQ5" => "WhisperLargeV3Turbo",
            other => other,
        };
        if migrated != name {
            *model = serde_json::Value::String(migrated.to_owned());
        }
    }
    match serde_json::from_value::<OverlayHostConfig>(value.clone()) {
        Ok(cfg) => cfg,
        Err(_) => {
            // Most likely a removed model (Kotoba-Whisper, Phonon): forget only the model choice.
            if let Some(obj) = value.as_object_mut() {
                obj.insert("voice_model".to_owned(), serde_json::Value::Null);
            }
            serde_json::from_value(value).unwrap_or_default()
        }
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
    fn legacy_voice_model_ids_are_migrated_without_resetting_other_settings() {
        let migrated = parse_host_config(
            r#"{"max_fps":60,"voice_enabled":true,"voice_model":"WhisperSmallQ5"}"#,
        );
        assert_eq!(migrated.max_fps, 60);
        assert!(migrated.voice_enabled);
        assert_eq!(
            migrated.voice_model,
            Some(alvr_overlay_protocol::VoiceModelId::WhisperSmall)
        );

        let removed = parse_host_config(
            r#"{"max_fps":60,"voice_enabled":true,"voice_model":"Phonon25Multi"}"#,
        );
        assert_eq!(removed.max_fps, 60);
        assert!(removed.voice_enabled);
        assert_eq!(removed.voice_model, None);

        assert_eq!(parse_host_config("not json"), OverlayHostConfig::default());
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
