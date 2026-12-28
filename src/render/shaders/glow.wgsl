// Blurs the picture at ever smaller sizes and adds the results back up.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var result: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var same_size: texture_2d<f32>;

fn tap(uv: vec2f) -> vec3f {
    return textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb;
}

fn shrunk(uv: vec2f) -> vec3f {
    let t = 1.0 / vec2f(textureDimensions(source));
    var c = tap(uv) * 0.25;
    c += (tap(uv + t * vec2f(1.0, 1.0)) + tap(uv + t * vec2f(-1.0, 1.0))
        + tap(uv + t * vec2f(1.0, -1.0)) + tap(uv + t * vec2f(-1.0, -1.0))) * 0.125;
    c += (tap(uv + t * vec2f(2.0, 0.0)) + tap(uv + t * vec2f(-2.0, 0.0))
        + tap(uv + t * vec2f(0.0, 2.0)) + tap(uv + t * vec2f(0.0, -2.0))) * 0.0625;
    return c;
}

// First step: dim areas give no glow, so dark stays dark.
@compute @workgroup_size(8, 8)
fn pick_bright(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2f(textureDimensions(result));
    if (f32(id.x) >= size.x || f32(id.y) >= size.y) { return; }
    let c = shrunk((vec2f(id.xy) + 0.5) / size);
    let peak = max(c.r, max(c.g, c.b));
    textureStore(result, id.xy, vec4f(c * peak / (peak + 1.6), 1.0));
}

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2f(textureDimensions(result));
    if (f32(id.x) >= size.x || f32(id.y) >= size.y) { return; }
    textureStore(result, id.xy, vec4f(shrunk((vec2f(id.xy) + 0.5) / size), 1.0));
}

@compute @workgroup_size(8, 8)
fn grow(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2f(textureDimensions(result));
    if (f32(id.x) >= size.x || f32(id.y) >= size.y) { return; }
    let uv = (vec2f(id.xy) + 0.5) / size;
    let t = 1.0 / vec2f(textureDimensions(source));
    var c = tap(uv) * 4.0;
    c += (tap(uv + t * vec2f(1.0, 0.0)) + tap(uv - t * vec2f(1.0, 0.0))
        + tap(uv + t * vec2f(0.0, 1.0)) + tap(uv - t * vec2f(0.0, 1.0))) * 2.0;
    c += tap(uv + t) + tap(uv - t) + tap(uv + t * vec2f(1.0, -1.0)) + tap(uv - t * vec2f(1.0, -1.0));
    let own = textureLoad(same_size, id.xy, 0).rgb;
    textureStore(result, id.xy, vec4f(own * 0.45 + c / 16.0 * 0.75, 1.0));
}
