//! Small building blocks for the time-domain side of the bass detector.

use std::f32::consts::PI;

/// Second-order filter section (RBJ cookbook form, transposed direct form II).
#[derive(Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    pub fn low_pass(hz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hz / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        let b = (1.0 - cos) * 0.5;
        Self::normalised(b, 1.0 - cos, b, alpha, cos)
    }

    pub fn high_pass(hz: f32, q: f32, rate: f32) -> Self {
        let (sin, cos) = (2.0 * PI * hz / rate).sin_cos();
        let alpha = sin / (2.0 * q);
        let b = (1.0 + cos) * 0.5;
        Self::normalised(b, -(1.0 + cos), b, alpha, cos)
    }

    fn normalised(b0: f32, b1: f32, b2: f32, alpha: f32, cos: f32) -> Self {
        let a0 = 1.0 + alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2 + 1e-20;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Fourth-order band-pass: Butterworth high-pass followed by Butterworth low-pass.
#[derive(Clone, Copy)]
pub struct Band {
    stages: [Biquad; 4],
}

impl Band {
    pub fn new(low_hz: f32, high_hz: f32, rate: f32) -> Self {
        const Q1: f32 = 0.541_196_1;
        const Q2: f32 = 1.306_563;
        Self {
            stages: [
                Biquad::high_pass(low_hz, Q1, rate),
                Biquad::high_pass(low_hz, Q2, rate),
                Biquad::low_pass(high_hz, Q1, rate),
                Biquad::low_pass(high_hz, Q2, rate),
            ],
        }
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        self.stages.iter_mut().fold(x, |v, s| s.run(v))
    }
}

/// Follows a level quickly upwards and slowly downwards. Times are in seconds.
#[derive(Clone, Copy)]
pub struct Follower {
    up: f32,
    down: f32,
    pub value: f32,
}

impl Follower {
    /// `step` is the time between calls to [`Follower::run`].
    pub fn new(attack: f32, release: f32, step: f32) -> Self {
        Self {
            up: 1.0 - (-step / attack.max(1e-5)).exp(),
            down: 1.0 - (-step / release.max(1e-5)).exp(),
            value: 0.0,
        }
    }

    #[inline]
    pub fn run(&mut self, target: f32) -> f32 {
        let k = if target > self.value { self.up } else { self.down };
        self.value += (target - self.value) * k;
        self.value
    }
}
