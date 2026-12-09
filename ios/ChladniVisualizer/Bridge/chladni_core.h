#ifndef CHLADNI_CORE_H
#define CHLADNI_CORE_H

#include "ShaderTypes.h"
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ChladniDspHandle ChladniDspHandle;

typedef struct {
    float input_gain;
    float noise_gate_threshold;
    uint32_t fft_size;
    uint32_t tracking_mode;
    float attack_speed;
    float release_speed;
    uint32_t mapping_curve;
    uint32_t manual_override;
    float manual_m;
    float manual_n;
    float manual_a;
    float manual_b;
} ChladniDspConfig;

typedef struct {
    float detected_frequency;
    float smoothed_energy;
    float m;
    float n;
    float a;
    float b;
    float bass_m;
    float bass_n;
    float mid_m;
    float mid_n;
    float treble_m;
    float treble_n;
    float e_bass;
    float e_mid;
    float e_treble;
    float beat_kick;
    float vu_peak;
    float vu_rms;
} ChladniDspOutput;

ChladniDspHandle* chladni_dsp_create(uint32_t fft_size);
void chladni_dsp_destroy(ChladniDspHandle* handle);
void chladni_dsp_trigger_kick(ChladniDspHandle* handle, float strength);

ChladniDspOutput chladni_dsp_process(
    ChladniDspHandle* handle,
    const float* samples_ptr,
    size_t sample_count,
    uint32_t sample_rate,
    float dt,
    const ChladniDspConfig* config_ptr
);

void chladni_fill_initial_particles(ChladniParticle* out_ptr, size_t count);

char* chladni_presets_load_json(const char* path_utf8);
int32_t chladni_presets_save_json(const char* path_utf8, const char* json_utf8);
char* chladni_presets_built_in_json(void);
void chladni_string_free(char* ptr);

#ifdef __cplusplus
}
#endif

#endif /* CHLADNI_CORE_H */
