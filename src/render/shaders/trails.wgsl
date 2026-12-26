// Turns this frame's light into colour and lets older frames fade behind it.

@group(0) @binding(1) var<storage, read_write> light: array<u32>;
@group(0) @binding(2) var before: texture_2d<f32>;
@group(0) @binding(3) var after: texture_storage_2d<rgba16float, write>;

// Performance mode: see grains.wgsl.
override PACKED: bool = false;

fn colour(heat: f32) -> vec3f {
    let x = clamp(heat, 0.0, 1.0) * 3.0;
    let i = min(u32(x), 2u);
    let k = x - f32(i);
    return mix(f.stops[i].rgb, f.stops[i + 1u].rgb, k * k * (3.0 - 2.0 * k));
}

@compute @workgroup_size(8, 8)
fn blend_trails(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2u(f.size);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let pixel = id.y * size.x + id.x;
    var amount = 0.0;
    var heat = 0.0;
    if (PACKED) {
        let both = light[pixel];
        amount = f32(both >> 18u) / 16.0;
        heat = f32(both & 0x3ffffu) / 240.0;
        light[pixel] = 0u;
    } else {
        let at = pixel * 2u;
        amount = f32(light[at]) / 512.0;
        heat = f32(light[at + 1u]) / 512.0;
        light[at] = 0u;
        light[at + 1u] = 0u;
    }

    var fresh = vec3f(0.0);
    if (amount > 0.0) {
        fresh = colour(heat / amount) * amount * f.exposure;
    }
    let old = textureLoad(before, id.xy, 0).rgb;
    let mixed = old * f.trail_keep + fresh * (1.0 - f.trail_keep);
    textureStore(after, id.xy, vec4f(min(mixed, vec3f(4000.0)), 1.0));
}
