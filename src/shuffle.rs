//! Moves on to another preset every few minutes, landing on a kick.

use crate::presets::store::Preset;

/// How long to wait for a kick before changing anyway.
const PATIENCE: f32 = 6.0;

pub struct Shuffle {
    waited: f32,
    seed: u32,
}

impl Default for Shuffle {
    fn default() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos());
        Self { waited: 0.0, seed: now | 1 }
    }
}

impl Shuffle {
    /// Starts the wait again, e.g. after a preset was picked by hand.
    pub fn restart(&mut self) {
        self.waited = 0.0;
    }

    pub fn advance(&mut self, dt: f32, minutes: f32, kick: bool) -> bool {
        self.waited += dt;
        let due = minutes * 60.0;
        let change = self.waited >= due && (kick || self.waited >= due + PATIENCE);
        if change {
            self.waited = 0.0;
        }
        change
    }

    /// A random ticked preset that is not the current one.
    pub fn pick(&mut self, presets: &[Preset], current: Option<usize>) -> Option<usize> {
        let choices: Vec<usize> = (0..presets.len()).filter(|&i| presets[i].in_shuffle && Some(i) != current).collect();
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        choices.get(self.seed as usize % choices.len().max(1)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::look::Look;

    #[test]
    fn waits_for_a_kick_but_not_forever() {
        let mut s = Shuffle::default();
        assert!(!s.advance(59.0, 1.0, true));
        assert!(!s.advance(1.5, 1.0, false));
        assert!(s.advance(0.1, 1.0, true));
        assert!(!s.advance(60.0, 1.0, false));
        assert!(s.advance(PATIENCE, 1.0, false));
    }

    #[test]
    fn picks_only_ticked_presets_and_never_the_same() {
        let preset = |n: &str, on| Preset { name: n.into(), look: Look::default(), built_in: false, in_shuffle: on };
        let list = [preset("a", true), preset("b", false), preset("c", true)];
        let mut s = Shuffle::default();
        assert!((0..50).all(|_| s.pick(&list, Some(0)) == Some(2)));
        assert_eq!(s.pick(&list[..2], Some(0)), None);
    }
}
