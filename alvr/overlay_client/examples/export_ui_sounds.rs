//! Renders the embedded KeyPress UI sound effect to mono 16-bit WAVs for auditioning.
//!
//! `cargo run -p alvr_overlay_client --example export_ui_sounds -- <out_dir>`
//! Writes `key_press.wav` (single press) and `key_press_typing.wav` (12 rapid keystrokes).

use alvr_overlay_client::{UiSoundEvent, UiSoundKind, UiSoundMixer};
use std::{fs, path::Path};

const SAMPLE_RATE: u32 = 48_000;

/// Runs the real realtime mixer path so the output matches what the headset plays.
fn render(events: &[(usize, UiSoundEvent)], total_frames: usize) -> Vec<i16> {
    let mut mixer = UiSoundMixer::new(SAMPLE_RATE);
    let mut out = Vec::with_capacity(total_frames);
    let mut stereo = vec![0.0f32; 512 * 2];
    let mut pending = events.iter().peekable();
    while out.len() < total_frames {
        let block_start = out.len();
        while let Some((at, ev)) = pending.peek() {
            if *at < block_start + 512 {
                mixer.trigger(*ev);
                pending.next();
            } else {
                break;
            }
        }
        mixer.mix_stereo_f32(&mut stereo);
        for frame in stereo.chunks_exact(2) {
            out.push((frame[0] * i16::MAX as f32) as i16);
        }
    }
    out.truncate(total_frames);
    out
}

fn write_wav(path: &Path, samples: &[i16]) {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend(b"RIFF");
    b.extend((36 + data_len).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes()); // PCM
    b.extend(1u16.to_le_bytes()); // mono
    b.extend(SAMPLE_RATE.to_le_bytes());
    b.extend((SAMPLE_RATE * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data_len.to_le_bytes());
    for s in samples {
        b.extend(s.to_le_bytes());
    }
    fs::write(path, b).unwrap();
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: export_ui_sounds <out_dir>");
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).unwrap();

    let ev = UiSoundEvent {
        kind: UiSoundKind::KeyPress,
        pitch: 1.0,
        gain: 1.0,
    };

    write_wav(
        &dir.join("key_press.wav"),
        &render(&[(0, ev)], SAMPLE_RATE as usize * 3 / 10),
    );

    // Realistic cadence (~110-165 ms between keystrokes) to preview the embedded variations
    let gaps_ms: [usize; 12] = [0, 125, 240, 380, 495, 610, 770, 885, 1005, 1145, 1260, 1385];
    let events: Vec<_> = gaps_ms
        .iter()
        .map(|&ms| (ms * SAMPLE_RATE as usize / 1000, ev))
        .collect();
    write_wav(
        &dir.join("key_press_typing.wav"),
        &render(&events, SAMPLE_RATE as usize * 17 / 10),
    );

    println!("wrote key_press.wav and key_press_typing.wav to {}", dir.display());
}
