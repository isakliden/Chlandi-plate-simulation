//! Loading and saving. Files are written next to the old one and swapped in,
//! so a crash or power cut cannot leave half a file.

use super::{builtin, import_old};
use crate::audio::capture::Source;
use crate::sim::look::Look;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub look: Look,
    #[serde(default)]
    pub built_in: bool,
    #[serde(default = "yes")]
    pub in_shuffle: bool,
}

fn yes() -> bool {
    true
}

/// Stands for one picture across all monitors.
pub const ALL_SCREENS: &str = "All screens";
/// Stands for the same picture on each monitor.
pub const EACH_SCREEN: &str = "Each screen";

/// Everything remembered between runs that is not part of a look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub source: Source,
    pub sync_ms: f32,
    pub auto_grains: bool,
    /// Fewer pictures per second and cheaper drawing.
    pub performance: bool,
    pub shuffle: bool,
    pub shuffle_minutes: f32,
    pub panel_open: bool,
    /// Which monitor the wallpaper goes on, by name, or
    /// [`ALL_SCREENS`] or [`EACH_SCREEN`].
    pub wallpaper_monitor: Option<String>,
    pub wallpaper: bool,
    /// The minimise button hides the window next to the clock.
    pub minimise_to_tray: bool,
    /// Nothing is drawn while another program fills a screen.
    pub pause_for_apps: bool,
    pub window_size: [u32; 2],
    pub window_at: Option<[i32; 2]>,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Full screen covers every monitor instead of one.
    pub fullscreen_all: bool,
    /// The look as it was when the app closed, and the preset it came from.
    pub look: Look,
    pub preset: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            source: Source::Auto,
            sync_ms: 0.0,
            auto_grains: true,
            performance: false,
            shuffle: false,
            shuffle_minutes: 3.0,
            panel_open: true,
            wallpaper_monitor: None,
            wallpaper: false,
            minimise_to_tray: true,
            pause_for_apps: false,
            window_size: [1600, 900],
            window_at: None,
            maximized: false,
            fullscreen: false,
            fullscreen_all: false,
            look: Look::default(),
            preset: "NLG 1M".into(),
        }
    }
}

pub struct Store {
    folder: PathBuf,
    pub presets: Vec<Preset>,
    /// Problems worth telling the user about.
    pub trouble: Option<String>,
}

impl Store {
    pub fn default_folder() -> PathBuf {
        std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from).join("Chladni")
    }

    pub fn open(folder: PathBuf) -> (Self, Settings) {
        let mut trouble = None;
        if let Err(e) = std::fs::create_dir_all(&folder) {
            trouble = Some(format!("Settings cannot be saved: {e}"));
        }
        let presets_file = folder.join("presets.json");
        let first_run = !presets_file.exists();
        let mut presets: Vec<Preset> = if first_run {
            let mut list = builtin::all();
            let old = import_old::default_file().and_then(|f| std::fs::read_to_string(f).ok());
            for p in import_old::read(&old.unwrap_or_default()) {
                // "NLG 1M" is already there as the built-in startup look.
                if !list.iter().any(|q| q.name == p.name) {
                    list.push(p);
                }
            }
            list
        } else {
            load(&presets_file).unwrap_or_else(|| {
                trouble = Some("The preset file was damaged. A copy was kept and the built-in looks restored.".into());
                builtin::all()
            })
        };
        if presets.is_empty() {
            presets = builtin::all();
        }
        for p in &mut presets {
            p.look = p.look.clone().sanitized();
        }
        let mut settings: Settings = load(&folder.join("settings.json")).unwrap_or_default();
        settings.look = settings.look.sanitized();
        settings.sync_ms = settings.sync_ms.clamp(0.0, 500.0);
        settings.shuffle_minutes = settings.shuffle_minutes.clamp(0.25, 30.0);

        let mut store = Self { folder, presets, trouble };
        if first_run {
            store.save_presets();
        }
        (store, settings)
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.presets.iter().position(|p| p.name == name)
    }

    pub fn save_presets(&mut self) {
        let result = save(&self.folder.join("presets.json"), &self.presets);
        self.report(result);
    }

    pub fn save_settings(&mut self, settings: &Settings) {
        let result = save(&self.folder.join("settings.json"), settings);
        self.report(result);
    }

    fn report(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.trouble = Some(format!("Could not save: {e}"));
        }
    }

    /// Saves a look under a name, replacing the user's own preset of that name.
    /// Built-in looks are never overwritten; the name gets a number instead.
    pub fn save_look(&mut self, name: &str, look: &Look) -> usize {
        let wanted = match name.trim() {
            "" => "My look",
            n => n,
        };
        let taken_by_builtin = |n: &str| self.presets.iter().any(|p| p.built_in && p.name.eq_ignore_ascii_case(n));
        let name = if taken_by_builtin(wanted) {
            (2..).map(|i| format!("{wanted} {i}")).find(|n| self.position(n).is_none()).unwrap_or_default()
        } else {
            wanted.to_owned()
        };
        let at = match self.position(&name) {
            Some(i) => {
                self.presets[i].look = look.clone();
                i
            }
            None => {
                self.presets.push(Preset { name, look: look.clone(), built_in: false, in_shuffle: true });
                self.presets.len() - 1
            }
        };
        self.save_presets();
        at
    }

    pub fn delete(&mut self, at: usize) {
        if self.presets.len() > 1 && at < self.presets.len() {
            self.presets.remove(at);
            self.save_presets();
        }
    }

    pub fn restore_builtin(&mut self) {
        for p in builtin::all() {
            if self.position(&p.name).is_none() {
                self.presets.push(p);
            }
        }
        self.save_presets();
    }
}

/// `None` if the file is missing or damaged. A damaged one is kept as `.bad`.
fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("[settings] {}: {e}", path.display());
            let _ = std::fs::copy(path, path.with_extension("json.bad"));
            None
        }
    }
}

fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, text).map_err(|e| e.to_string())?;
    std::fs::rename(&fresh, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("chladni-test-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            Self(p)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_comes_back_after_a_restart() {
        let f = Folder::new("restart");
        let (mut store, mut settings) = Store::open(f.0.clone());
        assert_eq!(settings.preset, "NLG 1M");
        settings.look.trails = 0.77;
        settings.source = Source::App("Spotify.exe".into());
        store.save_settings(&settings);
        let at = store.save_look("Mine", &settings.look);
        let count = store.presets.len();
        let (again, same) = Store::open(f.0.clone());
        assert_eq!(same, settings);
        assert_eq!(again.presets.len(), count);
        assert_eq!(again.presets[at].look.trails, 0.77);
    }

    #[test]
    fn built_in_looks_are_not_overwritten() {
        let f = Folder::new("builtin");
        let (mut store, _) = Store::open(f.0.clone());
        let look = Look { trails: 0.9, ..Look::default() };
        let at = store.save_look("NLG 1M", &look);
        assert_eq!(store.presets[at].name, "NLG 1M 2");
        assert_ne!(store.presets[store.position("NLG 1M").unwrap()].look, look);
    }

    #[test]
    fn damaged_files_are_kept_and_replaced() {
        let f = Folder::new("damaged");
        std::fs::create_dir_all(&f.0).unwrap();
        std::fs::write(f.0.join("presets.json"), "[{oops").unwrap();
        let (store, _) = Store::open(f.0.clone());
        assert!(store.presets.len() >= 6 && store.trouble.is_some());
        assert!(f.0.join("presets.json.bad").exists());
    }
}
