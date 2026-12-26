//! Turns raw sound into the few numbers the visual needs.
//!
//! Two paths run side by side. A time-domain path reacts within a few
//! milliseconds and answers "how hard is the bass hitting right now". A slower
//! frequency path answers "which bass note is it", which picks the pattern.
//! Every level is measured against a slowly moving reference, so quiet and loud
//! playback look the same.

use super::filters::{Band, Biquad, Follower};
use realfft::{num_complex::Complex, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::f32::consts::PI;
use std::sync::Arc;

pub const RATE: u32 = 48_000;
/// Samples per analysis step (5.3 ms).
pub const HOP: usize = 256;
const STEP: f32 = HOP as f32 / RATE as f32;

/// Number of bars in the spectrum shown in the panel.
pub const BARS: usize = 64;
const BAR_LOW: f32 = 25.0;
const BAR_HIGH: f32 = 14_000.0;

/// Anything below this overall level is treated as silence (about -78 dBFS). It has to
/// be this low: some virtual outputs deliver the mix at a peak of only 0.01.
const FLOOR: f32 = 0.00012;

const WIDE_FFT: usize = 4096;
const DECIMATE: usize = 16;
const BASS_FFT: usize = 1024;
const BASS_RATE: f32 = RATE as f32 / DECIMATE as f32;
pub const BASS_LOW: f32 = 28.0;
pub const BASS_HIGH: f32 = 200.0;

/// One analysis step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Features {
    /// Seconds on the caller's clock.
    pub time: f64,
    pub bass: f32,
    pub mid: f32,
    pub high: f32,
    /// Sum of all kick strength so far. The renderer uses the difference
    /// between two frames, so a kick can never fall between frames.
    pub kick_total: f64,
    pub bass_hz: f32,
    pub mid_hz: f32,
    /// 0 in silence, 1 when something is playing.
    pub presence: f32,
}

pub struct Analyzer {
    pending: Vec<f32>,

    bass_band: Band,
    kick_band: Band,
    mid_band: Band,
    high_band: Band,

    total_ref: Follower,
    bass_ref: Follower,
    mid_ref: Follower,
    high_ref: Follower,
    kick_ref: Follower,
    recent: Follower,
    quieter_for: f32,

    bass_env: Follower,
    mid_env: Follower,
    high_env: Follower,
    kick_env: Follower,
    presence: Follower,

    kick_recent: VecDeque<f32>,
    kick_sent: f32,
    kick_age: f32,
    kick_total: f64,

    pre_decimate: [Biquad; 3],
    decimate_at: usize,
    bass_ring: VecDeque<f32>,
    bass_fft: Arc<dyn RealToComplex<f32>>,
    bass_window: Vec<f32>,
    bass_in: Vec<f32>,
    bass_out: Vec<Complex<f32>>,
    bass_hz: f32,
    rival_hz: f32,
    rival_age: f32,

    wide_ring: VecDeque<f32>,
    wide_fft: Arc<dyn RealToComplex<f32>>,
    wide_window: Vec<f32>,
    wide_in: Vec<f32>,
    wide_out: Vec<Complex<f32>>,
    mid_hz: f32,
    pub bars: [f32; BARS],
    bars_ref: f32,

    steps: u64,
}

fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos())
        .collect()
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Self {
        let rate = RATE as f32;
        let mut planner = RealFftPlanner::<f32>::new();
        let bass_fft = planner.plan_fft_forward(BASS_FFT);
        let wide_fft = planner.plan_fft_forward(WIDE_FFT);
        let reference = || Follower::new(0.08, 9.0, STEP);
        Self {
            pending: Vec::with_capacity(HOP),
            bass_band: Band::new(BASS_LOW, 160.0, rate),
            kick_band: Band::new(35.0, 120.0, rate),
            mid_band: Band::new(250.0, 2_000.0, rate),
            high_band: Band::new(4_000.0, 14_000.0, rate),
            total_ref: reference(),
            bass_ref: reference(),
            mid_ref: reference(),
            high_ref: reference(),
            kick_ref: Follower::new(0.02, 6.0, STEP),
            recent: Follower::new(0.02, 0.4, STEP),
            quieter_for: 0.0,
            bass_env: Follower::new(0.012, 0.16, STEP),
            mid_env: Follower::new(0.02, 0.18, STEP),
            high_env: Follower::new(0.004, 0.07, STEP),
            kick_env: Follower::new(0.004, 0.045, STEP),
            presence: Follower::new(0.05, 0.8, STEP),
            kick_recent: VecDeque::from(vec![0.0; 14]),
            kick_sent: 0.0,
            kick_age: 1.0,
            kick_total: 0.0,
            pre_decimate: [
                Biquad::low_pass(500.0, 0.517_64, rate),
                Biquad::low_pass(500.0, std::f32::consts::FRAC_1_SQRT_2, rate),
                Biquad::low_pass(500.0, 1.931_85, rate),
            ],
            decimate_at: 0,
            bass_ring: VecDeque::from(vec![0.0; BASS_FFT]),
            bass_in: vec![0.0; BASS_FFT],
            bass_out: bass_fft.make_output_vec(),
            bass_window: hann(BASS_FFT),
            bass_fft,
            bass_hz: 60.0,
            rival_hz: 60.0,
            rival_age: 0.0,
            wide_ring: VecDeque::from(vec![0.0; WIDE_FFT]),
            wide_in: vec![0.0; WIDE_FFT],
            wide_out: wide_fft.make_output_vec(),
            wide_window: hann(WIDE_FFT),
            wide_fft,
            mid_hz: 500.0,
            bars: [0.0; BARS],
            bars_ref: FLOOR,
            steps: 0,
        }
    }

    /// Feeds mono samples. `end` is the time of the last sample; `out` is
    /// called once per finished analysis step.
    pub fn feed(&mut self, samples: &[f32], end: f64, mut out: impl FnMut(Features)) {
        let total = samples.len();
        for (i, &s) in samples.iter().enumerate() {
            self.pending.push(if s.is_finite() { s } else { 0.0 });
            if self.pending.len() == HOP {
                let block = std::mem::take(&mut self.pending);
                let time = end - (total - 1 - i) as f64 / RATE as f64;
                out(self.step(&block, time));
                self.pending = block;
                self.pending.clear();
            }
        }
    }

    fn step(&mut self, block: &[f32], time: f64) -> Features {
        let (mut total, mut bass, mut mid, mut high, mut kick) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &s in block {
            total += s * s;
            let b = self.bass_band.run(s);
            bass += b * b;
            let m = self.mid_band.run(s);
            mid += m * m;
            let h = self.high_band.run(s);
            high += h * h;
            kick = kick.max(self.kick_band.run(s).abs());

            let d = self.pre_decimate.iter_mut().fold(s, |v, f| f.run(v));
            self.decimate_at += 1;
            if self.decimate_at == DECIMATE {
                self.decimate_at = 0;
                self.bass_ring.pop_front();
                self.bass_ring.push_back(d);
            }
        }
        self.wide_ring.drain(..block.len());
        self.wide_ring.extend(block);

        let rms = |sum: f32| (sum / block.len() as f32).sqrt();
        let (total, bass, mid, high) = (rms(total), rms(bass), rms(mid), rms(high));

        // Each band is compared with its own recent peak, but never with less
        // than a share of the whole mix. That keeps a band that is really
        // absent (a hi-hat loop has no bass) at zero.
        let overall = self.total_ref.run(total).max(FLOOR);
        self.follow_volume_down(total, overall);
        let level = |r: &mut Follower, v: f32, share: f32| {
            let reference = r.run(v).max(overall * share);
            (v / reference).min(1.5)
        };
        let bass_now = level(&mut self.bass_ref, bass, 0.16);
        let mid_now = level(&mut self.mid_ref, mid, 0.16);
        let high_now = level(&mut self.high_ref, high, 0.08);
        let kick_now = level(&mut self.kick_ref, kick, 0.25);

        let present = if total > FLOOR { 1.0 } else { 0.0 };
        let presence = self.presence.run(present);
        let bass = self.bass_env.run(bass_now * present);
        let mid = self.mid_env.run(mid_now * present);
        let high = self.high_env.run(high_now * present);
        self.detect_kick(kick_now * present);

        if self.steps.is_multiple_of(4) && present > 0.0 {
            self.find_bass_note();
        }
        if self.steps.is_multiple_of(3) {
            self.wide_spectrum(overall);
        }
        self.steps += 1;

        Features {
            time,
            bass,
            mid,
            high,
            kick_total: self.kick_total,
            bass_hz: self.bass_hz,
            mid_hz: self.mid_hz,
            presence,
        }
    }

    /// Forgets how loud things were, for when a different source is opened.
    pub fn forget_level(&mut self) {
        for r in [&mut self.total_ref, &mut self.bass_ref, &mut self.mid_ref, &mut self.high_ref, &mut self.kick_ref, &mut self.recent] {
            r.value = 0.0;
        }
        self.bars_ref = FLOOR;
    }

    /// The references fall slowly so quiet parts of a song stay quiet. When
    /// someone turns the volume down that would take half a minute, so after a
    /// moment of much less sound they are pulled down quickly.
    fn follow_volume_down(&mut self, total: f32, overall: f32) {
        let recent = self.recent.run(total);
        if total > FLOOR && recent < overall * 0.25 {
            self.quieter_for += STEP;
        } else if recent > overall * 0.5 {
            self.quieter_for = 0.0;
        }
        if self.quieter_for > 1.2 {
            let k = (-STEP / 0.5).exp();
            for r in [&mut self.total_ref, &mut self.bass_ref, &mut self.mid_ref, &mut self.high_ref, &mut self.kick_ref] {
                r.value *= k;
            }
        }
    }

    /// A kick is a sharp rise over the lowest level of the last 75 ms. It fires
    /// at the start of the rise and tops up while the rise is still going, so
    /// it is both early and full strength.
    fn detect_kick(&mut self, now: f32) {
        let env = self.kick_env.run(now);
        self.kick_recent.pop_front();
        self.kick_recent.push_back(env);
        let base = self.kick_recent.iter().copied().fold(f32::MAX, f32::min);
        let rise = (env - base).max(0.0);

        self.kick_age += STEP;
        if self.kick_age > 0.14 && rise > 0.28 {
            self.kick_age = 0.0;
            self.kick_sent = 0.0;
        }
        if self.kick_age < 0.05 && rise > self.kick_sent {
            self.kick_total += (rise - self.kick_sent) as f64;
            self.kick_sent = rise;
        }
    }

    fn find_bass_note(&mut self) {
        for ((dst, src), w) in self
            .bass_in
            .iter_mut()
            .zip(&self.bass_ring)
            .zip(&self.bass_window)
        {
            *dst = src * w;
        }
        if self.bass_fft.process(&mut self.bass_in, &mut self.bass_out).is_err() {
            return;
        }
        let bin = BASS_RATE / BASS_FFT as f32;
        let mag = |i: usize| self.bass_out[i].norm();
        let first = (BASS_LOW / bin) as usize;
        let last = (BASS_HIGH / bin) as usize;
        let mut best = first;
        for i in first..=last {
            // Slight lean to lower notes, so the root wins over its harmonics.
            let lean = |k: usize| (k as f32).powf(-0.25);
            if mag(i) * lean(i) > mag(best) * lean(best) {
                best = i;
            }
        }
        let peak = mag(best);
        if peak < 1e-4 {
            return;
        }
        let (l, r) = (mag(best - 1), mag(best + 1));
        let curve = l - 2.0 * peak + r;
        let shift = if curve.abs() > 1e-9 {
            (0.5 * (l - r) / curve).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let hz = (best as f32 + shift) * bin;

        let octaves = |a: f32, b: f32| (a / b).log2().abs();
        if octaves(hz, self.bass_hz) < 0.08 {
            // Same note: follow small bends directly.
            self.bass_hz += (hz - self.bass_hz) * 0.3;
            self.rival_age = 0.0;
        } else {
            // Different note: it has to last before the pattern moves to it.
            if octaves(hz, self.rival_hz) > 0.12 {
                self.rival_age = 0.0;
            }
            self.rival_hz = hz;
            self.rival_age += STEP * 4.0;
            if self.rival_age > 0.075 {
                self.bass_hz = hz;
                self.rival_age = 0.0;
            }
        }
    }

    fn wide_spectrum(&mut self, overall: f32) {
        for ((dst, src), w) in self
            .wide_in
            .iter_mut()
            .zip(&self.wide_ring)
            .zip(&self.wide_window)
        {
            *dst = src * w;
        }
        if self.wide_fft.process(&mut self.wide_in, &mut self.wide_out).is_err() {
            return;
        }
        let bin = RATE as f32 / WIDE_FFT as f32;
        let scale = 4.0 / WIDE_FFT as f32;

        let (first, last) = ((250.0 / bin) as usize, (2_000.0 / bin) as usize);
        let mut best = (first, 0.0f32);
        for (i, bin) in self.wide_out.iter().enumerate().take(last + 1).skip(first) {
            let m = bin.norm() * scale * (i as f32).powf(0.3);
            if m > best.1 {
                best = (i, m);
            }
        }
        if best.1 > overall * 0.02 {
            let hz = best.0 as f32 * bin;
            self.mid_hz += (hz - self.mid_hz) * 0.12;
        }

        let mut top = 0.0f32;
        let mut raw = [0.0f32; BARS];
        for (i, bar) in raw.iter_mut().enumerate() {
            let (lo, hi) = (bar_hz(i as f32), bar_hz(i as f32 + 1.0));
            let a = lo / bin;
            let b = hi / bin;
            let mut m = 0.0f32;
            if b - a < 1.5 {
                // Narrower than one bin: read between bins for a smooth curve.
                let c = (a + b) * 0.5;
                let k = c as usize;
                let f = c - k as f32;
                m = self.wide_out[k].norm() * (1.0 - f) + self.wide_out[k + 1].norm() * f;
            } else {
                let bins = &self.wide_out[a as usize..=(b as usize).min(WIDE_FFT / 2)];
                m = bins.iter().fold(m, |m, v| m.max(v.norm()));
            }
            // Music falls off towards the highs; tilt it back for display only.
            *bar = m * scale * (lo / 100.0).powf(0.35);
            top = top.max(*bar);
        }
        self.bars_ref = (self.bars_ref * 0.995).max(top).max(FLOOR);
        for (shown, m) in self.bars.iter_mut().zip(raw) {
            let v = (1.0 + (m / self.bars_ref).max(1e-4).log10() / 2.2).clamp(0.0, 1.0);
            let k = if v > *shown { 0.6 } else { 0.14 };
            *shown += (v - *shown) * k;
        }
    }
}

/// Frequency at the left edge of a spectrum bar.
pub fn bar_hz(i: f32) -> f32 {
    BAR_LOW * (BAR_HIGH / BAR_LOW).powf(i / BARS as f32)
}

/// Position of a frequency on the spectrum display, 0 to 1.
pub fn bar_position(hz: f32) -> f32 {
    ((hz / BAR_LOW).ln() / (BAR_HIGH / BAR_LOW).ln()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::testtrack::{self, Part};

    fn run(samples: &[f32]) -> Vec<Features> {
        let mut a = Analyzer::new();
        let mut out = Vec::new();
        a.feed(samples, samples.len() as f64 / RATE as f64, |f| out.push(f));
        out
    }

    fn mean_bass(f: &[Features]) -> f32 {
        let tail = &f[f.len() / 3..];
        tail.iter().map(|x| x.bass).sum::<f32>() / tail.len() as f32
    }

    #[test]
    fn same_result_at_any_volume() {
        let loud = testtrack::render(8.0, &Part::ALL);
        let quiet: Vec<f32> = loud.iter().map(|s| s * 0.01).collect();
        let (a, b) = (run(&loud), run(&quiet));
        let (ma, mb) = (mean_bass(&a), mean_bass(&b));
        assert!((ma / mb - 1.0).abs() < 0.05, "loud {ma} quiet {mb}");
        let (ka, kb) = (a.last().unwrap().kick_total, b.last().unwrap().kick_total);
        assert!((ka / kb - 1.0).abs() < 0.05, "loud {ka} quiet {kb}");
    }

    #[test]
    fn turning_the_volume_down_is_forgiven_quickly() {
        let mut track = testtrack::render(10.0, &Part::ALL);
        let half = track.len() / 2;
        track[half..].iter_mut().for_each(|s| *s *= 0.1);
        let f = run(&track);
        let mean = |from: f64, to: f64| {
            let part: Vec<f32> = f.iter().filter(|x| x.time > from && x.time < to).map(|x| x.bass).collect();
            part.iter().sum::<f32>() / part.len() as f32
        };
        let (before, after) = (mean(3.0, 5.0), mean(8.0, 10.0));
        assert!(after > before * 0.75, "before {before} after {after}");
    }

    #[test]
    fn hats_do_not_count_as_bass() {
        let hats = run(&testtrack::render(6.0, &[Part::Hats]));
        assert!(mean_bass(&hats) < 0.02, "bass {}", mean_bass(&hats));
        assert!(hats.last().unwrap().kick_total < 0.05);
    }

    #[test]
    fn every_kick_is_found_once() {
        let f = run(&testtrack::render(8.0, &Part::ALL));
        // Count separate rises of the running total, skipping the settling-in time.
        let mut hits = 0;
        let mut quiet = 1.0;
        for w in f.windows(2) {
            if w[1].kick_total > w[0].kick_total {
                if quiet > 0.1 {
                    hits += 1;
                }
                quiet = 0.0;
            } else {
                quiet += STEP;
            }
        }
        let expected = (8.0 / testtrack::BEAT) as i32;
        assert!((hits - expected).abs() <= 1, "{hits} hits, expected {expected}");
    }

    #[test]
    fn kick_is_found_quickly() {
        let mut s = vec![0.0; RATE as usize / 2];
        let start = s.len() as f64 / RATE as f64;
        s.extend(testtrack::render(0.4, &[Part::Kick]));
        let f = run(&s);
        let hit = f.iter().find(|x| x.kick_total > 0.2).expect("no kick found");
        assert!(hit.time - start < 0.03, "took {} s", hit.time - start);
    }

    #[test]
    fn bass_note_is_accurate() {
        for hz in [41.2f32, 55.0, 82.4, 110.0, 146.8] {
            let tone: Vec<f32> = (0..RATE as usize * 2)
                .map(|i| 0.3 * (2.0 * PI * hz * i as f32 / RATE as f32).sin())
                .collect();
            let got = run(&tone).last().unwrap().bass_hz;
            assert!((got / hz - 1.0).abs() < 0.02, "{hz} Hz read as {got}");
        }
    }

    #[test]
    fn silence_is_silent() {
        let f = run(&vec![0.0; RATE as usize * 2]);
        let last = f.last().unwrap();
        assert_eq!(last.kick_total, 0.0);
        assert!(last.bass < 1e-3 && last.presence < 1e-3);
    }
}
