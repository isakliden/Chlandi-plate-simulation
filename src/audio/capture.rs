//! Listening to the PC.
//!
//! Two threads. The scout looks around a few times a second: which outputs
//! exist, which apps are making sound, what we should be listening to. The
//! listener keeps one stream open on whatever the scout picked and feeds the
//! analyzer. If a device disappears or an app restarts, the scout points the
//! listener somewhere else and nothing needs a click.

use super::analysis::{Analyzer, Features, BARS, RATE};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wasapi::{AudioClient, Device, DeviceEnumerator, Direction, SampleType, SessionState, StreamMode, WaveFormat};
use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

type Res<T> = Result<T, Box<dyn Error>>;

/// How much analysis history is kept, which also limits the sync delay.
const HISTORY_SECONDS: f64 = 1.5;
/// A peak below this counts as "no sound" when choosing an output.
const AUDIBLE: f32 = 0.0002;

/// What the user asked to listen to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Whichever output is playing something.
    #[default]
    Auto,
    /// One program, by file name, e.g. `Spotify.exe`.
    App(String),
    Output(DeviceKey),
    Input(DeviceKey),
}

/// Windows renumbers devices ("2- Headset"), so both id and name are kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceKey {
    pub id: String,
    pub name: String,
}

impl DeviceKey {
    fn matches(&self, other: &DeviceKey) -> bool {
        self.id == other.id || plain_name(&self.name) == plain_name(&other.name)
    }
}

/// Drops the "2- " that Windows adds when a device is plugged in again.
pub fn plain_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find('(') {
        let (head, tail) = rest.split_at(at + 1);
        out.push_str(head);
        let digits = tail.chars().take_while(char::is_ascii_digit).count();
        rest = if digits > 0 && tail[digits..].starts_with("- ") {
            &tail[digits + 2..]
        } else {
            tail
        };
    }
    out.push_str(rest);
    out
}

#[derive(Clone, Debug)]
pub struct DeviceEntry {
    pub key: DeviceKey,
    pub is_default: bool,
    pub peak: f32,
}

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub exe: String,
    pub name: String,
    pub pid: u32,
    pub peak: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Lists {
    pub outputs: Vec<DeviceEntry>,
    pub inputs: Vec<DeviceEntry>,
    pub apps: Vec<AppEntry>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Starting,
    Hearing,
    Silent,
    /// The chosen app is not running or has no sound open.
    WaitingForApp,
    /// The chosen device is not there.
    Missing,
    /// The chosen output shows sound on its meter but hands over silence.
    /// SteelSeries Sonar's virtual outputs do this.
    Deaf,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub state: State,
    /// Friendly name of what we listen to.
    pub what: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    None,
    Output(DeviceKey),
    Input(DeviceKey),
    App { pid: u32, name: String },
}

/// Stereo sound for the video recorder, with the time of its last sample.
pub type Tap = Sender<(f64, Vec<f32>)>;

struct Shared {
    epoch: Instant,
    source: Mutex<Source>,
    target: Mutex<Target>,
    status: Mutex<Status>,
    lists: Mutex<Lists>,
    history: Mutex<VecDeque<Features>>,
    bars: Mutex<[f32; BARS]>,
    tap: Mutex<Option<Tap>>,
    /// Outputs found to be [`State::Deaf`], and when.
    deaf: Mutex<Vec<(String, Instant)>>,
    scout_now: AtomicBool,
    asleep: AtomicBool,
    quit: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Listener {
    shared: Arc<Shared>,
}

impl Listener {
    pub fn start(source: Source) -> Self {
        let shared = Arc::new(Shared {
            epoch: Instant::now(),
            source: Mutex::new(source),
            target: Mutex::new(Target::None),
            status: Mutex::default(),
            lists: Mutex::default(),
            history: Mutex::default(),
            bars: Mutex::new([0.0; BARS]),
            tap: Mutex::default(),
            deaf: Mutex::default(),
            scout_now: AtomicBool::new(true),
            asleep: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        });
        for (name, body) in [("scout", scout as fn(&Shared)), ("listener", listen)] {
            let shared = Arc::clone(&shared);
            let _ = std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    let _ = wasapi::initialize_mta().ok();
                    body(&shared);
                });
        }
        Self { shared }
    }

    /// The clock used in [`Features::time`].
    pub fn now(&self) -> f64 {
        self.shared.epoch.elapsed().as_secs_f64()
    }

    pub fn source(&self) -> Source {
        lock(&self.shared.source).clone()
    }

    pub fn set_source(&self, source: Source) {
        *lock(&self.shared.source) = source;
        self.shared.scout_now.store(true, Ordering::Relaxed);
    }

    /// Stops listening while nobody looks. An open sound stream also keeps
    /// the PC from going to sleep.
    pub fn set_asleep(&self, asleep: bool) {
        if self.shared.asleep.swap(asleep, Ordering::Relaxed) && !asleep {
            self.shared.scout_now.store(true, Ordering::Relaxed);
        }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    pub fn lists(&self) -> Lists {
        lock(&self.shared.lists).clone()
    }

    pub fn bars(&self) -> [f32; BARS] {
        *lock(&self.shared.bars)
    }

    pub fn set_tap(&self, tap: Option<Tap>) {
        *lock(&self.shared.tap) = tap;
    }

    /// What the sound was doing at `time`.
    pub fn at(&self, time: f64) -> Features {
        let history = lock(&self.shared.history);
        let i = history.partition_point(|f| f.time <= time);
        match (i.checked_sub(1).and_then(|k| history.get(k)), history.get(i)) {
            (Some(a), Some(b)) => blend(a, b, time),
            (Some(a), None) => *a,
            (None, Some(b)) => Features { bass: 0.0, mid: 0.0, high: 0.0, presence: 0.0, ..*b },
            (None, None) => Features { bass_hz: 60.0, mid_hz: 500.0, ..Default::default() },
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
    }
}

fn blend(a: &Features, b: &Features, time: f64) -> Features {
    let k = ((time - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0) as f32;
    let mix = |x: f32, y: f32| x + (y - x) * k;
    Features {
        time,
        bass: mix(a.bass, b.bass),
        mid: mix(a.mid, b.mid),
        high: mix(a.high, b.high),
        presence: mix(a.presence, b.presence),
        ..*a
    }
}

// ---------------------------------------------------------------- scout

fn scout(shared: &Shared) {
    let mut last_heard: Option<(DeviceKey, Instant)> = None;
    let mut wait = Duration::ZERO;
    while !shared.quit.load(Ordering::Relaxed) {
        if shared.asleep.load(Ordering::Relaxed) {
            *lock(&shared.target) = Target::None;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if wait > Duration::ZERO && !shared.scout_now.load(Ordering::Relaxed) {
            let nap = Duration::from_millis(50);
            std::thread::sleep(nap);
            wait = wait.saturating_sub(nap);
            continue;
        }
        shared.scout_now.store(false, Ordering::Relaxed);
        wait = Duration::from_millis(400);

        let lists = match look_around() {
            Ok(l) => l,
            Err(e) => {
                log(&format!("looking for audio devices failed: {e}"));
                continue;
            }
        };
        let source = lock(&shared.source).clone();
        let deaf: Vec<String> = {
            let mut deaf = lock(&shared.deaf);
            deaf.retain(|(_, since)| since.elapsed() < Duration::from_secs(120));
            deaf.iter().map(|(id, _)| id.clone()).collect()
        };
        let (target, missing) = choose(&source, &lists, &deaf, &mut last_heard);
        *lock(&shared.lists) = lists;
        if let Some(status) = missing {
            *lock(&shared.status) = status;
        }
        *lock(&shared.target) = target;
    }
}

fn look_around() -> Res<Lists> {
    let all = DeviceEnumerator::new()?;
    let mut lists = Lists::default();
    let own = std::process::id();
    for direction in [Direction::Render, Direction::Capture] {
        let default = all.get_default_device(direction).and_then(|d| d.get_id()).unwrap_or_default();
        for device in &all.get_device_collection(direction)? {
            let Ok(device) = device else { continue };
            let (Ok(id), Ok(name)) = (device.get_id(), device.get_friendlyname()) else { continue };
            let peak = device
                .get_audiometerinformation()
                .and_then(|m| m.get_peak_value())
                .unwrap_or(0.0);
            let entry = DeviceEntry { is_default: id == default, key: DeviceKey { id, name }, peak };
            if direction == Direction::Capture {
                lists.inputs.push(entry);
                continue;
            }
            lists.outputs.push(entry);
            // One odd device must not hide the others.
            let _ = add_apps(&device, own, &mut lists.apps);
        }
    }
    lists.outputs.sort_by_key(|d| (!d.is_default, d.key.name.clone()));
    lists.inputs.sort_by_key(|d| (!d.is_default, d.key.name.clone()));
    lists.apps.sort_by_key(|a| a.name.to_lowercase());
    Ok(lists)
}

fn add_apps(device: &Device, own: u32, apps: &mut Vec<AppEntry>) -> Res<()> {
    let sessions = device.get_iaudiosessionmanager()?.get_audiosessionenumerator()?;
    for session in &sessions {
        let session = session?;
        if session.get_state()? == SessionState::Expired {
            continue;
        }
        let pid = session.get_process_id().unwrap_or(0);
        if pid == 0 || pid == own {
            continue;
        }
        let Some(exe) = exe_name(pid) else { continue };
        if exe.eq_ignore_ascii_case("audiodg.exe") {
            continue; // Windows itself
        }
        let peak = session
            .get_audiometerinformation()
            .and_then(|m| m.get_peak_value())
            .unwrap_or(0.0);
        match apps.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&exe)) {
            // Several sessions of one program: keep the one making sound.
            Some(known) if peak > known.peak => {
                known.pid = pid;
                known.peak = peak;
            }
            Some(_) => {}
            None => apps.push(AppEntry { name: app_name(&exe), exe, pid, peak }),
        }
    }
    Ok(())
}

fn exe_name(pid: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: the buffer outlives the call and `len` is its real length.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
    }
    let path = String::from_utf16_lossy(&buffer[..len as usize]);
    path.rsplit(['\\', '/']).next().map(str::to_owned)
}

/// `spotify.exe` becomes `Spotify`.
pub fn app_name(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").or(exe.strip_suffix(".EXE")).unwrap_or(exe);
    let mut chars = stem.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn choose(source: &Source, lists: &Lists, deaf: &[String], last_heard: &mut Option<(DeviceKey, Instant)>) -> (Target, Option<Status>) {
    let missing = |state, what: &str| (Target::None, Some(Status { state, what: what.to_owned() }));
    match source {
        Source::App(exe) => match lists.apps.iter().find(|a| a.exe.eq_ignore_ascii_case(exe)) {
            Some(a) => (Target::App { pid: a.pid, name: a.name.clone() }, None),
            None => missing(State::WaitingForApp, &app_name(exe)),
        },
        Source::Output(key) => match lists.outputs.iter().find(|d| key.matches(&d.key)) {
            Some(d) => (Target::Output(d.key.clone()), None),
            None => missing(State::Missing, &key.name),
        },
        Source::Input(key) => match lists.inputs.iter().find(|d| key.matches(&d.key)) {
            Some(d) => (Target::Input(d.key.clone()), None),
            None => missing(State::Missing, &key.name),
        },
        Source::Auto => {
            let now = Instant::now();
            let usable = |d: &&DeviceEntry| !deaf.contains(&d.key.id);
            // Stay where we are while it plays, and through short pauses.
            if let Some((key, heard)) = last_heard {
                match lists.outputs.iter().filter(usable).find(|d| d.key.id == key.id) {
                    Some(d) if d.peak > AUDIBLE => {
                        *heard = now;
                        return (Target::Output(d.key.clone()), None);
                    }
                    Some(d) if now - *heard < Duration::from_millis(900) => {
                        return (Target::Output(d.key.clone()), None);
                    }
                    _ => {}
                }
            }
            // Otherwise the default output if it plays, else the loudest one.
            let playing = lists
                .outputs
                .iter()
                .filter(usable)
                .filter(|d| d.peak > AUDIBLE)
                .max_by(|a, b| (a.is_default, a.peak).partial_cmp(&(b.is_default, b.peak)).unwrap_or(std::cmp::Ordering::Equal));
            if let Some(d) = playing {
                *last_heard = Some((d.key.clone(), now));
                return (Target::Output(d.key.clone()), None);
            }
            // Nothing plays anywhere: stay put if possible.
            let stay = last_heard
                .as_ref()
                .and_then(|(key, _)| lists.outputs.iter().filter(usable).find(|d| d.key.id == key.id));
            match stay.or(lists.outputs.iter().find(usable)) {
                Some(d) => (Target::Output(d.key.clone()), None),
                None => missing(State::Missing, "No audio output found"),
            }
        }
    }
}

// ------------------------------------------------------------- listener

fn listen(shared: &Shared) {
    let mut analyzer = Analyzer::new();
    let mut fed_until = 0.0f64;
    while !shared.quit.load(Ordering::Relaxed) {
        let target = lock(&shared.target).clone();
        if target == Target::None && shared.asleep.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if target == Target::None {
            fill_silence(shared, &mut analyzer, &mut fed_until);
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        if let Err(e) = listen_to(&target, shared, &mut analyzer, &mut fed_until) {
            log(&format!("listening to {target:?} failed: {e}"));
            *lock(&shared.status) = Status { state: State::Failed, what: target.name().to_owned() };
            shared.scout_now.store(true, Ordering::Relaxed);
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until && !shared.quit.load(Ordering::Relaxed) {
                fill_silence(shared, &mut analyzer, &mut fed_until);
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    }
}

impl Target {
    fn name(&self) -> &str {
        match self {
            Target::None => "",
            Target::Output(k) | Target::Input(k) => &k.name,
            Target::App { name, .. } => name,
        }
    }
}

fn open(target: &Target) -> Res<AudioClient> {
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None);
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
    let mut client = match target {
        Target::App { pid, .. } => AudioClient::new_application_loopback_client(*pid, true)?,
        Target::Output(key) | Target::Input(key) => {
            DeviceEnumerator::new()?.get_device(&key.id)?.get_iaudioclient()?
        }
        Target::None => return Err("nothing to open".into()),
    };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    Ok(client)
}

/// Runs until the scout changes the target (Ok) or the stream breaks (Err).
fn listen_to(target: &Target, shared: &Shared, analyzer: &mut Analyzer, fed_until: &mut f64) -> Res<()> {
    let client = open(target)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    analyzer.forget_level();

    let mut bytes: VecDeque<u8> = VecDeque::new();
    let mut stereo: Vec<f32> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    let mut last_sound: Option<Instant> = None;
    let mut last_check = Instant::now();
    // The device's own meter, to notice outputs that hide their sound.
    let meter = match target {
        Target::Output(key) => DeviceEnumerator::new()?.get_device(&key.id)?.get_audiometerinformation().ok(),
        _ => None,
    };
    let (mut heard_peak, mut meter_peak, mut compared) = (0.0f32, 0.0f32, 0);
    let mut deaf = false;

    while !shared.quit.load(Ordering::Relaxed) {
        let _ = event.wait_for_event(15);
        bytes.clear();
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            capture.read_from_device_to_deque(&mut bytes)?;
        }

        if bytes.is_empty() {
            fill_silence(shared, analyzer, fed_until);
        } else {
            stereo.clear();
            stereo.extend(
                bytes
                    .make_contiguous()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b)),
            );
            mono.clear();
            mono.extend(stereo.as_chunks::<2>().0.iter().map(|[l, r]| (l + r) * 0.5));
            let peak = stereo.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            heard_peak = heard_peak.max(peak);
            if peak > AUDIBLE {
                last_sound = Some(Instant::now());
            }
            let now = shared.epoch.elapsed().as_secs_f64();
            feed(shared, analyzer, &mono, now);
            *fed_until = now;
            let mut tap = lock(&shared.tap);
            if let Some(sender) = tap.as_ref() {
                if sender.send((now, stereo.clone())).is_err() {
                    *tap = None;
                }
            }
        }

        if last_check.elapsed() > Duration::from_millis(60) {
            last_check = Instant::now();
            if *lock(&shared.target) != *target {
                break;
            }
            if let Some(m) = &meter {
                meter_peak = meter_peak.max(m.get_peak_value().unwrap_or(0.0));
                compared += 1;
                if compared >= 8 {
                    if meter_peak > 0.002 {
                        deaf = heard_peak < meter_peak * 0.02;
                        let mut known = lock(&shared.deaf);
                        if let (true, Target::Output(key)) = (deaf, target) {
                            known.retain(|(id, _)| *id != key.id);
                            known.push((key.id.clone(), Instant::now()));
                            shared.scout_now.store(true, Ordering::Relaxed);
                        }
                    }
                    (heard_peak, meter_peak, compared) = (0.0, 0.0, 0);
                }
            }
            let hearing = last_sound.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
            let state = if deaf {
                State::Deaf
            } else if hearing {
                State::Hearing
            } else {
                State::Silent
            };
            *lock(&shared.status) = Status { state, what: target.name().to_owned() };
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

/// Windows sends nothing at all while nothing plays, so silence has to be
/// filled in for levels to fall back to zero.
fn fill_silence(shared: &Shared, analyzer: &mut Analyzer, fed_until: &mut f64) {
    let now = shared.epoch.elapsed().as_secs_f64();
    let gap = now - *fed_until;
    if gap > 0.045 {
        let end = now - 0.02;
        let samples = ((end - *fed_until) * RATE as f64).min(RATE as f64 * 0.5) as usize;
        feed(shared, analyzer, &vec![0.0; samples], end);
        *fed_until = end;
    }
}

fn feed(shared: &Shared, analyzer: &mut Analyzer, mono: &[f32], end: f64) {
    let mut fresh = Vec::with_capacity(mono.len() / super::analysis::HOP + 1);
    analyzer.feed(mono, end, |f| fresh.push(f));
    if fresh.is_empty() {
        return;
    }
    let mut history = lock(&shared.history);
    for mut f in fresh {
        // Times must never run backwards, or lookups would misbehave.
        if let Some(last) = history.back() {
            f.time = f.time.max(last.time + 1e-6);
        }
        history.push_back(f);
    }
    while history.front().is_some_and(|f| f.time < end - HISTORY_SECONDS) {
        history.pop_front();
    }
    drop(history);
    *lock(&shared.bars) = analyzer.bars;
}

pub fn log(message: &str) {
    eprintln!("[sound] {message}");
}

// --------------------------------------------------------- test playback

/// Plays the generated loop on an output, for testing the live path.
pub fn play_test_track(seconds: f64, volume: f32, output: Option<&str>) -> Res<()> {
    wasapi::initialize_mta().ok()?;
    let all = DeviceEnumerator::new()?;
    let device = match output {
        Some(part) => (&all.get_device_collection(Direction::Render)?)
            .into_iter()
            .flatten()
            .find(|d| d.get_friendlyname().is_ok_and(|n| n.contains(part)))
            .ok_or("no output with that name")?,
        None => all.get_default_device(Direction::Render)?,
    };
    println!("playing on {}", device.get_friendlyname()?);
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None);
    let mut client = device.get_iaudioclient()?;
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
    client.initialize_client(&format, Direction::Render, mode, None)?;
    let event = client.set_get_eventhandle()?;
    let render = client.get_audiorenderclient()?;
    let bytes: Vec<u8> = super::testtrack::render(seconds, &super::testtrack::Part::ALL)
        .iter()
        .flat_map(|s| {
            let b = (s * volume).to_le_bytes();
            [b, b].concat()
        })
        .collect();
    let mut at = 0;
    client.start_stream()?;
    while at < bytes.len() {
        let frames = client.get_available_space_in_frames()? as usize;
        let n = (frames * 8).min(bytes.len() - at);
        render.write_to_device(&bytes[at..at + n], None)?;
        at += n;
        event.wait_for_event(1000)?;
    }
    client.stop_stream()?;
    Ok(())
}

/// Prints what every output delivers for a moment (hidden `--probe` switch).
pub fn probe() -> Res<()> {
    wasapi::initialize_mta().ok()?;
    let lists = look_around()?;
    let mut targets: Vec<Target> = lists.outputs.iter().map(|d| Target::Output(d.key.clone())).collect();
    targets.extend(lists.apps.iter().map(|a| Target::App { pid: a.pid, name: a.name.clone() }));
    // Side by side, so all rows describe the same moment.
    std::thread::scope(|s| {
        for t in &targets {
            s.spawn(move || {
                let _ = wasapi::initialize_mta().ok();
                match probe_one(t) {
                    Ok(line) => println!("{:<72} {line}", t.name()),
                    Err(e) => println!("{:<72} error: {e}", t.name()),
                }
            });
        }
    });
    Ok(())
}

fn probe_one(target: &Target) -> Res<String> {
    let client = open(target)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    let meter = match target {
        Target::Output(k) => DeviceEnumerator::new()?.get_device(&k.id)?.get_audiometerinformation().ok(),
        _ => None,
    };
    let (mut packets, mut frames, mut silent, mut events, mut peak, mut meter_peak) = (0, 0usize, 0, 0, 0.0f32, 0.0f32);
    let end = Instant::now() + Duration::from_secs(3);
    let mut bytes = VecDeque::new();
    while Instant::now() < end {
        events += event.wait_for_event(15).is_ok() as u32;
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            bytes.clear();
            let info = capture.read_from_device_to_deque(&mut bytes)?;
            packets += 1;
            silent += info.flags.silent as u32;
            frames += bytes.len() / 8;
            for b in bytes.make_contiguous().as_chunks::<4>().0 {
                peak = peak.max(f32::from_le_bytes(*b).abs());
            }
        }
        meter_peak = meter_peak.max(meter.as_ref().and_then(|m| m.get_peak_value().ok()).unwrap_or(0.0));
    }
    Ok(format!("events {events} packets {packets} (silent {silent}) frames {frames} peak {peak:.4} meter {meter_peak:.4}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str, is_default: bool, peak: f32) -> DeviceEntry {
        DeviceEntry { key: DeviceKey { id: name.into(), name: name.into() }, is_default, peak }
    }

    #[test]
    fn renumbered_device_is_still_found() {
        assert_eq!(plain_name("Headphones (2- Crusher ANC 2)"), "Headphones (Crusher ANC 2)");
        assert_eq!(plain_name("Headphones (Crusher ANC 2)"), "Headphones (Crusher ANC 2)");
        assert_eq!(plain_name("Digital Audio (S/PDIF) (High Definition)"), "Digital Audio (S/PDIF) (High Definition)");
    }

    #[test]
    fn auto_follows_the_output_with_sound() {
        let mut heard = None;
        let mut lists = Lists { outputs: vec![output("A", true, 0.0), output("B", false, 0.3)], ..Default::default() };
        let pick = |l: &Lists, h: &mut _| choose(&Source::Auto, l, &[], h).0;
        assert_eq!(pick(&lists, &mut heard), Target::Output(lists.outputs[1].key.clone()));
        // Both play: no jumping while the current one is fine.
        lists.outputs[0].peak = 0.5;
        assert_eq!(pick(&lists, &mut heard), Target::Output(lists.outputs[1].key.clone()));
        // The current one is unplugged: move at once.
        lists.outputs.remove(1);
        assert_eq!(pick(&lists, &mut heard), Target::Output(lists.outputs[0].key.clone()));
    }

    #[test]
    fn auto_skips_an_output_that_hides_its_sound() {
        let lists = Lists { outputs: vec![output("Sonar", true, 0.6), output("Headphones", false, 0.01)], ..Default::default() };
        let target = choose(&Source::Auto, &lists, &["Sonar".to_owned()], &mut None).0;
        assert_eq!(target, Target::Output(lists.outputs[1].key.clone()));
    }

    #[test]
    fn missing_app_waits_instead_of_hearing_everything() {
        let lists = Lists { outputs: vec![output("A", true, 0.5)], ..Default::default() };
        let (target, status) = choose(&Source::App("spotify.exe".into()), &lists, &[], &mut None);
        assert_eq!(target, Target::None);
        let status = status.unwrap();
        assert_eq!((status.state, status.what.as_str()), (State::WaitingForApp, "Spotify"));
    }
}
