struct Frame {
    size: vec2f,
    aspect: f32,
    time: f32,

    grains: u32,
    seed: u32,
    step: f32,
    ahead: f32,

    bass: vec4f,
    mid: vec4f,
    high: vec4f,

    pattern_a: u32,
    pattern_b: u32,
    pattern_mix: f32,
    angle: f32,

    force: f32,
    damping: f32,
    swirl: f32,
    jitter: f32,

    kick: f32,
    refresh: f32,
    edge: u32,
    grain_size: f32,

    exposure: f32,
    trail_keep: f32,
    glow: f32,
    color_shift: f32,

    stops: array<vec4f, 4>,
    background: vec4f,
}

@group(0) @binding(0) var<uniform> f: Frame;

const PI = 3.14159265;
const PLATE = 0.93;

fn scramble(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Two random numbers from 0 to 1; advances the state.
fn random2(state: ptr<function, u32>) -> vec2f {
    let a = scramble(*state);
    let b = scramble(a ^ 0x9e3779b9u);
    *state = b;
    return vec2f(f32(a >> 8u), f32(b >> 8u)) / 16777216.0;
}

// Distance past the edge of the area the sand lives on; negative is inside.
// The screen spans -aspect..aspect by -1..1.
fn outside(p: vec2f) -> f32 {
    if (f.edge == 0u) {
        return max(abs(p.x) - f.aspect, abs(p.y) - 1.0);
    }
    let square = max(abs(p.x), abs(p.y)) - PLATE;
    let q = abs(p);
    let hexagon = max(q.x * 0.8660254 + q.y * 0.5, q.y) - PLATE;
    var d = length(p) - PLATE;
    if (f.pattern_b == 2u) { d = square; }
    if (f.pattern_b == 3u) { d = hexagon; }
    return d;
}
