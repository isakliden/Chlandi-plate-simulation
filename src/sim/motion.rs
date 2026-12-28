//! Turns sound and settings into the numbers the shaders need each frame.

use super::look::{Edge, Look, Pattern, Rgb};
use crate::audio::analysis::Features;
use bytemuck::{Pod, Zeroable};

/// The sand always moves in steps of this length, whatever the monitor does.
pub const STEP: f32 = 1.0 / 120.0;
/// Enough for the fastest flow at just under 30 frames a second.
const MAX_STEPS: u32 = 11;

/// Mirrors `struct Frame` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Frame {
    pub size: [f32; 2],
    pub aspect: f32,
    pub time: f32,

    pub grains: u32,
    pub seed: u32,
    pub step: f32,
    pub ahead: f32,

    /// Radial count, petal count and strength per band. The fourth number of
    /// `bass` picks the current that a kick sets off, that of `high` is the
    /// length of this frame for motion blur.
    pub bass: [f32; 4],
    pub mid: [f32; 4],
    pub high: [f32; 4],

    pub pattern_a: u32,
    pub pattern_b: u32,
    pub pattern_mix: f32,
    pub angle: f32,

    pub force: f32,
    pub damping: f32,
    pub swirl: f32,
    pub jitter: f32,

    pub kick: f32,
    pub refresh: f32,
    pub edge: u32,
    pub grain_size: f32,

    pub exposure: f32,
    pub trail_keep: f32,
    pub glow: f32,
    pub color_shift: f32,

    pub stops: [[f32; 4]; 4],
    pub background: [f32; 4],
}

pub struct Motion {
    time: f64,
    owed: f32,
    bass_octave: f32,
    mid_octave: f32,
    angle: f32,
    drive: f32,
    pulse: f32,
    kick_seen: Option<f64>,
    kick_waiting: f32,
    since_kick: f32,
    current: f32,
    seed: u32,
    from: Pattern,
    to: Pattern,
    change: f32,
}

pub struct Plan {
    pub frame: Frame,
    /// How many simulation steps to run before drawing.
    pub steps: u32,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            time: 0.0,
            owed: 0.0,
            bass_octave: 0.6,
            mid_octave: 3.6,
            angle: 0.0,
            drive: 0.0,
            pulse: 0.0,
            kick_seen: None,
            kick_waiting: 0.0,
            since_kick: 1.0,
            current: 0.0,
            seed: 1,
            from: Pattern::Petals,
            to: Pattern::Petals,
            change: 1.0,
        }
    }
}

/// Moves a value towards a target at a rate that does not depend on frame rate.
fn glide(value: &mut f32, target: f32, rate: f32, dt: f32) {
    *value += (target - *value) * (1.0 - (-rate * dt).exp());
}

/// Higher notes give more rings and more petals.
fn mode(octave: f32, detail: f32) -> (f32, f32) {
    let o = octave.max(0.0);
    let rings = (2.0 + o * 1.45) * detail;
    let petals = (2.0 + o * 2.15 + (o * 1.7).sin() * 0.45) * detail.sqrt();
    (rings, petals)
}

fn linear(c: Rgb) -> [f32; 4] {
    let f = |v: f32| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    [f(c[0]), f(c[1]), f(c[2]), 1.0]
}

impl Motion {
    pub fn advance(&mut self, dt: f32, sound: &Features, look: &Look, size: [u32; 2], grains: u32) -> Plan {
        let dt = dt.clamp(0.0, 0.1);
        self.time += dt as f64;

        // How hard the plate shakes.
        let focus = look.bass_focus;
        let everything = sound.bass.max(sound.mid * 0.8).max(sound.high * 0.35);
        let heard = (everything + (sound.bass - everything) * focus) * look.sensitivity;
        let rate = if heard > self.drive { 60.0 } else { 18.0 };
        glide(&mut self.drive, heard.min(2.0), rate, dt);
        let breathing = 0.75 + 0.25 * (self.time * 0.6).sin() as f32;
        let idle = 0.10 * look.idle * breathing;
        let drive = idle + self.drive;

        // Which pattern.
        let rate = 1.2 * 18.0f32.powf(look.morph);
        let quiet_drift = (1.0 - sound.presence) * (self.time * 0.13).sin() as f32 * 0.9 * look.idle;
        let bass_target = (sound.bass_hz / 40.0).max(0.7).log2() + quiet_drift;
        glide(&mut self.bass_octave, bass_target.clamp(-0.2, 2.6), rate, dt);
        let mid_target = (sound.mid_hz / 40.0).max(1.0).log2().clamp(2.3, 6.0);
        glide(&mut self.mid_octave, mid_target, rate * 0.6, dt);

        if look.pattern != self.to {
            // Start from whichever pattern is showing most right now.
            if self.change >= 0.5 {
                self.from = self.to;
            }
            self.to = look.pattern;
            self.change = 0.0;
        }
        self.change = (self.change + dt / 0.9).min(1.0);
        self.angle = (self.angle + look.spin * 0.35 * dt * (0.4 + drive)) % std::f32::consts::TAU;

        // Kicks are counted, not sampled, so none can be missed.
        let new_kick = (sound.kick_total - self.kick_seen.unwrap_or(sound.kick_total)).clamp(0.0, 3.0) as f32;
        self.kick_seen = Some(sound.kick_total);
        self.kick_waiting += new_kick;
        self.since_kick += dt;
        if new_kick > 0.0 {
            if self.since_kick > 0.12 {
                self.current = (self.current + 2.4) % 1000.0;
            }
            self.since_kick = 0.0;
        }
        self.pulse = self.pulse.max(new_kick * look.punch * look.sensitivity.min(1.5)).min(1.5);
        self.pulse *= (-dt * 7.0).exp();

        // Whole simulation steps for the time that has passed.
        self.owed += dt * look.flow.max(0.01);
        let steps = ((self.owed / STEP) as u32).min(MAX_STEPS);
        self.owed = (self.owed - steps as f32 * STEP).min(STEP);
        let kick = if steps > 0 {
            std::mem::take(&mut self.kick_waiting) * look.punch * look.sensitivity.min(1.5) / steps as f32
        } else {
            0.0
        };
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);

        let (bass_rings, bass_petals) = mode(self.bass_octave, look.detail);
        let (mid_rings, mid_petals) = mode(self.mid_octave, look.detail);
        let side = 1.0 - focus;
        let mid_part = (side * sound.mid * 0.9).min(0.9);
        let high_part = (side * side * sound.high * 0.5).min(0.5);

        let pixels = (size[0].max(1) * size[1].max(1)) as f32;
        // How long a trail takes to fade: 8 ms to about 1.5 s.
        let fade = 0.008 * 190.0f32.powf(look.trails);

        Plan {
            steps,
            frame: Frame {
                size: [size[0] as f32, size[1] as f32],
                aspect: size[0].max(1) as f32 / size[1].max(1) as f32,
                time: self.time as f32,
                grains,
                seed: self.seed,
                step: STEP,
                ahead: self.owed,
                bass: [bass_rings, bass_petals, 1.0, self.current],
                mid: [mid_rings, mid_petals, mid_part, 0.0],
                high: [mid_rings * 1.6, mid_petals * 1.5, high_part, (dt * look.flow).min(0.04)],
                pattern_a: self.from as u32,
                pattern_b: self.to as u32,
                pattern_mix: self.change * self.change * (3.0 - 2.0 * self.change),
                angle: self.angle,
                force: 2.6 * drive,
                damping: 1.1 * 13.0f32.powf(look.settle),
                swirl: look.swirl,
                jitter: look.jitter * (0.2 + drive),
                kick: kick * 1.9,
                refresh: look.refresh * look.refresh * 0.8,
                edge: (look.edge == Edge::Plate) as u32,
                grain_size: look.grain_size * (size[1] as f32 / 1440.0).clamp(0.6, 2.0),
                exposure: look.brightness * 0.62 * (1.0 + self.pulse * 0.35) * pixels / grains.max(1) as f32,
                trail_keep: (-dt / fade).exp(),
                glow: look.glow * (1.0 + self.pulse * 0.5),
                color_shift: look.color_shift,
                stops: look.palette.stops.map(linear),
                background: linear(look.palette.background),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total_kick(fps: f32) -> f32 {
        let mut m = Motion::default();
        let look = Look::default();
        let mut sum = 0.0;
        for i in 0..(fps * 2.0) as usize {
            let t = i as f64 / fps as f64;
            let s = Features { kick_total: (t / 0.5).floor() * 0.6, bass: 0.5, bass_hz: 50.0, mid_hz: 500.0, ..Default::default() };
            let p = m.advance(1.0 / fps, &s, &look, [1280, 720], 1000);
            sum += p.frame.kick * p.steps as f32;
        }
        sum
    }

    #[test]
    fn kicks_have_the_same_strength_at_any_frame_rate() {
        let (a, b) = (total_kick(60.0), total_kick(144.0));
        assert!((a / b - 1.0).abs() < 0.02, "{a} at 60 fps, {b} at 144 fps");
    }

    #[test]
    fn fast_sand_keeps_its_speed_at_few_frames() {
        let look = Look { flow: 2.5, ..Look::default() };
        let mut m = Motion::default();
        let steps: u32 = (0..29 * 4).map(|_| m.advance(1.0 / 29.0, &Features::default(), &look, [100, 100], 1).steps).sum();
        assert!((steps as i32 - 1200).abs() <= 3, "{steps}");
    }

    #[test]
    fn time_does_not_drift_with_frame_rate() {
        for fps in [30.0f32, 59.0, 75.0, 144.0, 240.0] {
            let mut m = Motion::default();
            let steps: u32 = (0..(fps * 4.0) as usize)
                .map(|_| m.advance(1.0 / fps, &Features::default(), &Look::default(), [100, 100], 1).steps)
                .sum();
            assert!((steps as i32 - 480).abs() <= 3, "{fps} fps ran {steps} steps");
        }
    }
}
