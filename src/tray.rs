//! The icon next to the clock, there while the wallpaper is on.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Open,
    Next,
    Shuffle,
    StopWallpaper,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    shuffle: CheckMenuItem,
}

impl Tray {
    /// `send` is called from Windows' message handling on the main thread.
    pub fn new(shuffling: bool, send: impl Fn(Command) + Send + Sync + Clone + 'static) -> Result<Self, String> {
        let item = |id: &str, text: &str| MenuItem::with_id(id, text, true, None);
        let shuffle = CheckMenuItem::with_id("shuffle", "Auto-shuffle", true, shuffling, None);
        let menu = Menu::with_items(&[
            &item("open", "Open Chladni"),
            &item("next", "Next preset"),
            &shuffle,
            &PredefinedMenuItem::separator(),
            &item("stop", "Turn off wallpaper"),
            &item("quit", "Quit"),
        ])
        .map_err(|e| e.to_string())?;
        let on_menu = send.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let command = match e.id.0.as_str() {
                "open" => Command::Open,
                "next" => Command::Next,
                "shuffle" => Command::Shuffle,
                "stop" => Command::StopWallpaper,
                _ => Command::Quit,
            };
            on_menu(command);
        })));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                send(Command::Open);
            }
        }));
        const SIZE: u32 = 32;
        let icon = Icon::from_rgba(picture(SIZE), SIZE, SIZE).map_err(|e| e.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Chladni wallpaper")
            .with_icon(icon)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { _icon: icon, shuffle })
    }

    pub fn show_shuffle(&self, on: bool) {
        self.shuffle.set_checked(on);
    }
}

/// The app icon: six petals of sand on a round plate.
pub fn picture(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    const SUB: u32 = 4;
    for i in 0..size * size {
        let mut sum = [0.0f32; 4];
        for s in 0..SUB * SUB {
            let x = (i % size) as f32 + ((s % SUB) as f32 + 0.5) / SUB as f32;
            let y = (i / size) as f32 + ((s / SUB) as f32 + 0.5) / SUB as f32;
            let (x, y) = (x / size as f32 * 2.0 - 1.0, y / size as f32 * 2.0 - 1.0);
            let (r, a) = (x.hypot(y), y.atan2(x));
            if r > 0.98 {
                continue;
            }
            let petal = 0.52 + 0.27 * (6.0 * a).cos();
            let line = (1.0 - (r - petal).abs() / 0.13).max(0.0) + (1.0 - (r - 0.12).abs() / 0.1).max(0.0);
            let line = (line * 1.7).min(1.0);
            let k = (r / 0.8).min(1.0);
            let sand = [0.10 + 0.90 * k, 0.85 - 0.70 * k, 1.0 - 0.3 * k];
            for c in 0..3 {
                sum[c] += 0.05 + (sand[c] - 0.05) * line;
            }
            sum[3] += 1.0;
        }
        let n = sum[3].max(1.0);
        for c in &sum[..3] {
            out.push((c / n * 255.0) as u8);
        }
        out.push((sum[3] / (SUB * SUB) as f32 * 255.0) as u8);
    }
    out
}
