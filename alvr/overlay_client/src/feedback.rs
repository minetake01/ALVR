//! Tactile haptics and embedded mechanical keyboard SFX for the "Optical Slate" overlay.
//!
//! `OverlayManager` emits platform-agnostic [`UiFeedbackEvent`] values on UI interactions.
//! Frontends dispatch haptic pulses via OpenXR (`xrApplyHapticFeedback`) and feed sound events
//! into [`UiSoundMixer`], which mixes pre-decoded embedded WAV variations with zero allocations
//! inside the realtime audio callback.

use crate::input_mask::HandSide;
use std::{sync::Arc, time::Duration};

const KEYPRESS_WAV: &[u8] = include_bytes!("../resources/sounds/keypress.wav");

/// High-level UI feedback cue emitted by [`crate::OverlayManager`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiFeedbackCue {
    /// Laser entered a new UI button or key.
    Hover,
    /// Standard UI button press.
    Click,
    /// Virtual keyboard or numpad key press.
    KeyPress,
    /// Click on a captured desktop/window panel.
    PanelClick,
    /// Toggle switched ON or a UI panel/popover opened.
    ToggleOn,
    /// Toggle switched OFF or a UI panel/popover closed.
    ToggleOff,
    /// Slider crossed a detent step (`value` in `0.0..=1.0`).
    SliderTick { value: f32 },
    /// Started grabbing a panel or floating UI surface.
    GrabStart,
    /// Released a grabbed panel or floating UI surface.
    GrabEnd,
    /// Closed a panel or cleared a slot.
    Close,
    /// Confirmed a major action (panel added, layout saved/loaded).
    Confirm,
    /// Toast notification appeared (no haptics or SFX).
    Notification,
    /// Entire overlay shown.
    OverlayShow,
    /// Entire overlay hidden.
    OverlayHide,
}

/// Controller haptic vibration parameters for OpenXR `HapticVibration`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HapticPulse {
    pub hand: HandSide,
    /// Normalized amplitude in `0.0..=1.0`.
    pub amplitude: f32,
    pub duration: Duration,
    /// Vibration frequency in Hz (`0.0` lets the runtime pick its optimal resonant frequency).
    pub frequency_hz: f32,
}

/// Embedded UI sound effect identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSoundKind {
    KeyPress,
}

/// A single sound trigger with optional pitch shift and gain multiplier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiSoundEvent {
    pub kind: UiSoundKind,
    /// Playback rate multiplier (`1.0` = nominal pitch).
    pub pitch: f32,
    /// Gain multiplier (`1.0` = nominal loudness).
    pub gain: f32,
}

/// Combined haptic + audio feedback event produced by [`crate::OverlayManager`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiFeedbackEvent {
    pub haptic: Option<HapticPulse>,
    pub sound: Option<UiSoundEvent>,
}

impl UiFeedbackCue {
    /// Converts a high-level cue into concrete haptic and sound parameters, respecting user prefs.
    pub fn resolve(
        self,
        hand: Option<HandSide>,
        haptics_enabled: bool,
        sounds_enabled: bool,
    ) -> Option<UiFeedbackEvent> {
        let haptic = if haptics_enabled {
            hand.and_then(|hand| self.haptic_pulse(hand))
        } else {
            None
        };
        let sound = if sounds_enabled {
            self.sound_event()
        } else {
            None
        };
        if haptic.is_none() && sound.is_none() {
            None
        } else {
            Some(UiFeedbackEvent { haptic, sound })
        }
    }

    fn haptic_pulse(self, hand: HandSide) -> Option<HapticPulse> {
        let (amplitude, ms, frequency_hz) = match self {
            Self::Hover => (0.12, 12, 220.0),
            Self::Click => (0.35, 22, 180.0),
            Self::KeyPress => (0.28, 18, 210.0),
            Self::PanelClick => (0.22, 16, 200.0),
            Self::ToggleOn => (0.38, 26, 190.0),
            Self::ToggleOff => (0.25, 20, 140.0),
            Self::SliderTick { .. } => (0.18, 14, 240.0),
            Self::GrabStart => (0.42, 30, 140.0),
            Self::GrabEnd => (0.22, 18, 120.0),
            Self::Close => (0.30, 24, 130.0),
            Self::Confirm => (0.40, 32, 200.0),
            Self::Notification => return None,
            Self::OverlayShow => (0.45, 35, 180.0),
            Self::OverlayHide => (0.30, 25, 130.0),
        };
        Some(HapticPulse {
            hand,
            amplitude,
            duration: Duration::from_millis(ms),
            frequency_hz,
        })
    }

    fn sound_event(self) -> Option<UiSoundEvent> {
        match self {
            Self::KeyPress => Some(UiSoundEvent {
                kind: UiSoundKind::KeyPress,
                pitch: 1.0,
                gain: 1.0,
            }),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Embedded WAV Decoder & Realtime Polyphonic Mixer
// ---------------------------------------------------------------------------

const MAX_VOICES: usize = 8;

#[derive(Clone, Copy)]
struct ActiveVoice {
    pos: f32,
    rate: f32,
    gain: f32,
}

/// Lock-light realtime polyphonic mixer backed by the pre-decoded embedded WAV.
///
/// All WAV decoding and sample-rate conversion happen once at construction time.
/// `mix_stereo_f32` performs only linear interpolation and addition (zero heap allocations).
pub struct UiSoundMixer {
    sample_rate: u32,
    keypress_clip: Arc<[f32]>,
    voices: [Option<ActiveVoice>; MAX_VOICES],
    next_steal: usize,
    master_gain: f32,
    rng_state: u32,
}

impl UiSoundMixer {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        let keypress_clip = Arc::from(decode_pcm16_wav_mono(KEYPRESS_WAV, sr));
        Self {
            sample_rate: sr,
            keypress_clip,
            voices: [None; MAX_VOICES],
            next_steal: 0,
            master_gain: 1.0,
            rng_state: 0x9E37_79B9,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Triggers a sound event. Safe to call from any thread holding the mixer lock.
    pub fn trigger(&mut self, event: UiSoundEvent) {
        let _ = event.kind;
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 17;
        self.rng_state ^= self.rng_state << 5;

        let jitter = ((self.rng_state >> 16) as f32 / 65535.0) * 2.0 - 1.0;
        let voice = ActiveVoice {
            pos: 0.0,
            rate: (event.pitch * (1.0 + jitter * 0.02)).clamp(0.5, 2.0),
            gain: (event.gain * (1.0 + jitter * 0.03)).clamp(0.0, 2.0),
        };
        if let Some(slot) = self.voices.iter_mut().find(|v| v.is_none()) {
            *slot = Some(voice);
        } else {
            self.voices[self.next_steal] = Some(voice);
            self.next_steal = (self.next_steal + 1) % MAX_VOICES;
        }
    }

    pub fn has_active_voices(&self) -> bool {
        self.voices.iter().any(Option::is_some)
    }

    /// Fills an interleaved stereo `f32` buffer (`[L0, R0, L1, R1, ...]`).
    pub fn mix_stereo_f32(&mut self, out: &mut [f32]) {
        if !self.has_active_voices() {
            out.fill(0.0);
            return;
        }

        let frames = out.len() / 2;
        for frame in 0..frames {
            let mut sample = 0.0f32;
            for slot in &mut self.voices {
                let Some(v) = slot.as_mut() else {
                    continue;
                };
                let clip = &self.keypress_clip;
                let idx = v.pos as usize;
                if idx >= clip.len() {
                    *slot = None;
                    continue;
                }
                let frac = v.pos - idx as f32;
                let s0 = clip[idx];
                let s1 = clip.get(idx + 1).copied().unwrap_or(0.0);
                sample += (s0 + (s1 - s0) * frac) * v.gain;
                v.pos += v.rate;
                if (v.pos as usize) >= clip.len() {
                    *slot = None;
                }
            }
            let out_s = soft_clip(sample * self.master_gain);
            out[frame * 2] = out_s;
            out[frame * 2 + 1] = out_s;
        }
    }
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    if x.abs() <= 0.75 {
        x
    } else {
        x.signum() * (0.75 + 0.20 * ((x.abs() - 0.75) * 4.0).tanh())
    }
}

/// Decodes an embedded mono or stereo 16-bit PCM WAV to mono `f32` and linearly resamples if
/// `target_sr != src_sr`.
fn decode_pcm16_wav_mono(bytes: &[u8], target_sr: u32) -> Vec<f32> {
    assert!(bytes.len() >= 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE");
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut src_sr = 48_000u32;
    let mut pcm_bytes: &[u8] = &[];

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data_start = pos + 8;
        let data_end = (data_start + size).min(bytes.len());
        if id == b"fmt " && data_end - data_start >= 16 {
            channels = u16::from_le_bytes(bytes[data_start + 2..data_start + 4].try_into().unwrap());
            src_sr = u32::from_le_bytes(bytes[data_start + 4..data_start + 8].try_into().unwrap());
            let bits = u16::from_le_bytes(bytes[data_start + 14..data_start + 16].try_into().unwrap());
            assert!(matches!(channels, 1 | 2), "embedded UI WAV must be mono or stereo");
            assert_eq!(bits, 16, "embedded UI WAV must be 16-bit PCM");
        } else if id == b"data" {
            pcm_bytes = &bytes[data_start..data_end];
        }
        pos = data_start + size + (size & 1);
    }

    let ch = channels as usize;
    let samples: Vec<f32> = pcm_bytes
        .chunks_exact(2 * ch)
        .map(|frame| {
            let sum: f32 = frame
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                .sum();
            sum / ch as f32
        })
        .collect();

    if src_sr == target_sr || samples.is_empty() {
        return samples;
    }

    let out_len = ((samples.len() as f64 * target_sr as f64) / src_sr as f64).round() as usize;
    let ratio = src_sr as f64 / target_sr as f64;
    (0..out_len)
        .map(|i| {
            let p = i as f64 * ratio;
            let idx = p as usize;
            let frac = (p - idx as f64) as f32;
            let s0 = samples[idx.min(samples.len() - 1)];
            let s1 = samples.get(idx + 1).copied().unwrap_or(0.0);
            s0 + (s1 - s0) * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_keypress_clip_is_finite_non_empty_and_bounded() {
        let mixer = UiSoundMixer::new(48_000);
        assert!(!mixer.keypress_clip.is_empty());
        let peak = mixer.keypress_clip.iter().fold(0.0f32, |acc, &s| {
            assert!(s.is_finite(), "clip has non-finite sample");
            acc.max(s.abs())
        });
        assert!(peak > 0.05 && peak <= 1.0, "clip peak out of range: {peak}");
    }

    #[test]
    fn mixer_outputs_silence_when_idle_and_audio_when_triggered() {
        let mut mixer = UiSoundMixer::new(48_000);
        let mut buf = vec![1.0f32; 2048];
        mixer.mix_stereo_f32(&mut buf);
        assert!(buf.iter().all(|&s| s == 0.0));

        mixer.trigger(UiFeedbackCue::KeyPress.sound_event().unwrap());
        assert!(mixer.has_active_voices());
        mixer.mix_stereo_f32(&mut buf);
        let energy: f32 = buf.iter().map(|s| s * s).sum();
        assert!(energy > 0.01);
        for frame in buf.chunks_exact(2) {
            assert_eq!(frame[0], frame[1]);
            assert!(frame[0].abs() <= 1.0);
        }
    }

    #[test]
    fn resolve_limits_sound_to_keypress_and_respects_prefs() {
        let keypress = UiFeedbackCue::KeyPress
            .resolve(Some(HandSide::Right), true, true)
            .unwrap();
        assert!(keypress.haptic.is_some());
        assert_eq!(keypress.sound.unwrap().kind, UiSoundKind::KeyPress);

        // Non-keypress UI cues produce haptics only (no sound)
        let click = UiFeedbackCue::Click
            .resolve(Some(HandSide::Right), true, true)
            .unwrap();
        assert!(click.haptic.is_some());
        assert!(click.sound.is_none());

        assert!(UiFeedbackCue::Click.resolve(Some(HandSide::Right), false, true).is_none());

        let sound_only = UiFeedbackCue::KeyPress
            .resolve(Some(HandSide::Right), false, true)
            .unwrap();
        assert!(sound_only.haptic.is_none());
        assert!(sound_only.sound.is_some());

        let haptic_only = UiFeedbackCue::KeyPress
            .resolve(Some(HandSide::Right), true, false)
            .unwrap();
        assert!(haptic_only.haptic.is_some());
        assert!(haptic_only.sound.is_none());

        assert!(UiFeedbackCue::KeyPress.resolve(Some(HandSide::Right), false, false).is_none());
        assert!(UiFeedbackCue::Notification.resolve(Some(HandSide::Left), true, true).is_none());
    }
}
