//! Reads presets of the first version of the visualizer. Never writes to them.
//!
//! The old numbers meant different things, so they are translated: trail and
//! friction were "per frame at 60 fps", volume settings are obsolete because
//! levels are automatic now, and m/n were only a snapshot of the moment.

use super::store::Preset;
use crate::sim::look::{Edge, Look, Palette, Pattern, Rgb, PALETTES};
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Deserialize)]
struct OldPreset {
    name: String,
    #[serde(default)]
    audio: OldAudio,
    #[serde(default)]
    physics: OldPhysics,
    #[serde(default)]
    visual: OldVisual,
}

#[derive(Deserialize)]
#[serde(default)]
struct OldAudio {
    tracking_mode: String,
}

#[derive(Deserialize)]
#[serde(default)]
struct OldPhysics {
    geometry: String,
    solver: String,
    friction: f32,
    brownian_jitter: f32,
    use_screen_borders: bool,
}

#[derive(Deserialize)]
#[serde(default)]
struct OldVisual {
    particle_count: u32,
    particle_size: f32,
    color_mode: String,
    trail_persistence: f32,
    custom_color_low: Rgb,
    custom_color_high: Rgb,
}

impl Default for OldAudio {
    fn default() -> Self {
        Self { tracking_mode: "TriBandSuperposition".into() }
    }
}

impl Default for OldPhysics {
    fn default() -> Self {
        Self {
            geometry: "Square".into(),
            solver: "ClassicSymmetric".into(),
            friction: 0.065,
            brownian_jitter: 0.0012,
            use_screen_borders: true,
        }
    }
}

impl Default for OldVisual {
    fn default() -> Self {
        Self {
            particle_count: 150_000,
            particle_size: 2.2,
            color_mode: "MetallicSand".into(),
            trail_persistence: 0.88,
            custom_color_low: [0.1, 0.4, 0.9],
            custom_color_high: [1.0, 0.7, 0.2],
        }
    }
}

pub fn default_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ChladniVisualizer").join("presets.json"))
}

pub fn read(json: &str) -> Vec<Preset> {
    let old: Vec<OldPreset> = serde_json::from_str(json).unwrap_or_default();
    let mut out: Vec<Preset> = Vec::new();
    for o in old {
        let look = translate(&o).sanitized();
        // Presets that differed only in obsolete values are the same look now.
        if !out.iter().any(|p| p.look == look) {
            out.push(Preset { name: o.name, look, built_in: false, in_shuffle: true });
        }
    }
    out
}

fn translate(o: &OldPreset) -> Look {
    let named = |name: &str| PALETTES.iter().find(|(n, _)| *n == name).map_or(PALETTES[0].1, |(_, p)| *p);
    let palette = match o.visual.color_mode.as_str() {
        "VelocityHeatmap" => named("Heat"),
        "MetallicSand" => named("Gold"),
        "CyberPhosphor" => named("Acid"),
        "CustomGradient" => {
            let (a, b) = (o.visual.custom_color_low, o.visual.custom_color_high);
            let at = |k: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k);
            Palette { stops: [at(0.0), at(0.33), at(0.67), at(1.0)], ..PALETTES[0].1 }
        }
        _ => named("Neon"),
    };
    let pattern = match (o.physics.geometry.as_str(), o.physics.solver.as_str()) {
        ("Circular", "BesselCircular") => Pattern::Drum,
        ("Circular", _) => Pattern::Petals,
        ("Hexagonal", _) => Pattern::Hex,
        _ => Pattern::Square,
    };
    let keep = o.visual.trail_persistence.clamp(0.05, 0.99);
    let fade_seconds = -1.0 / (60.0 * keep.ln());
    let slow_down = -(1.0 - o.physics.friction.clamp(0.005, 0.3)).ln() * 60.0;
    Look {
        bass_focus: match o.audio.tracking_mode.as_str() {
            "SubBassFocus" => 1.0,
            "TriBandSuperposition" => 0.85,
            _ => 0.6,
        },
        pattern,
        palette,
        settle: (slow_down / 1.1).ln() / 13.0f32.ln(),
        trails: (fade_seconds / 0.008).ln() / 190.0f32.ln(),
        jitter: o.physics.brownian_jitter / 0.005,
        grains: o.visual.particle_count,
        grain_size: o.visual.particle_size,
        edge: if o.physics.use_screen_borders { Edge::Screen } else { Edge::Plate },
        ..Look::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r#"[
      {"name":"HMP 1M","audio":{"tracking_mode":"TriBandSuperposition","input_gain":10.0},
       "physics":{"geometry":"Circular","solver":"ClassicSymmetric","m":2.7,"n":4.6,"friction":0.05,"brownian_jitter":0.0001,"use_screen_borders":true},
       "visual":{"particle_count":1000000,"particle_size":0.8,"color_mode":"VelocityHeatmap","trail_persistence":0.5}},
      {"name":"HMP 1M 2.0","audio":{"tracking_mode":"TriBandSuperposition","input_gain":10.0},
       "physics":{"geometry":"Circular","solver":"ClassicSymmetric","m":1.2,"n":2.4,"friction":0.05,"brownian_jitter":0.0001,"use_screen_borders":true},
       "visual":{"particle_count":1000000,"particle_size":0.8,"color_mode":"VelocityHeatmap","trail_persistence":0.5}},
      {"name":"Liquid","physics":{"geometry":"Circular","solver":"BesselCircular"},"visual":{"trail_persistence":0.82}}
    ]"#;

    #[test]
    fn old_presets_are_translated_and_deduplicated() {
        let got = read(OLD);
        assert_eq!(got.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["HMP 1M", "Liquid"]);
        let hmp = &got[0].look;
        assert_eq!((hmp.pattern, hmp.grains), (Pattern::Petals, 1_000_000));
        assert!((0.15..0.3).contains(&hmp.trails), "trails {}", hmp.trails);
        assert!((0.3..0.5).contains(&hmp.settle), "settle {}", hmp.settle);
        assert_eq!(got[1].look.pattern, Pattern::Drum);
    }

    #[test]
    fn damaged_file_gives_nothing() {
        assert!(read("{ not json").is_empty());
    }
}
