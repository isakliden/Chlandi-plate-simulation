//! The picture itself: plate, sand, trails, glow. Knows nothing about windows.

use super::gpu::{Gpu, GpuTimer};
use crate::sim::look::MAX_GRAINS;
use crate::sim::motion::{Frame, Plan};
use std::collections::HashMap;

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const GLOW_LEVELS: usize = 6;
const FIELD_HEIGHT: u32 = 720;
const BESSEL_ORDERS: u32 = 28;
const BESSEL_COLUMNS: u32 = 2048;
const BESSEL_RANGE: f32 = 90.0;
/// Bytes per grain in the storage buffer.
const GRAIN: u64 = 16;

pub struct Scene {
    frame_buffer: wgpu::Buffer,
    pub grains: wgpu::Buffer,
    sampler: wgpu::Sampler,
    bessel: wgpu::TextureView,
    draw_field: wgpu::ComputePipeline,
    move_grains: wgpu::ComputePipeline,
    /// Two versions each: the full one and the one for performance mode.
    draw_grains: [wgpu::ComputePipeline; 2],
    blend_trails: [wgpu::ComputePipeline; 2],
    glow_steps: [GlowSteps; 2],
    final_shader: wgpu::ShaderModule,
    final_layout: wgpu::BindGroupLayout,
    finals: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    fits: Vec<wgpu::Buffer>,
    sized: Option<Sized>,
    /// Performance mode: cheaper drawing for nearly the same picture.
    pub performance: bool,
    pub timer: Option<GpuTimer>,
}

struct GlowSteps {
    format: wgpu::TextureFormat,
    pick_bright: wgpu::ComputePipeline,
    shrink: wgpu::ComputePipeline,
    grow: wgpu::ComputePipeline,
}

/// Everything that has to be rebuilt when the picture size changes.
struct Sized {
    size: [u32; 2],
    field_size: [u32; 2],
    field_group: wgpu::BindGroup,
    move_group: wgpu::BindGroup,
    draw_groups: [wgpu::BindGroup; 2],
    /// By version, then by which trail texture is the older one.
    trail_groups: [[wgpu::BindGroup; 2]; 2],
    trails: [wgpu::TextureView; 2],
    /// Which trail texture holds the newest picture.
    newest: usize,
    /// No older picture to blend with yet.
    first: bool,
    glow_sizes: Vec<[u32; 2]>,
    glows: [Glow; 2],
    /// The version of the glow that belongs to the newest picture.
    glow_shown: usize,
}

struct Glow {
    /// By which trail texture is blurred.
    shrink_groups: [Vec<wgpu::BindGroup>; 2],
    grow_groups: Vec<wgpu::BindGroup>,
    result: wgpu::TextureView,
}

/// One place the finished picture goes: a window, a wallpaper, a file.
pub struct Output<'a> {
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: [u32; 2],
}

fn bind<'a>(binding: u32, resource: wgpu::BindingResource<'a>) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

fn tex(view: &wgpu::TextureView) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::TextureView(view)
}

impl Scene {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = |name: &str, body: &str, common: bool| {
            let source = if common {
                format!("{}\n{body}", include_str!("shaders/common.wgsl"))
            } else {
                body.to_owned()
            };
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let field = module("field", include_str!("shaders/field.wgsl"), true);
        let grains_shader = module("grains", include_str!("shaders/grains.wgsl"), true);
        let trails = module("trails", include_str!("shaders/trails.wgsl"), true);
        let small = if gpu.small_colors { wgpu::TextureFormat::Rg11b10Ufloat } else { HDR };
        let glow = module("glow", include_str!("shaders/glow.wgsl"), false);
        let small_glow = if gpu.small_colors {
            module("small glow", &include_str!("shaders/glow.wgsl").replace("rgba16float", "rg11b10ufloat"), false)
        } else {
            glow.clone()
        };
        let final_shader = module("final", include_str!("shaders/final.wgsl"), true);

        let compute = |module: &wgpu::ShaderModule, entry: &str, packed: bool| {
            let constants = [("PACKED", 1.0)];
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: if packed { &constants } else { &[] },
                    ..Default::default()
                },
                cache: None,
            })
        };

        // Compiling is slow, so all of them at once.
        let [draw_field, move_grains, draw_full, draw_packed, blend_full, blend_packed, pick_bright, shrink, grow, small_pick, small_shrink, small_grow] = std::thread::scope(|s| {
            let steps = [
                (&field, "draw_field", false),
                (&grains_shader, "move_grains", false),
                (&grains_shader, "draw_grains", false),
                (&grains_shader, "draw_grains", true),
                (&trails, "blend_trails", false),
                (&trails, "blend_trails", true),
                (&glow, "pick_bright", false),
                (&glow, "shrink", false),
                (&glow, "grow", false),
                (&small_glow, "pick_bright", false),
                (&small_glow, "shrink", false),
                (&small_glow, "grow", false),
            ];
            let compute = &compute;
            steps.map(|(module, entry, packed)| s.spawn(move || compute(module, entry, packed))).map(|t| t.join().expect("shader compiler"))
        });

        let uniform = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let final_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("final"),
            entries: &[
                uniform(0),
                picture(1),
                picture(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                uniform(4),
            ],
        });

        // Room for the most grains this card can hand to a shader in one piece.
        let most = (MAX_GRAINS as u64 * GRAIN).min(device.limits().max_storage_buffer_binding_size);
        Self {
            frame_buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame"),
                size: size_of::<Frame>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            grains: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("grains"),
                size: most,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("smooth"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            bessel: bessel_table(gpu),
            draw_field,
            move_grains,
            draw_grains: [draw_full, draw_packed],
            blend_trails: [blend_full, blend_packed],
            glow_steps: [
                GlowSteps { format: HDR, pick_bright, shrink, grow },
                GlowSteps { format: small, pick_bright: small_pick, shrink: small_shrink, grow: small_grow },
            ],
            final_shader,
            final_layout,
            finals: HashMap::new(),
            fits: Vec::new(),
            sized: None,
            performance: false,
            timer: GpuTimer::new(gpu),
        }
    }

    pub fn most_grains(&self) -> u32 {
        (self.grains.size() / GRAIN) as u32
    }

    pub fn resize(&mut self, gpu: &Gpu, size: [u32; 2]) {
        // Shrinks both sides alike, so a very wide desktop keeps its shape.
        let shrink = (8192.0 / size[0].max(size[1]).max(1) as f32).min(1.0);
        let size = size.map(|v| ((v as f32 * shrink) as u32).clamp(16, 8192));
        if self.sized.as_ref().is_some_and(|s| s.size == size) {
            return;
        }
        let device = &gpu.device;
        let texture = |label: &str, [w, h]: [u32; 2], format: wgpu::TextureFormat| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let group = |label: &str, pipeline: &wgpu::ComputePipeline, entries: &[wgpu::BindGroupEntry]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &pipeline.get_bind_group_layout(0),
                entries,
            })
        };
        let frame = || bind(0, self.frame_buffer.as_entire_binding());
        let sampler = |at| bind(at, wgpu::BindingResource::Sampler(&self.sampler));

        let aspect = size[0] as f32 / size[1] as f32;
        let field_size = [((FIELD_HEIGHT as f32 * aspect) as u32).clamp(64, 4096), FIELD_HEIGHT];
        let field = texture("field", field_size, HDR);
        let light = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("light"),
            size: size[0] as u64 * size[1] as u64 * 8,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let trails = [texture("trails a", size, HDR), texture("trails b", size, HDR)];

        let glow_sizes: Vec<[u32; 2]> = (1..=GLOW_LEVELS).map(|i| size.map(|v| (v >> i).max(1))).collect();
        let glows = self.glow_steps.each_ref().map(|steps| {
            let down: Vec<_> = glow_sizes.iter().map(|&s| texture("glow down", s, steps.format)).collect();
            let up: Vec<_> = glow_sizes[..GLOW_LEVELS - 1].iter().map(|&s| texture("glow up", s, steps.format)).collect();
            let shrink_from = |first: &wgpu::TextureView| -> Vec<_> {
                (0..GLOW_LEVELS)
                    .map(|i| {
                        let (source, step) = if i == 0 { (first, &steps.pick_bright) } else { (&down[i - 1], &steps.shrink) };
                        group("shrink", step, &[bind(0, tex(source)), sampler(1), bind(2, tex(&down[i]))])
                    })
                    .collect()
            };
            let grow_groups = (0..GLOW_LEVELS - 1)
                .map(|i| {
                    let source = if i == GLOW_LEVELS - 2 { &down[i + 1] } else { &up[i + 1] };
                    group("grow", &steps.grow, &[bind(0, tex(source)), sampler(1), bind(2, tex(&up[i])), bind(3, tex(&down[i]))])
                })
                .collect();
            Glow { shrink_groups: [shrink_from(&trails[0]), shrink_from(&trails[1])], grow_groups, result: up[0].clone() }
        });
        let trail_group = |version: usize, before: usize, after: usize| {
            group(
                "trails",
                &self.blend_trails[version],
                &[frame(), bind(1, light.as_entire_binding()), bind(2, tex(&trails[before])), bind(3, tex(&trails[after]))],
            )
        };

        self.sized = Some(Sized {
            size,
            field_size,
            field_group: group("field", &self.draw_field, &[frame(), bind(1, tex(&field)), bind(2, tex(&self.bessel))]),
            move_group: group(
                "move",
                &self.move_grains,
                &[frame(), bind(1, self.grains.as_entire_binding()), bind(2, tex(&field)), sampler(3)],
            ),
            draw_groups: self.draw_grains.each_ref().map(|version| {
                group(
                    "draw",
                    version,
                    &[
                        frame(),
                        bind(1, self.grains.as_entire_binding()),
                        bind(2, tex(&field)),
                        sampler(3),
                        bind(4, light.as_entire_binding()),
                    ],
                )
            }),
            trail_groups: [0, 1].map(|version| [trail_group(version, 0, 1), trail_group(version, 1, 0)]),
            newest: 0,
            first: true,
            glow_sizes,
            glows,
            glow_shown: 0,
            trails,
        });
    }

    pub fn size(&self) -> [u32; 2] {
        self.sized.as_ref().map_or([0, 0], |s| s.size)
    }

    /// Moves the sand and draws the picture into its own textures.
    /// Returns the timer slot to pass to [`GpuTimer::collect`] after submitting.
    pub fn simulate(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, plan: &Plan) -> Option<usize> {
        let s = self.sized.as_mut()?;
        let mut frame = plan.frame;
        if std::mem::take(&mut s.first) {
            // Blending with nothing would show as a dark blink.
            frame.trail_keep = 0.0;
        }
        gpu.queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame));
        let tiles = |[w, h]: [u32; 2]| (w.div_ceil(8), h.div_ceil(8));
        let batches = plan.frame.grains.min((self.grains.size() / GRAIN) as u32).div_ceil(256);
        // Each version leaves the light buffer empty, so switching is free.
        let version = self.performance as usize;

        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("sand"),
                timestamp_writes: self.timer.as_ref().map(GpuTimer::start),
            });
            let (x, y) = tiles(s.field_size);
            pass.set_pipeline(&self.draw_field);
            pass.set_bind_group(0, &s.field_group, &[]);
            pass.dispatch_workgroups(x, y, 1);

            pass.set_pipeline(&self.move_grains);
            pass.set_bind_group(0, &s.move_group, &[]);
            for _ in 0..plan.steps {
                pass.dispatch_workgroups(batches, 1, 1);
            }
            pass.set_pipeline(&self.draw_grains[version]);
            pass.set_bind_group(0, &s.draw_groups[version], &[]);
            pass.dispatch_workgroups(batches, 1, 1);
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("light"),
                timestamp_writes: self.timer.as_ref().map(GpuTimer::end),
            });
            let (x, y) = tiles(s.size);
            pass.set_pipeline(&self.blend_trails[version]);
            pass.set_bind_group(0, &s.trail_groups[version][s.newest], &[]);
            pass.dispatch_workgroups(x, y, 1);
            s.newest = 1 - s.newest;

            let (steps, glow) = (&self.glow_steps[version], &s.glows[version]);
            s.glow_shown = version;
            for (i, (group, &size)) in glow.shrink_groups[s.newest].iter().zip(&s.glow_sizes).enumerate() {
                pass.set_pipeline(if i == 0 { &steps.pick_bright } else { &steps.shrink });
                let (x, y) = tiles(size);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            }
            pass.set_pipeline(&steps.grow);
            for (group, &size) in glow.grow_groups.iter().zip(&s.glow_sizes).rev() {
                let (x, y) = tiles(size);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        self.timer.as_ref().and_then(|t| t.resolve(encoder))
    }

    /// Shows the current picture on one output, filling it edge to edge.
    /// `slot` must differ between outputs used in the same frame.
    pub fn show(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, output: &Output, slot: usize) {
        let Some(s) = &self.sized else { return };
        while self.fits.len() <= slot {
            self.fits.push(gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fit"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let ours = s.size[0] as f32 / s.size[1] as f32;
        let theirs = output.size[0].max(1) as f32 / output.size[1].max(1) as f32;
        let fit = [(theirs / ours).min(1.0), (ours / theirs).min(1.0), 0.0, 0.0];
        gpu.queue.write_buffer(&self.fits[slot], 0, bytemuck::cast_slice(&fit));

        let pipeline = self.finals.entry(output.format).or_insert_with(|| {
            let layout = gpu.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("final"),
                bind_group_layouts: &[Some(&self.final_layout)],
                immediate_size: 0,
            });
            gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("final"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.final_shader,
                    entry_point: Some("cover"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.final_shader,
                    entry_point: Some("show"),
                    targets: &[Some(output.format.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("final"),
            layout: &self.final_layout,
            entries: &[
                bind(0, self.frame_buffer.as_entire_binding()),
                bind(1, tex(&s.trails[s.newest])),
                bind(2, tex(&s.glows[s.glow_shown].result)),
                bind(3, wgpu::BindingResource::Sampler(&self.sampler)),
                bind(4, self.fits[slot].as_entire_binding()),
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("final"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Table of Bessel functions, one row per order.
fn bessel_table(gpu: &Gpu) -> wgpu::TextureView {
    let mut data = Vec::with_capacity((BESSEL_ORDERS * BESSEL_COLUMNS) as usize);
    for order in 0..BESSEL_ORDERS {
        for i in 0..BESSEL_COLUMNS {
            data.push(bessel(order, BESSEL_RANGE * i as f32 / (BESSEL_COLUMNS - 1) as f32));
        }
    }
    let size = wgpu::Extent3d { width: BESSEL_COLUMNS, height: BESSEL_ORDERS, depth_or_array_layers: 1 };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bessel"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&data),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(BESSEL_COLUMNS * 4), rows_per_image: None },
        size,
    );
    texture.create_view(&Default::default())
}

/// J_n(x) from its integral form. Slow, exact, and only run at startup.
pub fn bessel(order: u32, x: f32) -> f32 {
    const N: usize = 160;
    let sum: f32 = (0..N)
        .map(|i| {
            let t = std::f32::consts::PI * (i as f32 + 0.5) / N as f32;
            (order as f32 * t - x * t.sin()).cos()
        })
        .sum();
    sum / N as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bessel_matches_known_values() {
        for (n, x, want) in [(0, 0.0, 1.0), (0, 2.404_826, 0.0), (1, 1.0, 0.440_051), (5, 10.0, -0.234_062), (2, 50.0, -0.059_713)] {
            let got = bessel(n, x);
            assert!((got - want).abs() < 1e-3, "J{n}({x}) = {got}, want {want}");
        }
    }
}
