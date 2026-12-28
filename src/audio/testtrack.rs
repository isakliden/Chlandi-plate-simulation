//! A generated drum-and-bass loop, so results can be measured and repeated.

use super::analysis::RATE;
use std::f32::consts::TAU;

/// Seconds between kicks (124 bpm).
pub const BEAT: f64 = 60.0 / 124.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Kick,
    Bass,
    Chords,
    Hats,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Kick, Part::Bass, Part::Chords, Part::Hats];
}

pub fn render(seconds: f64, parts: &[Part]) -> Vec<f32> {
    let rate = RATE as f64;
    let mut noise = 0x1234_5678u32;
    let mut last_noise = 0.0f32;
    let mut bass_phase = 0.0f32;
    let notes = [43.65f32, 43.65, 65.41, 51.91, 58.27, 87.31, 43.65, 77.78];
    (0..(seconds * rate) as usize)
        .map(|i| {
            let t = i as f64 / rate;
            let in_beat = (t % BEAT) as f32;
            let half = BEAT / 2.0;
            let in_half = ((t + half) % BEAT) as f32;
            let bar = (t / (BEAT * 2.0)) as usize;
            let mut s = 0.0;
            if parts.contains(&Part::Kick) {
                let phase = 48.0 * in_beat + 90.0 / 28.0 * (1.0 - (-in_beat * 28.0).exp());
                s += 0.55 * (TAU * phase).sin() * (-in_beat * 9.0).exp() * (in_beat * 700.0).min(1.0);
            }
            if parts.contains(&Part::Bass) {
                let hz = notes[bar % notes.len()];
                bass_phase = (bass_phase + hz / RATE as f32).fract();
                let duck = 1.0 - 0.7 * (-in_beat * 8.0).exp();
                let p = bass_phase * TAU;
                s += 0.2 * duck * (p.sin() + 0.35 * (2.0 * p).sin() + 0.15 * (3.0 * p).sin());
            }
            if parts.contains(&Part::Chords) {
                let root = notes[bar % notes.len()] * 6.0;
                let tt = t as f32;
                for ratio in [1.0, 1.189, 1.498] {
                    s += 0.03 * (TAU * (root * ratio * tt).fract()).sin();
                }
            }
            if parts.contains(&Part::Hats) {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let white = noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let bright = white - last_noise;
                last_noise = white;
                s += 0.09 * bright * (-in_half * 45.0).exp();
            }
            s
        })
        .collect()
}
