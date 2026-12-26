//! Opening the graphics card, and measuring how long it works per frame.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub can_time: bool,
    pub small_colors: bool,
    /// Set when the driver was reset or updated and everything must be rebuilt.
    pub lost: Arc<AtomicBool>,
}

impl Gpu {
    pub fn open() -> Result<Self, String> {
        // Vulkan first: it compiles the shaders in a fraction of the time.
        let wanted = wgpu::Backends::from_env().map_or(vec![wgpu::Backends::VULKAN, wgpu::Backends::DX12], |b| vec![b]);
        let mut found = Err("No usable graphics card found".to_owned());
        for backends in wanted {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            }));
            // A processor pretending to be a graphics card is the last resort.
            let real = adapter.as_ref().is_ok_and(|a| a.get_info().device_type != wgpu::DeviceType::Cpu);
            if let Ok(adapter) = adapter {
                if real || found.is_err() {
                    found = Ok((instance, adapter));
                }
            }
            if real {
                break;
            }
        }
        let (instance, adapter) = found?;

        let can_time = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        // Colours in half the memory, for the glow in performance mode.
        let extra = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let small = adapter.get_texture_format_features(wgpu::TextureFormat::Rg11b10Ufloat);
        let small_colors = adapter.features().contains(extra) && small.allowed_usages.contains(wgpu::TextureUsages::STORAGE_BINDING);
        let mut features = wgpu::Features::empty();
        features.set(wgpu::Features::TIMESTAMP_QUERY, can_time);
        features.set(extra, small_colors);
        let available = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("chladni"),
            required_features: features,
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: available.max_texture_dimension_2d,
                max_buffer_size: available.max_buffer_size,
                max_storage_buffer_binding_size: available.max_storage_buffer_binding_size,
                ..Default::default()
            },
            ..Default::default()
        }))
        .map_err(|e| format!("The graphics card could not be opened: {e}"))?;

        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| {
            if !matches!(reason, wgpu::DeviceLostReason::Destroyed) {
                eprintln!("[graphics] device lost: {message}");
                flag.store(true, Ordering::Relaxed);
            }
        });
        Ok(Self { instance, adapter, device, queue, can_time, small_colors, lost })
    }
}

const SLOTS: usize = 4;

/// Reads the card's own clock at the start of a frame, after the sand and at
/// the end. Results arrive
/// a few frames late and never make the program wait.
pub struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: [Slot; SLOTS],
    period_ns: f32,
    last_ms: Arc<AtomicU32>,
    last_sand_ms: Arc<AtomicU32>,
}

struct Slot {
    buffer: wgpu::Buffer,
    busy: Arc<AtomicBool>,
}

impl GpuTimer {
    pub fn new(gpu: &Gpu) -> Option<Self> {
        if !gpu.can_time {
            return None;
        }
        let buffer = |usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("timer"),
                size: 24,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("timer"),
                ty: wgpu::QueryType::Timestamp,
                count: 3,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: std::array::from_fn(|_| Slot {
                buffer: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                busy: Arc::default(),
            }),
            period_ns: gpu.queue.get_timestamp_period(),
            last_ms: Arc::default(),
            last_sand_ms: Arc::default(),
        })
    }

    pub fn start(&self) -> wgpu::ComputePassTimestampWrites<'_> {
        wgpu::ComputePassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }
    }

    pub fn end(&self) -> wgpu::ComputePassTimestampWrites<'_> {
        wgpu::ComputePassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: None,
            end_of_pass_write_index: Some(2),
        }
    }

    /// Call after the last pass. Returns the slot for [`GpuTimer::collect`].
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let i = self.slots.iter().position(|s| !s.busy.load(Ordering::Acquire))?;
        encoder.resolve_query_set(&self.queries, 0..3, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.slots[i].buffer, 0, 24);
        self.slots[i].busy.store(true, Ordering::Release);
        Some(i)
    }

    /// Call after the commands were submitted.
    pub fn collect(&self, slot: usize) {
        let (buffer, busy) = (self.slots[slot].buffer.clone(), Arc::clone(&self.slots[slot].busy));
        let (last, sand, period) = (Arc::clone(&self.last_ms), Arc::clone(&self.last_sand_ms), self.period_ns);
        self.slots[slot].buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            if result.is_ok() {
                if let Ok(view) = buffer.get_mapped_range(..) {
                    let t: &[u64] = bytemuck::cast_slice(&view);
                    let ms = |to: usize| t[to].saturating_sub(t[0]) as f32 * period / 1e6;
                    if ms(2) < 1000.0 {
                        last.store(ms(2).to_bits(), Ordering::Relaxed);
                        sand.store(ms(1).to_bits(), Ordering::Relaxed);
                    }
                }
                buffer.unmap();
            }
            busy.store(false, Ordering::Release);
        });
    }

    pub fn milliseconds(&self) -> f32 {
        f32::from_bits(self.last_ms.load(Ordering::Relaxed))
    }

    /// The part of [`GpuTimer::milliseconds`] that depends on the grain count.
    pub fn sand_milliseconds(&self) -> f32 {
        f32::from_bits(self.last_sand_ms.load(Ordering::Relaxed))
    }
}
