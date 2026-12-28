//! The program itself: windows, keys, the frame loop and what is remembered.

use crate::audio::capture::Listener;
use crate::presets::store::{Settings, Store, ALL_SCREENS, EACH_SCREEN};
use crate::render::{gpu::Gpu, paint::Painter, scene::Output, scene::Scene};
use crate::shuffle::Shuffle;
use crate::sim::{look::Look, look::MIN_GRAINS, motion::Motion};
use crate::tray::{self, Tray};
use crate::ui::overlay::{Action, UiState, View};
use crate::record::{self, Recorder};
use crate::{sight, startup, wallpaper};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, MSG,
};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::monitor::MonitorHandle;
use winit::platform::windows::{EventLoopBuilderExtWindows, WindowAttributesExtWindows};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Fullscreen, Icon, Window, WindowId, WindowLevel};

/// How long a change of preset takes, by hand and by shuffle.
const FADE_BY_HAND: f32 = 0.7;
const FADE_BY_SHUFFLE: f32 = 2.5;

/// With `hidden` only the icon next to the clock shows, and the wallpaper.
pub fn run(folder: PathBuf, hidden: bool, stats: bool, never_pause: bool) -> Result<(), String> {
    let mut builder = EventLoop::<tray::Command>::with_user_event();
    let proxy = Arc::new(OnceLock::<EventLoopProxy<tray::Command>>::new());
    let (wake, for_hook) = (wake_message(), Arc::clone(&proxy));
    builder.with_msg_hook(move |msg| {
        // SAFETY: winit passes a pointer to the MSG it just received.
        let ours = unsafe { (*(msg as *const MSG)).message == wake };
        if let (true, Some(p)) = (ours, for_hook.get()) {
            let _ = p.send_event(tray::Command::Open);
        }
        ours
    });
    let events = builder.build().map_err(|e| e.to_string())?;
    let _ = proxy.set(events.create_proxy());
    let mut app = App::new(folder, events.create_proxy());
    (app.hidden, app.stats, app.never_pause) = (hidden, stats, never_pause);
    sight::watch_screens();
    events.run_app(&mut app).map_err(|e| e.to_string())?;
    app.save_now();
    app.failed.map_or(Ok(()), Err)
}

fn wake_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("ChladniShowWindow")) }
}

/// Whether the program runs already. With `wake` that one is brought up; it
/// may be hidden next to the clock.
pub fn already_running(wake: bool) -> bool {
    unsafe {
        // Never closed on purpose: Windows frees it when the program ends.
        let Ok(_) = CreateMutexW(None, false, w!("Local\\ChladniVisualizerRunning")) else { return false };
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if !wake {
            return true;
        }
        let Ok(other) = FindWindowW(None, w!("Chladni")) else { return false };
        // Windows lets only the program in front hand over the focus.
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        PostMessageW(Some(other), wake_message(), WPARAM(0), LPARAM(0)).is_ok()
    }
}

/// A window the picture is shown in.
struct Pane {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Pane {
    fn new(gpu: &Gpu, window: Arc<Window>) -> Result<Self, String> {
        let surface = gpu.instance.create_surface(Arc::clone(&window)).map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("This graphics card cannot draw to the window")?;
        // The shader already produces display colours.
        config.format = config.format.remove_srgb_suffix();
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);
        Ok(Self { window, surface, config })
    }

    fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    fn resize(&mut self, gpu: &Gpu, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 && [size.width, size.height] != self.size() {
            (self.config.width, self.config.height) = (size.width, size.height);
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    /// Only one window may wait for its monitor, or the two would slow each
    /// other down.
    fn wait_for_monitor(&mut self, gpu: &Gpu, wait: bool) {
        let mode = if wait { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    fn next(&mut self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture as T;
        match self.surface.get_current_texture() {
            T::Success(t) => Some(t),
            T::Suboptimal(t) => {
                drop(t);
                self.surface.configure(&gpu.device, &self.config);
                None
            }
            T::Lost => {
                if let Ok(surface) = gpu.instance.create_surface(Arc::clone(&self.window)) {
                    self.surface = surface;
                    self.surface.configure(&gpu.device, &self.config);
                }
                None
            }
            T::Outdated | T::Validation => {
                self.surface.configure(&gpu.device, &self.config);
                None
            }
            T::Timeout | T::Occluded => None,
        }
    }

    fn handle(&self) -> isize {
        match self.window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        }
    }
}

struct Controls {
    ctx: egui::Context,
    input: egui_winit::State,
    painter: Painter,
    state: UiState,
}

/// One window of the wallpaper.
struct Sheet {
    pane: Pane,
    area: [i32; 4],
    hz: f32,
    unseen: bool,
    /// Seconds since it last got a picture.
    waited: f32,
}

struct Backdrop {
    /// A monitor's name, [`ALL_SCREENS`] or [`EACH_SCREEN`].
    place: String,
    sheets: Vec<Sheet>,
}

/// Everything tied to the graphics card. Rebuilt if the driver resets.
struct Graphics {
    wallpaper: Option<Backdrop>,
    main: Pane,
    controls: Controls,
    scene: Scene,
    gpu: Gpu,
}

struct Monitor {
    name: String,
    area: [i32; 4],
    hz: f32,
}

const LEAST_GRAINS: f32 = 0.4;
/// Silence this long and the sand has settled.
const QUIET_AFTER: Duration = Duration::from_millis(1500);

/// Out of sight this long, it also stops listening.
const ASLEEP_AFTER: Duration = Duration::from_secs(10);
/// How long to wait for the desktop when it is not there yet, or restarting.
const DESKTOP_WAIT: Duration = Duration::from_secs(60);

/// The share of the chosen grains to draw next. `ms` is what a frame takes,
/// `sand` the part of it that shrinks with fewer grains, `room` the time there is.
fn allowed_grains(now: f32, ms: f32, sand: f32, room: f32) -> f32 {
    if ms > room * 0.75 {
        // Below this the picture falls apart, which is worse than a few
        // frames less. Trails and glow cost the same however few grains.
        let fits = (room * 0.65 - (ms - sand)) / sand.max(0.01);
        (now * fits.clamp(0.6, 1.0)).max(LEAST_GRAINS)
    } else if ms < room * 0.55 {
        (now * 1.12).min(1.0)
    } else {
        now
    }
}

/// How many monitor refreshes each picture is shown for in performance mode. Whole
/// refreshes keep motion even: 144 Hz gives 72 pictures a second, or 36 while
/// nothing plays; 60 Hz gives 60 or 30.
fn refreshes(hz: f32, quiet: bool) -> u32 {
    let least = if quiet { 30.0 } else { 60.0 };
    // Monitors often run slightly below their round number.
    ((hz / least + 0.05) as u32).max(1)
}

fn area_of(m: &MonitorHandle) -> [i32; 4] {
    let (at, size) = (m.position(), m.size());
    [at.x, at.y, size.width as i32, size.height as i32]
}

fn hz_of(m: &MonitorHandle) -> f32 {
    m.refresh_rate_millihertz().map_or(60.0, |v| v as f32 / 1000.0)
}

/// The smallest box around `[x, y, width, height]` boxes.
fn around(areas: impl Iterator<Item = [i32; 4]>) -> [i32; 4] {
    let both = |a: [i32; 4], b: [i32; 4]| {
        let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
        [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
    };
    areas.reduce(both).unwrap_or([0, 0, 1280, 720])
}

struct App {
    proxy: EventLoopProxy<tray::Command>,
    store: Store,
    settings: Settings,
    saved: Settings,
    current: Option<usize>,
    listener: Listener,
    motion: Motion,
    shuffle: Shuffle,
    graphics: Option<Graphics>,
    monitors: Vec<Monitor>,
    /// The look being left while a preset fades in.
    leaving: Option<(Look, f32, f32)>,
    recorder: Option<Recorder>,
    video_folder: PathBuf,
    /// How much of the wanted sand the graphics card manages, from 0 to 1.
    allowed: f32,
    judged: Instant,
    last_frame: Instant,
    /// Time the sand has not moved for yet. In performance mode only every
    /// second or later refresh moves it.
    unmoved: f32,
    grains: u32,
    /// Since when nothing has played or changed.
    quiet_since: Instant,
    last_check: Instant,
    fps: f32,
    kicks: f64,
    mouse: PhysicalPosition<f64>,
    clicked: Instant,
    started: Instant,
    cursor_hidden: bool,
    tray: Option<Tray>,
    /// The window is only an icon next to the clock.
    hidden: bool,
    /// Full screen has to wait until a window hidden from the start is shown.
    full_later: bool,
    /// Other windows are in front of all of ours, or nobody is there.
    unseen: bool,
    seen_at: Instant,
    at_startup: bool,
    /// A wallpaper to bring back once there is a desktop, and until when.
    missing: Option<(String, Instant)>,
    /// The window covers several monitors right now.
    spanning: bool,
    /// Print measurements, for testing.
    stats: bool,
    never_pause: bool,
    failed: Option<String>,
}

impl App {
    fn new(folder: PathBuf, proxy: EventLoopProxy<tray::Command>) -> Self {
        // Tests with their own settings folder keep their videos there too.
        let video_folder = if folder == Store::default_folder() { record::default_folder() } else { folder.join("videos") };
        let (store, settings) = Store::open(folder);
        let now = Instant::now();
        Self {
            proxy,
            current: store.position(&settings.preset),
            listener: Listener::start(settings.source.clone()),
            saved: settings.clone(),
            settings,
            store,
            motion: Motion::default(),
            shuffle: Shuffle::default(),
            graphics: None,
            monitors: Vec::new(),
            leaving: None,
            recorder: None,
            video_folder,
            allowed: 1.0,
            judged: now,
            last_frame: now,
            unmoved: 0.0,
            grains: 0,
            quiet_since: now,
            last_check: now,
            fps: 60.0,
            kicks: 0.0,
            mouse: PhysicalPosition::new(-1.0, -1.0),
            clicked: now,
            started: now,
            cursor_hidden: false,
            tray: None,
            hidden: false,
            full_later: false,
            unseen: false,
            seen_at: now,
            at_startup: false,
            missing: None,
            spanning: false,
            stats: false,
            never_pause: false,
            failed: None,
        }
    }

    // -------------------------------------------------- starting up

    fn open_window(&self, events: &ActiveEventLoop) -> Result<Window, String> {
        // The first time: most of the main monitor, in the middle.
        let first = events.primary_monitor().or_else(|| events.available_monitors().next()).map(|m| (m.position(), m.size()));
        let (at, [w, h]) = match (self.settings.window_at, first) {
            (None, Some((at, size))) => {
                let (w, h) = (size.width * 4 / 5, size.height * 4 / 5);
                (Some([at.x + (size.width - w) as i32 / 2, at.y + (size.height - h) as i32 / 3]), [w, h])
            }
            (at, _) => (at, self.settings.window_size.map(|v| v.clamp(320, 16_000))),
        };
        let mut attributes = Window::default_attributes()
            .with_title("Chladni")
            .with_inner_size(PhysicalSize::new(w, h))
            .with_min_inner_size(PhysicalSize::new(480, 360))
            .with_maximized(self.settings.maximized)
            .with_theme(Some(winit::window::Theme::Dark))
            // Shown once the first picture is ready, so there is no white flash.
            .with_visible(false);
        if let Ok(icon) = Icon::from_rgba(tray::picture(64), 64, 64) {
            attributes = attributes.with_window_icon(Some(icon));
        }
        // Back to where it was, if that place still exists.
        if let Some([x, y]) = at {
            let inside = |m: &Monitor| (m.area[0] - 8..m.area[0] + m.area[2] - 80).contains(&x) && (m.area[1] - 8..m.area[1] + m.area[3] - 40).contains(&y);
            if self.monitors.iter().any(inside) {
                attributes = attributes.with_position(PhysicalPosition::new(x, y));
            }
        }
        events.create_window(attributes).map_err(|e| format!("No window could be opened: {e}"))
    }

    fn open_graphics(&mut self, window: Arc<Window>) -> Result<Graphics, String> {
        let gpu = Gpu::open()?;
        let (scene, controls) = std::thread::scope(|threads| {
            let scene = threads.spawn(|| Scene::new(&gpu));
            let controls = (|| {
                let main = Pane::new(&gpu, window)?;
                let ctx = egui::Context::default();
                let input = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, &main.window, None, None, Some(8192));
                let state = UiState::new(&ctx);
                let painter = Painter::new(&gpu, main.config.format);
                Ok::<_, String>((main, Controls { ctx, input, painter, state }))
            })();
            (scene.join(), controls)
        });
        let (main, controls) = controls?;
        let mut scene = scene.map_err(|_| "The shaders could not be prepared")?;
        scene.resize(&gpu, main.size());
        Ok(Graphics { wallpaper: None, main, controls, scene, gpu })
    }

    fn look_up_monitors(&mut self, events: &ActiveEventLoop) {
        let mut out: Vec<Monitor> = Vec::new();
        for m in events.available_monitors() {
            let device = m.name().unwrap_or_default();
            let mut name = wallpaper::monitor_name(&device).unwrap_or_else(|| format!("Monitor {}", out.len() + 1));
            if out.iter().any(|o| o.name == name) {
                name = format!("{name} ({})", out.len() + 1);
            }
            out.push(Monitor { name, area: area_of(&m), hz: hz_of(&m) });
        }
        self.monitors = out;
    }

    // -------------------------------------------------- presets

    fn say(&mut self, words: impl Into<String>) {
        if let Some(g) = &mut self.graphics {
            g.controls.state.say(words);
        }
    }

    fn select(&mut self, at: usize, seconds: f32) {
        let Some(preset) = self.store.presets.get(at) else { return };
        self.leaving = Some((self.shown_look(), 0.0, seconds));
        self.settings.look = preset.look.clone();
        self.settings.preset = preset.name.clone();
        self.current = Some(at);
        self.shuffle.restart();
        let hidden = self.graphics.as_ref().is_some_and(|g| g.controls.state.hidden());
        if hidden && seconds == FADE_BY_HAND {
            let name = self.settings.preset.clone();
            self.say(name);
        }
    }

    fn step_preset(&mut self, by: isize) {
        let n = self.store.presets.len() as isize;
        let at = self.current.map_or(0, |i| (i as isize + by).rem_euclid(n));
        self.select(at as usize, FADE_BY_HAND);
    }

    fn modified(&self) -> bool {
        self.current.is_none_or(|i| self.store.presets[i].look != self.settings.look)
    }

    /// The look on screen, which may be on its way to the chosen one.
    fn shown_look(&self) -> Look {
        match &self.leaving {
            Some((from, t, total)) => {
                let k = (t / total).clamp(0.0, 1.0);
                Look::between(from, &self.settings.look, k * k * (3.0 - 2.0 * k))
            }
            None => self.settings.look.clone(),
        }
    }

    fn act(&mut self, action: Action, events: &ActiveEventLoop) {
        match action {
            Action::Select(i) => self.select(i, FADE_BY_HAND),
            Action::Previous => self.step_preset(-1),
            Action::Next => self.step_preset(1),
            Action::Shuffle => {
                self.settings.shuffle = !self.settings.shuffle;
                self.shuffle.restart();
                let words = if self.settings.shuffle { "Auto-shuffle on" } else { "Auto-shuffle off" };
                self.say(words);
            }
            Action::SaveAs(name) => {
                let at = self.store.save_look(&name, &self.settings.look);
                self.current = Some(at);
                self.settings.preset = self.store.presets[at].name.clone();
                self.say(format!("Saved as {}", self.settings.preset));
            }
            Action::Revert => {
                if let Some(i) = self.current {
                    self.select(i, FADE_BY_HAND);
                }
            }
            Action::Delete(i) => {
                if i < self.store.presets.len() && self.store.presets.len() > 1 {
                    let name = self.store.presets[i].name.clone();
                    self.store.delete(i);
                    self.current = self.store.position(&self.settings.preset);
                    self.say(format!("Deleted {name}"));
                }
            }
            Action::ShuffleTick(i, on) => {
                if let Some(p) = self.store.presets.get_mut(i) {
                    p.in_shuffle = on;
                    self.store.save_presets();
                }
            }
            Action::RestoreBuiltIn => {
                self.store.restore_builtin();
                self.say("Built-in looks are back");
            }
            Action::Fullscreen => self.set_fullscreen(!self.settings.fullscreen),
            Action::FullscreenOn { all } => {
                self.settings.fullscreen_all = all;
                self.look_up_monitors(events);
                self.set_fullscreen(true);
            }
            Action::Wallpaper => {
                if self.graphics.as_ref().is_some_and(|g| g.wallpaper.is_some()) {
                    self.stop_wallpaper();
                } else {
                    let name = self.settings.wallpaper_monitor.clone();
                    self.start_wallpaper(events, name, true);
                }
            }
            Action::WallpaperOn(name) => self.start_wallpaper(events, Some(name), true),
            Action::Performance => {
                self.settings.performance = !self.settings.performance;
                let words = if self.settings.performance {
                    "Performance mode on. The graphics card has much less to do."
                } else {
                    "Performance mode off"
                };
                self.say(words);
            }
            Action::Startup(on) => {
                match startup::set(on) {
                    Ok(()) if on => self.say("Opens next to the clock when Windows starts"),
                    Ok(()) => self.say("No longer opens when Windows starts"),
                    Err(e) => self.say(e),
                }
                self.at_startup = startup::enabled();
            }
            Action::Record => {
                if self.recorder.is_some() {
                    self.stop_recording();
                } else {
                    self.start_recording();
                }
            }
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        let all = on && self.settings.fullscreen_all && self.monitors.len() > 1;
        let was_all = std::mem::replace(&mut self.spanning, all);
        self.settings.fullscreen = on;
        let Some(g) = &self.graphics else { return };
        let w = &g.main.window;
        if all {
            // Windows only knows full screen on one monitor, so this is a
            // window without a frame, as big as the whole desktop.
            let [x, y, width, height] = self.desktop();
            w.set_fullscreen(None);
            w.set_maximized(false);
            w.set_decorations(false);
            w.set_outer_position(PhysicalPosition::new(x, y));
            let _ = w.request_inner_size(PhysicalSize::new(width as u32, height as u32));
            w.set_window_level(WindowLevel::AlwaysOnTop);
            return;
        }
        if was_all {
            w.set_window_level(WindowLevel::Normal);
            w.set_decorations(true);
            let [width, height] = self.settings.window_size;
            let _ = w.request_inner_size(PhysicalSize::new(width, height));
            if let Some([x, y]) = self.settings.window_at {
                w.set_outer_position(PhysicalPosition::new(x, y));
            }
            w.set_maximized(self.settings.maximized);
        }
        w.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
    }

    /// The smallest box around all monitors.
    fn desktop(&self) -> [i32; 4] {
        around(self.monitors.iter().map(|m| m.area))
    }

    /// The monitor the mouse is on, in the window's own points. Controls in
    /// the middle of a spanning window would sit on the gap between monitors.
    fn screen_for_controls(&self) -> Option<egui::Rect> {
        let g = self.graphics.as_ref().filter(|_| self.spanning)?;
        let at = g.main.window.inner_position().ok()?;
        let (x, y) = (self.mouse.x as i32 + at.x, self.mouse.y as i32 + at.y);
        let inside = |m: &&Monitor| (m.area[0]..m.area[0] + m.area[2]).contains(&x) && (m.area[1]..m.area[1] + m.area[3]).contains(&y);
        let [left, top, width, height] = self.monitors.iter().find(inside).or(self.monitors.first())?.area;
        let scale = g.controls.ctx.pixels_per_point();
        let min = egui::pos2((left - at.x) as f32, (top - at.y) as f32) / scale;
        Some(egui::Rect::from_min_size(min, egui::vec2(width as f32, height as f32) / scale))
    }

    // -------------------------------------------------- video

    fn start_recording(&mut self) {
        let Some(g) = &self.graphics else { return };
        let (send, sound) = std::sync::mpsc::channel();
        match Recorder::start(&g.gpu, g.scene.size(), sound, &self.video_folder) {
            Ok(r) => {
                self.listener.set_tap(Some(send));
                self.recorder = Some(r);
                self.say("Recording. Press R to stop.");
            }
            Err(e) => self.say(e),
        }
    }

    fn stop_recording(&mut self) {
        self.listener.set_tap(None);
        let (Some(r), Some(g)) = (self.recorder.take(), &self.graphics) else { return };
        let words = match r.finish(&g.gpu) {
            Ok(done) => {
                if self.stats {
                    eprintln!("saved {} lost {}", done.path.display(), done.lost);
                }
                let name = done.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let folder = self.video_folder.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy().into_owned();
                let lost = if done.lost > 0 { format!(" ({} frames were too slow)", done.lost) } else { String::new() };
                format!("Saved in {folder} \u{203A} Chladni: {name}{lost}")
            }
            Err(e) => e,
        };
        self.say(words);
    }

    // -------------------------------------------------- wallpaper

    /// The parts of the desktop a wallpaper goes on, and how fast they are.
    /// While the chosen monitor is away, the main one stands in for it.
    fn places(&self, place: &str) -> Vec<([i32; 4], f32)> {
        let mut each = self.monitors.iter().map(|m| (m.area, m.hz));
        match place {
            ALL_SCREENS => vec![(self.desktop(), each.map(|m| m.1).fold(0.0, f32::max))],
            EACH_SCREEN => each.collect(),
            name => self.monitors.iter().find(|m| m.name == name).map(|m| (m.area, m.hz)).or(each.next()).into_iter().collect(),
        }
    }

    /// `by_hand` is false when a wallpaper only comes back, after a start or
    /// when the monitors changed.
    fn start_wallpaper(&mut self, events: &ActiveEventLoop, place: Option<String>, by_hand: bool) {
        self.look_up_monitors(events);
        let Some(place) = place.or(self.monitors.first().map(|m| m.name.clone())) else { return };
        let areas = self.places(&place);
        let missing = self.missing.take();
        self.stop_wallpaper();
        let Some(g) = &mut self.graphics else { return };
        let open = |&(area, hz): &([i32; 4], f32)| {
            let attributes = Window::default_attributes()
                .with_title("Chladni wallpaper")
                .with_decorations(false)
                .with_skip_taskbar(true)
                .with_active(false)
                .with_visible(false)
                .with_position(PhysicalPosition::new(area[0], area[1]))
                .with_inner_size(PhysicalSize::new(area[2] as u32, area[3] as u32));
            let window = Arc::new(events.create_window(attributes).map_err(|e| e.to_string())?);
            let handle = match window.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => return Err("No window handle".to_owned()),
            };
            wallpaper::attach(handle, area)?;
            Ok(Sheet { pane: Pane::new(&g.gpu, window)?, area, hz, unseen: false, waited: 1.0 })
        };
        let sheets = if areas.is_empty() { Err("No screen was found".to_owned()) } else { areas.iter().map(open).collect() };
        self.settings.wallpaper_monitor = Some(place.clone());
        self.settings.wallpaper = sheets.is_ok() || !by_hand;
        match sheets {
            Ok(sheets) => {
                let words = match place.as_str() {
                    ALL_SCREENS => "One wallpaper across all screens",
                    EACH_SCREEN => "The same wallpaper on every screen",
                    name => &format!("Wallpaper on {name}"),
                };
                g.wallpaper = Some(Backdrop { place, sheets });
                if by_hand {
                    self.say(format!("{words}. Close this window to leave only the wallpaper."));
                }
            }
            Err(e) if by_hand => self.say(format!("Wallpaper did not work: {e}")),
            Err(e) => {
                if missing.is_none() {
                    eprintln!("[wallpaper] {e}");
                }
                let until = missing.map_or_else(|| Instant::now() + DESKTOP_WAIT, |m| m.1);
                self.missing = (Instant::now() < until).then_some((place, until));
            }
        }
    }

    fn stop_wallpaper(&mut self) {
        if let Some(g) = &mut self.graphics {
            if g.wallpaper.take().is_some() {
                wallpaper::repaint_desktop();
            }
        }
        self.missing = None;
        self.settings.wallpaper = false;
    }

    // -------------------------------------------------- window and tray

    fn show_window(&mut self) {
        (self.hidden, self.unseen) = (false, false);
        if std::mem::take(&mut self.full_later) {
            self.set_fullscreen(true);
        }
        if let Some(g) = &self.graphics {
            g.main.window.set_visible(true);
            g.main.window.set_minimized(false);
            g.main.window.focus_window();
        }
    }

    /// Leaves only the icon next to the clock.
    fn hide_window(&mut self) {
        self.stop_recording();
        self.hidden = true;
        self.look_after_tray();
        // Without the icon there would be no way back in.
        self.hidden = self.tray.is_some();
        if let Some(g) = &self.graphics {
            if self.hidden {
                g.main.window.set_visible(false);
            } else {
                g.main.window.set_minimized(true);
            }
        }
    }

    /// The icon is there while the window is hidden or the wallpaper is on.
    fn look_after_tray(&mut self) {
        let wallpaper = self.graphics.as_ref().is_some_and(|g| g.wallpaper.is_some());
        if !self.hidden && !wallpaper {
            self.tray = None;
            return;
        }
        if self.tray.is_none() {
            let proxy = self.proxy.clone();
            let tray = Tray::new(move |c| {
                let _ = proxy.send_event(c);
            });
            self.tray = tray.map_err(|e| eprintln!("[tray] {e}")).ok();
        }
        if let Some(tray) = &self.tray {
            tray.show(wallpaper, self.settings.shuffle, self.settings.performance);
        }
    }

    // -------------------------------------------------- frames

    fn save_now(&mut self) {
        if self.saved != self.settings {
            self.store.save_settings(&self.settings);
            self.saved = self.settings.clone();
        }
    }

    /// Things that are fine to look at only twice a second.
    fn housekeeping(&mut self, events: &ActiveEventLoop) {
        // More often while something is out of sight, to be back quickly.
        let sheets = |g: &Graphics| g.wallpaper.as_ref().is_some_and(|w| w.sheets.iter().any(|s| s.unseen));
        let pause = if self.unseen || self.graphics.as_ref().is_some_and(sheets) { 200 } else { 500 };
        if self.last_check.elapsed() < Duration::from_millis(pause) {
            return;
        }
        self.last_check = Instant::now();
        if self.listener.source() != self.settings.source {
            self.listener.set_source(self.settings.source.clone());
        }
        if self.stats {
            self.print_stats();
        }
        if let Some(words) = self.store.trouble.take() {
            self.say(words);
        }
        let same = |(m, known): (_, &Monitor)| (area_of(&m), hz_of(&m)) == (known.area, known.hz);
        if events.available_monitors().count() != self.monitors.len() || !events.available_monitors().zip(&self.monitors).all(same) {
            self.look_up_monitors(events);
        }
        let always = self.never_pause || self.recorder.is_some();
        let nobody = !always && sight::nobody_there();
        let app = !always && self.settings.pause_for_apps && sight::full_screen_app(self.monitors.iter().map(|m| m.area));
        let wanted = self.graphics.as_ref().and_then(|g| g.wallpaper.as_ref()).map(|w| self.places(&w.place));
        let mut again = None;
        if let Some(g) = &mut self.graphics {
            let w = &g.main.window;
            if !self.settings.fullscreen && !self.hidden && w.is_minimized() != Some(true) {
                self.settings.maximized = w.is_maximized();
                if !w.is_maximized() {
                    let size = w.inner_size();
                    self.settings.window_size = [size.width, size.height];
                    self.settings.window_at = w.outer_position().ok().map(|p| [p.x, p.y]);
                }
            }
            if !self.hidden && w.is_minimized() != Some(true) {
                let (at, size) = (w.inner_position().unwrap_or_default(), w.inner_size());
                let area = [at.x, at.y, size.width as i32, size.height as i32];
                self.unseen = nobody || !always && sight::unseen(area, Some(g.main.handle()));
            }
            if let Some(b) = &mut g.wallpaper {
                for s in &mut b.sheets {
                    // Across all screens it is worth drawing while any is in sight.
                    let all = b.place == ALL_SCREENS;
                    let covered = |s: &Sheet| if all { self.monitors.iter().all(|m| sight::unseen(m.area, None)) } else { sight::unseen(s.area, None) };
                    s.unseen = nobody || app || !always && covered(s);
                }
                let now = b.sheets.iter().map(|s| (s.area, s.hz));
                if wanted.is_some_and(|w| !w.into_iter().eq(now)) || b.sheets.iter().any(|s| !wallpaper::alive(s.pane.handle())) {
                    again = Some(b.place.clone());
                }
            }
        }
        if let Some(place) = again {
            self.start_wallpaper(events, Some(place), false);
        } else if let Some((place, _)) = self.missing.clone() {
            self.start_wallpaper(events, Some(place), false);
        }
        if self.main_visible() || self.wallpaper_visible() {
            self.seen_at = Instant::now();
        }
        self.listener.set_asleep(!always && self.seen_at.elapsed() > ASLEEP_AFTER);
        if self.main_visible() {
            self.at_startup = startup::enabled();
        }
        self.look_after_tray();
        self.save_now();
    }

    fn print_stats(&self) {
        let Some(g) = &self.graphics else { return };
        let s = self.listener.status();
        let f = self.listener.at(self.listener.now());
        eprintln!(
            "fps {:.0} gpu {:.1} ms (sand {:.1}) allowed {:.2} size {:?} main {} wall {:?} preset '{}' {:?} '{}' bass {:.2} kicks {:.1}",
            self.fps,
            g.scene.timer.as_ref().map_or(0.0, |t| t.milliseconds()),
            g.scene.timer.as_ref().map_or(0.0, |t| t.sand_milliseconds()),
            self.allowed,
            g.scene.size(),
            self.main_visible(),
            g.wallpaper.iter().flat_map(|w| &w.sheets).map(|s| !s.unseen).collect::<Vec<_>>(),
            self.settings.preset,
            s.state,
            s.what,
            f.bass,
            f.kick_total,
        );
    }

    fn main_visible(&self) -> bool {
        let Some(g) = &self.graphics else { return false };
        !self.hidden && !self.unseen && g.main.window.is_minimized() != Some(true)
    }

    fn wallpaper_visible(&self) -> bool {
        self.graphics.as_ref().and_then(|g| g.wallpaper.as_ref()).is_some_and(|w| w.sheets.iter().any(|s| !s.unseen))
    }

    /// Fewer grains if the card is too slow for the monitor, more if it can.
    fn judge_speed(&mut self, hz: f32) {
        if self.judged.elapsed() < Duration::from_millis(400) {
            return;
        }
        self.judged = Instant::now();
        if !self.settings.auto_grains {
            self.allowed = 1.0;
            return;
        }
        let Some(t) = self.graphics.as_ref().and_then(|g| g.scene.timer.as_ref()) else { return };
        self.allowed = allowed_grains(self.allowed, t.milliseconds(), t.sand_milliseconds(), 1000.0 / hz.clamp(30.0, 360.0));
    }

    fn frame(&mut self, events: &ActiveEventLoop) {
        let (main_on, wall_on) = (self.main_visible(), self.wallpaper_visible());
        if !main_on && !wall_on {
            return;
        }
        if self.graphics.as_ref().is_some_and(|g| g.gpu.lost.load(Ordering::Relaxed)) {
            self.rebuild_graphics(events);
            return;
        }

        // Time since the last refresh, evened out to whole ones.
        let hz = self.current_hz();
        let mut dt = self.last_frame.elapsed().as_secs_f32();
        self.last_frame = Instant::now();
        if (dt * hz - 1.0).abs() < 0.25 {
            dt = 1.0 / hz;
        }
        // Also in performance mode a picture has to fit into one refresh. The
        // time saved is there to be saved, not to be filled with more grains.
        self.judge_speed(hz);
        let every = if self.settings.performance { refreshes(hz, self.quiet_since.elapsed() > QUIET_AFTER) } else { 1 };
        self.unmoved += dt;
        let mut fresh = self.unmoved * hz > every as f32 - 0.5;

        let now = self.listener.now();
        let sound = self.listener.at(now - self.settings.sync_ms as f64 / 1000.0);
        let kick = sound.kick_total > self.kicks + 0.1;
        if kick || sound.kick_total < self.kicks {
            self.kicks = sound.kick_total;
        }
        if let Some((_, t, total)) = &mut self.leaving {
            *t += dt;
            if *t >= *total {
                self.leaving = None;
            }
        }
        if self.settings.shuffle && self.shuffle.advance(dt, self.settings.shuffle_minutes, kick) {
            if let Some(i) = self.shuffle.pick(&self.store.presets, self.current) {
                self.select(i, FADE_BY_SHUFFLE);
            }
        }
        let look = self.shown_look();
        let controls = main_on && self.graphics.as_ref().is_some_and(|g| g.controls.state.needs_drawing() || g.controls.state.awake());
        if sound.presence > 0.02 || kick || controls || self.leaving.is_some() || self.recorder.is_some() {
            self.quiet_since = Instant::now();
        }

        let modified = self.modified();
        let screen = self.screen_for_controls();
        let Some(g) = &mut self.graphics else { return };
        let area = |s: [u32; 2]| s[0] as u64 * s[1] as u64;
        // One picture for both places, as sharp as the bigger one needs.
        let mut size = if main_on { g.main.size() } else { [0, 0] };
        let mut lead = None;
        for (i, s) in g.wallpaper.iter().flat_map(|w| &w.sheets).enumerate().filter(|(_, s)| !s.unseen) {
            if area(s.pane.size()) > area(size) {
                size = s.pane.size();
            }
            // The fastest monitor sets the pace.
            if !main_on && lead.is_none_or(|(_, hz)| s.hz > hz) {
                lead = Some((i, s.hz));
            }
        }
        g.scene.performance = self.settings.performance;
        let before = g.scene.size();
        g.scene.resize(&g.gpu, size);
        let size = g.scene.size();
        fresh |= size != before;
        let wanted = look.grains.min(g.scene.most_grains());
        let grains = ((wanted as f32 * self.allowed) as u32).max(MIN_GRAINS.min(wanted));
        // Between two pictures the last one is shown again. Pausing instead
        // would be less even, and Windows would count the pause as work.
        let plan = fresh.then(|| {
            self.grains = grains;
            self.fps += (1.0 / self.unmoved.max(1e-4) - self.fps) * 0.05;
            self.motion.advance(std::mem::take(&mut self.unmoved), &sound, &look, size, grains)
        });

        // The controls are laid out before anything waits for the monitor.
        let mut actions = Vec::new();
        let mut drawn = None;
        if main_on {
            let c = &mut g.controls;
            let input = c.input.take_egui_input(&g.main.window);
            if controls {
                let (lists, status, bars) = (self.listener.lists(), self.listener.status(), self.listener.bars());
                let names: Vec<String> = self.monitors.iter().map(|m| m.name.clone()).collect();
                let mut view = View {
                    look: &mut self.settings.look.clone(),
                    presets: &self.store.presets,
                    current: self.current,
                    modified,
                    lists: &lists,
                    status: &status,
                    bars: &bars,
                    note_hz: sound.bass_hz,
                    presence: sound.presence,
                    fullscreen: self.settings.fullscreen,
                    wallpaper: g.wallpaper.is_some(),
                    at_startup: self.at_startup,
                    monitors: &names,
                    screen,
                    recording: self.recorder.as_ref().map(|r| r.seconds),
                    fps: self.fps,
                    gpu_ms: g.scene.timer.as_ref().map_or(0.0, |t| t.milliseconds()),
                    grains: self.grains,
                    settings: &mut self.settings,
                };
                let state = &mut c.state;
                let output = c.ctx.run_ui(input, |ui| actions = state.draw(ui, &mut view, dt));
                let edited = view.look.clone();
                self.settings.look = edited;
                c.input.handle_platform_output(&g.main.window, output.platform_output.clone());
                drawn = Some(output);
            }
            let hide = c.state.hidden();
            if hide != self.cursor_hidden {
                self.cursor_hidden = hide;
                g.main.window.set_cursor_visible(!hide);
            }
        }

        let mut encoder = g.gpu.device.create_command_encoder(&Default::default());
        let timer = plan.and_then(|plan| g.scene.simulate(&g.gpu, &mut encoder, &plan));
        let mut waiting = Vec::new();
        if main_on {
            g.main.wait_for_monitor(&g.gpu, true);
            if let Some(texture) = g.main.next(&g.gpu) {
                let view = texture.texture.create_view(&Default::default());
                let output = Output { view: &view, format: g.main.config.format, size: g.main.size() };
                g.scene.show(&g.gpu, &mut encoder, &output, 0);
                if let Some(d) = drawn.take() {
                    g.controls.painter.paint(&g.gpu, &mut encoder, &view, g.main.size(), &g.controls.ctx, d);
                }
                waiting.push(texture);
            }
        }
        for (i, w) in g.wallpaper.iter_mut().flat_map(|w| &mut w.sheets).enumerate().filter(|(_, s)| !s.unseen) {
            let leads = lead.is_some_and(|(at, _)| at == i);
            w.waited += dt;
            // The others get no more pictures than their monitor can show.
            if !leads && !(fresh && w.waited * w.hz > 0.7) {
                continue;
            }
            w.waited = 0.0;
            w.pane.wait_for_monitor(&g.gpu, leads);
            if let Some(texture) = w.pane.next(&g.gpu) {
                let view = texture.texture.create_view(&Default::default());
                let output = Output { view: &view, format: w.pane.config.format, size: w.pane.size() };
                g.scene.show(&g.gpu, &mut encoder, &output, 2 + i);
                waiting.push(texture);
            }
        }
        if let Some(r) = self.recorder.as_mut().filter(|_| fresh) {
            r.add(&g.gpu, &mut encoder, &mut g.scene, now - self.settings.sync_ms as f64 / 1000.0, 1);
        }
        g.gpu.queue.submit([encoder.finish()]);
        if let Some(r) = &mut self.recorder {
            r.collect();
        }
        for texture in waiting {
            g.gpu.queue.present(texture);
        }
        if let (Some(t), Some(slot)) = (&g.scene.timer, timer) {
            t.collect(slot);
        }
        let _ = g.gpu.device.poll(wgpu::PollType::Poll);

        if self.recorder.as_ref().is_some_and(Recorder::broken) {
            self.stop_recording();
        }
        for a in actions {
            self.act(a, events);
        }
    }

    fn current_hz(&self) -> f32 {
        let Some(g) = &self.graphics else { return 60.0 };
        let shown = if self.main_visible() {
            g.main.window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|v| v as f32 / 1000.0)
        } else {
            g.wallpaper.iter().flat_map(|w| &w.sheets).filter(|s| !s.unseen).map(|s| s.hz).reduce(f32::max)
        };
        shown.unwrap_or(60.0)
    }

    fn rebuild_graphics(&mut self, events: &ActiveEventLoop) {
        eprintln!("[graphics] starting again");
        self.stop_recording();
        let Some(old) = self.graphics.take() else { return };
        let window = Arc::clone(&old.main.window);
        let wallpaper = old.wallpaper.as_ref().map(|w| w.place.clone());
        drop(old);
        match self.open_graphics(window) {
            Ok(g) => self.graphics = Some(g),
            Err(e) => {
                self.failed = Some(e);
                events.exit();
            }
        }
        if wallpaper.is_some() {
            self.start_wallpaper(events, wallpaper, false);
        }
    }

    // -------------------------------------------------- keys

    fn key(&mut self, key: &Key, events: &ActiveEventLoop) {
        let Some(g) = &mut self.graphics else { return };
        let state = &mut g.controls.state;
        let action = match key {
            Key::Named(NamedKey::F11) => Action::Fullscreen,
            Key::Named(NamedKey::ArrowLeft) => Action::Previous,
            Key::Named(NamedKey::ArrowRight) => Action::Next,
            Key::Named(NamedKey::Tab) => {
                self.settings.panel_open = state.hidden() || !self.settings.panel_open;
                state.wake();
                return;
            }
            Key::Named(NamedKey::Escape) => {
                if state.popup.take().is_none() && self.settings.fullscreen {
                    self.set_fullscreen(false);
                }
                return;
            }
            Key::Character(c) => match c.to_lowercase().as_str() {
                "s" => Action::Shuffle,
                "r" => Action::Record,
                "w" => Action::Wallpaper,
                "p" => Action::Performance,
                _ => return,
            },
            _ => return,
        };
        self.act(action, events);
    }
}

impl ApplicationHandler<tray::Command> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }
        self.look_up_monitors(events);
        let opened = self.open_window(events).and_then(|w| {
            let g = self.open_graphics(Arc::new(w))?;
            self.graphics = Some(g);
            Ok(())
        });
        if let Err(e) = opened {
            self.failed = Some(e);
            events.exit();
            return;
        }
        let (fullscreen, wallpaper) = (self.settings.fullscreen, self.settings.wallpaper);
        if let Some(g) = &self.graphics {
            let proxy = self.proxy.clone();
            tray::catch_minimise(g.main.handle(), move |c| {
                let _ = proxy.send_event(c);
            });
        }
        self.last_frame = Instant::now();
        if self.hidden {
            self.full_later = fullscreen;
            self.look_after_tray();
        } else {
            self.set_fullscreen(fullscreen);
            self.frame(events);
            self.show_window();
        }
        if self.stats {
            eprintln!("visible after {:.2} s", self.started.elapsed().as_secs_f32());
        }
        if wallpaper {
            let monitor = self.settings.wallpaper_monitor.clone();
            self.start_wallpaper(events, monitor, false);
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, command: tray::Command) {
        match command {
            tray::Command::Open => self.show_window(),
            tray::Command::Next => self.act(Action::Next, events),
            tray::Command::Shuffle => self.act(Action::Shuffle, events),
            tray::Command::Performance => self.act(Action::Performance, events),
            tray::Command::Wallpaper => self.act(Action::Wallpaper, events),
            tray::Command::Minimised if self.settings.minimise_to_tray => self.hide_window(),
            tray::Command::Minimised => {
                if let Some(g) = &self.graphics {
                    g.main.window.set_minimized(true);
                }
            }
            tray::Command::Quit => events.exit(),
        }
        // Windows changes a tick by itself; this sets it right.
        self.look_after_tray();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(g) = &mut self.graphics else { return };
        if g.main.window.id() != id {
            return;
        }
        let typing = g.controls.ctx.egui_wants_keyboard_input();
        let ours = matches!(&event, WindowEvent::KeyboardInput { event, .. } if !typing || event.logical_key == Key::Named(NamedKey::F11));
        let over_controls = g.controls.ctx.is_pointer_over_egui() && !g.controls.state.hidden();
        if !ours {
            let _ = g.controls.input.on_window_event(&g.main.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => {
                if g.wallpaper.is_some() {
                    self.hide_window();
                } else {
                    events.exit();
                }
            }
            WindowEvent::Focused(true) if self.unseen => self.unseen = false,
            WindowEvent::Resized(size) => g.main.resize(&g.gpu, size),
            // Above the taskbar while in use, but never in the way of another
            // program that was switched to.
            WindowEvent::Focused(focused) if self.spanning => {
                g.main.window.set_window_level(if focused { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
            }
            WindowEvent::CursorMoved { position, .. } => {
                // Windows also reports a move when only the window changed.
                let far = (position.x - self.mouse.x).hypot(position.y - self.mouse.y);
                if far > 3.0 {
                    if self.mouse.x >= 0.0 {
                        g.controls.state.wake();
                    }
                    self.mouse = position;
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button, .. } => {
                g.controls.state.wake();
                if button == MouseButton::Left && !over_controls {
                    if self.clicked.elapsed() < Duration::from_millis(400) {
                        self.act(Action::Fullscreen, events);
                    }
                    self.clicked = Instant::now();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if ours => {
                if event.state == ElementState::Pressed && (!event.repeat || matches!(event.logical_key, Key::Named(_))) {
                    self.key(&event.logical_key, events);
                }
            }
            WindowEvent::RedrawRequested => {
                self.housekeeping(events);
                self.frame(events);
                if self.main_visible() {
                    if let Some(g) = &self.graphics {
                        g.main.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.main_visible() {
            if let Some(g) = &self.graphics {
                g.main.window.request_redraw();
            }
            events.set_control_flow(ControlFlow::Wait);
        } else if self.wallpaper_visible() {
            self.housekeeping(events);
            self.frame(events);
            events.set_control_flow(ControlFlow::Poll);
        } else {
            self.housekeeping(events);
            events.set_control_flow(ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(200)));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.stop_recording();
        // Remember that the wallpaper was on; only take it off the desktop.
        let on = self.settings.wallpaper;
        self.stop_wallpaper();
        self.settings.wallpaper = on;
        self.save_now();
        if self.failed.is_none() {
            // Everything is saved and off the screen. Ending here skips
            // Windows' unloading of sound and graphics drivers, which can
            // hang when a sound thread is stopped in the middle of a call.
            unsafe {
                let _ = TerminateProcess(GetCurrentProcess(), 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{allowed_grains, around, refreshes, LEAST_GRAINS};

    /// Runs the limiter against a card with fixed and per-grain costs.
    fn settles_at(fixed: f32, sand: f32, room: f32) -> f32 {
        (0..60).fold(1.0, |now, _| allowed_grains(now, fixed + sand * now, sand * now, room))
    }

    #[test]
    fn grain_limit() {
        assert_eq!(settles_at(1.0, 2.0, 6.9), 1.0);
        // Much sand: cut until it fits.
        let some = settles_at(1.0, 8.0, 6.9);
        assert!(some > 0.4 && 1.0 + 8.0 * some < 6.9 * 0.76, "{some}");
        // The rest alone is too slow: do not throw the sand away for nothing.
        assert_eq!(settles_at(6.5, 1.0, 6.9), LEAST_GRAINS);
    }

    #[test]
    fn pictures_per_second_in_performance_mode() {
        for (hz, playing, quiet) in [(144.0, 72.0, 36.0), (59.95, 59.95, 29.975), (120.0, 60.0, 30.0), (165.0, 82.5, 33.0), (240.0, 60.0, 30.0), (50.0, 50.0, 50.0)] {
            assert_eq!((hz / refreshes(hz, false) as f32, hz / refreshes(hz, true) as f32), (playing, quiet), "{hz} Hz");
        }
    }

    #[test]
    fn box_around_uneven_monitors() {
        // A small monitor left of a bigger one that starts higher up.
        assert_eq!(around([[0, 0, 1920, 1080], [1920, -243, 2560, 1440]].into_iter()), [0, -243, 4480, 1440]);
        // One on the left, with negative positions.
        assert_eq!(around([[0, 0, 100, 100], [-50, 20, 50, 200]].into_iter()), [-50, 0, 150, 220]);
        assert_eq!(around([[5, 6, 70, 80]].into_iter()), [5, 6, 70, 80]);
    }
}
