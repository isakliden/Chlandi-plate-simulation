use crate::audio::dsp::AudioDspProcessor;
use crate::physics::particles::GpuParticle;
use crate::types::{
    AppPreset, AudioSettings, FrequencyMappingCurve, FrequencyTrackingMode, PhysicsSettings,
};
use rand::{rngs::SmallRng, Rng, SeedableRng};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

pub struct ChladniDspHandle {
    processor: AudioDspProcessor,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ChladniDspConfig {
    pub input_gain: f32,
    pub noise_gate_threshold: f32,
    pub fft_size: u32,
    pub tracking_mode: u32,
    pub attack_speed: f32,
    pub release_speed: f32,
    pub mapping_curve: u32,
    pub manual_override: u32,
    pub manual_m: f32,
    pub manual_n: f32,
    pub manual_a: f32,
    pub manual_b: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ChladniDspOutput {
    pub detected_frequency: f32,
    pub smoothed_energy: f32,
    pub m: f32,
    pub n: f32,
    pub a: f32,
    pub b: f32,
    pub bass_m: f32,
    pub bass_n: f32,
    pub mid_m: f32,
    pub mid_n: f32,
    pub treble_m: f32,
    pub treble_n: f32,
    pub e_bass: f32,
    pub e_mid: f32,
    pub e_treble: f32,
    pub beat_kick: f32,
    pub vu_peak: f32,
    pub vu_rms: f32,
}

fn map_tracking_mode(code: u32) -> FrequencyTrackingMode {
    match code {
        0 => FrequencyTrackingMode::TriBandSuperposition,
        1 => FrequencyTrackingMode::DominantPeak,
        2 => FrequencyTrackingMode::SubBassFocus,
        3 => FrequencyTrackingMode::HarmonicChordBlend,
        4 => FrequencyTrackingMode::MultiBandWeighted,
        _ => FrequencyTrackingMode::TriBandSuperposition,
    }
}

fn map_curve(code: u32) -> FrequencyMappingCurve {
    match code {
        0 => FrequencyMappingCurve::Linear,
        1 => FrequencyMappingCurve::LogarithmicOctaves,
        2 => FrequencyMappingCurve::QuantizedHarmonics,
        _ => FrequencyMappingCurve::LogarithmicOctaves,
    }
}

fn build_output(processor: &AudioDspProcessor, physics: &PhysicsSettings) -> ChladniDspOutput {
    ChladniDspOutput {
        detected_frequency: processor.detected_frequency,
        smoothed_energy: processor.smoothed_energy,
        m: physics.m,
        n: physics.n,
        a: physics.a,
        b: physics.b,
        bass_m: processor.bass_m,
        bass_n: processor.bass_n,
        mid_m: processor.mid_m,
        mid_n: processor.mid_n,
        treble_m: processor.treble_m,
        treble_n: processor.treble_n,
        e_bass: processor.e_bass,
        e_mid: processor.e_mid,
        e_treble: processor.e_treble,
        beat_kick: processor.beat_kick,
        vu_peak: processor.vu_peak,
        vu_rms: processor.vu_rms,
    }
}

/// Allocates a new opaque `ChladniDspHandle` on the heap.
/// Callers must free it once with `chladni_dsp_destroy`.
#[no_mangle]
pub extern "C" fn chladni_dsp_create(fft_size: u32) -> *mut ChladniDspHandle {
    catch_unwind(|| {
        let size = (fft_size as usize).max(256);
        let handle = Box::new(ChladniDspHandle {
            processor: AudioDspProcessor::new(size),
        });
        Box::into_raw(handle)
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Frees a `ChladniDspHandle` previously returned by `chladni_dsp_create`.
///
/// # Safety
/// `handle` must either be null or a valid pointer allocated by `chladni_dsp_create`
/// that has not already been destroyed.
#[no_mangle]
pub unsafe extern "C" fn chladni_dsp_destroy(handle: *mut ChladniDspHandle) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(Box::from_raw(handle));
    }));
}

/// Injects an immediate beat scatter impulse into the DSP processor.
///
/// # Safety
/// `handle` must be null or point to a valid, exclusively accessed `ChladniDspHandle`.
#[no_mangle]
pub unsafe extern "C" fn chladni_dsp_trigger_kick(handle: *mut ChladniDspHandle, strength: f32) {
    if handle.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let dsp = unsafe { &mut (*handle).processor };
        dsp.beat_kick = dsp.beat_kick.max(strength.clamp(0.0, 2.5));
    }));
}

/// Runs one frame of sliding-window FFT, inverted perceptual tilt, tri-band modal extraction,
/// and bass-driven beat-kick detection over the supplied mono PCM samples.
///
/// # Safety
/// - `handle` must point to a valid `ChladniDspHandle` created by `chladni_dsp_create`.
/// - When `sample_count > 0`, `samples_ptr` must be valid for reads of `sample_count` `f32` values.
/// - `config_ptr`, if non-null, must be valid for reads of one `ChladniDspConfig`.
#[no_mangle]
pub unsafe extern "C" fn chladni_dsp_process(
    handle: *mut ChladniDspHandle,
    samples_ptr: *const f32,
    sample_count: usize,
    sample_rate: u32,
    dt: f32,
    config_ptr: *const ChladniDspConfig,
) -> ChladniDspOutput {
    if handle.is_null() {
        return ChladniDspOutput::default();
    }

    catch_unwind(AssertUnwindSafe(|| {
        let dsp = unsafe { &mut (*handle).processor };
        let cfg = if config_ptr.is_null() {
            None
        } else {
            Some(unsafe { *config_ptr })
        };

        let mut audio_settings = AudioSettings::default();
        let mut physics_settings = PhysicsSettings::default();

        if let Some(c) = cfg {
            audio_settings.input_gain = c.input_gain.clamp(0.0, 20.0);
            audio_settings.noise_gate_threshold = c.noise_gate_threshold.clamp(0.0, 1.0);
            audio_settings.fft_size = (c.fft_size as usize).clamp(256, 8192);
            audio_settings.tracking_mode = map_tracking_mode(c.tracking_mode);
            audio_settings.attack_speed = c.attack_speed.clamp(0.01, 1.0);
            audio_settings.release_speed = c.release_speed.clamp(0.01, 1.0);

            physics_settings.mapping_curve = map_curve(c.mapping_curve);
            physics_settings.manual_override = c.manual_override != 0;
            physics_settings.m = c.manual_m;
            physics_settings.n = c.manual_n;
            physics_settings.a = c.manual_a;
            physics_settings.b = c.manual_b;

            dsp.resize_fft(audio_settings.fft_size);
        }

        let samples: &[f32] = if samples_ptr.is_null() || sample_count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(samples_ptr, sample_count) }
        };

        dsp.process_samples(
            samples,
            sample_rate,
            &audio_settings,
            &mut physics_settings,
            dt,
        );

        build_output(dsp, &physics_settings)
    }))
    .unwrap_or_default()
}

/// Fills an output buffer of `count` `GpuParticle` elements using the deterministic Chladni seed.
///
/// # Safety
/// `out_ptr` must be valid for writes of `count` `GpuParticle` elements when `count > 0`.
#[no_mangle]
pub unsafe extern "C" fn chladni_fill_initial_particles(out_ptr: *mut GpuParticle, count: usize) {
    if out_ptr.is_null() || count == 0 {
        return;
    }

    let _ = catch_unwind(AssertUnwindSafe(|| {
        let out = unsafe { std::slice::from_raw_parts_mut(out_ptr, count) };
        let mut rng = SmallRng::seed_from_u64(0x00C0_FFEE_1AD1_9173);
        for particle in out.iter_mut() {
            particle.position = [rng.gen_range(-0.95..0.95), rng.gen_range(-0.95..0.95)];
            particle.velocity = [0.0, 0.0];
            particle.energy = 0.0;
            particle.life = rng.gen_range(0.0..1.0);
        }
    }));
}

fn c_str_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let cstr = unsafe { CStr::from_ptr(ptr) };
    cstr.to_str().ok().map(|s| s.to_owned())
}

fn string_to_c_ptr(s: String) -> *mut c_char {
    CString::new(s).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Loads presets JSON from `path_utf8` (seeding built-in presets if absent).
/// Returns a newly allocated UTF-8 C string that must be freed with `chladni_string_free`.
///
/// # Safety
/// `path_utf8` must be a valid null-terminated UTF-8 C string or null.
#[no_mangle]
pub unsafe extern "C" fn chladni_presets_load_json(path_utf8: *const c_char) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(path_str) = c_str_to_string(path_utf8) else {
            return std::ptr::null_mut();
        };
        let path = PathBuf::from(path_str);
        let presets = AppPreset::load_from_path(&path);
        match serde_json::to_string(&presets) {
            Ok(json) => string_to_c_ptr(json),
            Err(_) => std::ptr::null_mut(),
        }
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Serializes and saves `json_utf8` (validated as `Vec<AppPreset>`) to `path_utf8`.
/// Returns `0` on success, `-1` on invalid arguments/JSON, or `-2` on I/O error.
///
/// # Safety
/// `path_utf8` and `json_utf8` must be valid null-terminated UTF-8 C strings.
#[no_mangle]
pub unsafe extern "C" fn chladni_presets_save_json(
    path_utf8: *const c_char,
    json_utf8: *const c_char,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(path_str) = c_str_to_string(path_utf8) else {
            return -1;
        };
        let Some(json_str) = c_str_to_string(json_utf8) else {
            return -1;
        };
        let Ok(presets) = serde_json::from_str::<Vec<AppPreset>>(&json_str) else {
            return -1;
        };
        let path = PathBuf::from(path_str);
        match AppPreset::save_to_path(&presets, &path) {
            Ok(()) => 0,
            Err(_) => -2,
        }
    }))
    .unwrap_or(-1)
}

/// Returns built-in default presets serialized as a UTF-8 JSON C string.
/// Caller must free the returned string with `chladni_string_free`.
#[no_mangle]
pub extern "C" fn chladni_presets_built_in_json() -> *mut c_char {
    catch_unwind(|| {
        let presets = AppPreset::built_in_presets();
        match serde_json::to_string(&presets) {
            Ok(json) => string_to_c_ptr(json),
            Err(_) => std::ptr::null_mut(),
        }
    })
    .unwrap_or(std::ptr::null_mut())
}

/// Frees a C string returned by `chladni_presets_load_json` or `chladni_presets_built_in_json`.
///
/// # Safety
/// `ptr` must either be null or a pointer returned by one of the `chladni_presets_*_json`
/// functions that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn chladni_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(CString::from_raw(ptr));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn ffi_structs_have_expected_sizes() {
        assert_eq!(std::mem::size_of::<GpuParticle>(), 24);
        assert_eq!(std::mem::size_of::<ChladniDspConfig>(), 48);
        assert_eq!(std::mem::size_of::<ChladniDspOutput>(), 72);
    }

    #[test]
    fn ffi_dsp_roundtrip_and_bass_kick() {
        let handle = chladni_dsp_create(1024);
        assert!(!handle.is_null());

        let cfg = ChladniDspConfig {
            input_gain: 2.2,
            noise_gate_threshold: 0.005,
            fft_size: 1024,
            tracking_mode: 0,
            attack_speed: 0.45,
            release_speed: 0.12,
            mapping_curve: 1,
            manual_override: 0,
            manual_m: 3.0,
            manual_n: 5.0,
            manual_a: 1.0,
            manual_b: 1.0,
        };

        let silence = vec![0.0_f32; 1024];
        for _ in 0..8 {
            unsafe {
                chladni_dsp_process(handle, silence.as_ptr(), silence.len(), 48_000, 1.0 / 60.0, &cfg);
            }
        }

        let mut hihat = vec![0.0_f32; 1024];
        for (i, s) in hihat.iter_mut().enumerate() {
            let env = (i as f32 / 128.0).min(1.0);
            *s = env * 0.8 * (2.0 * PI * 8000.0 * i as f32 / 48_000.0).sin();
        }
        let hihat_out = unsafe {
            chladni_dsp_process(handle, hihat.as_ptr(), hihat.len(), 48_000, 1.0 / 60.0, &cfg)
        };
        assert!(hihat_out.beat_kick < 0.05);

        let mut bass = vec![0.0_f32; 1024];
        for (i, s) in bass.iter_mut().enumerate() {
            let env = (i as f32 / 64.0).min(1.0);
            *s = env * 0.8 * (2.0 * PI * 60.0 * i as f32 / 48_000.0).sin();
        }
        let bass_out = unsafe {
            chladni_dsp_process(handle, bass.as_ptr(), bass.len(), 48_000, 1.0 / 60.0, &cfg)
        };
        assert!(bass_out.beat_kick > 0.3);

        unsafe {
            chladni_dsp_trigger_kick(handle, 1.8);
            let kicked = chladni_dsp_process(handle, std::ptr::null(), 0, 48_000, 1.0 / 60.0, &cfg);
            assert!(kicked.beat_kick > 1.0);
            chladni_dsp_destroy(handle);
            chladni_dsp_destroy(std::ptr::null_mut());
        }
    }

    #[test]
    fn ffi_particles_and_presets_roundtrip() {
        let mut buf = vec![
            GpuParticle {
                position: [0.0, 0.0],
                velocity: [9.0, 9.0],
                energy: 9.0,
                life: 9.0,
            };
            256
        ];
        unsafe {
            chladni_fill_initial_particles(buf.as_mut_ptr(), buf.len());
        }
        for p in &buf {
            assert!(p.position[0].abs() <= 0.95);
            assert!(p.position[1].abs() <= 0.95);
            assert_eq!(p.velocity, [0.0, 0.0]);
            assert_eq!(p.energy, 0.0);
            assert!((0.0..=1.0).contains(&p.life));
        }

        let dir = std::env::temp_dir().join(format!("chladni_ffi_preset_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path_c = CString::new(dir.join("presets.json").to_string_lossy().as_ref()).unwrap();

        unsafe {
            let loaded_ptr = chladni_presets_load_json(path_c.as_ptr());
            assert!(!loaded_ptr.is_null());
            let loaded_str = CStr::from_ptr(loaded_ptr).to_str().unwrap().to_owned();
            chladni_string_free(loaded_ptr);

            let mut presets: Vec<AppPreset> = serde_json::from_str(&loaded_str).unwrap();
            assert!(!presets.is_empty());
            presets[0].name = "iOS Custom Test".to_string();
            let updated_c = CString::new(serde_json::to_string(&presets).unwrap()).unwrap();
            assert_eq!(chladni_presets_save_json(path_c.as_ptr(), updated_c.as_ptr()), 0);

            let reloaded_ptr = chladni_presets_load_json(path_c.as_ptr());
            let reloaded_str = CStr::from_ptr(reloaded_ptr).to_str().unwrap().to_owned();
            chladni_string_free(reloaded_ptr);
            let reloaded: Vec<AppPreset> = serde_json::from_str(&reloaded_str).unwrap();
            assert_eq!(reloaded[0].name, "iOS Custom Test");

            let built_in_ptr = chladni_presets_built_in_json();
            assert!(!built_in_ptr.is_null());
            chladni_string_free(built_in_ptr);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
