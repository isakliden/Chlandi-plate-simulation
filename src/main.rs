// No console window. Test output still arrives when it is redirected.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod presets;
mod record;
mod render;
mod selftest;
mod shuffle;
mod sim;
mod tray;
mod ui;
mod wallpaper;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: f64| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    match args.first().map(String::as_str) {
        Some("--play-test") => {
            if let Err(e) = audio::capture::play_test_track(num(1, 5.0), num(2, 0.1) as f32, args.get(3).map(String::as_str)) {
                eprintln!("{e}");
            }
        }
        Some("--probe") => println!("{:?}", audio::capture::probe()),
        Some("--test") => {
            let folder = std::path::PathBuf::from("test-output");
            if let Err(e) = selftest::main(args.get(1).map_or("look", String::as_str), &folder) {
                eprintln!("{e}");
            }
        }
        Some("--listen") => listen(num(1, 5.0), args.get(2)),
        _ => {
            // "--data-dir <folder>" keeps a second set of settings, e.g. for a test.
            let folder = args.iter().position(|a| a == "--data-dir").and_then(|i| args.get(i + 1));
            if folder.is_none() && app::wake_other() {
                return;
            }
            let folder = folder.map_or_else(presets::store::Store::default_folder, std::path::PathBuf::from);
            let has = |name: &str| args.iter().any(|a| a == name);
            if let Err(e) = app::run(folder, has("--stats"), has("--never-pause")) {
                eprintln!("{e}");
                show_error(&e);
            }
        }
    }
}

fn show_error(message: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), w!("Chladni"), MB_ICONERROR);
    }
}

fn listen(seconds: f64, app: Option<&String>) {
    use audio::capture::{Listener, Source};
    let l = Listener::start(app.map_or(Source::Auto, |a| Source::App(a.clone())));
    while l.now() < seconds {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let (f, s) = (l.at(l.now()), l.status());
        println!("{:5.2}s {:?} '{}' bass {:.2} mid {:.2} high {:.2} kicks {:.2} note {:.0} Hz age {:.0} ms", l.now(), s.state, s.what, f.bass, f.mid, f.high, f.kick_total, f.bass_hz, (l.now() - f.time) * 1000.0);
    }
    let lists = l.lists();
    for d in &lists.outputs { println!("out  {} default={} peak={:.4}", d.key.name, d.is_default, d.peak); }
    for a in &lists.apps { println!("app  {} ({}) pid {} peak={:.4}", a.name, a.exe, a.pid, a.peak); }
}
