//! Low-latency UI sound effect output for the OpenXR client.
//!
//! On Android (Meta Quest), opens a shared `LowLatency` AAudio output stream that mixes procedural
//! UI sound effects independently of the PC game audio stream.

use alvr_common::parking_lot::Mutex;
use alvr_overlay_client::{UiSoundEvent, UiSoundMixer};
use std::sync::Arc;

#[derive(Clone)]
pub struct UiAudioHandle {
    mixer: Arc<Mutex<UiSoundMixer>>,
}

impl UiAudioHandle {
    pub fn play(&self, event: UiSoundEvent) {
        self.mixer.lock().trigger(event);
    }
}

pub struct UiAudioPlayer {
    mixer: Arc<Mutex<UiSoundMixer>>,
    #[cfg(target_os = "android")]
    stream: Option<ndk::audio::AudioStream>,
}

impl UiAudioPlayer {
    pub fn new() -> Self {
        let mixer = Arc::new(Mutex::new(UiSoundMixer::new(48_000)));

        #[cfg(target_os = "android")]
        let stream = Self::open_android_stream(&mixer);

        Self {
            mixer,
            #[cfg(target_os = "android")]
            stream,
        }
    }

    pub fn handle(&self) -> UiAudioHandle {
        UiAudioHandle {
            mixer: Arc::clone(&self.mixer),
        }
    }

    #[cfg(target_os = "android")]
    fn open_android_stream(mixer: &Arc<Mutex<UiSoundMixer>>) -> Option<ndk::audio::AudioStream> {
        use alvr_common::{info, warn};
        use ndk::audio::{
            AudioCallbackResult, AudioDirection, AudioFormat, AudioPerformanceMode,
            AudioSharingMode, AudioStreamBuilder,
        };
        use std::slice;

        let builder = match AudioStreamBuilder::new() {
            Ok(b) => b,
            Err(e) => {
                warn!("Overlay UI audio disabled (AudioStreamBuilder failed: {e})");
                return None;
            }
        };

        let stream = match builder
            .direction(AudioDirection::Output)
            .channel_count(2)
            .sample_rate(48_000)
            .format(AudioFormat::PCM_Float)
            .performance_mode(AudioPerformanceMode::LowLatency)
            .sharing_mode(AudioSharingMode::Shared)
            .data_callback({
                let mixer = Arc::clone(mixer);
                Box::new(move |_, data_ptr, frames_count| {
                    let out = unsafe {
                        slice::from_raw_parts_mut(
                            data_ptr as *mut f32,
                            frames_count.max(0) as usize * 2,
                        )
                    };
                    if let Some(mut guard) = mixer.try_lock() {
                        guard.mix_stereo_f32(out);
                    } else {
                        out.fill(0.0);
                    }
                    AudioCallbackResult::Continue
                })
            })
            .open_stream()
        {
            Ok(s) => s,
            Err(e) => {
                warn!("Overlay UI audio disabled (AAudio open_stream failed: {e})");
                return None;
            }
        };

        let actual_sr = stream.sample_rate().max(8_000) as u32;
        if actual_sr != 48_000 {
            *mixer.lock() = UiSoundMixer::new(actual_sr);
        }

        if let Err(e) = stream.request_start() {
            warn!("Overlay UI audio disabled (AAudio request_start failed: {e})");
            return None;
        }

        info!("Overlay UI audio stream started ({actual_sr} Hz, stereo f32)");
        Some(stream)
    }
}

#[cfg(target_os = "android")]
impl Drop for UiAudioPlayer {
    fn drop(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.request_stop();
        }
    }
}
