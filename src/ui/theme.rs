//! Colours, fonts and icons. Fonts come from Windows, nothing is shipped.

use crate::sim::look::{Palette, Rgb};
use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub const PANEL: Color32 = Color32::from_rgba_premultiplied(13, 13, 17, 238);
pub const EDGE: Color32 = Color32::from_rgba_premultiplied(24, 24, 26, 26);
pub const RAISED: Color32 = Color32::from_rgba_premultiplied(17, 17, 18, 18);
pub const HOVER: Color32 = Color32::from_rgba_premultiplied(32, 32, 34, 34);
pub const TRACK: Color32 = Color32::from_rgba_premultiplied(36, 36, 38, 38);
pub const TEXT: Color32 = Color32::from_rgb(236, 237, 240);
pub const SOFT: Color32 = Color32::from_rgb(160, 163, 172);
pub const FAINT: Color32 = Color32::from_rgb(112, 115, 125);
pub const RED: Color32 = Color32::from_rgb(255, 82, 82);
pub const AMBER: Color32 = Color32::from_rgb(255, 190, 92);

pub const RADIUS: u8 = 14;

/// Symbols from "Segoe Fluent Icons".
pub mod icon {
    pub const PREVIOUS: &str = "\u{E76B}";
    pub const NEXT: &str = "\u{E76C}";
    pub const SHUFFLE: &str = "\u{E8B1}";
    pub const SAVE: &str = "\u{E74E}";
    pub const RECORD: &str = "\u{E7C8}";
    pub const STOP: &str = "\u{E71A}";
    pub const WALLPAPER: &str = "\u{E7F4}";
    pub const FULLSCREEN: &str = "\u{E740}";
    pub const WINDOWED: &str = "\u{E73F}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const DELETE: &str = "\u{E74D}";
    pub const CHECK: &str = "\u{E73E}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const SPEAKER: &str = "\u{E767}";
    pub const APP: &str = "\u{ECAA}";
    pub const MICROPHONE: &str = "\u{E720}";
    pub const BOLT: &str = "\u{E945}";
    pub const UNDO: &str = "\u{E7A7}";
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn apply(ctx: &egui::Context) {
    let windows = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from);
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut add = |files: &[&str], key: &str| {
        let data = files.iter().find_map(|f| std::fs::read(windows.join("Fonts").join(f)).ok());
        let mut list = Vec::new();
        if let Some(data) = data {
            fonts.font_data.insert(key.to_owned(), Arc::new(FontData::from_owned(data)));
            list.push(key.to_owned());
        }
        list.extend(fallback.iter().cloned());
        list
    };
    let body = add(&["segoeui.ttf", "SegUIVar.ttf"], "body");
    let strong = add(&["seguisb.ttf", "segoeuib.ttf"], "strong");
    let icons = add(&["SegoeIcons.ttf", "segmdl2.ttf"], "icons");
    fonts.families.insert(FontFamily::Proportional, body);
    fonts.families.insert(FontFamily::Name("strong".into()), strong);
    fonts.families.insert(FontFamily::Name("icons".into()), icons);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, text(13.5));
        s.text_styles.insert(TextStyle::Button, text(13.5));
        s.text_styles.insert(TextStyle::Small, text(12.0));
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.45;
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.animation_time = 0.12;
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXT);
        v.window_fill = Color32::from_rgb(20, 20, 25);
        v.panel_fill = Color32::TRANSPARENT;
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.window_corner_radius = 10.into();
        v.menu_corner_radius = 10.into();
        v.popup_shadow = egui::epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(120) };
        v.extreme_bg_color = Color32::from_rgb(8, 8, 11);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = 7.into();
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.active.weak_bg_fill = HOVER;
    });
}

pub fn color(c: Rgb) -> Color32 {
    let v = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    Color32::from_rgb(v(c[0]), v(c[1]), v(c[2]))
}

/// The controls take their highlight colour from the sand, lifted so it stays
/// readable on the dark panel.
pub fn accent(p: &Palette) -> Color32 {
    let c = p.stops[2];
    let bright = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let lift = ((0.5 - bright) / (1.0 - bright).max(0.01)).max(0.0);
    color(c.map(|v| v + (1.0 - v) * lift))
}

/// Black or white, whichever reads better on `on`.
pub fn ink(on: Color32) -> Color32 {
    let l = 0.3 * on.r() as f32 + 0.59 * on.g() as f32 + 0.11 * on.b() as f32;
    if l > 130.0 { Color32::from_rgb(14, 14, 18) } else { Color32::WHITE }
}
