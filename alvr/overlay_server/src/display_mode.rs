use alvr_common::{
    anyhow::{Result, anyhow, bail},
    glam::UVec2,
    info, warn,
};
use alvr_overlay_protocol::{MonitorResolutionState, pick_optimal_resolution, same_aspect_ratio};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const DISPLAY_BACKUP_FILE: &str = "overlay_display_backup.json";

/// Standard Windows DPI scale steps exposed by DisplayConfig (25% / 50% increments).
pub const WINDOWS_DPI_SCALES: &[u32] = &[
    100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500,
];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SavedDisplayMode {
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits_per_pel: u32,
    /// Original Windows DPI scaling percentage (e.g. 100, 125, 150) before ALVR changed it.
    #[serde(default)]
    pub dpi_percent: Option<u32>,
}

fn backup_path(config_dir: &Path) -> PathBuf {
    config_dir.join(DISPLAY_BACKUP_FILE)
}

fn write_backups(config_dir: &Path, saved: &BTreeMap<String, SavedDisplayMode>) -> Result<()> {
    if saved.is_empty() {
        remove_backups(config_dir);
        return Ok(());
    }
    fs::create_dir_all(config_dir)?;
    let tmp = config_dir.join(format!("{DISPLAY_BACKUP_FILE}.tmp"));
    fs::write(&tmp, serde_json::to_string_pretty(saved)?)?;
    fs::rename(&tmp, backup_path(config_dir))?;
    Ok(())
}

fn read_backups(config_dir: &Path) -> BTreeMap<String, SavedDisplayMode> {
    let Ok(text) = fs::read_to_string(backup_path(config_dir)) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn remove_backups(config_dir: &Path) {
    let _ = fs::remove_file(backup_path(config_dir));
}

/// Picks the closest supported Windows DPI scale percentage for a monitor whose original
/// resolution was `original_width` at `original_dpi_percent`, now switched to `target_width`.
pub fn target_dpi_percent(
    original_dpi_percent: u32,
    original_width: u32,
    target_width: u32,
    min_percent: u32,
    max_percent: u32,
) -> u32 {
    if original_width == 0 || target_width == 0 || original_dpi_percent == 0 {
        return original_dpi_percent;
    }
    let desired =
        (original_dpi_percent as f64 * target_width as f64 / original_width as f64).round() as u32;
    WINDOWS_DPI_SCALES
        .iter()
        .copied()
        .filter(|&p| p >= min_percent && p <= max_percent)
        .min_by_key(|&p| (p.abs_diff(desired), p))
        .unwrap_or(original_dpi_percent)
}

/// Returns the unique `(width, height)` resolutions supported by `device_name`.
pub fn monitor_supported_resolutions(device_name: &str) -> Vec<UVec2> {
    let Ok(current) = platform::query_monitor_mode(device_name) else {
        return Vec::new();
    };
    let Ok(modes) = platform::enumerate_modes(device_name) else {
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

/// Filters `supported` to same-aspect modes at or above `baseline`, sorted ascending.
pub fn same_aspect_modes_from(supported: &[UVec2], baseline: UVec2) -> Vec<UVec2> {
    let mut out: Vec<UVec2> = supported
        .iter()
        .copied()
        .filter(|r| same_aspect_ratio(*r, baseline))
        .filter(|r| r.x >= baseline.x && r.y >= baseline.y)
        .collect();
    if baseline.x > 0 && baseline.y > 0 && !out.contains(&baseline) {
        out.push(baseline);
    }
    out.sort_by_key(|r| (r.x, r.y));
    out.dedup();
    out
}

/// Whether "optimize resolution" has a higher mode to switch a monitor to.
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
    let has_within_atlas = supported.iter().copied().any(|r| {
        same_aspect_ratio(r, baseline)
            && r.x > baseline.x
            && r.y > baseline.y
            && r.x <= max_resolution.x
            && r.y <= max_resolution.y
    });
    if has_within_atlas {
        return HigherResolutionAvailability::Available;
    }
    let smallest_above = supported
        .iter()
        .copied()
        .filter(|r| same_aspect_ratio(*r, baseline) && r.x > baseline.x && r.y > baseline.y)
        .min_by_key(|r| (r.x, r.y));
    match smallest_above {
        Some(smallest) => HigherResolutionAvailability::BlockedByAtlasLimit(smallest),
        None => HigherResolutionAvailability::NoHigherMode,
    }
}

/// Live per-monitor display summary for the Dashboard UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorDisplayStatus {
    pub device_name: String,
    pub display_index: u32,
    pub is_primary: bool,
    pub current_resolution: UVec2,
    pub original_resolution: UVec2,
    pub dpi_percent: Option<u32>,
    pub availability: HigherResolutionAvailability,
}

impl MonitorDisplayStatus {
    /// Current width ratio relative to the monitor's original (baseline) resolution.
    pub fn scale_factor(&self) -> f32 {
        if self.original_resolution.x == 0 {
            1.0
        } else {
            self.current_resolution.x as f32 / self.original_resolution.x as f32
        }
    }
}

/// Enumerates all active Windows monitors with their current/baseline resolutions, DPI scale,
/// and higher-resolution availability.
pub fn enumerate_monitor_display_statuses(
    config_dir: &Path,
    max_resolution: UVec2,
) -> Vec<MonitorDisplayStatus> {
    let backups = read_backups(config_dir);
    let Ok(devices) = platform::enumerate_active_monitors() else {
        return Vec::new();
    };
    devices
        .into_iter()
        .enumerate()
        .filter_map(|(idx, (device_name, is_primary))| {
            let cur = platform::query_monitor_mode(&device_name).ok()?;
            let current_resolution = UVec2::new(cur.width, cur.height);
            let original_resolution = backups
                .get(&device_name)
                .map(|orig| UVec2::new(orig.width, orig.height))
                .unwrap_or(current_resolution);
            let supported = monitor_supported_resolutions(&device_name);
            let availability =
                classify_higher_resolution(&supported, original_resolution, max_resolution);
            Some(MonitorDisplayStatus {
                device_name,
                display_index: idx as u32,
                is_primary,
                current_resolution,
                original_resolution,
                dpi_percent: cur.dpi_percent,
                availability,
            })
        })
        .collect()
}

/// Opens the NVIDIA Control Panel so users can enable DSR / DLDSR resolutions.
/// Prefers the legacy installer build, then the Microsoft Store (DCH) app; if neither
/// is installed, opens its Microsoft Store page and returns an error.
pub fn open_nvidia_control_panel() -> Result<()> {
    platform::open_nvidia_control_panel()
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

/// Manages temporary per-monitor Windows resolution and DPI scaling changes with crash-safe
/// backup persistence and automatic restoration on drop.
pub struct DisplayModeController {
    config_dir: PathBuf,
    saved_originals: BTreeMap<String, SavedDisplayMode>,
    applied_targets: BTreeMap<String, UVec2>,
}

impl DisplayModeController {
    pub fn new(config_dir: PathBuf) -> Self {
        let mut ctrl = Self {
            config_dir,
            saved_originals: BTreeMap::new(),
            applied_targets: BTreeMap::new(),
        };
        ctrl.recover_stale_backups();
        ctrl
    }

    /// If a previous streamer process crashed while temporary display modes were active, restore
    /// all persisted original display modes (and DPI scaling) before applying new settings.
    fn recover_stale_backups(&mut self) {
        let stale = read_backups(&self.config_dir);
        if stale.is_empty() {
            return;
        }
        for orig in stale.values() {
            warn!(
                "Found stale display mode backup for {} ({}x{}@{}Hz, DPI {:?}); restoring original",
                orig.device_name, orig.width, orig.height, orig.refresh_hz, orig.dpi_percent
            );
            if let Err(e) = platform::apply_mode(orig) {
                warn!(
                    "Failed to restore stale display mode backup for {}: {e:#}",
                    orig.device_name
                );
            }
            if let Some(dpi) = orig.dpi_percent
                && let Err(e) = platform::set_dpi_percent(&orig.device_name, dpi)
            {
                warn!(
                    "Failed to restore stale DPI scaling for {}: {e:#}",
                    orig.device_name
                );
            }
        }
        remove_backups(&self.config_dir);
    }

    /// Returns the baseline resolution for `device_name` (the backed-up original if modified,
    /// otherwise its current OS resolution).
    pub fn original_resolution(&self, device_name: &str) -> Option<UVec2> {
        if let Some(orig) = self.saved_originals.get(device_name) {
            return Some(UVec2::new(orig.width, orig.height));
        }
        let cur = platform::query_monitor_mode(device_name).ok()?;
        Some(UVec2::new(cur.width, cur.height))
    }

    /// Builds [`MonitorResolutionState`] for a monitor to attach to `CaptureSourceInfo`.
    pub fn monitor_resolution_state(&self, device_name: &str) -> Option<MonitorResolutionState> {
        let original_resolution = self.original_resolution(device_name)?;
        let supported = monitor_supported_resolutions(device_name);
        let available_resolutions = same_aspect_modes_from(&supported, original_resolution);
        Some(MonitorResolutionState {
            original_resolution,
            available_resolutions,
        })
    }

    /// Applies `target` resolution on `device_name`. Returns `Ok(true)` if the OS display mode
    /// actually changed.
    pub fn apply_resolution(
        &mut self,
        device_name: &str,
        target: UVec2,
        adjust_dpi: bool,
    ) -> Result<bool> {
        if target.x < 640 || target.y < 480 {
            bail!("Invalid resolution {}x{}", target.x, target.y);
        }
        if self.applied_targets.get(device_name) == Some(&target) {
            return Ok(false);
        }

        let current = platform::query_monitor_mode(device_name)?;
        let original = match self.saved_originals.get(device_name) {
            Some(orig) => orig.clone(),
            None => {
                if current.width == target.x && current.height == target.y {
                    return Ok(false);
                }
                current.clone()
            }
        };

        // Switching back to the original resolution restores both mode and DPI directly.
        if original.width == target.x && original.height == target.y {
            return self.restore_monitor(device_name);
        }

        let supported = platform::enumerate_modes(device_name)?;
        let (w, h, hz, bpp) =
            pick_best_mode(&supported, target, original.refresh_hz, original.bits_per_pel)
                .ok_or_else(|| {
                    anyhow!(
                        "Monitor {} does not support {}x{}",
                        device_name,
                        target.x,
                        target.y
                    )
                })?;

        let newly_saved = !self.saved_originals.contains_key(device_name);
        if newly_saved {
            self.saved_originals
                .insert(device_name.to_owned(), original.clone());
            write_backups(&self.config_dir, &self.saved_originals)?;
        }

        let next_mode = SavedDisplayMode {
            device_name: device_name.to_owned(),
            width: w,
            height: h,
            refresh_hz: hz,
            bits_per_pel: bpp,
            dpi_percent: original.dpi_percent,
        };
        if let Err(e) = platform::apply_mode(&next_mode) {
            if newly_saved {
                self.saved_originals.remove(device_name);
                let _ = write_backups(&self.config_dir, &self.saved_originals);
            }
            return Err(e);
        }

        self.applied_targets.insert(device_name.to_owned(), target);

        if let Some(orig_dpi) = original.dpi_percent {
            let desired_dpi = if adjust_dpi {
                platform::apply_proportional_dpi(device_name, orig_dpi, original.width, w)
            } else {
                platform::set_dpi_percent(device_name, orig_dpi).map(|()| orig_dpi)
            };
            if let Err(e) = desired_dpi {
                warn!("Adjusting DPI scaling for {device_name} failed: {e:#}");
            }
        }

        info!(
            "Switched display {} from {}x{}@{}Hz to {}x{}@{}Hz",
            device_name, original.width, original.height, original.refresh_hz, w, h, hz
        );
        Ok(true)
    }

    /// Adjusts `device_name` to the best supported resolution for `target_width` (bounded below
    /// by the monitor's original resolution and above by `max_resolution`).
    /// Returns `Ok(Some((new_res, is_original)))` when the display mode changed.
    pub fn optimize_monitor(
        &mut self,
        device_name: &str,
        target_width: u32,
        max_resolution: UVec2,
        adjust_dpi: bool,
    ) -> Result<Option<(UVec2, bool)>> {
        let current = platform::query_monitor_mode(device_name)?;
        let current_res = UVec2::new(current.width, current.height);
        let original_res = self
            .saved_originals
            .get(device_name)
            .map(|o| UVec2::new(o.width, o.height))
            .unwrap_or(current_res);
        let supported = monitor_supported_resolutions(device_name);
        let Some(target) =
            pick_optimal_resolution(&supported, original_res, target_width, max_resolution)
        else {
            return Ok(None);
        };
        if target == current_res {
            return Ok(None);
        }
        let changed = self.apply_resolution(device_name, target, adjust_dpi)?;
        if changed {
            Ok(Some((target, target == original_res)))
        } else {
            Ok(None)
        }
    }

    /// Re-applies a previously optimized resolution for `device_name` when a headset connects.
    /// Never lowers the current resolution and skips modes the monitor no longer offers.
    pub fn apply_saved_optimized(
        &mut self,
        device_name: &str,
        saved: UVec2,
        adjust_dpi: bool,
    ) -> Result<bool> {
        let current = platform::query_monitor_mode(device_name)?;
        if !should_apply_saved(
            saved,
            UVec2::new(current.width, current.height),
            &monitor_supported_resolutions(device_name),
        ) {
            return Ok(false);
        }
        self.apply_resolution(device_name, saved, adjust_dpi)
    }

    /// Updates Windows DPI scaling on all currently modified monitors when the user toggles
    /// `auto_adjust_dpi_scaling` mid-session.
    pub fn sync_dpi_scaling(&self, adjust_dpi: bool) {
        for (device_name, original) in &self.saved_originals {
            let Some(orig_dpi) = original.dpi_percent else {
                continue;
            };
            let Some(&target) = self.applied_targets.get(device_name) else {
                continue;
            };
            let res = if adjust_dpi {
                platform::apply_proportional_dpi(device_name, orig_dpi, original.width, target.x)
                    .map(|_| ())
            } else {
                platform::set_dpi_percent(device_name, orig_dpi)
            };
            if let Err(e) = res {
                warn!("Updating DPI scaling for {device_name} failed: {e:#}");
            }
        }
    }

    /// Restores a single monitor's original display mode and DPI scaling.
    pub fn restore_monitor(&mut self, device_name: &str) -> Result<bool> {
        self.applied_targets.remove(device_name);
        let Some(original) = self.saved_originals.remove(device_name) else {
            return Ok(false);
        };
        let mode_res = platform::apply_mode(&original);
        if let Some(dpi) = original.dpi_percent
            && let Err(e) = platform::set_dpi_percent(&original.device_name, dpi)
        {
            warn!(
                "Failed to restore DPI scaling for {}: {e:#}",
                original.device_name
            );
        }
        let _ = write_backups(&self.config_dir, &self.saved_originals);
        mode_res?;
        info!(
            "Restored display {} to {}x{}@{}Hz (DPI {:?})",
            original.device_name,
            original.width,
            original.height,
            original.refresh_hz,
            original.dpi_percent
        );
        Ok(true)
    }

    /// Restores all modified monitors to their original display modes and DPI scaling.
    pub fn restore_all(&mut self) -> Result<bool> {
        let devices: Vec<String> = self.saved_originals.keys().cloned().collect();
        let mut any_restored = false;
        let mut last_err = None;
        for device in devices {
            match self.restore_monitor(&device) {
                Ok(true) => any_restored = true,
                Ok(false) => {}
                Err(e) => last_err = Some(e),
            }
        }
        if let Some(e) = last_err {
            return Err(e);
        }
        Ok(any_restored)
    }
}

impl Drop for DisplayModeController {
    fn drop(&mut self) {
        if let Err(e) = self.restore_all() {
            warn!("Failed to restore display resolutions on exit: {e:#}");
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{SavedDisplayMode, WINDOWS_DPI_SCALES, target_dpi_percent};
    use alvr_common::anyhow::{Result, anyhow, bail};
    use windows::{
        Win32::{
            Devices::Display::{
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
                DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
                DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo,
                DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
                QueryDisplayConfig,
            },
            Foundation::{ERROR_SUCCESS, LUID},
            Graphics::Gdi::{
                CDS_FULLSCREEN, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
                DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW,
                DM_BITSPERPEL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
                ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplayDevicesW,
                EnumDisplaySettingsW,
            },
        },
        core::PCWSTR,
    };

    // Undocumented but stable Windows 10/11 DisplayConfig DPI scale info types.
    const DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE: i32 = -3;
    const DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE: i32 = -4;

    #[repr(C)]
    struct DisplayConfigSourceDpiScaleGet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        min_scale_rel: i32,
        cur_scale_rel: i32,
        max_scale_rel: i32,
    }

    #[repr(C)]
    struct DisplayConfigSourceDpiScaleSet {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        scale_rel: i32,
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide_null(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    /// Enumerates all active Windows display devices as `(device_name, is_primary)`.
    pub fn enumerate_active_monitors() -> Result<Vec<(String, bool)>> {
        let mut out = Vec::new();
        let mut idx = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if !unsafe { EnumDisplayDevicesW(None, idx, &mut dd, 0) }.as_bool() {
                break;
            }
            if (dd.StateFlags & DISPLAY_DEVICE_ACTIVE).0 != 0 {
                let name = from_wide_null(&dd.DeviceName);
                let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE).0 != 0;
                out.push((name, is_primary));
            }
            idx += 1;
        }
        // Keep primary monitor first for consistent UI ordering.
        out.sort_by_key(|(name, is_primary)| (!*is_primary, name.clone()));
        Ok(out)
    }

    fn find_display_config_source(device_name: &str) -> Result<(LUID, u32)> {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        let err = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if err != ERROR_SUCCESS {
            bail!("GetDisplayConfigBufferSizes failed with error {}", err.0);
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        let err = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if err != ERROR_SUCCESS {
            bail!("QueryDisplayConfig failed with error {}", err.0);
        }
        paths.truncate(path_count as usize);

        for path in &paths {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            let status = unsafe {
                DisplayConfigGetDeviceInfo(
                    &mut src_name.header as *mut DISPLAYCONFIG_DEVICE_INFO_HEADER,
                )
            };
            if status == 0 && from_wide_null(&src_name.viewGdiDeviceName) == device_name {
                return Ok((path.sourceInfo.adapterId, path.sourceInfo.id));
            }
        }
        bail!("DisplayConfig source not found for {device_name}")
    }

    fn query_dpi_scale_info(device_name: &str) -> Result<(LUID, u32, i32, i32, i32)> {
        let (adapter_id, source_id) = find_display_config_source(device_name)?;
        let mut info = DisplayConfigSourceDpiScaleGet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_GET_DPI_SCALE),
                size: std::mem::size_of::<DisplayConfigSourceDpiScaleGet>() as u32,
                adapterId: adapter_id,
                id: source_id,
            },
            min_scale_rel: 0,
            cur_scale_rel: 0,
            max_scale_rel: 0,
        };
        let status = unsafe {
            DisplayConfigGetDeviceInfo(&mut info.header as *mut DISPLAYCONFIG_DEVICE_INFO_HEADER)
        };
        if status != 0 {
            bail!("DisplayConfigGetDeviceInfo(GET_DPI_SCALE) failed with code {status}");
        }
        Ok((
            adapter_id,
            source_id,
            info.min_scale_rel,
            info.cur_scale_rel,
            info.max_scale_rel,
        ))
    }

    pub fn query_dpi_percent(device_name: &str) -> Option<u32> {
        let (_, _, min_rel, cur_rel, _) = query_dpi_scale_info(device_name).ok()?;
        let rec_idx = -min_rel;
        let idx = (rec_idx + cur_rel).clamp(0, WINDOWS_DPI_SCALES.len() as i32 - 1) as usize;
        Some(WINDOWS_DPI_SCALES[idx])
    }

    pub fn set_dpi_percent(device_name: &str, percent: u32) -> Result<()> {
        let (adapter_id, source_id, min_rel, _, max_rel) = query_dpi_scale_info(device_name)?;
        let rec_idx = -min_rel;
        let max_idx = (rec_idx + max_rel).clamp(0, WINDOWS_DPI_SCALES.len() as i32 - 1) as usize;
        let target_idx = WINDOWS_DPI_SCALES[..=max_idx]
            .iter()
            .enumerate()
            .min_by_key(|&(_, &p)| p.abs_diff(percent))
            .map(|(i, _)| i as i32)
            .unwrap_or(rec_idx);
        let scale_rel = target_idx - rec_idx;
        let set_req = DisplayConfigSourceDpiScaleSet {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DISPLAYCONFIG_DEVICE_INFO_SET_DPI_SCALE),
                size: std::mem::size_of::<DisplayConfigSourceDpiScaleSet>() as u32,
                adapterId: adapter_id,
                id: source_id,
            },
            scale_rel,
        };
        let status = unsafe {
            DisplayConfigSetDeviceInfo(
                &set_req.header as *const DISPLAYCONFIG_DEVICE_INFO_HEADER,
            )
        };
        if status != 0 {
            bail!(
                "DisplayConfigSetDeviceInfo(SET_DPI_SCALE -> {percent}%) failed with code {status}"
            );
        }
        Ok(())
    }

    pub fn apply_proportional_dpi(
        device_name: &str,
        original_dpi_percent: u32,
        original_width: u32,
        target_width: u32,
    ) -> Result<u32> {
        let (_, _, min_rel, _, max_rel) = query_dpi_scale_info(device_name)?;
        let rec_idx = -min_rel;
        let max_idx = (rec_idx + max_rel).clamp(0, WINDOWS_DPI_SCALES.len() as i32 - 1) as usize;
        let min_pct = WINDOWS_DPI_SCALES[0];
        let max_pct = WINDOWS_DPI_SCALES[max_idx];
        let next_dpi = target_dpi_percent(
            original_dpi_percent,
            original_width,
            target_width,
            min_pct,
            max_pct,
        );
        set_dpi_percent(device_name, next_dpi)?;
        Ok(next_dpi)
    }

    pub fn query_monitor_mode(device_name: &str) -> Result<SavedDisplayMode> {
        let wide = to_wide_null(device_name);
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
            device_name: device_name.to_owned(),
            width: dm.dmPelsWidth,
            height: dm.dmPelsHeight,
            refresh_hz: dm.dmDisplayFrequency,
            bits_per_pel: dm.dmBitsPerPel,
            dpi_percent: query_dpi_percent(device_name),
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

    pub fn enumerate_active_monitors() -> Result<Vec<(String, bool)>> {
        Ok(Vec::new())
    }

    pub fn query_monitor_mode(_device_name: &str) -> Result<SavedDisplayMode> {
        bail!("Display resolution optimization is currently supported on Windows only")
    }

    pub fn enumerate_modes(_device_name: &str) -> Result<Vec<(u32, u32, u32, u32)>> {
        Ok(Vec::new())
    }

    pub fn set_dpi_percent(_device_name: &str, _percent: u32) -> Result<()> {
        bail!("DPI scaling adjustment is currently supported on Windows only")
    }

    pub fn apply_proportional_dpi(
        _device_name: &str,
        original_dpi_percent: u32,
        _original_width: u32,
        _target_width: u32,
    ) -> Result<u32> {
        Ok(original_dpi_percent)
    }

    pub fn open_nvidia_control_panel() -> Result<()> {
        bail!("NVIDIA Control Panel is available on Windows only")
    }

    pub fn apply_mode(_mode: &SavedDisplayMode) -> Result<()> {
        bail!("Display resolution optimization is currently supported on Windows only")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_dpi_percent_picks_nearest_windows_step() {
        // 1080p@100% -> 1440p (1.333x) -> 125% (closest to 133%)
        assert_eq!(target_dpi_percent(100, 1920, 2560, 100, 300), 125);
        // 1080p@100% -> 1620p (1.50x) -> 150%
        assert_eq!(target_dpi_percent(100, 1920, 2880, 100, 300), 150);
        // 1080p@100% -> 4K (2.00x) -> 200%
        assert_eq!(target_dpi_percent(100, 1920, 3840, 100, 300), 200);
        // 1080p@125% -> 4K (2.00x) -> 250%
        assert_eq!(target_dpi_percent(125, 1920, 3840, 100, 300), 250);
        // Respects max_percent cap
        assert_eq!(target_dpi_percent(150, 1920, 3840, 100, 225), 225);
    }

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
        assert_eq!(
            classify_higher_resolution(&modes, cur, UVec2::new(1920, 1080)),
            HigherResolutionAvailability::BlockedByAtlasLimit(UVec2::new(2560, 1440))
        );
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
        assert!(!should_apply_saved(cur, UVec2::new(2560, 1440), &supported));
        assert!(!should_apply_saved(cur, cur, &supported));
        assert!(!should_apply_saved(UVec2::new(3840, 2160), cur, &supported));
    }

    #[test]
    fn backups_roundtrip_multiple_monitors_and_cleanup() {
        let dir = std::env::temp_dir().join(format!(
            "alvr_display_mode_backup_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let mut map = BTreeMap::new();
        map.insert(
            r"\\.\DISPLAY1".to_owned(),
            SavedDisplayMode {
                device_name: r"\\.\DISPLAY1".to_owned(),
                width: 1920,
                height: 1080,
                refresh_hz: 144,
                bits_per_pel: 32,
                dpi_percent: Some(100),
            },
        );
        map.insert(
            r"\\.\DISPLAY2".to_owned(),
            SavedDisplayMode {
                device_name: r"\\.\DISPLAY2".to_owned(),
                width: 1920,
                height: 1080,
                refresh_hz: 60,
                bits_per_pel: 32,
                dpi_percent: Some(125),
            },
        );
        write_backups(&dir, &map).unwrap();
        assert_eq!(read_backups(&dir), map);
        remove_backups(&dir);
        assert!(read_backups(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
