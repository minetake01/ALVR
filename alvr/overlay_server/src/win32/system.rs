use crate::traits::{NotificationBackend, SystemStatusBackend};
use alvr_common::anyhow::Result;
use alvr_overlay_protocol::{AudioDeviceVolume, HostNotification, HostSystemStatus};
use chrono::Local;
use windows::Win32::{
    Media::Audio::{
        Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole,
        eRender,
    },
    System::{
        Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
};

pub struct Win32SystemStatusBackend {
    endpoint_volume: Option<IAudioEndpointVolume>,
}

// Exclusively owned by OverlayServerRuntime worker thread.
unsafe impl Send for Win32SystemStatusBackend {}

impl Default for Win32SystemStatusBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl Win32SystemStatusBackend {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let endpoint_volume = init_master_volume_endpoint().ok();
        Self { endpoint_volume }
    }
}

fn init_master_volume_endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        Ok(volume)
    }
}

impl SystemStatusBackend for Win32SystemStatusBackend {
    fn query_status(&mut self) -> HostSystemStatus {
        let mut power = SYSTEM_POWER_STATUS::default();
        let (pc_battery_percent, pc_plugged_in) = if unsafe { GetSystemPowerStatus(&mut power) }.is_ok()
        {
            let pct = (power.BatteryLifePercent <= 100).then_some(power.BatteryLifePercent);
            let plugged = match power.ACLineStatus {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            };
            (pct, plugged)
        } else {
            (None, None)
        };

        let audio = if let Some(vol) = &self.endpoint_volume {
            let master_volume = unsafe { vol.GetMasterVolumeLevelScalar() }.unwrap_or(1.0);
            let muted = unsafe { vol.GetMute() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            AudioDeviceVolume {
                master_volume,
                muted,
            }
        } else {
            AudioDeviceVolume {
                master_volume: 1.0,
                muted: false,
            }
        };

        HostSystemStatus {
            pc_battery_percent,
            pc_plugged_in,
            audio,
            local_time_hhmm: Local::now().format("%H:%M").to_string(),
        }
    }

    fn set_master_volume(&mut self, volume: AudioDeviceVolume) -> Result<()> {
        if self.endpoint_volume.is_none() {
            self.endpoint_volume = Some(init_master_volume_endpoint()?);
        }
        if let Some(vol) = &self.endpoint_volume {
            unsafe {
                vol.SetMasterVolumeLevelScalar(volume.master_volume.clamp(0.0, 1.0), std::ptr::null())?;
                vol.SetMute(volume.muted, std::ptr::null())?;
            }
        }
        Ok(())
    }
}

/// Placeholder Windows notification backend (Phase 2 wires WinRT `UserNotificationListener`).
pub struct Win32NotificationBackend;

impl NotificationBackend for Win32NotificationBackend {
    fn drain_notifications(&mut self) -> Vec<HostNotification> {
        Vec::new()
    }
}
