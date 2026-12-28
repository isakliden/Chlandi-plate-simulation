//! The bar at the bottom, the panel at the side and small messages. All of it
//! appears when the mouse moves and fades when it rests.

use super::theme::{self, icon, icons, strong, text, FAINT, HOVER, SOFT, TEXT};
use super::widgets::{card, elided, heading, segments, strip, toggle, IconButton, Slider};
use super::tabs;
use crate::audio::analysis::BARS;
use crate::audio::capture::{Lists, State, Status};
use crate::presets::store::{Preset, Settings, ALL_SCREENS, EACH_SCREEN};
use crate::sim::look::{Look, Pattern};
use egui::{pos2, vec2, Align2, Area, Color32, CursorIcon, Id, Margin, Order, Rect, Sense, Ui, WidgetInfo, Role};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Select(usize),
    Previous,
    Next,
    Shuffle,
    SaveAs(String),
    /// Put the look back to how its preset has it.
    Revert,
    Delete(usize),
    ShuffleTick(usize, bool),
    RestoreBuiltIn,
    Fullscreen,
    /// Full screen on one monitor, or across all of them.
    FullscreenOn { all: bool },
    Wallpaper,
    WallpaperOn(String),
    Record,
    Performance,
    /// Open together with Windows, or not.
    Startup(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Sound,
    Motion,
    Look,
    App,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Popup {
    Presets,
    Save,
    Shuffle,
    Wallpaper,
    Fullscreen,
}

/// What the controls show and may change this frame.
pub struct View<'a> {
    pub look: &'a mut Look,
    pub settings: &'a mut Settings,
    pub presets: &'a [Preset],
    pub current: Option<usize>,
    pub modified: bool,
    pub lists: &'a Lists,
    pub status: &'a Status,
    pub bars: &'a [f32; BARS],
    pub note_hz: f32,
    pub presence: f32,
    pub fullscreen: bool,
    pub wallpaper: bool,
    pub at_startup: bool,
    pub monitors: &'a [String],
    /// Where to put the controls when the window covers several monitors.
    pub screen: Option<Rect>,
    /// Seconds recorded so far.
    pub recording: Option<f32>,
    pub fps: f32,
    pub gpu_ms: f32,
    pub grains: u32,
}

pub struct UiState {
    pub tab: Tab,
    pub popup: Option<Popup>,
    pub sources_open: bool,
    pub motion_more: bool,
    pub look_more: bool,
    pub thumbs: Vec<egui::TextureHandle>,
    name: String,
    focus_name: bool,
    asked_delete: Option<usize>,
    moved: Instant,
    shown: f32,
    message: Option<(String, Instant)>,
    areas: Vec<Rect>,
    quiet_since: Instant,
}

/// Width of a settings page.
const PAGE: f32 = 292.0;
const LINGER: f32 = 2.2;
/// With the mouse resting on the controls they stay longer.
const LINGER_ON: f32 = 12.0;

impl UiState {
    pub fn new(ctx: &egui::Context) -> Self {
        theme::apply(ctx);
        Self {
            tab: Tab::Sound,
            popup: None,
            sources_open: false,
            motion_more: false,
            look_more: false,
            thumbs: Pattern::ALL.iter().map(|&p| thumbnail(ctx, p)).collect(),
            name: String::new(),
            focus_name: false,
            asked_delete: None,
            // A few seconds more at the start, to be seen.
            moved: Instant::now() + std::time::Duration::from_secs(4),
            shown: 1.0,
            message: None,
            areas: Vec::new(),
            quiet_since: Instant::now(),
        }
    }

    /// Call when the mouse moved or a control key was used.
    pub fn wake(&mut self) {
        self.moved = Instant::now();
    }

    pub fn say(&mut self, message: impl Into<String>) {
        self.message = Some((message.into(), Instant::now()));
    }

    pub fn hidden(&self) -> bool {
        self.shown <= 0.0
    }

    pub fn open_save(&mut self, name: &str) {
        self.name = name.to_owned();
        self.focus_name = true;
        self.popup = Some(Popup::Save);
        self.wake();
    }

    /// Something happened just now, so the controls should come up.
    pub fn awake(&self) -> bool {
        self.moved.elapsed().as_secs_f32() < LINGER
    }

    pub fn needs_drawing(&self) -> bool {
        !self.hidden() || self.message.is_some()
    }

    pub fn draw(&mut self, ui: &mut Ui, view: &mut View, dt: f32) -> Vec<Action> {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        let pointer = ctx.pointer_latest_pos();
        let over = pointer.is_some_and(|p| self.areas.iter().any(|r| r.expand(8.0).contains(p)));
        let busy = ctx.input(|i| i.pointer.any_down()) && over || ctx.any_popup_open() || ctx.egui_wants_keyboard_input();
        if busy {
            self.wake();
        }
        let linger = if over { LINGER_ON } else { LINGER };
        let wanted = self.moved.elapsed().as_secs_f32() < linger;
        let speed = if wanted { 7.0 } else { -2.5 };
        self.shown = (self.shown + speed * dt).clamp(0.0, 1.0);
        self.areas.clear();

        let accent = theme::accent(&view.look.palette);
        self.messages(&ctx, view);
        if self.hidden() {
            self.popup = None;
            self.asked_delete = None;
            return actions;
        }
        let alpha = self.shown * self.shown * (3.0 - 2.0 * self.shown);
        let screen = view.screen.unwrap_or(ctx.content_rect());
        self.bar(&ctx, screen, alpha, view, &mut actions, accent);
        if view.settings.panel_open {
            self.panel(&ctx, screen, alpha, view, &mut actions, accent);
        }
        if let Some(popup) = self.popup {
            self.popup(&ctx, screen, alpha, popup, view, &mut actions, accent);
        }
        actions
    }

    fn bar(&mut self, ctx: &egui::Context, screen: Rect, alpha: f32, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
        let inner = Area::new(Id::unique("bar"))
            .order(Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(screen.center().x, screen.bottom() - 20.0 + (1.0 - alpha) * 8.0))
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                card().inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if (IconButton { icon: icon::PREVIOUS, name: "Previous preset (Left arrow)", lit: None }).ui(ui).clicked() {
                            actions.push(Action::Previous);
                        }
                        // Small windows still have to fit every button.
                        let width = (screen.width() - 460.0).clamp(80.0, 170.0);
                        self.preset_name(ui, width, view, accent);
                        if (IconButton { icon: icon::NEXT, name: "Next preset (Right arrow)", lit: None }).ui(ui).clicked() {
                            actions.push(Action::Next);
                        }
                        divider(ui);
                        let lit = view.settings.shuffle.then_some(accent);
                        self.opener(ui, Popup::Shuffle, icon::SHUFFLE, "Auto-shuffle (S)", lit);
                        if view.modified
                            && (IconButton { icon: icon::UNDO, name: "Undo changes to this preset", lit: None }).ui(ui).clicked()
                        {
                            actions.push(Action::Revert);
                        }
                        let save = IconButton { icon: icon::SAVE, name: "Save as preset", lit: view.modified.then_some(accent) }.ui(ui);
                        if save.clicked() {
                            if self.popup == Some(Popup::Save) {
                                self.popup = None;
                            } else {
                                let name = view.current.map_or("My look", |i| view.presets[i].name.as_str());
                                self.open_save(name);
                            }
                        }
                        divider(ui);
                        match view.recording {
                            Some(t) => {
                                let stop = IconButton { icon: icon::STOP, name: "Stop recording (R)", lit: Some(theme::RED) }.ui(ui);
                                ui.colored_label(theme::RED, format!("{}:{:02}", t as u32 / 60, t as u32 % 60));
                                if stop.clicked() {
                                    actions.push(Action::Record);
                                }
                            }
                            None => {
                                if (IconButton { icon: icon::RECORD, name: "Record video (R)", lit: None }).ui(ui).clicked() {
                                    actions.push(Action::Record);
                                }
                            }
                        }
                        let lit = view.wallpaper.then_some(accent);
                        if view.monitors.len() > 1 {
                            self.opener(ui, Popup::Wallpaper, icon::WALLPAPER, "Desktop wallpaper (W)", lit);
                        } else if (IconButton { icon: icon::WALLPAPER, name: "Desktop wallpaper (W)", lit }).ui(ui).clicked() {
                            actions.push(Action::Wallpaper);
                        }
                        let (icon, name) = if view.fullscreen {
                            (icon::WINDOWED, "Leave full screen (F11)")
                        } else {
                            (icon::FULLSCREEN, "Full screen (F11)")
                        };
                        if view.monitors.len() > 1 && !view.fullscreen {
                            self.opener(ui, Popup::Fullscreen, icon, name, None);
                        } else if (IconButton { icon, name, lit: None }).ui(ui).clicked() {
                            actions.push(Action::Fullscreen);
                        }
                        let (name, lit) = if view.settings.performance {
                            ("Performance mode is on (P)", Some(accent))
                        } else {
                            ("Performance mode (P): much less work for the graphics card", None)
                        };
                        if (IconButton { icon: icon::BOLT, name, lit }).ui(ui).clicked() {
                            actions.push(Action::Performance);
                        }
                        let lit = view.settings.panel_open.then_some(TEXT);
                        if (IconButton { icon: icon::SETTINGS, name: "Settings (Tab)", lit }).ui(ui).clicked() {
                            view.settings.panel_open = !view.settings.panel_open;
                        }
                    });
                });
            });
        self.areas.push(inner.response.rect);
    }

    fn opener(&mut self, ui: &mut Ui, popup: Popup, icon: &str, name: &str, lit: Option<Color32>) {
        if (IconButton { icon, name, lit }).ui(ui).clicked() {
            self.popup = if self.popup == Some(popup) { None } else { Some(popup) };
        }
    }

    fn preset_name(&mut self, ui: &mut Ui, width: f32, view: &View, accent: Color32) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
        let name = view.current.map_or("Unsaved look", |i| view.presets[i].name.as_str());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if response.hovered() || self.popup == Some(Popup::Presets) {
            ui.painter().rect_filled(rect, 9.0, HOVER);
        }
        let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), strong(14.0), TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 34.0);
        let galley = ui.painter().layout_job(job);
        let size = galley.size();
        let at = rect.center() - size * 0.5;
        ui.painter().galley(at, galley, TEXT);
        if view.modified {
            ui.painter().circle_filled(pos2(at.x + size.x + 8.0, rect.center().y), 3.0, accent);
        }
        let hint = if view.modified { "Presets (changed since it was saved)" } else { "Presets" };
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
            self.popup = if self.popup == Some(Popup::Presets) { None } else { Some(Popup::Presets) };
        }
    }

    fn panel(&mut self, ctx: &egui::Context, screen: Rect, alpha: f32, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
        let height = screen.height() - 40.0 - if screen.width() < 1050.0 { 76.0 } else { 0.0 };
        let inner = Area::new(Id::unique("panel"))
            .order(Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(pos2(screen.right() - 20.0 + (1.0 - alpha) * 10.0, screen.top() + 20.0))
            .default_size(vec2(330.0, height))
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                // The scroll bar lives in the right margin.
                card().inner_margin(Margin { left: 14, right: 4, top: 14, bottom: 14 }).show(ui, |ui| {
                    ui.set_width(PAGE + 10.0);
                    // Otherwise it stays as high as the page shown before.
                    ui.set_max_height(height - 28.0);
                    let tabs = [(Tab::Sound, "Sound"), (Tab::Motion, "Motion"), (Tab::Look, "Look"), (Tab::App, "App")];
                    ui.scope(|ui| {
                        ui.set_max_width(PAGE);
                        segments(ui, &tabs, &mut self.tab, accent);
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().id_salt(self.tab as u8).max_height((height - 90.0).max(120.0)).auto_shrink([false, true]).show(ui, |ui| {
                        ui.set_max_width(PAGE);
                        tabs::show(ui, self, view, actions, accent);
                    });
                });
            });
        self.areas.push(inner.response.rect);
    }

    #[expect(clippy::too_many_arguments)]
    fn popup(&mut self, ctx: &egui::Context, screen: Rect, alpha: f32, popup: Popup, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
        let inner = Area::new(Id::unique(("popup", popup as u8)))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(screen.center().x, screen.bottom() - 82.0))
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                card().inner_margin(Margin::same(10)).show(ui, |ui| match popup {
                    Popup::Presets => self.preset_list(ui, screen, view, actions, accent),
                    Popup::Save => self.save_box(ui, view, actions, accent),
                    Popup::Shuffle => shuffle_box(ui, view, actions, accent),
                    Popup::Wallpaper => self.wallpaper_box(ui, view, actions, accent),
                    Popup::Fullscreen => self.fullscreen_box(ui, view, actions, accent),
                });
            });
        let rect = inner.response.rect;
        self.areas.push(rect);
        // A click anywhere else closes it. The bar handles its own buttons.
        let outside = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| self.areas.iter().all(|r| !r.contains(p)));
        if outside {
            self.popup = None;
        }
    }

    fn preset_list(&mut self, ui: &mut Ui, screen: Rect, view: &View, actions: &mut Vec<Action>, accent: Color32) {
        ui.set_width(320.0);
        ui.set_max_height(screen.height() - 140.0);
        egui::ScrollArea::vertical().max_height((screen.height() - 200.0).clamp(120.0, 460.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, preset) in view.presets.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(312.0, 38.0), Sense::click());
                let chosen = view.current == Some(i);
                response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, &preset.name));
                let inside = ui.rect_contains_pointer(rect);
                if chosen || inside {
                    ui.painter().rect_filled(rect, 8.0, if chosen { HOVER } else { theme::RAISED });
                }
                strip(ui, Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), vec2(28.0, 14.0)), &preset.look.palette, 4.0);
                elided(ui, pos2(rect.left() + 50.0, rect.center().y), 180.0, &preset.name, if chosen { accent } else { TEXT });

                if inside || self.asked_delete == Some(i) {
                    let bin = Rect::from_center_size(rect.right_center() - vec2(20.0, 0.0), vec2(28.0, 28.0));
                    let sure = self.asked_delete == Some(i);
                    let del = ui.interact(bin, ui.scope_id().with(("delete", i)), Sense::click());
                    let color = if sure || del.hovered() { theme::RED } else { FAINT };
                    if sure {
                        ui.painter().text(bin.left_center() - vec2(4.0, 0.0), Align2::RIGHT_CENTER, "Delete?", text(12.0), theme::RED);
                    }
                    ui.painter().text(bin.center(), Align2::CENTER_CENTER, icon::DELETE, icons(13.0), color);
                    let hint = if sure { "Click again to delete" } else { "Delete this preset" };
                    if del.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(hint).clicked() {
                        if sure {
                            actions.push(Action::Delete(i));
                            self.asked_delete = None;
                        } else {
                            self.asked_delete = Some(i);
                        }
                        continue;
                    }
                }
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.asked_delete = None;
                    actions.push(Action::Select(i));
                }
            }
        });
    }

    fn save_box(&mut self, ui: &mut Ui, view: &View, actions: &mut Vec<Action>, accent: Color32) {
        ui.set_width(300.0);
        heading(ui, "Save this look as");
        ui.horizontal(|ui| {
            let edit = ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(204.0).char_limit(40).margin(Margin::symmetric(8, 6)));
            if std::mem::take(&mut self.focus_name) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let button = egui::Button::new(egui::RichText::new("Save").font(strong(13.5)).color(theme::ink(accent))).fill(accent);
            if ui.add_sized([70.0, 30.0], button).clicked() || enter {
                actions.push(Action::SaveAs(self.name.clone()));
                self.popup = None;
            }
        });
        let wanted = self.name.trim();
        let note = match view.presets.iter().find(|p| p.name.eq_ignore_ascii_case(wanted)) {
            Some(p) if p.built_in => "Built-in looks stay as they are. Yours is saved with a number.",
            Some(_) => "This replaces your preset of that name.",
            None => "",
        };
        if !note.is_empty() {
            ui.colored_label(SOFT, egui::RichText::new(note).size(12.0));
        }
    }

    fn wallpaper_box(&mut self, ui: &mut Ui, view: &View, actions: &mut Vec<Action>, accent: Color32) {
        ui.set_width(280.0);
        heading(ui, "Show behind the desktop icons on");
        let monitors = view.monitors.iter().map(|m| (m.as_str(), m.as_str()));
        for (place, name) in monitors.chain([(EACH_SCREEN, "Same picture on every screen"), (ALL_SCREENS, "One picture across all screens")]) {
            let chosen = view.wallpaper && view.settings.wallpaper_monitor.as_deref() == Some(place);
            if (super::widgets::Row { icon: icon::WALLPAPER, name, chosen, level: None }).ui(ui, accent).clicked() {
                actions.push(if chosen { Action::Wallpaper } else { Action::WallpaperOn(place.to_owned()) });
                self.popup = None;
            }
        }
        if view.wallpaper && ui.button("Turn off").clicked() {
            actions.push(Action::Wallpaper);
            self.popup = None;
        }
    }

    fn fullscreen_box(&mut self, ui: &mut Ui, view: &View, actions: &mut Vec<Action>, accent: Color32) {
        ui.set_width(280.0);
        heading(ui, "Full screen on (F11 repeats your choice)");
        for (name, all) in [("This screen", false), (ALL_SCREENS, true)] {
            let chosen = view.settings.fullscreen_all == all;
            if (super::widgets::Row { icon: icon::FULLSCREEN, name, chosen, level: None }).ui(ui, accent).clicked() {
                actions.push(Action::FullscreenOn { all });
                self.popup = None;
            }
        }
    }

    /// Short notes at the top, and a hint when there is nothing to hear.
    fn messages(&mut self, ctx: &egui::Context, view: &View) {
        if view.status.state == State::Hearing || view.presence > 0.2 {
            self.quiet_since = Instant::now();
        }
        if self.message.as_ref().is_some_and(|(_, t)| t.elapsed().as_secs_f32() > 5.0) {
            self.message = None;
        }
        let (words, alpha) = match &self.message {
            Some((m, t)) => {
                let age = t.elapsed().as_secs_f32();
                (m.clone(), (age * 6.0).min((5.0 - age) * 2.0).clamp(0.0, 1.0))
            }
            None if self.quiet_since.elapsed().as_secs_f32() > 4.0 && !self.hidden() => {
                let (status, problem) = tabs::status_text(view);
                (if problem { status } else { "Nothing is playing. Start some music.".into() }, self.shown)
            }
            None => return,
        };
        let screen = view.screen.unwrap_or(ctx.content_rect());
        Area::new(Id::unique("message"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(pos2(screen.center().x, screen.top() + 22.0))
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                card().inner_margin(Margin::symmetric(16, 9)).show(ui, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(egui::RichText::new(words).font(text(13.5)));
                });
            });
    }
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(11.0, 36.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.shrink2(vec2(0.0, 9.0)).y_range(), egui::Stroke::new(1.0, theme::EDGE));
}

fn shuffle_box(ui: &mut Ui, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
    ui.set_width(280.0);
    ui.set_max_height(600.0);
    let mut on = view.settings.shuffle;
    if toggle(ui, "Auto-shuffle", "Changes the preset by itself, on a kick.", &mut on, accent).changed() {
        actions.push(Action::Shuffle);
    }
    Slider {
        label: "Change every",
        help: "Time on each preset.",
        range: (0.25, 30.0),
        default: 3.0,
        curved: true,
        show: |v| if v < 1.0 { format!("{:.0} s", v * 60.0) } else { format!("{v:.1} min") },
    }
    .ui(ui, &mut view.settings.shuffle_minutes, accent);
    heading(ui, "Include");
    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, preset) in view.presets.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(272.0, 28.0), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, preset.in_shuffle, &preset.name));
            if response.hovered() {
                ui.painter().rect_filled(rect, 7.0, theme::RAISED);
            }
            let tick = Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(16.0, 16.0));
            ui.painter().rect_filled(tick, 4.0, if preset.in_shuffle { accent } else { theme::TRACK });
            if preset.in_shuffle {
                ui.painter().text(tick.center(), Align2::CENTER_CENTER, icon::CHECK, icons(10.0), theme::ink(accent));
            }
            elided(ui, pos2(rect.left() + 32.0, rect.center().y), 230.0, &preset.name, if preset.in_shuffle { TEXT } else { SOFT });
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                actions.push(Action::ShuffleTick(i, !preset.in_shuffle));
            }
        }
    });
}

/// A small picture of where sand would settle for each pattern.
fn thumbnail(ctx: &egui::Context, pattern: Pattern) -> egui::TextureHandle {
    use std::f32::consts::PI;
    const W: usize = 112;
    const H: usize = 84;
    let height = |x: f32, y: f32| -> f32 {
        let (r, a) = (x.hypot(y), y.atan2(x));
        match pattern {
            Pattern::Petals => (1.9 * PI * r).cos() * (4.0 * a).cos(),
            Pattern::Drum => crate::render::scene::bessel(1, r * 12.5) * a.sin() * 1.9,
            Pattern::Square => ((3.0 * PI * x).cos() * (2.0 * PI * y).cos() - (2.0 * PI * x).cos() * (3.0 * PI * y).cos()) * 0.6,
            Pattern::Hex => (0..3).map(|i| (i as f32 * PI / 3.0).sin_cos()).map(|(s, c)| (8.5 * (x * c + y * s)).cos()).sum::<f32>() * 0.45 + 0.3,
        }
    };
    let pixels = (0..W * H)
        .map(|i| {
            let x = ((i % W) as f32 + 0.5) / H as f32 * 2.0 - W as f32 / H as f32;
            let y = ((i / W) as f32 + 0.5) / H as f32 * 2.0 - 1.0;
            let e = 0.01;
            let w = height(x, y);
            let slope = ((height(x + e, y) - w) / e).hypot((height(x, y + e) - w) / e);
            // Distance to the still line, so all lines get the same width.
            let d = w.abs() / slope.max(0.8);
            let fade = (1.25 - (x * 0.72).hypot(y)).clamp(0.0, 0.35) / 0.35;
            Color32::from_white_alpha(((1.0 - ((d - 0.018) / 0.03).clamp(0.0, 1.0)) * fade * 255.0) as u8)
        })
        .collect();
    let image = egui::ColorImage::new([W, H], pixels);
    ctx.load_texture(pattern.name(), image, egui::TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::capture::{State, Status};

    /// Draws a few frames, clicking each spot in turn, and returns what the
    /// controls asked for.
    fn click(monitors: &[&str], spots: &[(f32, f32)]) -> Vec<Action> {
        let ctx = egui::Context::default();
        let mut state = UiState::new(&ctx);
        let mut settings = Settings { panel_open: false, ..Settings::default() };
        let mut look = settings.look.clone();
        let monitors: Vec<String> = monitors.iter().map(|m| m.to_string()).collect();
        let (lists, status) = (Default::default(), Status { state: State::Silent, what: String::new() });
        let mut out = Vec::new();
        let mut frame = 0;
        let mut draw = |events: Vec<egui::Event>| {
            frame += 1;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1500.0, 840.0))),
                time: Some(frame as f64 / 60.0),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                let mut view = View {
                    look: &mut look,
                    settings: &mut settings,
                    presets: &[],
                    current: None,
                    modified: false,
                    lists: &lists,
                    status: &status,
                    bars: &[0.0; 64],
                    note_hz: 50.0,
                    presence: 1.0,
                    fullscreen: false,
                    wallpaper: false,
                    at_startup: false,
                    monitors: &monitors,
                    screen: None,
                    recording: None,
                    fps: 60.0,
                    gpu_ms: 1.0,
                    grains: 1,
                };
                out.extend(state.draw(ui, &mut view, 1.0 / 60.0));
            });
        };
        for &(x, y) in spots {
            let pos = pos2(x, y);
            let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            draw(vec![egui::Event::PointerMoved(pos)]);
            draw(vec![egui::Event::PointerMoved(pos)]);
            draw(vec![button(true)]);
            draw(vec![button(false)]);
            draw(vec![]);
        }
        out
    }

    const PERFORMANCE: (f32, f32) = (963.0, 795.0);
    const FULLSCREEN: (f32, f32) = (925.0, 795.0);
    const WALLPAPER: (f32, f32) = (887.0, 795.0);
    /// The last row of an open menu.
    const LAST: (f32, f32) = (750.0, 730.0);
    const LAST_BUT_ONE: (f32, f32) = (750.0, 698.0);

    #[test]
    fn performance_button() {
        assert!(matches!(click(&["Only"], &[PERFORMANCE])[..], [Action::Performance]));
    }

    #[test]
    fn startup_switch() {
        let (settings, app_page, switch) = ((1001.0, 795.0), (1428.0, 52.0), (1448.0, 94.0));
        assert!(matches!(click(&["Only"], &[settings, app_page, switch])[..], [Action::Startup(true)]));
    }

    #[test]
    fn menus_offer_all_screens() {
        let two = ["Left", "Right"];
        assert!(matches!(click(&two, &[FULLSCREEN, LAST])[..], [Action::FullscreenOn { all: true }]));
        assert!(matches!(&click(&two, &[WALLPAPER, LAST])[..], [Action::WallpaperOn(name)] if name == ALL_SCREENS));
        assert!(matches!(&click(&two, &[WALLPAPER, LAST_BUT_ONE])[..], [Action::WallpaperOn(name)] if name == EACH_SCREEN));
        // With one monitor there is nothing to choose.
        assert!(matches!(click(&["Only"], &[FULLSCREEN])[..], [Action::Fullscreen]));
        assert!(matches!(click(&["Only"], &[WALLPAPER])[..], [Action::Wallpaper]));
    }
}
