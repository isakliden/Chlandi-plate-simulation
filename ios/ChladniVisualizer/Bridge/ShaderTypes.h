#ifndef SHADER_TYPES_H
#define SHADER_TYPES_H

#ifdef __METAL_VERSION__
#include <metal_stdlib>
#define CHLADNI_U32 uint
#else
#include <stdint.h>
#define CHLADNI_U32 uint32_t
#endif

typedef struct {
    // Block 0 (16 bytes)
    float view_width;
    float view_height;
    float time;
    float dt;

    // Block 1 (16 bytes)
    float particle_size;
    CHLADNI_U32 active_particles;
    CHLADNI_U32 color_mode;
    CHLADNI_U32 show_nodal_lines;

    // Block 2 (16 bytes)
    float nodal_intensity;
    CHLADNI_U32 geometry;
    CHLADNI_U32 solver;
    CHLADNI_U32 boundary_mode;

    // Block 3 (16 bytes)
    float m;
    float n;
    float a;
    float b;

    // Block 4 (16 bytes)
    float kick_force;
    float friction;
    float brownian_jitter;
    float drive_energy;

    // Block 5 (16 bytes)
    float bass_m;
    float bass_n;
    float mid_m;
    float mid_n;

    // Block 6 (16 bytes)
    float treble_m;
    float treble_n;
    float e_bass;
    float e_mid;

    // Block 7 (16 bytes)
    float e_treble;
    CHLADNI_U32 use_tri_band;
    float beat_kick;
    float trail_persistence;

    // Block 8 (16 bytes)
    float custom_low_r;
    float custom_low_g;
    float custom_low_b;
    float swirl_strength;

    // Block 9 (16 bytes)
    float custom_high_r;
    float custom_high_g;
    float custom_high_b;
    CHLADNI_U32 use_screen_borders;
} ShaderUniforms;

typedef struct {
    float pos_x;
    float pos_y;
    float vel_x;
    float vel_y;
    float energy;
    float life;
} ChladniParticle;

#ifdef __METAL_VERSION__
static_assert(sizeof(ShaderUniforms) == 160, "ShaderUniforms must be 160 bytes");
static_assert(sizeof(ChladniParticle) == 24, "ChladniParticle must be 24 bytes");
#else
_Static_assert(sizeof(ShaderUniforms) == 160, "ShaderUniforms must be 160 bytes");
_Static_assert(sizeof(ChladniParticle) == 24, "ChladniParticle must be 24 bytes");
#endif

#endif /* SHADER_TYPES_H */
