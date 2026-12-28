// Moves the sand, then adds every grain to the light buffer.

struct Grain { pos: vec2f, vel: vec2f }

@group(0) @binding(1) var<storage, read_write> grains: array<Grain>;
@group(0) @binding(2) var field: texture_2d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;
@group(0) @binding(4) var<storage, read_write> light: array<atomic<u32>>;

const TOP_SPEED = 1.9;

fn plate_at(p: vec2f) -> vec3f {
    let uv = (p / vec2f(f.aspect, 1.0)) * 0.5 + 0.5;
    return textureSampleLevel(field, smooth_sampler, uv, 0.0).xyz;
}

fn somewhere(state: ptr<function, u32>) -> vec2f {
    // A few tries always suffice: the plate fills most of its square.
    let reach = select(vec2f(f.aspect, 1.0), vec2f(PLATE), f.edge == 1u);
    var p = vec2f(0.0);
    for (var i = 0; i < 5; i++) {
        p = (random2(state) * 2.0 - 1.0) * reach * 0.999;
        if (outside(p) < 0.0) { return p; }
    }
    return p * 0.5;
}

// A swirling flow without sources or sinks. Every kick gets a new one.
fn current(p: vec2f) -> vec2f {
    let t = f.bass.w;
    var v = vec2f(0.0);
    for (var i = 0; i < 4; i++) {
        let k = f32(i);
        let a = t * (1.0 + k * 0.37) + k * 2.399;
        let along = vec2f(cos(a), sin(a));
        let wave = sin(dot(p, along) * (2.6 + k * 1.7) + t * 3.1 + k * 1.3);
        v += vec2f(-along.y, along.x) * wave;
    }
    let out = p / max(length(p), 0.08);
    return v * 0.42 + out * 0.3;
}

@compute @workgroup_size(256)
fn move_grains(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= f.grains) { return; }
    var g = grains[id.x];
    var rng = scramble(id.x ^ f.seed) ^ bitcast<u32>(g.pos.x + g.vel.y);

    let luck = random2(&rng);
    let fresh = g.pos.x == 0.0 && g.pos.y == 0.0;
    // Now and then a grain is dropped somewhere new, so empty areas and new
    // patterns always have sand to work with.
    if (fresh || outside(g.pos) > 0.0 || luck.x < f.refresh * f.step) {
        grains[id.x] = Grain(somewhere(&rng), vec2f(0.0));
        return;
    }

    let plate = plate_at(g.pos);
    let w = plate.x;
    let slope = plate.yz;

    // Downhill on the vibration energy, towards the lines that stand still.
    var push = -2.0 * w * slope * f.force;
    // Along the lines, which makes the sheets flow.
    push += vec2f(-slope.y, slope.x) * w * f.swirl * f.force * 1.4;
    var vel = g.vel + push * f.step;

    // Shaken grains hop; grains on a still line do not.
    let hop = random2(&rng) * 2.0 - 1.0;
    vel += hop * f.jitter * (abs(w) + 0.02) * 0.5;

    if (f.kick > 0.0) {
        // Mostly a smooth current, so sheets of sand fold instead of turning
        // to dust, plus a little scatter of each grain's own.
        let r = random2(&rng);
        let a = r.x * 2.0 * PI;
        vel += (current(g.pos) + vec2f(cos(a), sin(a)) * r.y * (0.10 + f.jitter * 0.5)) * f.kick;
    }

    vel *= exp(-f.damping * f.step);
    let speed = length(vel);
    if (speed > TOP_SPEED) { vel *= TOP_SPEED / speed; }
    g.pos += vel * f.step;
    g.vel = vel;
    grains[id.x] = g;
}

const UNIT = 512.0;

// Performance mode packs a pixel into one number: light in the upper 14 bits,
// light times heat (0 to 15) in the lower 18, so the lower part cannot spill
// over before the upper one is full. Must match trails.wgsl.
override PACKED: bool = false;
const PACKED_UNIT = 16.0;
// About 900 grains. Settled sand can pile up higher on a single pixel.
const PACKED_FULL = 0xe0000000u;

fn add_packed(px: vec2i, v: u32, heat: f32) {
    let size = vec2i(f.size);
    if (v == 0u || px.x < 0 || px.y < 0 || px.x >= size.x || px.y >= size.y) { return; }
    let at = u32(px.y * size.x + px.x);
    let both = (v << 18u) + u32(f32(v) * heat * 15.0 + 0.5);
    // A full pixel is far past white, so what is taken back is never missed.
    if (atomicAdd(&light[at], both) > PACKED_FULL) { atomicSub(&light[at], both); }
}

fn add_light(px: vec2i, amount: f32, heat: f32) {
    let size = vec2i(f.size);
    if (px.x < 0 || px.y < 0 || px.x >= size.x || px.y >= size.y) { return; }
    let v = u32(amount * UNIT + 0.5);
    if (v == 0u) { return; }
    let at = u32(px.y * size.x + px.x) * 2u;
    atomicAdd(&light[at], v);
    atomicAdd(&light[at + 1u], u32(amount * UNIT * heat + 0.5));
}

@compute @workgroup_size(256)
fn draw_grains(@builtin(global_invocation_id) id: vec3u) {
    if (id.x >= f.grains) { return; }
    let g = grains[id.x];
    if (g.pos.x == 0.0 && g.pos.y == 0.0) { return; }

    // Spread grains along their path of this whole frame: motion blur for
    // free, and without it fast sheets of sand break up into stripes.
    var rng = scramble(id.x * 31u ^ f.seed);
    let chance = random2(&rng).x;

    let speed = length(g.vel);
    let shake = abs(plate_at(g.pos).x);
    let heat = 1.0 - exp(-(speed * 1.7 + shake * 0.35) * (0.25 + f.color_shift * 1.5));

    let to_pixels = 0.5 * f.size / vec2f(f.aspect, 1.0);
    if (f.grain_size <= 1.05 && PACKED) {
        // Two dots, one in each half of the path, instead of one dot shared
        // between four pixels. That also keeps the streaks at half the frames.
        let early = g.pos + g.vel * (f.ahead - (0.5 + 0.5 * chance) * f.high.w);
        let late = g.pos + g.vel * (f.ahead - 0.5 * chance * f.high.w);
        add_packed(vec2i(floor(early * to_pixels + 0.5 * f.size)), 8u, heat);
        add_packed(vec2i(floor(late * to_pixels + 0.5 * f.size)), 8u, heat);
        return;
    }
    let p = g.pos + g.vel * (f.ahead - chance * f.high.w);
    let at = p * to_pixels + 0.5 * f.size - 0.5;
    let base = floor(at);
    let part = at - base;
    let cell = vec2i(base);
    if (f.grain_size <= 1.05) {
        // Smaller than a pixel: share it between the four nearest.
        add_light(cell, (1.0 - part.x) * (1.0 - part.y), heat);
        add_light(cell + vec2i(1, 0), part.x * (1.0 - part.y), heat);
        add_light(cell + vec2i(0, 1), (1.0 - part.x) * part.y, heat);
        add_light(cell + vec2i(1, 1), part.x * part.y, heat);
        return;
    }
    let radius = f.grain_size * 0.62;
    let reach = i32(ceil(radius * 1.6));
    let scale = 1.0 / (radius * radius * 2.0);
    // Bigger grains may be a little brighter in total, not radius squared.
    let gain = scale * 0.44;
    for (var y = -reach; y <= reach + 1; y++) {
        for (var x = -reach; x <= reach + 1; x++) {
            let d = vec2f(f32(x), f32(y)) - part;
            let amount = exp(-dot(d, d) * scale) * gain * (1.0 + 0.25 * radius);
            if (PACKED) {
                // Rounded up or down by chance, which skips most faint pixels.
                add_packed(cell + vec2i(x, y), u32(amount * PACKED_UNIT + random2(&rng).x), heat);
            } else {
                add_light(cell + vec2i(x, y), amount, heat);
            }
        }
    }
}
