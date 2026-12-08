use alvr_common::{
    anyhow::{Result, anyhow, bail},
    glam::UVec2,
    info, warn,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const DISPLAY_BACKUP_FILE: &str = "overlay_display_backup.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SavedDisplayMode {
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits_per_pel: u32,
}

fn backup_path(config_dir: &Path) -> PathBuf {
    config_dir.join(DISPLAY_BACKUP_FILE)
}

fn write_backup(config_dir: &Path, saved: &SavedDisplayMode) -> Result<()> {
    fs::create_dir_all(config_dir)?;
    let tmp = config_dir.join(format!("{DISPLAY_BACKUP_FILE}.tmp"));
    fs::write(&tmp, serde_json::to_string_pretty(saved)?)?;
    fs::rename(&tmp, backup_path(config_dir))?;
    Ok(())
}

fn read_backup(config_dir: &Path) -> Option<SavedDisplayMode> {
    let text = fs::read_to_string(backup_path(config_dir)).ok()?;
    serde_json::from_str(&text).ok()
}

fn remove_backup(config_dir: &Path) {
    let _ = fs::remove_file(backup_path(config_dir));
}

/// Returns the unique `(width, height)` resolutions supported by the current primary display.
pub fn primary_supported_resolutions() -> Vec<UVec2> {
    let Ok(current) = platform::query_primary_mode() else {
        return Vec::new();
    };
    let Ok(modes) = platform::enumerate_modes(&current.device_name) else {
        return Vec::new();
    };
    let mut unique: Vec<UVec2> = modes
        .into_iter()
        .filter(|&(_, _, _, bpp)| bpp >= current.bits_per_pel.min(32))
        .map(|(w, h, _, _)| UVec2::new(w, h))
        .collect();
    unique.sort_by_key(|r| (r.x, r.y));
    unique.dedup();
    unique
}

/// Picks the best supported display mode matching `target` resolution, preferring the refresh rate
/// closest to `preferred_hz` (ties broken by higher refresh rate).
pub fn pick_best_mode(
    candidates: &[(u32, u32, u32, u32)], // (width, height, refresh_hz, bits_per_pel)
    target: UVec2,
    preferred_hz: u32,
    preferred_bpp: u32,
) -> Option<(u32, u32, u32, u32)> {
    candidates
        .iter()
        .copied()
        .filter(|&(w, h, _, bpp)| w == target.x && h == target.y && bpp >= preferred_bpp.min(32))
        .min_by_key(|&(_, _, hz, _)| {
            let diff = hz.abs_diff(preferred_hz);
            (diff, std::cmp::Reverse(hz))
        })
}

/// Manages temporary Windows primary-monitor resolution switching ("Use optimal resolution") with
/// crash-safe backup persistence and automatic restoration on drop.
pub struct DisplayModeController {
    config_dir: PathBuf,
    saved_original: Option<SavedDisplayMode>,
    applied_target: Option<UVec2>,
}

impl DisplayModeController {
    pub fn new(config_dir: PathBuf) -> Self {
        let mut ctrl = Self {
            config_dir,
            saved_original: None,
            applied_target: None,
        };
        ctrl.recover_stale_backup();
        ctrl
    }

    /// If a previous streamer process crashed while a temporary resolution was active, restore the
    /// persisted original display mode before applying any new settings.
    fn recover_stale_backup(&mut self) {
        let Some(stale) = read_backup(&self.config_dir) else {
            return;
        };
        warn!(
            "Found stale display mode backup for {} ({}x{}@{}Hz); restoring original resolution",
            stale.device_name, stale.width, stale.height, stale.refresh_hz
        );
        if let Err(e) = platform::apply_mode(&stale) {
            warn!("Failed to restore stale display mode backup: {e:#}");
        }
        remove_backup(&self.config_dir);
    }

    /// Applies `target` resolution on the primary display. Returns `Ok(true)` if the OS display
    /// mode actually changed (so callers know to re-enumerate monitors / reconfigure the atlas).
    pub fn apply_optimal(&mut self, target: UVec2) -> Result<bool> {
        if target.x < 640 || target.y < 480 {
            bail!("Invalid optimal resolution {}x{}", target.x, target.y);
        }
        if self.applied_target == Some(target) {
            return Ok(false);
        }

        let current = platform::query_primary_mode()?;
        let original = match &self.saved_original {
            Some(orig) => orig.clone(),
            None => {
                if current.width == target.x && current.height == target.y {
                    // Already at target resolution; nothing to change or restore.
                    self.applied_target = Some(target);
                    return Ok(false);
                }
                current.clone()
            }
        };

        // If the user switched back to the original resolution, restore directly.
        if original.width == target.x && original.height == target.y {
            return self.restore();
        }

        let supported = platform::enumerate_modes(&original.device_name)?;
        let (w, h, hz, bpp) =
            pick_best_mode(&supported, target, original.refresh_hz, original.bits_per_pel)
                .ok_or_else(|| {
                    anyhow!(
                        "Primary monitor {} does not support {}x{}",
                        original.device_name,
                        target.x,
                        target.y
                    )
                })?;

        if self.saved_original.is_none() {
            write_backup(&self.config_dir, &original)?;
            self.saved_original = Some(original.clone());
        }

        let next_mode = SavedDisplayMode {
            device_name: original.device_name.clone(),
            width: w,
            height: h,
            refresh_hz: hz,
            bits_per_pel: bpp,
        };
        if let Err(e) = platform::apply_mode(&next_mode) {
            if self.applied_target.is_none() {
                self.saved_original = None;
                remove_backup(&self.config_dir);
            }
            return Err(e);
        }

        self.applied_target = Some(target);
        info!(
            "Switched primary display {} from {}x{}@{}Hz to {}x{}@{}Hz (Use optimal resolution)",
            original.device_name,
            original.width,
            original.height,
            original.refresh_hz,
            w,
            h,
            hz
        );
        Ok(true)
    }

    /// Restores the original display mode if it was changed. Returns `Ok(true)` if restored.
    pub fn restore(&mut self) -> Result<bool> {
        self.applied_target = None;
        let Some(original) = self.saved_original.take() else {
            return Ok(false);
        };
        let res = platform::apply_mode(&original);
        remove_backup(&self.config_dir);
        res?;
        info!(
            "Restored primary display {} to {}x{}@{}Hz",
            original.device_name, original.width, original.height, original.refresh_hz
        );
        Ok(true)
    }
}

impl Drop for DisplayModeController {
    fn drop(&mut self) {
        if let Err(e) = self.restore() {
            warn!("Failed to restore primary display resolution on exit: {e:#}");
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::SavedDisplayMode;
    use alvr_common::anyhow::{Result, anyhow, bail};
    use windows::{
        Win32::Graphics::Gdi::{
            CDS_FULLSCREEN, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
            DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, DM_BITSPERPEL, DM_DISPLAYFREQUENCY,
            DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
            EnumDisplayDevicesW, EnumDisplaySettingsW,
        },
        core::PCWSTR,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide_null(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    fn find_primary_device_name() -> Result<String> {
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe { EnumDisplayDevicesW(None, idx, &mut dd, 0) }.as_bool() {
                break;
            }
            if (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE).0 != 0 {
                return Ok(from_wide_null(&dd.DeviceName));
            }
            idx += 1;
        }
        bail!("No primary Windows display device found")
    }

    pub fn query_primary_mode() -> Result<SavedDisplayMode> {
        let device_name = find_primary_device_name()?;
        let wide = to_wide_null(&device_name);
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }
            .as_bool()
        {
            return Err(anyhow!(
                "EnumDisplaySettingsW(ENUM_CURRENT_SETTINGS) failed for {device_name}"
            ));
        }
        Ok(SavedDisplayMode {
            device_name,
            width: dm.dmPelsWidth,
            height: dm.dmPelsHeight,
            refresh_hz: dm.dmDisplayFrequency,
            bits_per_pel: dm.dmBitsPerPel,
        })
    }

    pub fn enumerate_modes(device_name: &str) -> Result<Vec<(u32, u32, u32, u32)>> {
        let wide = to_wide_null(device_name);
        let mut modes = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            if !unsafe {
                EnumDisplaySettingsW(
                    PCWSTR(wide.as_ptr()),
                    ENUM_DISPLAY_SETTINGS_MODE(idx),
                    &mut dm,
                )
            }
            .as_bool()
            {
                break;
            }
            modes.push((
                dm.dmPelsWidth,
                dm.dmPelsHeight,
                dm.dmDisplayFrequency,
                dm.dmBitsPerPel,
            ));
            idx += 1;
        }
        Ok(modes)
    }

    pub fn apply_mode(mode: &SavedDisplayMode) -> Result<()> {
        let wide = to_wide_null(&mode.device_name);
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            dmPelsWidth: mode.width,
            dmPelsHeight: mode.height,
            dmDisplayFrequency: mode.refresh_hz,
            dmBitsPerPel: mode.bits_per_pel,
            dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_BITSPERPEL,
            ..Default::default()
        };
        let status = unsafe {
            ChangeDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut dm),
                None,
                CDS_FULLSCREEN,
                None,
            )
        };
        if status != DISP_CHANGE_SUCCESSFUL {
            bail!(
                "ChangeDisplaySettingsExW({} -> {}x{}@{}Hz) failed with code {}",
                mode.device_name,
                mode.width,
                mode.height,
                mode.refresh_hz,
                status.0
            );
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::SavedDisplayMode;
    use alvr_common::anyhow::{Result, bail};

    pub fn query_primary_mode() -> Result<SavedDisplayMode> {
        bail!("Use optimal resolution is currently supported on Windows only")
    }

    pub fn enumerate_modes(_device_name: &str) -> Result<Vec<(u32, u32, u32, u32)>> {
        Ok(Vec::new())
    }

    pub fn apply_mode(_mode: &SavedDisplayMode) -> Result<()> {
        bail!("Use optimal resolution is currently supported on Windows only")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_best_mode_prefers_closest_refresh_rate() {
        let modes = vec![
            (1920, 1080, 60, 32),
            (1920, 1080, 120, 32),
            (1920, 1080, 144, 32),
            (2560, 1440, 144, 32),
        ];
        assert_eq!(
            pick_best_mode(&modes, UVec2::new(1920, 1080), 144, 32),
            Some((1920, 1080, 144, 32))
        );
        assert_eq!(
            pick_best_mode(&modes, UVec2::new(1920, 1080), 90, 32),
            Some((1920, 1080, 120, 32))
        );
        assert_eq!(
            pick_best_mode(&modes, UVec2::new(3840, 2160), 60, 32),
            None
        );
    }

    #[test]
    fn backup_roundtrip_and_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "alvr_display_mode_backup_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let saved = SavedDisplayMode {
            device_name: r"\\.\DISPLAY1".to_owned(),
            width: 2560,
            height: 1440,
            refresh_hz: 144,
            bits_per_pel: 32,
        };
        write_backup(&dir, &saved).unwrap();
        assert_eq!(read_backup(&dir), Some(saved));
        remove_backup(&dir);
        assert_eq!(read_backup(&dir), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
