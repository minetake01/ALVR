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

/// Whether "optimize resolution" has anywhere to switch the primary monitor to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HigherResolutionAvailability {
    /// A larger same-aspect mode exists within the atlas limit.
    Available,
    /// Larger modes exist, but all exceed the max atlas resolution; the smallest such mode is
    /// reported so the user can raise the atlas limit to at least this.
    BlockedByAtlasLimit(UVec2),
    /// The monitor offers nothing larger (DSR / DLDSR needed).
    NoHigherMode,
}

/// Classifies [`HigherResolutionAvailability`] from a mode list (pure, for testing).
pub fn classify_higher_resolution(
    supported: &[UVec2],
    baseline: UVec2,
    max_resolution: UVec2,
) -> HigherResolutionAvailability {
    if pick_raised_resolution(supported, baseline, u32::MAX, max_resolution).is_some() {
        return HigherResolutionAvailability::Available;
    }
    match pick_raised_resolution(supported, baseline, 0, UVec2::MAX) {
        Some(smallest) => HigherResolutionAvailability::BlockedByAtlasLimit(smallest),
        None => HigherResolutionAvailability::NoHigherMode,
    }
}

/// Checks the live primary monitor. While ALVR has temporarily raised the resolution, the saved
/// original in `config_dir` is used as the baseline.
pub fn higher_primary_resolution_availability(
    config_dir: &Path,
    max_resolution: UVec2,
) -> HigherResolutionAvailability {
    let baseline = match read_backup(config_dir) {
        Some(orig) => UVec2::new(orig.width, orig.height),
        None => match platform::query_primary_mode() {
            Ok(cur) => UVec2::new(cur.width, cur.height),
            Err(_) => return HigherResolutionAvailability::NoHigherMode,
        },
    };
    classify_higher_resolution(&primary_supported_resolutions(), baseline, max_resolution)
}

/// Opens the NVIDIA Control Panel so users can enable DSR / DLDSR resolutions for "Use optimal
/// resolution". Prefers the legacy installer build, then the Microsoft Store (DCH) app; if neither
/// is installed, opens its Microsoft Store page and returns an error.
pub fn open_nvidia_control_panel() -> Result<()> {
    platform::open_nvidia_control_panel()
}

/// Chooses the resolution to switch the primary monitor to for "Optimize resolution":
/// the smallest supported mode with the current aspect ratio whose width is at least `min_width`,
/// capped by `max_resolution` (the overlay atlas limit) and the monitor's largest mode.
/// Returns `None` when no larger resolution is available (never lowers the resolution).
pub fn pick_raised_resolution(
    supported: &[UVec2],
    current: UVec2,
    min_width: u32,
    max_resolution: UVec2,
) -> Option<UVec2> {
    if current.x == 0 || current.y == 0 {
        return None;
    }
    let same_aspect = |r: &UVec2| {
        // Cross-multiplied with a 1% tolerance (e.g. 1366x768 vs 16:9).
        let lhs = r.x as u64 * current.y as u64;
        let rhs = r.y as u64 * current.x as u64;
        lhs.abs_diff(rhs) * 100 <= rhs
    };
    let mut candidates: Vec<UVec2> = supported
        .iter()
        .copied()
        .filter(|r| same_aspect(r))
        .filter(|r| r.x > current.x && r.y > current.y)
        .filter(|r| r.x <= max_resolution.x && r.y <= max_resolution.y)
        .collect();
    candidates.sort_by_key(|r| (r.x, r.y));
    candidates
        .iter()
        .copied()
        .find(|r| r.x >= min_width)
        .or_else(|| candidates.last().copied())
}

/// Whether a remembered optimized resolution should be applied on connect: only if it is larger
/// than the current one and still offered by the monitor.
pub fn should_apply_saved(saved: UVec2, current: UVec2, supported: &[UVec2]) -> bool {
    saved.x > current.x && saved.y > current.y && supported.contains(&saved)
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

    /// Raises the primary monitor resolution for a VR panel that needs `min_width` desktop pixels.
    /// Returns the resolution that is now active if it changed, `Ok(None)` if nothing larger fits.
    pub fn raise_to_width(
        &mut self,
        min_width: u32,
        max_resolution: UVec2,
    ) -> Result<Option<UVec2>> {
        let current = platform::query_primary_mode()?;
        let current_res = UVec2::new(current.width, current.height);
        let Some(target) = pick_raised_resolution(
            &primary_supported_resolutions(),
            current_res,
            min_width,
            max_resolution,
        ) else {
            return Ok(None);
        };
        if self.apply_optimal(target)? {
            Ok(Some(target))
        } else {
            Ok(None)
        }
    }

    /// Re-applies a previously optimized resolution when a headset connects. Never lowers the
    /// current resolution and skips modes the monitor no longer offers (e.g. DSR turned off).
    /// Returns `Ok(true)` if the display mode changed.
    pub fn apply_saved_optimized(&mut self, saved: UVec2) -> Result<bool> {
        let current = platform::query_primary_mode()?;
        if !should_apply_saved(
            saved,
            UVec2::new(current.width, current.height),
            &primary_supported_resolutions(),
        ) {
            return Ok(false);
        }
        self.apply_optimal(saved)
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

    pub fn open_nvidia_control_panel() -> Result<()> {
        use alvr_common::anyhow::Context;
        use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const STORE_APP_ID: &str = r"shell:AppsFolder\NVIDIACorp.NVIDIAControlPanel_56jybvy8sckqj!NVIDIACorp.NVIDIAControlPanel";
        const STORE_PAGE: &str = "ms-windows-store://pdp/?ProductId=9NF8H0H7WMLT";

        let legacy = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join(r"NVIDIA Corporation\Control Panel Client\nvcplui.exe");
        if legacy.is_file() {
            Command::new(&legacy)
                .spawn()
                .context("Failed to launch NVIDIA Control Panel")?;
            return Ok(());
        }

        // DCH drivers ship the panel as a Microsoft Store app.
        let store_installed = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "if (Get-AppxPackage NVIDIACorp.NVIDIAControlPanel) { exit 0 } else { exit 1 }",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|s| s.success());
        if store_installed {
            Command::new("explorer.exe")
                .arg(STORE_APP_ID)
                .spawn()
                .context("Failed to launch NVIDIA Control Panel")?;
            return Ok(());
        }

        let _ = Command::new("explorer.exe").arg(STORE_PAGE).spawn();
        bail!("NVIDIA Control Panel is not installed; opened its Microsoft Store page.")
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

    pub fn open_nvidia_control_panel() -> Result<()> {
        bail!("NVIDIA Control Panel is available on Windows only")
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
    fn raised_resolution_respects_aspect_caps_and_never_lowers() {
        let supported = [
            UVec2::new(1280, 720),
            UVec2::new(1280, 1024),
            UVec2::new(1920, 1080),
            UVec2::new(2560, 1440),
            UVec2::new(2880, 1620),
            UVec2::new(3840, 2160),
        ];
        let cur = UVec2::new(1920, 1080);
        let atlas = UVec2::new(3840, 2160);
        // Smallest mode satisfying the request.
        assert_eq!(
            pick_raised_resolution(&supported, cur, 2300, atlas),
            Some(UVec2::new(2560, 1440))
        );
        // Request above every mode -> largest allowed.
        assert_eq!(
            pick_raised_resolution(&supported, cur, 9000, atlas),
            Some(UVec2::new(3840, 2160))
        );
        // Atlas cap wins over the monitor's largest mode.
        assert_eq!(
            pick_raised_resolution(&supported, cur, 9000, UVec2::new(2560, 1440)),
            Some(UVec2::new(2560, 1440))
        );
        // Already large enough / nothing bigger -> no change (never lowers).
        assert_eq!(
            pick_raised_resolution(&supported, UVec2::new(3840, 2160), 9000, atlas),
            None
        );
        // Different aspect ratio modes are ignored.
        assert_eq!(
            pick_raised_resolution(&supported, UVec2::new(1280, 1024), 2000, atlas),
            None
        );
    }

    #[test]
    #[ignore = "diagnostic: reads the live primary monitor modes"]
    fn print_live_higher_resolution_availability() {
        let dir = std::env::temp_dir().join("alvr_display_mode_live_probe");
        eprintln!("primary modes = {:?}", primary_supported_resolutions());
        eprintln!("current = {:?}", platform::query_primary_mode().ok());
        eprintln!(
            "availability(4K cap) = {:?}",
            higher_primary_resolution_availability(&dir, UVec2::new(3840, 2160))
        );
    }

    #[test]
    fn higher_resolution_classification_distinguishes_atlas_limit() {
        let modes = [
            UVec2::new(1920, 1080),
            UVec2::new(2560, 1440),
            UVec2::new(3840, 2160),
        ];
        let cur = UVec2::new(1920, 1080);
        assert_eq!(
            classify_higher_resolution(&modes, cur, UVec2::new(3840, 2160)),
            HigherResolutionAvailability::Available
        );
        // Atlas capped at 1080p: larger modes exist but are blocked; suggest the smallest.
        assert_eq!(
            classify_higher_resolution(&modes, cur, UVec2::new(1920, 1080)),
            HigherResolutionAvailability::BlockedByAtlasLimit(UVec2::new(2560, 1440))
        );
        // Monitor offers nothing larger.
        assert_eq!(
            classify_higher_resolution(&modes[..1], cur, UVec2::new(3840, 2160)),
            HigherResolutionAvailability::NoHigherMode
        );
    }

    #[test]
    fn saved_optimized_resolution_applies_only_when_larger_and_supported() {
        let supported = [UVec2::new(1920, 1080), UVec2::new(2560, 1440)];
        let cur = UVec2::new(1920, 1080);
        assert!(should_apply_saved(UVec2::new(2560, 1440), cur, &supported));
        // Never lowers.
        assert!(!should_apply_saved(cur, UVec2::new(2560, 1440), &supported));
        assert!(!should_apply_saved(cur, cur, &supported));
        // Mode no longer offered (e.g. DSR disabled since).
        assert!(!should_apply_saved(UVec2::new(3840, 2160), cur, &supported));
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
