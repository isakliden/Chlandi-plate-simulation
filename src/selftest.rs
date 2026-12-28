//! Hidden test mode: renders a generated track to picture files and prints how
//! much the sand moved, without a window or real sound.

use crate::audio::analysis::{Analyzer, Features, RATE};
use crate::audio::testtrack::{self, Part};
use crate::render::{gpu::Gpu, readback, scene::Output, scene::Scene};
use crate::sim::{look::{Look, Pattern}, motion::Motion};
use std::path::Path;

pub struct Shot<'a> {
    pub look: Look,
    pub size: [u32; 2],
    pub fps: f32,
    pub seconds: f64,
    pub volume: f32,
    pub parts: &'a [Part],
    /// Times at which to save a picture.
    pub save_at: &'a [f64],
    pub prefix: String,
    pub performance: bool,
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// Mean grain speed over the second half.
    pub speed: f32,
    /// Mean speed in the 0.15 s after kicks divided by the time before them.
    pub kick_ratio: f32,
    pub gpu_ms: f32,
}

pub fn run(gpu: &Gpu, shot: &Shot, folder: &Path) -> Outcome {
    let track: Vec<f32> = testtrack::render(shot.seconds, shot.parts).iter().map(|s| s * shot.volume).collect();
    let mut features: Vec<Features> = Vec::new();
    Analyzer::new().feed(&track, track.len() as f64 / RATE as f64, |f| features.push(f));

    let mut scene = Scene::new(gpu);
    scene.performance = shot.performance;
    scene.resize(gpu, shot.size);
    let mut motion = Motion::default();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shot"),
        size: wgpu::Extent3d { width: shot.size[0], height: shot.size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());

    let dt = 1.0 / shot.fps;
    let frames = (shot.seconds * shot.fps as f64) as usize;
    let mut saves = shot.save_at.iter().copied().peekable();
    let (mut sum, mut n) = (0.0f64, 0);
    let (mut after, mut before) = ((0.0f64, 0), (0.0f64, 0));
    let mut gpu_ms = Vec::new();
    for i in 0..frames {
        let t = i as f64 * dt as f64;
        let at = features.partition_point(|f| f.time <= t);
        let sound = if at == 0 { Features::default() } else { features[at - 1] };
        let plan = motion.advance(dt, &sound, &shot.look, shot.size, shot.look.grains.min(scene.most_grains()));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let slot = scene.simulate(gpu, &mut encoder, &plan);
        scene.show(gpu, &mut encoder, &Output { view: &view, format, size: shot.size }, 0);
        gpu.queue.submit([encoder.finish()]);
        if let (Some(timer), Some(slot)) = (&scene.timer, slot) {
            timer.collect(slot);
        }
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        if i > 20 {
            gpu_ms.push(scene.timer.as_ref().map_or(0.0, |t| t.milliseconds()));
        }

        if t > shot.seconds * 0.5 && i % 3 == 0 {
            let speed = mean_speed(gpu, &scene) as f64;
            sum += speed;
            n += 1;
            let phase = t % testtrack::BEAT;
            if (0.03..0.18).contains(&phase) {
                after = (after.0 + speed, after.1 + 1);
            } else if phase > testtrack::BEAT - 0.12 {
                before = (before.0 + speed, before.1 + 1);
            }
        }
        if saves.next_if(|&s| t >= s).is_some() {
            let path = folder.join(format!("{}_{t:05.2}s.png", shot.prefix));
            let rgba = readback::read_picture(gpu, &target);
            if let Err(e) = readback::save_png(&path, &rgba, shot.size[0], shot.size[1]) {
                eprintln!("could not save {}: {e}", path.display());
            }
        }
    }
    gpu_ms.sort_by(f32::total_cmp);
    let mean = |(s, n): (f64, i32)| s / n.max(1) as f64;
    Outcome {
        speed: (sum / n.max(1) as f64) as f32,
        kick_ratio: (mean(after) / mean(before).max(1e-9)) as f32,
        gpu_ms: gpu_ms.get(gpu_ms.len() / 2).copied().unwrap_or(0.0),
    }
}

fn mean_speed(gpu: &Gpu, scene: &Scene) -> f32 {
    const SAMPLE: u64 = 20_000;
    let bytes = readback::read_buffer(gpu, &scene.grains, SAMPLE * 16);
    let grains: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
    grains.iter().map(|g| g[2].hypot(g[3])).sum::<f32>() / grains.len() as f32
}

pub fn main(what: &str, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let gpu = Gpu::open()?;
    println!("{:?}", gpu.adapter.get_info().name);
    let look = Look::default();
    let base = |prefix: &str| Shot {
        look: look.clone(),
        size: [1280, 720],
        fps: 60.0,
        seconds: 6.0,
        volume: 1.0,
        parts: &Part::ALL,
        save_at: &[],
        prefix: prefix.to_owned(),
        performance: false,
    };
    match what {
        "look" => {
            let shot = Shot { size: [2560, 1440], seconds: 7.0, save_at: &[1.0, 3.0, 4.5, 5.05, 5.4, 6.6], ..base("look") };
            println!("{:?}", run(&gpu, &shot, folder));
        }
        "patterns" => {
            for pattern in Pattern::ALL {
                let look = Look { pattern, ..look.clone() };
                let shot = Shot { look, size: [1920, 1080], seconds: 5.6, save_at: &[2.6, 5.4], ..base(&format!("look_{}", pattern.name())) };
                println!("{:<8} {:?}", pattern.name(), run(&gpu, &shot, folder));
            }
        }
        "ui" => ui_pictures(&gpu, folder),
        "startup" => startup_entry()?,
        "cost" => costs(&gpu),
        "modes" => {
            for (grain_size, performance) in [(0.8, false), (0.8, true), (2.5, false), (2.5, true)] {
                let look = Look { grain_size, ..look.clone() };
                let name = format!("grain{grain_size}_{}", if performance { "on" } else { "off" });
                // As the app shows it: every monitor refresh, or every second one.
                let fps = if performance { 72.0 } else { 144.0 };
                run(&gpu, &Shot { look, size: [2560, 1440], fps, performance, seconds: 5.5, save_at: &[2.95, 4.6, 5.4], ..base(&name) }, folder);
            }
        }
        "performance" => compare_modes(&gpu),
        "speed" => {
            for grains in [1_000_000, 2_000_000, 4_000_000] {
                let shot = Shot { look: Look { grains, ..look.clone() }, size: [2560, 1440], seconds: 1.5, ..base("speed") };
                println!("{grains:>8} grains at 1440p: {:.1} ms", run(&gpu, &shot, folder).gpu_ms);
            }
        }
        "checks" => {
            let full = run(&gpu, &base("full"), folder);
            let report = |name: &str, shot: Shot| {
                let r = run(&gpu, &shot, folder);
                println!("{name:<22} speed {:.3} ({:>4.0}% of normal)  kick ratio {:.2}", r.speed, r.speed / full.speed * 100.0, r.kick_ratio);
            };
            report("normal", base("full"));
            report("1% volume", Shot { volume: 0.01, ..base("quiet") });
            report("144 fps", Shot { fps: 144.0, seconds: 5.0, ..base("fast") });
            report("30 fps", Shot { fps: 30.0, ..base("slow") });
            report("hi-hats only", Shot { parts: &[Part::Hats], ..base("hats") });
            report("kicks only", Shot { parts: &[Part::Kick], ..base("kicks") });
            report("silence", Shot { parts: &[], ..base("silence") });
        }
        _ => return Err(format!("unknown test '{what}'")),
    }
    Ok(())
}

/// Draws every page of the controls over a moving picture.
/// Adds the startup entry and takes it away again. Leaves a real one alone.
fn startup_entry() -> Result<(), String> {
    use crate::startup::{enabled, set};
    if enabled() {
        return Err("Opening at startup is on, so there is nothing to test safely".to_owned());
    }
    set(true)?;
    let on = enabled();
    set(false)?;
    println!("switched on: {on}, off again: {}", !enabled());
    // Switching off twice is fine.
    set(false)
}

fn ui_pictures(gpu: &Gpu, folder: &Path) {
    use crate::audio::capture::{AppEntry, DeviceEntry, DeviceKey, Lists, Source, State, Status};
    use crate::presets::store::{Settings, Store, EACH_SCREEN};
    use crate::render::paint::Painter;
    use crate::ui::overlay::{Popup, Tab, UiState, View};

    let size = [1600u32, 900];
    let track = testtrack::render(3.0, &Part::ALL);
    let mut analyzer = Analyzer::new();
    let mut features = Vec::new();
    analyzer.feed(&track, 3.0, |f| features.push(f));

    let device = |id: &str, name: &str, peak| DeviceEntry { key: DeviceKey { id: id.into(), name: name.into() }, is_default: false, peak };
    let app = |exe: &str, name: &str, peak| AppEntry { exe: exe.into(), name: name.into(), pid: 1, peak };
    let lists = Lists {
        outputs: vec![device("a", "Headphones (Demo Audio)", 0.2), device("b", "A device with a very long name (Virtual Audio Device Number Two)", 0.0)],
        inputs: vec![device("c", "Microphone (Demo Audio)", 0.0)],
        apps: vec![app("Spotify.exe", "Spotify", 0.3), app("firefox.exe", "Firefox", 0.0)],
    };
    let monitors = ["Left monitor".to_owned(), "Right monitor".to_owned()];
    let (mut store, mut settings) = Store::open(std::env::temp_dir().join("chladni-ui-pictures"));
    store.presets.retain(|p| p.built_in);
    settings = Settings { look: store.presets[0].look.clone(), ..settings };

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ui"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    type Setup = fn(&mut UiState, &mut Settings, &mut Status);
    let pages: [(&str, usize, Setup); 12] = [
        ("sound", 0, |_, _, _| {}),
        ("sources", 0, |u, _, _| u.sources_open = true),
        ("motion", 1, |u, _, _| u.tab = Tab::Motion),
        ("motion_more", 2, |u, _, _| (u.tab, u.motion_more) = (Tab::Motion, true)),
        ("look", 3, |u, s, _| {
            u.tab = Tab::Look;
            s.look.trails = 0.7;
        }),
        ("look_more", 4, |u, _, _| (u.tab, u.look_more) = (Tab::Look, true)),
        ("app", 0, |u, s, _| {
            u.tab = Tab::App;
            s.wallpaper_monitor = Some(EACH_SCREEN.to_owned());
        }),
        ("presets", 5, |u, _, _| u.popup = Some(Popup::Presets)),
        ("shuffle", 6, |u, s, _| {
            u.popup = Some(Popup::Shuffle);
            s.shuffle = true;
        }),
        ("wallpaper", 0, |u, _, _| u.popup = Some(Popup::Wallpaper)),
        ("fullscreen", 0, |u, _, _| u.popup = Some(Popup::Fullscreen)),
        ("save", 7, |u, _, s| {
            u.open_save("Ink");
            u.say("Saved as My look");
            s.state = State::Deaf;
        }),
    ];
    for (name, preset, setup) in pages {
        let ctx = egui::Context::default();
        let mut ui = UiState::new(&ctx);
        let mut painter = Painter::new(gpu, format);
        let mut status = Status { state: State::Hearing, what: "Headphones (Demo Audio)".into() };
        settings.look = store.presets[preset].look.clone();
        settings.shuffle = false;
        settings.source = if name == "motion" { Source::App("Spotify.exe".into()) } else { Source::Auto };
        setup(&mut ui, &mut settings, &mut status);
        let mut scene = Scene::new(gpu);
        scene.resize(gpu, size);
        let mut motion = Motion::default();
        for i in 0..150 {
            let t = i as f64 / 60.0;
            let sound = features[features.partition_point(|f| f.time <= t).max(1) - 1];
            let grains = settings.look.grains;
            let plan = motion.advance(1.0 / 60.0, &sound, &settings.look, size, grains);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            scene.simulate(gpu, &mut encoder, &plan);
            if i > 120 {
                scene.show(gpu, &mut encoder, &Output { view: &view, format, size }, 0);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32))),
                    time: Some(t),
                    ..Default::default()
                };
                let mut look = settings.look.clone();
                let modified = look != store.presets[preset].look;
                let output = ctx.run_ui(input, |root| {
                    let mut v = View {
                        look: &mut look,
                        settings: &mut settings,
                        presets: &store.presets,
                        current: Some(preset),
                        modified,
                        lists: &lists,
                        status: &status,
                        bars: &analyzer.bars,
                        note_hz: sound.bass_hz,
                        presence: 1.0,
                        fullscreen: false,
                        wallpaper: name == "wallpaper",
                        at_startup: true,
                        monitors: &monitors,
                        screen: None,
                        recording: (name == "sources").then_some(75.0),
                        fps: 60.0,
                        gpu_ms: 4.8,
                        grains,
                    };
                    ui.draw(root, &mut v, 1.0 / 60.0);
                });
                painter.paint(gpu, &mut encoder, &view, size, &ctx, output);
            }
            gpu.queue.submit([encoder.finish()]);
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let rgba = readback::read_picture(gpu, &target);
        let _ = readback::save_png(&folder.join(format!("ui_{name}.png")), &rgba, size[0], size[1]);
    }
}

/// Card time with performance mode off and on. The two take turns every few
/// frames, so a card that changes its clock speed treats both the same.
fn compare_modes(gpu: &Gpu) {
    let sound = Features { bass: 0.7, bass_hz: 55.0, mid_hz: 500.0, presence: 1.0, ..Default::default() };
    let size_of = |grain_size| Look { grain_size, ..Look::default() };
    let cases = [
        ("1M grains, 1440p", Look::default(), [2560u32, 1440]),
        ("4M grains, 1440p", Look { grains: 4_000_000, ..Look::default() }, [2560, 1440]),
        ("1M grains, 1080p", Look::default(), [1920, 1080]),
        ("1M grains, 4480x1440", Look::default(), [4480, 1440]),
        ("1M big grains, 1440p", size_of(2.0), [2560, 1440]),
    ];
    println!("{:<22} {:>17}  {:>17}", "milliseconds", "sand off -> on", "light off -> on");
    for (name, look, size) in cases {
        let mut scene = Scene::new(gpu);
        scene.resize(gpu, size);
        let mut motion = Motion::default();
        let mut found: [Vec<(f32, f32)>; 2] = Default::default();
        for i in 0..320 {
            scene.performance = i / 8 % 2 == 1;
            let plan = motion.advance(1.0 / 60.0, &sound, &look, size, look.grains);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let slot = scene.simulate(gpu, &mut encoder, &plan);
            gpu.queue.submit([encoder.finish()]);
            if let (Some(t), Some(slot)) = (&scene.timer, slot) {
                t.collect(slot);
            }
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            if let (true, Some(t)) = (i >= 64, &scene.timer) {
                let sand = t.sand_milliseconds();
                found[scene.performance as usize].push((sand, t.milliseconds() - sand));
            }
        }
        // The lower quarter: other programs can only make it look slower.
        let usual = |mode: usize, part: fn(&(f32, f32)) -> f32| {
            let mut all: Vec<f32> = found[mode].iter().map(part).collect();
            all.sort_by(f32::total_cmp);
            all[all.len() / 4]
        };
        println!("{name:<22} {:>7.2} -> {:>5.2}   {:>7.2} -> {:>5.2}", usual(0, |p| p.0), usual(1, |p| p.0), usual(0, |p| p.1), usual(1, |p| p.1));
    }
}

/// Finds what each part of a frame costs by leaving parts out.
fn costs(gpu: &Gpu) {
    let cases = [(1_000_000u32, [2560u32, 1440]), (4_000_000, [2560, 1440]), (1_000_000, [4480, 1440]), (1_000_000, [2240, 720])];
    for ((grains, full), performance) in cases.into_iter().flat_map(|c| [(c, false), (c, true)]) {
        let mut scene = Scene::new(gpu);
        scene.performance = performance;
        let mut motion = Motion::default();
        let look = Look { grains, ..Look::default() };
        let sound = Features { bass: 0.7, bass_hz: 55.0, mid_hz: 500.0, presence: 1.0, ..Default::default() };
        // Milliseconds for one kind of frame, the middle one of many.
        let mut time = |scene: &mut Scene, size: [u32; 2], grains: u32, steps: u32| {
            scene.resize(gpu, size);
            let mut all = Vec::new();
            for _ in 0..90 {
                let mut plan = motion.advance(1.0 / 60.0, &sound, &look, size, grains);
                plan.steps = steps;
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                let slot = scene.simulate(gpu, &mut encoder, &plan);
                gpu.queue.submit([encoder.finish()]);
                if let (Some(t), Some(slot)) = (&scene.timer, slot) {
                    t.collect(slot);
                }
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                all.push(scene.timer.as_ref().map_or(0.0, |t| t.milliseconds()));
            }
            all.sort_by(f32::total_cmp);
            all[all.len() / 2]
        };
        for _ in 0..3 {
            time(&mut scene, full, grains, 2);
        }
        let two = time(&mut scene, full, grains, 2);
        let one = time(&mut scene, full, grains, 1);
        let none = time(&mut scene, full, grains, 0);
        let empty = time(&mut scene, full, 1, 0);
        let plate = time(&mut scene, [64, 36], 1, 0);
        let mode = if performance { ", performance mode" } else { "" };
        println!("{grains} grains at {}x{}, 60 fps{mode}: {two:.2} ms in total", full[0], full[1]);
        println!("  plate pattern           {plate:.2}");
        println!("  trails and glow         {:.2}", empty - plate);
        println!("  drawing the grains      {:.2}", none - empty);
        println!("  moving them, two steps  {:.2} (first {:.2}, second {:.2})", two - none, one - none, two - one);
    }
}
