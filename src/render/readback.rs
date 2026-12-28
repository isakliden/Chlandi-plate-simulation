//! Reading a picture or buffer back from the graphics card, for tests and stills.

use super::gpu::Gpu;

/// Waits for the card, so not for use while the visual is running.
pub fn read_buffer(gpu: &Gpu, source: &wgpu::Buffer, bytes: u64) -> Vec<u8> {
    let copy = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(source, 0, &copy, 0, bytes);
    gpu.queue.submit([encoder.finish()]);
    finish(gpu, &copy)
}

pub fn read_picture(gpu: &Gpu, picture: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (picture.width(), picture.height());
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let copy = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        picture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &copy,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
        },
        picture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    let padded = finish(gpu, &copy);
    padded.chunks(row as usize).flat_map(|r| &r[..w as usize * 4]).copied().collect()
}

fn finish(gpu: &Gpu, copy: &wgpu::Buffer) -> Vec<u8> {
    copy.map_async(wgpu::MapMode::Read, .., |_| {});
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    copy.get_mapped_range(..).map(|v| v.to_vec()).unwrap_or_default()
}

pub fn save_png(path: &std::path::Path, rgba: &[u8], width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut png = png::Encoder::new(file, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    png.write_header()?.write_image_data(rgba)?;
    Ok(())
}
