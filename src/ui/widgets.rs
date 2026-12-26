//! The few controls the panel is made of.

use super::theme::{self, icons, strong, text, EDGE, FAINT, HOVER, PANEL, RADIUS, RAISED, SOFT, TEXT, TRACK};
use crate::sim::look::{Palette, Rgb};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Frame, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, Role};

pub fn card() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, EDGE))
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(14))
        .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(110) })
}

/// Settings of one slider. Double-click puts it back to `default`.
pub struct Slider<'a> {
    pub label: &'a str,
    pub help: &'a str,
    pub range: (f32, f32),
    pub default: f32,
    /// Small values get more room when set.
    pub curved: bool,
    pub show: fn(f32) -> String,
}

pub fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

impl Slider<'_> {
    pub fn ui(self, ui: &mut Ui, value: &mut f32, accent: Color32) -> Response {
        let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click_and_drag());
        let (lo, hi) = self.range;
        let curve = if self.curved { 2.5 } else { 1.0 };
        let to_pos = |v: f32| ((v - lo) / (hi - lo)).clamp(0.0, 1.0).powf(1.0 / curve);
        let to_value = |p: f32| lo + (hi - lo) * p.clamp(0.0, 1.0).powf(curve);

        let track = Rect::from_min_max(pos2(rect.left() + 1.0, rect.bottom() - 13.0), pos2(rect.right() - 1.0, rect.bottom() - 9.0));
        let before = *value;
        if response.double_clicked() {
            *value = self.default;
        } else if response.dragged() || response.clicked() {
            if let Some(p) = response.interact_pointer_pos() {
                let mut at = (p.x - track.left()) / track.width();
                // Catches on the default, so it is easy to return to.
                if (at - to_pos(self.default)).abs() < 0.012 {
                    at = to_pos(self.default);
                }
                *value = to_value(at);
            }
        }
        if *value != before {
            response.mark_changed();
        }
        response.widget_info(|| WidgetInfo::slider(true, *value as f64, self.label));

        let near = ui.ctx().animate_bool_with_time(response.id, response.hovered() || response.dragged(), 0.1);
        let p = ui.painter();
        p.text(rect.left_top() + vec2(0.0, 2.0), Align2::LEFT_TOP, self.label, text(13.5), TEXT);
        let changed = (*value - self.default).abs() > (hi - lo) * 0.004;
        p.text(rect.right_top() + vec2(0.0, 2.0), Align2::RIGHT_TOP, (self.show)(*value), text(12.5), if changed { TEXT } else { FAINT });
        p.rect_filled(track, 2.0, TRACK);
        let x = track.left() + track.width() * to_pos(*value);
        p.rect_filled(Rect::from_min_max(track.min, pos2(x, track.bottom())), 2.0, accent);
        let home = track.left() + track.width() * to_pos(self.default);
        if changed {
            p.circle_filled(pos2(home, track.center().y), 1.6, SOFT);
        }
        p.circle_filled(pos2(x, track.center().y), 5.5 + near * 1.5, Color32::WHITE);
        response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(self.help)
    }
}

pub fn heading(ui: &mut Ui, label: &str) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, strong(12.5), SOFT);
}

pub fn toggle(ui: &mut Ui, label: &str, help: &str, on: &mut bool, accent: Color32) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *on, label));
    let k = ui.ctx().animate_bool_with_time(response.id, *on, 0.12);
    let p = ui.painter();
    p.text(rect.left_center(), Align2::LEFT_CENTER, label, text(13.5), TEXT);
    let track = Rect::from_center_size(rect.right_center() - vec2(17.0, 0.0), vec2(34.0, 18.0));
    p.rect_filled(track, 9.0, TRACK.lerp_to_gamma(accent, k));
    p.circle_filled(pos2(egui::lerp(track.left() + 9.0..=track.right() - 9.0, k), track.center().y), 6.5, Color32::WHITE);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(help)
}

/// One of several choices side by side. Returns true if it changed.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, choices: &[(T, &str)], current: &mut T, accent: Color32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().rect_filled(rect, 9.0, RAISED);
    let width = rect.width() / choices.len() as f32;
    let mut changed = false;
    for (i, (value, label)) in choices.iter().enumerate() {
        let cell = Rect::from_min_size(rect.min + vec2(width * i as f32, 0.0), vec2(width, rect.height()));
        let response = ui.interact(cell, ui.scope_id().with(("segment", *label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let chosen = *current == *value;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, *label));
        if response.clicked() && !chosen {
            *current = *value;
            changed = true;
        }
        let ink = if chosen {
            ui.painter().rect_filled(cell.shrink(3.0), 7.0, accent);
            theme::ink(accent)
        } else if response.hovered() {
            TEXT
        } else {
            SOFT
        };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, if chosen { strong(13.0) } else { text(13.0) }, ink);
    }
    changed
}

pub struct IconButton<'a> {
    pub icon: &'a str,
    pub name: &'a str,
    pub lit: Option<Color32>,
}

impl IconButton<'_> {
    pub fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.name));
        if response.hovered() {
            ui.painter().rect_filled(rect, 9.0, HOVER);
        }
        let color = self.lit.unwrap_or(if response.hovered() { TEXT } else { SOFT });
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, self.icon, icons(16.0), color);
        response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(self.name)
    }
}

/// A full-width line in a list: icon, name, something on the right.
pub struct Row<'a> {
    pub icon: &'a str,
    pub name: &'a str,
    pub chosen: bool,
    /// Live level from 0 to 1, drawn as a small meter.
    pub level: Option<f32>,
}

impl Row<'_> {
    pub fn ui(self, ui: &mut Ui, accent: Color32) -> Response {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, self.chosen, self.name));
        if self.chosen || response.hovered() {
            ui.painter().rect_filled(rect, 7.0, if self.chosen { HOVER } else { RAISED });
        }
        let color = if self.chosen { accent } else { SOFT };
        ui.painter().text(rect.left_center() + vec2(16.0, 0.0), Align2::CENTER_CENTER, self.icon, icons(13.0), color);
        let room = rect.width() - 34.0 - if self.level.is_some() { 48.0 } else { 8.0 };
        elided(ui, pos2(rect.left() + 32.0, rect.center().y), room, self.name, TEXT);
        if let Some(level) = self.level {
            let bar = Rect::from_center_size(rect.right_center() - vec2(22.0, 0.0), vec2(28.0, 3.0));
            ui.painter().rect_filled(bar, 1.5, TRACK);
            let full = Rect::from_min_size(bar.min, vec2(bar.width() * level.clamp(0.0, 1.0), bar.height()));
            ui.painter().rect_filled(full, 1.5, accent);
        }
        response.on_hover_cursor(CursorIcon::PointingHand)
    }
}

/// Text cut off with "…" when it does not fit.
pub fn elided(ui: &Ui, left_center: egui::Pos2, width: f32, what: &str, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(what.to_owned(), text(13.5), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(left_center - vec2(0.0, galley.size().y * 0.5), galley, color);
}

/// The colours of a palette as a smooth strip.
pub fn strip(ui: &Ui, rect: Rect, palette: &Palette, radius: f32) {
    let stops = palette.stops.map(theme::color);
    let mut mesh = egui::Mesh::default();
    for (i, c) in stops.iter().enumerate() {
        let x = egui::lerp(rect.left() + radius..=rect.right() - radius, i as f32 / 3.0);
        mesh.colored_vertex(pos2(x, rect.top()), *c);
        mesh.colored_vertex(pos2(x, rect.bottom()), *c);
        if i > 0 {
            let k = i as u32 * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    let p = ui.painter();
    let r = radius.min(rect.height() / 2.0);
    for (x, c) in [(rect.left(), stops[0]), (rect.right() - radius * 2.0, stops[3])] {
        p.rect_filled(Rect::from_min_size(pos2(x, rect.top()), vec2(radius * 2.0, rect.height())), r, c);
    }
    p.add(mesh);
}

pub fn palette_chip(ui: &mut Ui, size: egui::Vec2, name: &str, palette: &Palette, chosen: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name));
    strip(ui, rect.shrink(3.0), palette, 5.0);
    if chosen || response.hovered() {
        let stroke = Stroke::new(1.5, if chosen { Color32::WHITE } else { SOFT });
        ui.painter().rect_stroke(rect, 8.0, stroke, StrokeKind::Inside);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name)
}

pub fn swatch(ui: &mut Ui, color: &mut Rgb, help: &str) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size = vec2(40.0, 24.0);
        let mut bytes = color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let response = ui.color_edit_button_srgb(&mut bytes);
        if response.changed() {
            *color = bytes.map(|v| v as f32 / 255.0);
        }
        response
    })
    .inner
    .on_hover_text(help)
}
