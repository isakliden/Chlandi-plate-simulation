// Adds glow, compresses bright areas without losing their colour, and shows it.

struct Fit { scale: vec2f, _pad: vec2f }

@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var glow: texture_2d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;
@group(0) @binding(4) var<uniform> fit: Fit;

struct Corner { @builtin(position) position: vec4f, @location(0) uv: vec2f }

@vertex
fn cover(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

fn srgb(c: vec3f) -> vec3f {
    let low = c * 12.92;
    let high = 1.055 * pow(max(c, vec3f(1e-6)), vec3f(1.0 / 2.4)) - 0.055;
    return select(high, low, c <= vec3f(0.0031308));
}

@fragment
fn show(in: Corner) -> @location(0) vec4f {
    let uv = (in.uv - 0.5) * fit.scale + 0.5;
    var c = textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;
    c += textureSampleLevel(glow, smooth_sampler, uv, 0.0).rgb * f.glow * 0.55;

    // Compress by the brightest channel, which keeps the hue. Only the very
    // brightest spots are allowed to drift towards white.
    let peak = max(c.r, max(c.g, c.b));
    // The power gives thin dust deep blacks and lets dense folds stand out.
    let shown = 1.0 - exp(-pow(peak, 1.35) * 0.75);
    c = c / max(peak, 1e-6) * shown;
    c = mix(c, vec3f(shown), smoothstep(2.5, 22.0, peak) * 0.6);

    let p = (in.uv * 2.0 - 1.0) * vec2f(f.aspect, 1.0) * fit.scale;
    var back = f.background.rgb;
    if (f.edge == 1u) {
        let d = outside(p);
        let px = 2.0 / f.size.y;
        let rim = 1.0 - smoothstep(px, px * 2.5, abs(d));
        back = mix(back * 0.6, back * 1.6 + 0.0015, 1.0 - smoothstep(-px, px, d));
        back += f.stops[1].rgb * rim * 0.10;
    }
    c = back + c * (1.0 - back);

    // Fine noise hides colour steps in dark gradients.
    var rng = scramble(u32(in.position.x) + u32(in.position.y) * 8192u ^ f.seed);
    let r = random2(&rng);
    return vec4f(srgb(c) + (r.x - r.y) / 255.0, 1.0);
}
