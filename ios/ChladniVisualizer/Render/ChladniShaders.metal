#include <metal_stdlib>
#include "../Bridge/ShaderTypes.h"

using namespace metal;

constant float PI_F = 3.14159265359f;
constant float TAU_F = 6.28318530718f;

// --- Bessel Functions for Circular Plate Modes ---
inline float bessel_j0(float x) {
    float ax = abs(x);
    if (ax < 3.75f) {
        float t = x / 3.75f;
        float y = t * t;
        return 1.0f + y * (-2.2499997f + y * (1.2656208f + y * (-0.3163866f + y * (0.0444479f - y * 0.0039444f))));
    } else {
        float y = 3.75f / ax;
        float f0 = 0.79788456f + y * (-0.00000077f + y * (-0.00552740f + y * (0.00009512f + y * (0.00137237f - y * 0.00072805f))));
        float theta0 = ax - 0.78539816f + y * (-0.04166397f + y * (-0.00003954f + y * (0.00262573f + y * (-0.00054125f - y * 0.00029333f))));
        return (1.0f / sqrt(ax)) * f0 * cos(theta0);
    }
}

inline float bessel_j1(float x) {
    float ax = abs(x);
    float ans = 0.0f;
    if (ax < 3.75f) {
        float t = x / 3.75f;
        float y = t * t;
        ans = ax * (0.5f + y * (-0.56249985f + y * (0.21093573f + y * (-0.03954289f + y * (0.00443319f - y * 0.00031761f)))));
    } else {
        float y = 3.75f / ax;
        float f1 = 0.79788456f + y * (0.00000156f + y * (0.01659667f + y * (0.00017105f + y * (-0.00249511f + y * 0.00113653f))));
        float theta1 = ax - 2.35619449f + y * (0.04166397f + y * (-0.00003954f + y * (-0.00262573f + y * (-0.00054125f + y * 0.00029333f))));
        ans = (1.0f / sqrt(ax)) * f1 * cos(theta1);
    }
    return (x < 0.0f) ? -ans : ans;
}

inline float bessel_jn(int n_in, float x) {
    int ord = abs(n_in);
    if (ord == 0) {
        return bessel_j0(x);
    } else if (ord == 1) {
        return bessel_j1(x);
    }
    if (abs(x) < 1e-6f) {
        return 0.0f;
    }
    float j_prev = bessel_j0(x);
    float j_curr = bessel_j1(x);
    for (int k = 1; k < ord; ++k) {
        float j_next = (2.0f * float(k) / x) * j_curr - j_prev;
        j_prev = j_curr;
        j_curr = j_next;
    }
    return clamp(j_curr, -1.0f, 1.0f);
}

// --- Chladni Modal Displacement ---
inline float2 to_wave_space(constant ShaderUniforms& u, float2 p) {
    if (u.use_screen_borders == 0u) {
        return p;
    }
    float aspect = u.view_width / max(u.view_height, 1.0f);
    if (aspect > 1.0f) {
        return float2(p.x * aspect, p.y);
    } else {
        return float2(p.x, p.y / max(aspect, 1e-4f));
    }
}

inline float eval_mode_w(constant ShaderUniforms& u, float2 p, float m, float n, float a, float b) {
    float x = p.x;
    float y = p.y;
    if (u.geometry == 0u) { // Square
        if (u.solver == 0u) {
            return a * cos(n * PI_F * x) * cos(m * PI_F * y) - b * cos(m * PI_F * x) * cos(n * PI_F * y);
        } else if (u.solver == 1u) {
            return a * sin(n * PI_F * x) * cos(m * PI_F * y) + b * cos(m * PI_F * x) * sin(n * PI_F * y);
        } else {
            float r = (u.use_screen_borders != 0u) ? length(p) : min(length(p), 1.0f);
            float theta = (abs(x) < 1e-6f && abs(y) < 1e-6f) ? 0.0f : atan2(y, x);
            float j = bessel_jn(int(round(n)), (m + 1.0f) * PI_F * r);
            return j * cos(n * theta);
        }
    } else if (u.geometry == 1u) { // Circular
        float r = length(p);
        if (u.use_screen_borders == 0u && r > 1.0f) {
            return 0.0f;
        }
        float theta = (abs(x) < 1e-6f && abs(y) < 1e-6f) ? 0.0f : atan2(y, x);
        if (u.solver == 2u) {
            int ord = clamp(abs(int(round(n))), 0, 12);
            float k = max(round(m), 1.0f) * PI_F * 1.2f;
            float j = bessel_jn(ord, k * r);
            return j * cos(float(ord) * theta);
        } else if (u.solver == 0u) {
            return a * cos((m + 1.0f) * PI_F * r) * cos(n * theta);
        } else {
            return b * sin((m + 1.0f) * PI_F * r) * sin(n * theta);
        }
    } else { // Hexagonal
        float sum = 0.0f;
        for (uint i = 0u; i < 3u; ++i) {
            float angle = float(i) * (TAU_F / 3.0f);
            float ca = cos(angle);
            float sa = sin(angle);
            float u_coord = x * ca + y * sa;
            float v_coord = -x * sa + y * ca;
            sum += cos(n * PI_F * u_coord) * cos(m * PI_F * v_coord);
        }
        return a * (sum / 3.0f);
    }
}

inline float chladni_w(constant ShaderUniforms& u, float2 p) {
    float2 wp = to_wave_space(u, p);
    if (u.use_tri_band != 0u) {
        float w_bass = eval_mode_w(u, wp, u.bass_m, u.bass_n, 1.0f, 1.0f);
        float w_mid = eval_mode_w(u, wp, u.mid_m, u.mid_n, 1.0f, 1.0f);
        float w_treble = eval_mode_w(u, wp, u.treble_m, u.treble_n, 1.0f, 1.0f);
        return w_bass * u.e_bass + w_mid * u.e_mid + w_treble * u.e_treble;
    }
    return eval_mode_w(u, wp, u.m, u.n, u.a, u.b);
}

// --- Deterministic Per-Particle Hash RNG ---
inline uint pcg_hash(uint val) {
    uint state = val * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

inline float rand_01(uint seed) {
    return float(pcg_hash(seed)) / 4294967295.0f;
}

inline float rand_signed(uint seed) {
    return rand_01(seed) * 2.0f - 1.0f;
}

// --- GPU Compute Particle Simulation ---
kernel void cs_main(
    constant ShaderUniforms& u [[buffer(0)]],
    device ChladniParticle* particles [[buffer(1)]],
    uint idx [[thread_position_in_grid]]
) {
    if (idx >= u.active_particles) {
        return;
    }

    ChladniParticle p = particles[idx];
    float2 pos = float2(p.pos_x, p.pos_y);
    float2 vel = float2(p.vel_x, p.vel_y);

    float dt = clamp(u.dt, 0.001f, 0.033f);
    float eps = 0.002f;
    float aspect = u.view_width / max(u.view_height, 1.0f);
    float inv_aspect_x = (u.use_screen_borders != 0u && aspect > 1.0f) ? (1.0f / aspect) : 1.0f;
    float inv_aspect_y = (u.use_screen_borders != 0u && aspect < 1.0f) ? aspect : 1.0f;
    float eps_x = eps * inv_aspect_x;
    float eps_y = eps * inv_aspect_y;

    // 1. Gradient of vibration energy -grad(w^2) = -2 * w * grad(w)
    float w = chladni_w(u, pos);
    float abs_w = abs(w);
    float dw_dx = (chladni_w(u, pos + float2(eps_x, 0.0f)) - chladni_w(u, pos - float2(eps_x, 0.0f))) / (2.0f * eps);
    float dw_dy = (chladni_w(u, pos + float2(0.0f, eps_y)) - chladni_w(u, pos - float2(0.0f, eps_y))) / (2.0f * eps);

    float fx = -2.0f * w * dw_dx;
    float fy = -2.0f * w * dw_dy;

    // Tangential curl / swirl along iso-contours
    float curl_x = -dw_dy * w * u.swirl_strength;
    float curl_y = dw_dx * w * u.swirl_strength;

    float kick_force = u.kick_force * 60.0f * u.drive_energy;
    float friction_factor = pow(1.0f - clamp(u.friction, 0.001f, 0.3f), dt * 60.0f);
    float jitter = u.brownian_jitter * 60.0f * (u.drive_energy + 0.1f);

    uint frame_seed = idx ^ (uint(u.time * 1000.0f) * 1664525u + 1013904223u);
    float jx = rand_signed(frame_seed);
    float jy = rand_signed(frame_seed ^ 0x9e3779b9u);

    // 2. Beat-transient scatter impulse (NOT multiplied by w -> scatters settled w=0 grains, zero radial drift)
    float dist_center = length(pos);
    float2 radial = pos / max(dist_center, 1e-4f);
    float2 tangent = float2(-radial.y, radial.x);
    float bx = rand_signed(frame_seed ^ 0x85ebca6bu);
    float by = rand_signed(frame_seed ^ 0xc2b2ae35u);
    float2 beat_scatter = (tangent * 0.45f + float2(bx, by) * 0.95f) * (u.beat_kick * 3.4f);

    // 3. Integrate velocity & position
    float ax = (fx + curl_x) * kick_force + jx * jitter * abs_w;
    float ay = (fy + curl_y) * kick_force + jy * jitter * abs_w;

    vel = (vel + float2(ax, ay) * dt + beat_scatter * dt) * friction_factor;

    float max_speed = 1.8f;
    float speed_sq = dot(vel, vel);
    if (speed_sq > max_speed * max_speed) {
        vel = vel * (max_speed / sqrt(speed_sq));
    }

    pos = pos + float2(vel.x * inv_aspect_x, vel.y * inv_aspect_y) * dt;

    // 4. Boundary handling (0=Bounce, 1=Wrap, 2=RespawnRandom)
    if (u.use_screen_borders != 0u) {
        float bound = 0.995f;
        if (u.boundary_mode == 0u) {
            if (abs(pos.x) > bound) {
                pos.x = sign(pos.x) * bound;
                vel.x = -vel.x * 0.7f;
            }
            if (abs(pos.y) > bound) {
                pos.y = sign(pos.y) * bound;
                vel.y = -vel.y * 0.7f;
            }
        } else if (u.boundary_mode == 1u) {
            if (pos.x > bound) { pos.x = -bound; } else if (pos.x < -bound) { pos.x = bound; }
            if (pos.y > bound) { pos.y = -bound; } else if (pos.y < -bound) { pos.y = bound; }
        } else {
            if (abs(pos.x) > bound || abs(pos.y) > bound) {
                pos.x = rand_signed(frame_seed ^ 0x27d4eb2fu) * 0.98f;
                pos.y = rand_signed(frame_seed ^ 0x165667b1u) * 0.98f;
                vel = float2(0.0f, 0.0f);
            }
        }
    } else if (u.geometry == 0u) { // Square
        float bound = 0.98f;
        if (u.boundary_mode == 0u) {
            if (abs(pos.x) > bound) {
                pos.x = sign(pos.x) * bound;
                vel.x = -vel.x * 0.7f;
            }
            if (abs(pos.y) > bound) {
                pos.y = sign(pos.y) * bound;
                vel.y = -vel.y * 0.7f;
            }
        } else if (u.boundary_mode == 1u) {
            if (pos.x > bound) { pos.x = -bound; } else if (pos.x < -bound) { pos.x = bound; }
            if (pos.y > bound) { pos.y = -bound; } else if (pos.y < -bound) { pos.y = bound; }
        } else {
            if (abs(pos.x) > bound || abs(pos.y) > bound) {
                pos.x = rand_signed(frame_seed ^ 0x27d4eb2fu) * 0.9f;
                pos.y = rand_signed(frame_seed ^ 0x165667b1u) * 0.9f;
                vel = float2(0.0f, 0.0f);
            }
        }
    } else if (u.geometry == 1u) { // Circular
        float r = length(pos);
        float max_r = 0.98f;
        if (r > max_r) {
            if (u.boundary_mode == 0u) {
                float2 nrm = pos / max(r, 1e-5f);
                float d = dot(vel, nrm);
                vel = (vel - 2.0f * d * nrm) * 0.7f;
                pos = nrm * max_r;
            } else if (u.boundary_mode == 1u) {
                pos = -pos * 0.95f;
            } else {
                float ang = rand_01(frame_seed ^ 0x27d4eb2fu) * TAU_F;
                float dst = sqrt(rand_01(frame_seed ^ 0x165667b1u)) * 0.85f;
                pos = float2(cos(ang), sin(ang)) * dst;
                vel = float2(0.0f, 0.0f);
            }
        }
    } else { // Hexagonal
        float hex_bound = 0.96f;
        float qx = abs(pos.x);
        float qy = abs(pos.y);
        bool is_outside = (qx * 0.866025f + qy * 0.5f > hex_bound) || (qy > hex_bound);
        if (is_outside) {
            if (u.boundary_mode == 0u) {
                pos = pos * 0.95f;
                vel = -vel * 0.6f;
            } else if (u.boundary_mode == 1u) {
                pos = -pos * 0.9f;
            } else {
                pos.x = rand_signed(frame_seed ^ 0x27d4eb2fu) * 0.5f;
                pos.y = rand_signed(frame_seed ^ 0x165667b1u) * 0.5f;
                vel = float2(0.0f, 0.0f);
            }
        }
    }

    float vel_mag = length(vel);
    p.pos_x = pos.x;
    p.pos_y = pos.y;
    p.vel_x = vel.x;
    p.vel_y = vel.y;
    p.energy = clamp(vel_mag * 5.0f + abs_w * 2.0f, 0.0f, 1.0f);
    p.life = fract(p.life + dt * 0.1f);
    particles[idx] = p;
}

// --- Fullscreen Vertex Shader (Background Fade & Blit) ---
struct BgVertexOutput {
    float4 position [[position]];
    float2 uv;
    float2 tex_uv;
};

vertex BgVertexOutput vs_bg(uint vid [[vertex_id]]) {
    BgVertexOutput out;
    float x = float((vid << 1u) & 2u);
    float y = float(vid & 2u);
    float2 ndc = float2(x * 2.0f - 1.0f, y * 2.0f - 1.0f);
    out.position = float4(ndc, 0.0f, 1.0f);
    out.uv = ndc;
    out.tex_uv = float2(x, 1.0f - y);
    return out;
}

constexpr sampler trail_sampler(coord::normalized, address::clamp_to_edge, filter::linear);

// Offscreen Ping-Pong Persistence Decay Pass
fragment float4 fs_bg(
    BgVertexOutput in [[stage_in]],
    constant ShaderUniforms& u [[buffer(0)]],
    texture2d<float> prev_frame_tex [[texture(0)]]
) {
    float3 prev = prev_frame_tex.sample(trail_sampler, in.tex_uv).rgb;
    float3 decayed = prev * clamp(u.trail_persistence, 0.0f, 0.99f);
    return float4(decayed, 1.0f);
}

inline float3 compute_plate_bg(constant ShaderUniforms& u, float2 ndc_uv) {
    if (u.show_nodal_lines == 0u) {
        return float3(0.015f, 0.018f, 0.026f);
    }

    float2 plate_p = ndc_uv;
    if (u.use_screen_borders == 0u) {
        float aspect = u.view_width / max(u.view_height, 1.0f);
        float2 p = ndc_uv;
        if (aspect > 1.0f) {
            p.x = p.x * aspect;
        } else {
            p.y = p.y / aspect;
        }

        float scale = 1.15f;
        plate_p = p * scale;

        bool inside = false;
        if (u.geometry == 0u) {
            inside = abs(plate_p.x) <= 1.0f && abs(plate_p.y) <= 1.0f;
        } else if (u.geometry == 1u) {
            inside = length(plate_p) <= 1.0f;
        } else {
            float q_x = abs(plate_p.x);
            float q_y = abs(plate_p.y);
            inside = (q_x * 0.866025f + q_y * 0.5f <= 1.0f) && (q_y <= 1.0f);
        }

        if (!inside) {
            return float3(0.012f, 0.014f, 0.020f);
        }
    }

    float w = chladni_w(u, plate_p);
    float abs_w = abs(w);
    float line_width = 0.04f;
    float line_glow = exp(-abs_w * abs_w / (line_width * line_width));

    float3 base_bg = float3(0.022f, 0.026f, 0.036f);
    float3 glow_color = float3(0.10f, 0.34f, 0.62f) * u.nodal_intensity;

    return mix(base_bg, base_bg + glow_color, line_glow);
}

// Viewport Composite / Blit Fragment Shader
fragment float4 fs_blit(
    BgVertexOutput in [[stage_in]],
    constant ShaderUniforms& u [[buffer(0)]],
    texture2d<float> prev_frame_tex [[texture(0)]]
) {
    float3 base_bg = compute_plate_bg(u, in.uv);
    float3 trail_rgb = prev_frame_tex.sample(trail_sampler, in.tex_uv).rgb;
    float3 bloom = trail_rgb / (float3(1.0f) + trail_rgb * 0.28f);
    return float4(base_bg + bloom, 1.0f);
}

// --- Instanced Particle Pass (Rendered with Additive Blending into Ping-Pong Target) ---
constant float2 QUAD_VERTICES[6] = {
    float2(-1.0f, -1.0f),
    float2( 1.0f, -1.0f),
    float2(-1.0f,  1.0f),
    float2(-1.0f,  1.0f),
    float2( 1.0f, -1.0f),
    float2( 1.0f,  1.0f),
};

struct ParticleVertexOutput {
    float4 position [[position]];
    float2 quad_coord;
    float energy;
    float speed;
    float life;
};

vertex ParticleVertexOutput vs_particles(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    constant ShaderUniforms& u [[buffer(0)]],
    device const ChladniParticle* particles [[buffer(1)]]
) {
    ParticleVertexOutput out;

    float2 quad_pos = QUAD_VERTICES[vid];
    ChladniParticle inst = particles[iid];
    float2 inst_pos = float2(inst.pos_x, inst.pos_y);
    float2 inst_vel = float2(inst.vel_x, inst.vel_y);

    float aspect = u.view_width / max(u.view_height, 1.0f);
    float2 plate_pos = inst_pos;
    if (u.use_screen_borders == 0u) {
        float scale = 1.0f / 1.15f;
        plate_pos = inst_pos * scale;
        if (aspect > 1.0f) {
            plate_pos.x = plate_pos.x / aspect;
        } else {
            plate_pos.y = plate_pos.y * aspect;
        }
    }

    float p_radius = (u.particle_size / max(u.view_height, 1.0f)) * 2.0f;
    float2 screen_offset = quad_pos * p_radius;
    screen_offset.x = screen_offset.x / aspect;

    out.position = float4(plate_pos + screen_offset, 0.0f, 1.0f);
    out.quad_coord = quad_pos;
    out.energy = inst.energy;
    out.speed = length(inst_vel);
    out.life = inst.life;

    return out;
}

fragment float4 fs_particles(
    ParticleVertexOutput in [[stage_in]],
    constant ShaderUniforms& u [[buffer(0)]]
) {
    float dist_sq = dot(in.quad_coord, in.quad_coord);
    if (dist_sq > 1.0f) {
        discard_fragment();
    }

    float alpha = (1.0f - smoothstep(0.25f, 1.0f, dist_sq)) * 0.24f;
    float3 color = float3(1.0f);

    if (u.color_mode == 0u) { // Velocity Heatmap
        float t = clamp(in.speed * 4.0f + in.energy * 0.4f, 0.0f, 1.0f);
        float3 c0 = float3(0.1f, 0.15f, 0.85f);
        float3 c1 = float3(0.05f, 0.85f, 0.95f);
        float3 c2 = float3(0.95f, 0.9f, 0.1f);
        float3 c3 = float3(1.0f, 0.2f, 0.05f);

        if (t < 0.33f) {
            color = mix(c0, c1, t / 0.33f);
        } else if (t < 0.66f) {
            color = mix(c1, c2, (t - 0.33f) / 0.33f);
        } else {
            color = mix(c2, c3, (t - 0.66f) / 0.34f);
        }
    } else if (u.color_mode == 1u) { // Nodal Line Glow
        float nodal_proximity = 1.0f - clamp(in.energy * 1.5f, 0.0f, 1.0f);
        float3 base_cyan = float3(0.1f, 0.85f, 1.0f);
        float3 excited_magenta = float3(1.0f, 0.15f, 0.7f);
        color = mix(excited_magenta, base_cyan, nodal_proximity * nodal_proximity);
    } else if (u.color_mode == 2u) { // Metallic Sand
        float spec = pow(max(1.0f - dist_sq, 0.0f), 3.0f);
        float3 bronze = float3(0.72f, 0.52f, 0.28f);
        float3 gold = float3(0.98f, 0.82f, 0.42f);
        float3 highlight = float3(1.0f, 0.98f, 0.85f);
        float3 base_metal = mix(bronze, gold, clamp(in.energy * 2.0f, 0.0f, 1.0f));
        color = base_metal + highlight * spec * 0.6f;
    } else if (u.color_mode == 3u) { // Cyber Phosphor
        float3 phosphor_green = float3(0.2f, 1.0f, 0.4f);
        float3 phosphor_bright = float3(0.8f, 1.0f, 0.9f);
        float glow = clamp(in.speed * 3.0f + in.energy * 0.5f, 0.0f, 1.0f);
        color = mix(phosphor_green, phosphor_bright, glow);
    } else { // Custom Gradient
        float3 custom_low = float3(u.custom_low_r, u.custom_low_g, u.custom_low_b);
        float3 custom_high = float3(u.custom_high_r, u.custom_high_g, u.custom_high_b);
        float t = clamp(in.speed * 2.5f + in.energy * 0.5f, 0.0f, 1.0f);
        color = mix(custom_low, custom_high, t);
    }

    return float4(color * alpha, alpha);
}
