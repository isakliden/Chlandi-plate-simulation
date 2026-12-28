//! The looks that ship with the app.

use super::store::Preset;
use crate::sim::look::{Edge, Look, Palette, Pattern, PALETTES};

fn palette(name: &str) -> Palette {
    PALETTES.iter().find(|(n, _)| *n == name).map_or(PALETTES[0].1, |(_, p)| *p)
}

pub fn all() -> Vec<Preset> {
    let base = Look::default;
    [
        ("NLG 1M", base()),
        ("Ember Silk", Look { palette: palette("Ember"), trails: 0.36, settle: 0.32, swirl: 0.5, glow: 0.42, ..base() }),
        (
            "Brass Plate",
            Look {
                pattern: Pattern::Square,
                palette: palette("Gold"),
                edge: Edge::Plate,
                settle: 0.72,
                trails: 0.34,
                punch: 1.3,
                swirl: 0.1,
                spin: 0.0,
                glow: 0.22,
                grains: 700_000,
                ..base()
            },
        ),
        (
            "Deep Drum",
            Look { pattern: Pattern::Drum, palette: palette("Ice"), settle: 0.5, trails: 0.42, detail: 1.15, morph: 0.35, ..base() },
        ),
        (
            "Honeycomb",
            Look { pattern: Pattern::Hex, palette: palette("Aurora"), settle: 0.45, trails: 0.36, detail: 1.1, ..base() },
        ),
        (
            "Slow Sunset",
            Look {
                pattern: Pattern::Drum,
                palette: palette("Sunset"),
                flow: 0.5,
                trails: 0.62,
                morph: 0.12,
                punch: 0.7,
                settle: 0.3,
                glow: 0.5,
                spin: 0.25,
                ..base()
            },
        ),
        (
            "Acid Grid",
            Look { pattern: Pattern::Square, palette: palette("Acid"), detail: 1.3, settle: 0.55, trails: 0.22, punch: 1.4, ..base() },
        ),
        ("Ink", Look { palette: palette("Mono"), settle: 0.62, trails: 0.45, detail: 1.2, glow: 0.18, swirl: 0.2, ..base() }),
    ]
    .into_iter()
    .map(|(name, look)| Preset { name: name.to_owned(), look, built_in: true, in_shuffle: true })
    .collect()
}
