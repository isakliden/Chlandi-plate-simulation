//! Records the picture and its sound to an MP4 file.
//!
//! The picture is turned into video format on the graphics card, copied out a
//! few frames later so that drawing never waits, and handed to the video chip
//! through Windows' own encoder.

use crate::render::{gpu::Gpu, scene::Output, scene::Scene};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

const FPS: u32 = 60;
const RATE: u32 = 48_000;
/// Copies in flight between the graphics card and memory.
const RING: usize = 6;
/// Fine grain is hard to compress, so this is generous.
const BITS_PER_PIXEL: f64 = 0.22;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

struct Picture {
    /// Position on the 60 per second grid.
    index: u64,
    data: Vec<u8>,
}

struct Slot {
    buffer: wgpu::Buffer,
    busy: Arc<AtomicBool>,
}

pub struct Recorder {
    size: [u32; 2],
    texture: wgpu::TextureView,
    convert: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    packed: wgpu::Buffer,
    slots: Vec<Slot>,
    next_slot: usize,
    pending: Option<(usize, u64)>,
    pictures: Option<SyncSender<Picture>>,
    writer: Option<JoinHandle<Result<(), String>>>,
    /// When the first picture was taken, on the listener's clock.
    begin: Arc<OnceLock<f64>>,
    last_index: Option<u64>,
    pub seconds: f32,
    lost: Arc<AtomicU32>,
    path: PathBuf,
}

pub type Sound = Receiver<(f64, Vec<f32>)>;

pub struct Finished {
    pub path: PathBuf,
    pub lost: u32,
}

impl Recorder {
    pub fn start(gpu: &Gpu, size: [u32; 2], sound: Sound, folder: &Path) -> Result<Self, String> {
        // H.264 goes up to 4096 wide and needs even sizes.
        let shrink = (4096.0 / size[0] as f64).min(2304.0 / size[1] as f64).min(1.0);
        let size = [((size[0] as f64 * shrink) as u32 & !3).max(64), ((size[1] as f64 * shrink) as u32 & !1).max(64)];
        std::fs::create_dir_all(folder).map_err(|e| format!("The folder for videos cannot be made: {e}"))?;
        let path = folder.join(format!("Chladni {}.mp4", timestamp()));

        let (pictures, from_gpu) = sync_channel::<Picture>(24);
        let (ready, is_ready) = channel();
        let file = path.clone();
        let begin = Arc::new(OnceLock::new());
        let begun = Arc::clone(&begin);
        let writer = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || write_file(&file, size, &begun, &from_gpu, &sound, &ready))
            .map_err(|e| e.to_string())?;
        match is_ready.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("The video encoder did not start".into()),
        }

        let device = &gpu.device;
        let texture = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("video frame"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let bytes = size[0] as u64 * size[1] as u64 * 3 / 2;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some("video"), size: bytes, usage, mapped_at_creation: false })
        };
        let packed = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let module = device.create_shader_module(wgpu::include_wgsl!("render/shaders/nv12.wgsl"));
        let convert = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("nv12"),
            layout: None,
            module: &module,
            entry_point: Some("convert"),
            compilation_options: Default::default(),
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nv12"),
            layout: &convert.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&texture) },
                wgpu::BindGroupEntry { binding: 1, resource: packed.as_entire_binding() },
            ],
        });
        let slots = (0..RING)
            .map(|_| Slot { buffer: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST), busy: Arc::default() })
            .collect();
        Ok(Self {
            size,
            texture,
            convert,
            group,
            packed,
            slots,
            next_slot: 0,
            pending: None,
            pictures: Some(pictures),
            writer: Some(writer),
            begin,
            last_index: None,
            seconds: 0.0,
            lost: Arc::default(),
            path,
        })
    }

    /// Adds this frame if its turn has come. `time` is when its sound was
    /// heard; `output` is a slot for [`Scene::show`].
    pub fn add(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, scene: &mut Scene, time: f64, output: usize) {
        let begin = *self.begin.get_or_init(|| time);
        let Some(index) = next_index((time - begin) * FPS as f64, self.last_index) else { return };
        self.seconds = index as f32 / FPS as f32;
        self.last_index = Some(index);

        let slot = self.next_slot;
        if self.slots[slot].busy.load(Ordering::Acquire) {
            self.lost.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.next_slot = (slot + 1) % RING;
        scene.show(gpu, encoder, &Output { view: &self.texture, format: FORMAT, size: self.size }, output);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.convert);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups((self.size[0] / 4).div_ceil(8), (self.size[1] / 2).div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&self.packed, 0, &self.slots[slot].buffer, 0, self.packed.size());
        self.slots[slot].busy.store(true, Ordering::Release);
        self.pending = Some((slot, index));
    }

    /// Call after the commands were submitted.
    pub fn collect(&mut self) {
        let Some((slot, index)) = self.pending.take() else { return };
        let Some(pictures) = self.pictures.clone() else { return };
        let (buffer, busy) = (self.slots[slot].buffer.clone(), Arc::clone(&self.slots[slot].busy));
        let lost = Arc::clone(&self.lost);
        self.slots[slot].buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            if result.is_ok() {
                if let Ok(view) = buffer.get_mapped_range(..) {
                    let picture = Picture { index, data: view.to_vec() };
                    if let Err(TrySendError::Full(_)) = pictures.try_send(picture) {
                        lost.fetch_add(1, Ordering::Relaxed);
                    }
                }
                buffer.unmap();
            }
            busy.store(false, Ordering::Release);
        });
    }

    /// True if the encoder gave up, e.g. because the disk is full.
    pub fn broken(&self) -> bool {
        self.writer.as_ref().is_some_and(|w| w.is_finished())
    }

    pub fn finish(mut self, gpu: &Gpu) -> Result<Finished, String> {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        self.pictures = None;
        let result = self.writer.take().map_or(Ok(()), |w| w.join().unwrap_or(Err("The video encoder crashed".into())));
        result.map(|()| Finished { path: self.path.clone(), lost: self.lost.load(Ordering::Relaxed) })
    }
}

/// Which place in the video a picture taken at `at` (counted in frames) gets,
/// or none if it is too early. A monitor that is slightly off 60 Hz must not
/// cause doubled and missing frames, so small differences are ignored.
fn next_index(at: f64, last: Option<u64>) -> Option<u64> {
    let Some(last) = last else { return Some(0) };
    let next = last + 1;
    let late = at - next as f64;
    match late {
        x if x < -0.45 => None,
        x if x < 1.0 => Some(next),
        _ => Some(at.round() as u64),
    }
}

/// `Videos\Chladni`, wherever Windows keeps the user's videos.
pub fn default_folder() -> PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let videos = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let path = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            path
        })
    };
    videos.map_or_else(|| PathBuf::from("."), PathBuf::from).join("Chladni")
}

fn timestamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

// ------------------------------------------------------- encoder thread

const TICKS: u64 = 10_000_000;

fn write_file(
    path: &Path,
    size: [u32; 2],
    begin: &OnceLock<f64>,
    pictures: &Receiver<Picture>,
    sound: &Sound,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let started = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        // First choice is the video chip; the slow fallback still works.
        let file = started.and_then(|()| File::open(path, size, true).or_else(|_| File::open(path, size, false)));
        let mut file = match file {
            Ok(f) => {
                eprintln!("[video] encoder: {}", encoder_name(&f.writer, f.video).as_deref().unwrap_or("processor"));
                let _ = ready.send(Ok(()));
                f
            }
            Err(e) => {
                let _ = ready.send(Err(format!("This PC cannot encode the video: {}", e.message())));
                return Ok(());
            }
        };
        let result = run(&mut file, begin, pictures, sound);
        let closed = file.writer.Finalize();
        drop(file);
        let _ = MFShutdown();
        result.and(closed).map_err(|e| format!("The video could not be written: {}", e.message()))
    }
}

struct File {
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
    /// Audio frames written so far.
    heard: u64,
}

unsafe fn run(file: &mut File, begin: &OnceLock<f64>, pictures: &Receiver<Picture>, sound: &Sound) -> windows::core::Result<()> {
    let mut end = 0;
    // Pictures set the pace. The channel closes when recording stops.
    let mut start = 0.0;
    while let Ok(picture) = pictures.recv() {
        start = begin.get().copied().unwrap_or(start);
        file.add_picture(&picture)?;
        end = (picture.index + 1) * RATE as u64 / FPS as u64;
        for (t, samples) in sound.try_iter() {
            file.add_sound(t - start, &samples, u64::MAX)?;
        }
        // While nothing plays Windows sends nothing, so fill in silence.
        file.add_silence(end.saturating_sub(RATE as u64 / 2))?;
    }
    for (t, samples) in sound.try_iter() {
        file.add_sound(t - start, &samples, end)?;
    }
    file.add_silence(end)
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

impl File {
    unsafe fn open(path: &Path, size: [u32; 2], hardware: bool) -> windows::core::Result<Self> {
        let mut options = None;
        MFCreateAttributes(&mut options, 3)?;
        let options = options.ok_or_else(windows::core::Error::empty)?;
        options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware as u32)?;
        options.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &options)?;

        let kind = |major: &GUID, sub: &GUID| -> windows::core::Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            Ok(t)
        };
        let video_type = |sub: &GUID| -> windows::core::Result<IMFMediaType> {
            let t = kind(&MFMediaType_Video, sub)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pair(size[0], size[1]))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            Ok(t)
        };
        let out = video_type(&MFVideoFormat_H264)?;
        let bits = size[0] as f64 * size[1] as f64 * FPS as f64 * BITS_PER_PIXEL;
        out.SetUINT32(&MF_MT_AVG_BITRATE, bits.clamp(8e6, 120e6) as u32)?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        let video = writer.AddStream(&out)?;
        let input = video_type(&MFVideoFormat_NV12)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, size[0])?;
        writer.SetInputMediaType(video, &input, None)?;

        let audio_type = |sub: &GUID| -> windows::core::Result<IMFMediaType> {
            let t = kind(&MFMediaType_Audio, sub)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            Ok(t)
        };
        let out = audio_type(&MFAudioFormat_AAC)?;
        out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        let audio = writer.AddStream(&out)?;
        let input = audio_type(&MFAudioFormat_PCM)?;
        input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
        writer.SetInputMediaType(audio, &input, None)?;
        writer.BeginWriting()?;
        Ok(Self { writer, video, audio, heard: 0 })
    }

    unsafe fn sample(&self, stream: u32, data: &[u8], time: u64, length: u64) -> windows::core::Result<()> {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut to = std::ptr::null_mut();
        buffer.Lock(&mut to, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(data.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time as i64)?;
        sample.SetSampleDuration(length as i64)?;
        self.writer.WriteSample(stream, &sample)
    }

    unsafe fn add_picture(&mut self, p: &Picture) -> windows::core::Result<()> {
        let at = |i: u64| i * TICKS / FPS as u64;
        self.sample(self.video, &p.data, at(p.index), at(p.index + 1) - at(p.index))
    }

    unsafe fn write_sound(&mut self, stereo: &[f32]) -> windows::core::Result<()> {
        let bytes: Vec<u8> = stereo.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
        let frames = stereo.len() as u64 / 2;
        let at = |i: u64| i * TICKS / RATE as u64;
        let (from, to) = (at(self.heard), at(self.heard + frames));
        self.heard += frames;
        if frames == 0 {
            return Ok(());
        }
        self.sample(self.audio, &bytes, from, to - from)
    }

    unsafe fn add_silence(&mut self, until: u64) -> windows::core::Result<()> {
        while self.heard < until {
            let n = (until - self.heard).min(4800);
            self.write_sound(&vec![0.0; n as usize * 2])?;
        }
        Ok(())
    }

    /// `ended` is when the last of these samples was heard. Small differences
    /// are only jitter; bigger ones mean something is missing or doubled.
    unsafe fn add_sound(&mut self, ended: f64, stereo: &[f32], until: u64) -> windows::core::Result<()> {
        const JITTER: i64 = RATE as i64 * 6 / 100;
        let frames = stereo.len() as i64 / 2;
        let start = (ended * RATE as f64) as i64 - frames;
        let ahead = start - self.heard as i64;
        let mut skip = 0;
        if ahead > JITTER {
            self.add_silence(start as u64)?;
        } else if ahead < -JITTER || self.heard == 0 {
            skip = (-ahead).clamp(0, frames);
        }
        let room = until.saturating_sub(self.heard).min(frames as u64) as i64;
        let last = (skip + room).min(frames);
        self.write_sound(&stereo[skip as usize * 2..last as usize * 2])
    }
}

/// Which video chip Windows picked. None if the processor does the work.
unsafe fn encoder_name(writer: &IMFSinkWriter, stream: u32) -> Option<String> {
    let extended: IMFSinkWriterEx = writer.cast().ok()?;
    let mut transform = None;
    extended.GetTransformForStream(stream, 0, None, &mut transform).ok()?;
    let attributes = transform?.GetAttributes().ok()?;
    let mut buffer = [0u16; 128];
    attributes.GetString(&MFT_ENUM_HARDWARE_URL_Attribute, &mut buffer, None).ok()?;
    Some(String::from_utf16_lossy(&buffer).trim_end_matches('\0').to_owned())
}

#[cfg(test)]
mod tests {
    use super::next_index;

    /// Doubled frames cannot happen by design, so count the missing ones.
    fn missing(hz: f64, seconds: f64) -> u64 {
        let (mut last, mut taken) = (None, 0);
        for i in 0..(hz * seconds) as u64 {
            let wobble = ((i * 7919) % 13) as f64 / 13.0 * 0.004;
            if let Some(n) = next_index((i as f64 / hz + wobble) * 60.0, last) {
                last = Some(n);
                taken += 1;
            }
        }
        last.unwrap() + 1 - taken
    }

    #[test]
    fn no_needless_gaps() {
        assert_eq!(missing(60.0, 30.0), 0);
        assert_eq!(missing(75.0, 30.0), 0);
        assert_eq!(missing(144.0, 30.0), 0);
        // 59.95 Hz really has 1.5 pictures too few in 30 s.
        assert!(missing(59.95, 30.0) <= 2);
    }
}
