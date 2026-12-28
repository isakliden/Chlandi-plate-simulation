// Turns a finished picture into NV12, the layout video chips expect: full size
// brightness first, then colour at half size. Colours follow BT.709, limited range.

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bytes: array<u32>;

fn luma(c: vec3f) -> f32 {
    return (16.0 + 219.0 * dot(c, vec3f(0.2126, 0.7152, 0.0722))) / 255.0;
}

fn chroma(c: vec3f) -> vec2f {
    let y = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    return (128.0 + 224.0 * vec2f((c.b - y) / 1.8556, (c.r - y) / 1.5748)) / 255.0;
}

fn at(x: u32, y: u32) -> vec3f {
    return textureLoad(picture, vec2u(x, y), 0).rgb;
}

// One call packs four pixels of two rows, and the colour they share.
@compute @workgroup_size(8, 8)
fn convert(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    let across = size.x / 4u;
    if id.x >= across || id.y >= size.y / 2u {
        return;
    }
    var sums = array<vec3f, 2>(vec3f(0.0), vec3f(0.0));
    for (var row = 0u; row < 2u; row++) {
        var four = vec4f(0.0);
        for (var i = 0u; i < 4u; i++) {
            let c = at(id.x * 4u + i, id.y * 2u + row);
            four[i] = luma(c);
            sums[i / 2u] += c * 0.25;
        }
        bytes[(id.y * 2u + row) * across + id.x] = pack4x8unorm(four);
    }
    bytes[(size.y + id.y) * across + id.x] = pack4x8unorm(vec4f(chroma(sums[0]), chroma(sums[1])));
}
