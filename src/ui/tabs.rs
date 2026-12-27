//! The three pages of the settings panel.

use super::overlay::{Action, Tab, UiState, View};
use super::theme::{self, icon, icons, text, FAINT, RAISED, SOFT, TEXT};
use super::widgets::{elided, heading, palette_chip, percent, segments, swatch, toggle, Row, Slider};
use crate::audio::analysis::{bar_hz, bar_position, BARS, BASS_HIGH, BASS_LOW};
use crate::audio::capture::{plain_name, Source, State};
use crate::sim::look::{Edge, Look, Pattern, MAX_GRAINS, MIN_GRAINS, PALETTES};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui};

pub fn show(ui: &mut Ui, state: &mut UiState, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
    match state.tab {
        Tab::Sound => sound(ui, state, view, accent),
        Tab::Motion => motion(ui, state, view, accent),
        Tab::Look => look(ui, state, view, actions, accent),
        Tab::App => app(ui, view, actions, accent),
    }
}

/// A heading that opens and closes the rarely needed part of a page.
fn advanced(ui: &mut Ui, open: &mut bool, body: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    if response.clicked() {
        *open = !*open;
    }
    let color = if response.hovered() { TEXT } else { SOFT };
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Advanced", theme::strong(12.5), color);
    let arrow = if *open { icon::UP } else { icon::DOWN };
    ui.painter().text(rect.right_center() - vec2(6.0, 0.0), Align2::CENTER_CENTER, arrow, icons(10.0), color);
    response.on_hover_cursor(CursorIcon::PointingHand);
    if *open {
        body(ui);
    }
}

// --------------------------------------------------------------- sound

fn sound(ui: &mut Ui, state: &mut UiState, view: &mut View, accent: Color32) {
    let d = Look::default();
    source_picker(ui, state, view, accent);
    status_line(ui, view, accent);
    spectrum(ui, view, accent);

    Slider {
        label: "Bass focus",
        help: "At 100% only bass moves the sand. Lower it to let voices and melodies join in.",
        range: (0.0, 1.0),
        default: d.bass_focus,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut view.look.bass_focus, accent);
    Slider {
        label: "Punch",
        help: "How hard each kick throws the sand around.",
        range: (0.0, 2.5),
        default: d.punch,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut view.look.punch, accent);
    Slider {
        label: "Sensitivity",
        help: "Overall strength. Volume is evened out automatically, so this is only a matter of taste.",
        range: (0.2, 3.0),
        default: d.sensitivity,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut view.look.sensitivity, accent);
    Slider {
        label: "Sync delay",
        help: "Holds the picture back to match late sound. Bluetooth headphones usually need 100 to 250 ms, wired ones 0.",
        range: (0.0, 500.0),
        default: 0.0,
        curved: false,
        show: |v| format!("{v:.0} ms"),
    }
    .ui(ui, &mut view.settings.sync_ms, accent);
}

fn source_icon(s: &Source) -> &'static str {
    match s {
        Source::Auto | Source::Output(_) => icon::SPEAKER,
        Source::App(_) => icon::APP,
        Source::Input(_) => icon::MICROPHONE,
    }
}

fn source_name(s: &Source) -> String {
    match s {
        Source::Auto => "Auto: whatever is playing".into(),
        Source::App(exe) => crate::audio::capture::app_name(exe),
        Source::Output(d) | Source::Input(d) => {
            let name = plain_name(&d.name);
            // "Headphones (Brand)" needs its bracket, "Brand Model 3 (Driver Name)" does not.
            match name.split_once(" (") {
                Some((first, _)) if first.len() >= 12 => first.to_owned(),
                _ => name,
            }
        }
    }
}

fn source_picker(ui: &mut Ui, state: &mut UiState, view: &mut View, accent: Color32) {
    let (rect, button) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    if button.clicked() {
        state.sources_open = !state.sources_open;
    }
    let p = ui.painter();
    p.rect_filled(rect, 9.0, if button.hovered() { theme::HOVER } else { RAISED });
    p.text(rect.left_center() + vec2(18.0, 0.0), Align2::CENTER_CENTER, source_icon(&view.settings.source), icons(14.0), accent);
    elided(ui, pos2(rect.left() + 34.0, rect.center().y), rect.width() - 62.0, &source_name(&view.settings.source), TEXT);
    let arrow = if state.sources_open { icon::UP } else { icon::DOWN };
    ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::CENTER_CENTER, arrow, icons(10.0), SOFT);
    button.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Choose what the visual listens to");
    if !state.sources_open {
        return;
    }

    let mut chosen = None;
    let mut row = |ui: &mut Ui, source: Source, level: Option<f32>| {
        let here = match (&source, &view.settings.source) {
            (Source::App(a), Source::App(b)) => a.eq_ignore_ascii_case(b),
            (Source::Output(a), Source::Output(b)) | (Source::Input(a), Source::Input(b)) => a.id == b.id,
            (a, b) => a == b,
        };
        let name = source_name(&source);
        if (Row { icon: source_icon(&source), name: &name, chosen: here, level }).ui(ui, accent).clicked() {
            chosen = Some(source);
        }
    };
    // Loudness as it is heard: quiet sources should still show something.
    let level = |peak: f32| Some(if peak > 0.0 { (1.0 + peak.log10() / 3.0).clamp(0.0, 1.0) } else { 0.0 });
    ui.spacing_mut().item_spacing.y = 2.0;
    row(ui, Source::Auto, None);
    heading(ui, "Only one app");
    if view.lists.apps.is_empty() {
        ui.colored_label(FAINT, "No app has sound open right now");
    }
    for a in &view.lists.apps {
        row(ui, Source::App(a.exe.clone()), level(a.peak));
    }
    heading(ui, "One output");
    for d in &view.lists.outputs {
        row(ui, Source::Output(d.key.clone()), level(d.peak));
    }
    heading(ui, "Microphones");
    for d in &view.lists.inputs {
        row(ui, Source::Input(d.key.clone()), None);
    }
    ui.spacing_mut().item_spacing.y = 6.0;
    ui.add_space(4.0);
    if let Some(source) = chosen {
        view.settings.source = source;
        state.sources_open = false;
    }
}

/// What the listener is doing, in words. The flag marks a problem.
pub fn status_text(view: &View) -> (String, bool) {
    let what = plain_name(&view.status.what);
    match view.status.state {
        State::Starting => ("Starting…".into(), false),
        State::Hearing => (format!("Hearing {what}"), false),
        State::Silent if view.settings.source == Source::Auto => ("Nothing is playing".into(), false),
        State::Silent => (format!("{what} is quiet"), false),
        State::WaitingForApp => (format!("Waiting for {what} to play something"), true),
        State::Missing => (format!("{what} is not connected"), true),
        State::Deaf => (format!("{what} hides its sound from other programs. Use Auto, or pick your headphones."), true),
        State::Failed => (format!("Cannot open {what}, trying again"), true),
    }
}

fn status_line(ui: &mut Ui, view: &View, accent: Color32) {
    let (words, problem) = status_text(view);
    let color = if problem {
        theme::AMBER
    } else if view.status.state == State::Hearing {
        accent
    } else {
        FAINT
    };
    ui.horizontal_top(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 17.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.5, color);
        ui.add(egui::Label::new(egui::RichText::new(words).size(12.5).color(if problem { theme::AMBER } else { SOFT })).wrap());
    });
}

fn spectrum(ui: &mut Ui, view: &View, accent: Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 9.0, RAISED);
    let area = Rect::from_min_max(rect.min + vec2(8.0, 8.0), rect.max - vec2(8.0, 18.0));
    let x_of = |hz: f32| area.left() + area.width() * bar_position(hz);
    let zone = Rect::from_min_max(pos2(x_of(BASS_LOW) - 2.0, rect.top()), pos2(x_of(BASS_HIGH), rect.bottom()));
    p.rect_filled(zone, 9.0, accent.gamma_multiply(0.13));

    let step = area.width() / BARS as f32;
    for (i, v) in view.bars.iter().enumerate() {
        let hz = bar_hz(i as f32 + 0.5);
        let bass = (BASS_LOW..=BASS_HIGH).contains(&hz);
        let color = if bass { accent } else { FAINT };
        let h = (area.height() * v).max(1.5);
        let x = area.left() + step * i as f32;
        p.rect_filled(Rect::from_min_max(pos2(x, area.bottom() - h), pos2(x + step - 1.5, area.bottom())), 1.0, color);
    }
    if view.presence > 0.3 {
        let x = x_of(view.note_hz);
        p.line_segment([pos2(x, area.top()), pos2(x, area.bottom())], Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.7)));
    }
    let y = rect.bottom() - 9.0;
    p.text(pos2(zone.center().x, y), Align2::CENTER_CENTER, "bass", text(11.0), accent);
    p.text(pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, "highs", text(11.0), FAINT);
    response.on_hover_text("The marked zone drives the sand. The white line is the bass note that picks the pattern.");
}

// -------------------------------------------------------------- motion

fn motion(ui: &mut Ui, state: &mut UiState, view: &mut View, accent: Color32) {
    let d = Look::default();
    let look = &mut *view.look;
    heading(ui, "Pattern");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let width = (ui.available_width() - 18.0) / 4.0;
        for (i, pattern) in Pattern::ALL.into_iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(width, width * 0.78 + 20.0), Sense::click());
            let chosen = look.pattern == pattern;
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, pattern.name()));
            if response.clicked() {
                look.pattern = pattern;
            }
            let picture = Rect::from_min_size(rect.min, vec2(width, width * 0.78));
            let tint = if chosen { accent } else if response.hovered() { TEXT } else { SOFT };
            ui.painter().rect_filled(picture, 8.0, RAISED);
            if let Some(t) = state.thumbs.get(i) {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(t.id(), picture.shrink(4.0), uv, tint);
            }
            if chosen {
                ui.painter().rect_stroke(picture, 8.0, Stroke::new(1.5, accent), StrokeKind::Inside);
            }
            ui.painter().text(rect.center_bottom() - vec2(0.0, 8.0), Align2::CENTER_CENTER, pattern.name(), text(12.0), if chosen { TEXT } else { SOFT });
            response.on_hover_cursor(CursorIcon::PointingHand);
        }
    });
    ui.add_space(2.0);

    Slider {
        label: "Detail",
        help: "More rings and petals, or fewer big ones.",
        range: (0.4, 3.0),
        default: d.detail,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.detail, accent);
    Slider {
        label: "Flow",
        help: "Speed of everything. Lower is slow motion.",
        range: (0.1, 2.5),
        default: d.flow,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.flow, accent);
    Slider {
        label: "Settle",
        help: "Low: loose, silky sheets. High: crisp thin lines like real sand on a plate.",
        range: (0.0, 1.0),
        default: d.settle,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.settle, accent);
    Slider {
        label: "Morph speed",
        help: "How fast the shape follows a new bass note.",
        range: (0.0, 1.0),
        default: d.morph,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.morph, accent);

    advanced(ui, &mut state.motion_more, |ui| {
        Slider {
            label: "Swirl",
            help: "Lets sand stream along the lines instead of only falling onto them.",
            range: (-1.0, 1.0),
            default: d.swirl,
            curved: false,
            show: percent,
        }
        .ui(ui, &mut look.swirl, accent);
        Slider {
            label: "Scatter",
            help: "Random hopping of single grains. A little is dusty, a lot is fog.",
            range: (0.0, 1.0),
            default: d.jitter,
            curved: true,
            show: percent,
        }
        .ui(ui, &mut look.jitter, accent);
        Slider {
            label: "Rotation",
            help: "Slowly turns the whole pattern.",
            range: (-1.0, 1.0),
            default: d.spin,
            curved: false,
            show: percent,
        }
        .ui(ui, &mut look.spin, accent);
        Slider {
            label: "Fresh sand",
            help: "How often grains are dropped somewhere new, which fills empty areas.",
            range: (0.0, 1.0),
            default: d.refresh,
            curved: false,
            show: percent,
        }
        .ui(ui, &mut look.refresh, accent);
        Slider {
            label: "Idle motion",
            help: "How much the sand keeps drifting while nothing plays.",
            range: (0.0, 1.0),
            default: d.idle,
            curved: false,
            show: percent,
        }
        .ui(ui, &mut look.idle, accent);
        heading(ui, "Shape");
        segments(ui, &[(Edge::Screen, "Whole screen"), (Edge::Plate, "Plate")], &mut look.edge, accent);
    });
}

// ---------------------------------------------------------------- look

fn look(ui: &mut Ui, state: &mut UiState, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
    let d = Look::default();
    let look = &mut *view.look;
    heading(ui, "Colours");
    let width = (ui.available_width() - 4.0 * 5.0) / 5.0;
    ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
    for row in PALETTES.chunks(5) {
        ui.horizontal(|ui| {
            for (name, palette) in row {
                if palette_chip(ui, vec2(width, 28.0), name, palette, look.palette == *palette).clicked() {
                    look.palette = *palette;
                }
            }
        });
    }
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    ui.horizontal(|ui| {
        const NAMES: [&str; 4] = ["Sand at rest", "Slow sand", "Fast sand", "Fastest sand"];
        for (stop, name) in look.palette.stops.iter_mut().zip(NAMES) {
            swatch(ui, stop, name);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| swatch(ui, &mut look.palette.background, "Background"));
    });

    let mut millions = look.grains as f32;
    let grains = Slider {
        label: "Grains",
        help: "More grains look finer. With \"Hold frame rate\" on, fewer are drawn if your graphics card cannot keep up.",
        range: (MIN_GRAINS as f32, MAX_GRAINS as f32),
        default: d.grains as f32,
        curved: true,
        show: grain_text,
    };
    if grains.ui(ui, &mut millions, accent).changed() {
        look.grains = ((millions / 10_000.0).round() * 10_000.0) as u32;
    }
    Slider {
        label: "Grain size",
        help: "Below 1 is finer than a pixel. Big grains cost more speed.",
        range: (0.5, 5.0),
        default: d.grain_size,
        curved: true,
        show: |v| format!("{v:.1}"),
    }
    .ui(ui, &mut look.grain_size, accent);
    Slider { label: "Glow", help: "Light around dense sand.", range: (0.0, 1.0), default: d.glow, curved: false, show: percent }
        .ui(ui, &mut look.glow, accent);
    Slider {
        label: "Trails",
        help: "How long moving sand leaves a streak behind.",
        range: (0.0, 1.0),
        default: d.trails,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.trails, accent);
    Slider {
        label: "Brightness",
        help: "Brightness of the sand.",
        range: (0.2, 3.0),
        default: d.brightness,
        curved: false,
        show: percent,
    }
    .ui(ui, &mut look.brightness, accent);

    advanced(ui, &mut state.look_more, |ui| {
        Slider {
            label: "Colour shift",
            help: "How quickly moving sand reaches the fast colours.",
            range: (0.0, 1.0),
            default: d.color_shift,
            curved: false,
            show: percent,
        }
        .ui(ui, &mut look.color_shift, accent);
        toggle(
            ui,
            "Hold frame rate",
            "Draws fewer grains when needed so motion stays smooth.",
            &mut view.settings.auto_grains,
            accent,
        );
        ui.colored_label(
            FAINT,
            egui::RichText::new(format!("{} grains, {:.0} fps, {:.1} ms on the graphics card", grain_text(view.grains as f32), view.fps, view.gpu_ms)).size(12.0),
        );
        if ui.button("Bring back deleted built-in looks").clicked() {
            actions.push(Action::RestoreBuiltIn);
        }
    });
}

// ----------------------------------------------------------------- app

fn app(ui: &mut Ui, view: &mut View, actions: &mut Vec<Action>, accent: Color32) {
    let mut on = view.at_startup;
    let help = "Starts next to the clock when you sign in, without a window. A wallpaper that was on comes back.";
    if toggle(ui, "Open when Windows starts", help, &mut on, accent).changed() {
        actions.push(Action::Startup(on));
    }
    let help = "The minimise button hides the window next to the clock instead of on the taskbar.";
    toggle(ui, "Minimise to tray", help, &mut view.settings.minimise_to_tray, accent);
    let help = "While a game or video fills one screen, the wallpaper on the others stands still, so the game gets the whole graphics card.";
    toggle(ui, "Pause for full-screen apps", help, &mut view.settings.pause_for_apps, accent);
    let mut on = view.settings.performance;
    let help = "Nearly the same picture for much less work on the graphics card.";
    if toggle(ui, "Performance mode", help, &mut on, accent).changed() {
        actions.push(Action::Performance);
    }
    ui.add_space(4.0);
    let words = "Nothing is drawn while no one can see it: behind other windows, in the tray, with the screens off or the PC locked.";
    ui.colored_label(FAINT, egui::RichText::new(words).size(12.0));
}

fn grain_text(v: f32) -> String {
    if v >= 995_000.0 {
        format!("{:.1} M", v / 1e6)
    } else {
        format!("{:.0} k", v / 1e3)
    }
}
