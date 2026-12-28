//! Everything a preset stores: how the visual listens, moves and looks.

use serde::{Deserialize, Serialize};

pub const MIN_GRAINS: u32 = 50_000;
pub const MAX_GRAINS: u32 = 4_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    /// Rings crossed by petals. The look of the old NLG 1M preset.
    #[default]
    Petals,
    /// How a round drum skin really vibrates.
    Drum,
    /// The classic square metal plate.
    Square,
    /// Honeycomb interference.
    Hex,
}

impl Pattern {
    pub const ALL: [Pattern; 4] = [Pattern::Petals, Pattern::Drum, Pattern::Square, Pattern::Hex];

    pub fn name(self) -> &'static str {
        match self {
            Pattern::Petals => "Petals",
            Pattern::Drum => "Drum",
            Pattern::Square => "Square",
            Pattern::Hex => "Hex",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    /// The pattern runs over the whole window.
    #[default]
    Screen,
    /// A plate with a visible outline in the middle.
    Plate,
}

pub type Rgb = [f32; 3];

/// Colours from grains at rest to grains at full speed, as sRGB 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub stops: [Rgb; 4],
    pub background: Rgb,
}

pub const fn hex(rgb: u32) -> Rgb {
    [
        ((rgb >> 16) & 255) as f32 / 255.0,
        ((rgb >> 8) & 255) as f32 / 255.0,
        (rgb & 255) as f32 / 255.0,
    ]
}

impl Palette {
    pub const fn new(stops: [u32; 4], background: u32) -> Self {
        Self {
            stops: [hex(stops[0]), hex(stops[1]), hex(stops[2]), hex(stops[3])],
            background: hex(background),
        }
    }
}

/// Ready-made colours offered in the panel.
pub const PALETTES: [(&str, Palette); 10] = [
    ("Neon", Palette::new([0x19D9FF, 0x7A6BFF, 0xFF2BB0, 0xFF5CC8], 0x030409)),
    ("Ember", Palette::new([0x7A1208, 0xE03A0C, 0xFF7A1A, 0xFFD34D], 0x050304)),
    ("Heat", Palette::new([0x1A26D9, 0x0DD9F2, 0xF2E61A, 0xFF330D], 0x030409)),
    ("Gold", Palette::new([0x8C5A22, 0xD69A3A, 0xFFD479, 0xFFF4D0], 0x060504)),
    ("Ice", Palette::new([0x2B5BFF, 0x4FB4FF, 0xA8E8FF, 0xFFFFFF], 0x02050A)),
    ("Aurora", Palette::new([0x0B7A75, 0x19E3A1, 0x7BF1C6, 0xB388FF], 0x02060A)),
    ("Violet", Palette::new([0x3D1E9E, 0x7C3AED, 0xC084FC, 0xFDE2FF], 0x05030A)),
    ("Acid", Palette::new([0x0E6B2B, 0x35F06A, 0xC8FF3D, 0xFBFFD6], 0x020603)),
    ("Sunset", Palette::new([0x3B2FBF, 0xB5309E, 0xFF5E62, 0xFFC371], 0x06030A)),
    ("Mono", Palette::new([0x6E7681, 0xB8BEC6, 0xE8EBEF, 0xFFFFFF], 0x040405)),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    // Sound
    /// 1 = only bass moves the sand, 0 = everything does.
    pub bass_focus: f32,
    pub punch: f32,
    pub sensitivity: f32,

    // Motion
    pub pattern: Pattern,
    pub detail: f32,
    pub flow: f32,
    pub settle: f32,
    pub morph: f32,

    // Look
    pub palette: Palette,
    pub grains: u32,
    pub grain_size: f32,
    pub glow: f32,
    pub trails: f32,
    pub brightness: f32,

    // Advanced
    pub swirl: f32,
    pub jitter: f32,
    pub spin: f32,
    pub refresh: f32,
    pub idle: f32,
    pub color_shift: f32,
    pub edge: Edge,
}

impl Default for Look {
    /// The startup look: NLG 1M, translated.
    fn default() -> Self {
        Self {
            bass_focus: 0.85,
            punch: 1.0,
            sensitivity: 1.0,
            pattern: Pattern::Petals,
            detail: 1.0,
            flow: 1.0,
            settle: 0.35,
            morph: 0.45,
            palette: PALETTES[0].1,
            grains: 1_000_000,
            grain_size: 0.8,
            glow: 0.35,
            trails: 0.3,
            brightness: 1.0,
            swirl: 0.35,
            jitter: 0.05,
            spin: 0.1,
            refresh: 0.25,
            idle: 0.3,
            color_shift: 0.5,
            edge: Edge::Screen,
        }
    }
}

impl Look {
    /// Keeps values from a hand-edited or damaged file inside safe limits.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        let fix = |v: &mut f32, lo: f32, hi: f32, fallback: f32| {
            *v = if v.is_finite() { v.clamp(lo, hi) } else { fallback };
        };
        fix(&mut self.bass_focus, 0.0, 1.0, d.bass_focus);
        fix(&mut self.punch, 0.0, 2.5, d.punch);
        fix(&mut self.sensitivity, 0.2, 3.0, d.sensitivity);
        fix(&mut self.detail, 0.4, 3.0, d.detail);
        fix(&mut self.flow, 0.1, 2.5, d.flow);
        fix(&mut self.settle, 0.0, 1.0, d.settle);
        fix(&mut self.morph, 0.0, 1.0, d.morph);
        fix(&mut self.grain_size, 0.5, 5.0, d.grain_size);
        fix(&mut self.glow, 0.0, 1.0, d.glow);
        fix(&mut self.trails, 0.0, 1.0, d.trails);
        fix(&mut self.brightness, 0.2, 3.0, d.brightness);
        fix(&mut self.swirl, -1.0, 1.0, d.swirl);
        fix(&mut self.jitter, 0.0, 1.0, d.jitter);
        fix(&mut self.spin, -1.0, 1.0, d.spin);
        fix(&mut self.refresh, 0.0, 1.0, d.refresh);
        fix(&mut self.idle, 0.0, 1.0, d.idle);
        fix(&mut self.color_shift, 0.0, 1.0, d.color_shift);
        self.grains = self.grains.clamp(MIN_GRAINS, MAX_GRAINS);
        for c in self.palette.stops.iter_mut().chain([&mut self.palette.background]) {
            for v in c {
                fix(v, 0.0, 1.0, 0.0);
            }
        }
        self
    }

    /// A look part way between two others. `pattern` and `edge` cannot be
    /// averaged; the renderer blends the pattern itself.
    pub fn between(a: &Look, b: &Look, k: f32) -> Look {
        let mix = |x: f32, y: f32| x + (y - x) * k;
        let mix_rgb = |x: Rgb, y: Rgb| [mix(x[0], y[0]), mix(x[1], y[1]), mix(x[2], y[2])];
        let mut stops = a.palette.stops;
        for (s, t) in stops.iter_mut().zip(b.palette.stops) {
            *s = mix_rgb(*s, t);
        }
        Look {
            bass_focus: mix(a.bass_focus, b.bass_focus),
            punch: mix(a.punch, b.punch),
            sensitivity: mix(a.sensitivity, b.sensitivity),
            pattern: b.pattern,
            detail: mix(a.detail, b.detail),
            flow: mix(a.flow, b.flow),
            settle: mix(a.settle, b.settle),
            morph: mix(a.morph, b.morph),
            palette: Palette { stops, background: mix_rgb(a.palette.background, b.palette.background) },
            grains: mix(a.grains as f32, b.grains as f32) as u32,
            grain_size: mix(a.grain_size, b.grain_size),
            glow: mix(a.glow, b.glow),
            trails: mix(a.trails, b.trails),
            brightness: mix(a.brightness, b.brightness),
            swirl: mix(a.swirl, b.swirl),
            jitter: mix(a.jitter, b.jitter),
            spin: mix(a.spin, b.spin),
            refresh: mix(a.refresh, b.refresh),
            idle: mix(a.idle, b.idle),
            color_shift: mix(a.color_shift, b.color_shift),
            edge: b.edge,
        }
    }
}
