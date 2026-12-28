// Draws how far every point of the plate moves (w) and in which direction it
// gets stronger. Grains only read this, so their number does not matter here.

@group(0) @binding(1) var field_out: texture_storage_2d<rgba16float, write>;
// Rows are Bessel functions J0, J1, ... ; columns cover 0 to BESSEL_RANGE.
@group(0) @binding(2) var bessel: texture_2d<f32>;

const BESSEL_RANGE = 90.0;

fn bessel_at(order: i32, x: f32) -> f32 {
    let size = vec2i(textureDimensions(bessel));
    let at = clamp(x / BESSEL_RANGE, 0.0, 0.9999) * f32(size.x - 1);
    let row = min(order, size.y - 1);
    let a = textureLoad(bessel, vec2i(i32(at), row), 0).r;
    let b = textureLoad(bessel, vec2i(i32(at) + 1, row), 0).r;
    return mix(a, b, fract(at));
}

// A whole number of petals fits round the circle, anything else would leave a
// seam. In between, two whole numbers are blended.
struct Petals { low: f32, blend: f32 }

fn whole(n: f32) -> Petals {
    let low = floor(n);
    return Petals(low, smoothstep(0.2, 0.8, n - low));
}

fn petals(p: vec2f, rings: f32, count: f32) -> f32 {
    let r = length(p);
    let a = atan2(p.y, p.x);
    let n = whole(count);
    let around = mix(cos(n.low * a), cos((n.low + 1.0) * a), n.blend);
    return cos(rings * PI * r) * around;
}

fn drum(p: vec2f, rings: f32, count: f32) -> f32 {
    let r = length(p);
    let a = atan2(p.y, p.x);
    let n = whole(count);
    let x = rings * PI * r * 1.15;
    let one = bessel_at(i32(n.low), x) * cos(n.low * a);
    let two = bessel_at(i32(n.low) + 1, x) * cos((n.low + 1.0) * a);
    // Real drum modes fade outwards; lift them so the edge has shape too.
    return mix(one, two, n.blend) * sqrt(1.0 + x * 0.9) * 1.1;
}

fn square(p: vec2f, rings: f32, count: f32) -> f32 {
    let m = rings * 0.75;
    let n = count + 0.5;
    let c = cos(p * PI * m);
    let d = cos(p * PI * n);
    return (d.x * c.y - c.x * d.y) * 0.75;
}

fn honeycomb(p: vec2f, rings: f32, count: f32) -> f32 {
    let k1 = rings * PI * 1.1;
    let k2 = count * PI * 0.75;
    var one = 0.0;
    var two = 0.0;
    for (var i = 0; i < 3; i++) {
        let a = f32(i) * PI / 3.0;
        one += cos(k1 * dot(p, vec2f(cos(a), sin(a))));
        two += cos(k2 * dot(p, vec2f(-sin(a), cos(a))));
    }
    return (one + two * 0.8) * 0.3;
}

fn one_pattern(which: u32, p: vec2f, band: vec4f) -> f32 {
    switch which {
        case 0u: { return petals(p, band.x, band.y); }
        case 1u: { return drum(p, band.x, band.y); }
        case 2u: { return square(p, band.x, band.y); }
        default: { return honeycomb(p, band.x, band.y); }
    }
}

fn bands(which: u32, p: vec2f) -> f32 {
    var w = one_pattern(which, p, f.bass);
    if (f.mid.z > 0.004) { w += one_pattern(which, p, f.mid) * f.mid.z; }
    if (f.high.z > 0.004) { w += one_pattern(which, p, f.high) * f.high.z; }
    return w / (1.0 + 0.5 * (f.mid.z + f.high.z));
}

fn height(at: vec2f) -> f32 {
    let c = cos(f.angle);
    let s = sin(f.angle);
    let p = vec2f(c * at.x - s * at.y, s * at.x + c * at.y);
    if (f.pattern_mix >= 1.0 || f.pattern_a == f.pattern_b) {
        return bands(f.pattern_b, p);
    }
    return mix(bands(f.pattern_a, p), bands(f.pattern_b, p), f.pattern_mix);
}

@compute @workgroup_size(8, 8)
fn draw_field(@builtin(global_invocation_id) id: vec3u) {
    let size = vec2f(textureDimensions(field_out));
    if (f32(id.x) >= size.x || f32(id.y) >= size.y) { return; }
    let uv = (vec2f(id.xy) + 0.5) / size;
    let p = (uv * 2.0 - 1.0) * vec2f(f.aspect, 1.0);
    let e = 1.0 / size.y;
    let w = height(p);
    let slope = vec2f(
        height(p + vec2f(e, 0.0)) - height(p - vec2f(e, 0.0)),
        height(p + vec2f(0.0, e)) - height(p - vec2f(0.0, e)),
    ) / (2.0 * e);
    textureStore(field_out, id.xy, vec4f(w, clamp(slope, vec2f(-60.0), vec2f(60.0)), 0.0));
}
