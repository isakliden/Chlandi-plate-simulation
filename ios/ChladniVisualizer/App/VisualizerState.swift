import Combine
import Foundation
import SwiftUI
import UIKit

enum PlateGeometryCodable: String, Codable, CaseIterable, Identifiable {
    case Square
    case Circular
    case Hexagonal

    var id: String { rawValue }

    var label: String { rawValue }

    var shaderCode: UInt32 {
        switch self {
        case .Square: return 0
        case .Circular: return 1
        case .Hexagonal: return 2
        }
    }
}

enum ModalSolverCodable: String, Codable, CaseIterable, Identifiable {
    case ClassicSymmetric
    case AsymmetricMixed
    case BesselCircular

    var id: String { rawValue }

    var label: String {
        switch self {
        case .ClassicSymmetric: return "Classic Symmetric"
        case .AsymmetricMixed: return "Asymmetric Mixed"
        case .BesselCircular: return "Bessel Circular Modes"
        }
    }

    var shaderCode: UInt32 {
        switch self {
        case .ClassicSymmetric: return 0
        case .AsymmetricMixed: return 1
        case .BesselCircular: return 2
        }
    }
}

enum FrequencyTrackingCodable: String, Codable, CaseIterable, Identifiable {
    case TriBandSuperposition
    case DominantPeak
    case SubBassFocus
    case HarmonicChordBlend
    case MultiBandWeighted

    var id: String { rawValue }

    var label: String {
        switch self {
        case .TriBandSuperposition: return "Tri-Band Superposition"
        case .DominantPeak: return "Dominant Peak"
        case .SubBassFocus: return "Sub-Bass Focus"
        case .HarmonicChordBlend: return "Harmonic Chord Blend"
        case .MultiBandWeighted: return "Multi-Band Weighted"
        }
    }

    var ffiCode: UInt32 {
        switch self {
        case .TriBandSuperposition: return 0
        case .DominantPeak: return 1
        case .SubBassFocus: return 2
        case .HarmonicChordBlend: return 3
        case .MultiBandWeighted: return 4
        }
    }
}

enum FrequencyMappingCodable: String, Codable, CaseIterable, Identifiable {
    case Linear
    case LogarithmicOctaves
    case QuantizedHarmonics

    var id: String { rawValue }

    var label: String {
        switch self {
        case .Linear: return "Linear"
        case .LogarithmicOctaves: return "Logarithmic Octaves"
        case .QuantizedHarmonics: return "Quantized Harmonics"
        }
    }

    var ffiCode: UInt32 {
        switch self {
        case .Linear: return 0
        case .LogarithmicOctaves: return 1
        case .QuantizedHarmonics: return 2
        }
    }
}

enum ColorMappingCodable: String, Codable, CaseIterable, Identifiable {
    case VelocityHeatmap
    case NodalLineGlow
    case MetallicSand
    case CyberPhosphor
    case CustomGradient

    var id: String { rawValue }

    var label: String {
        switch self {
        case .VelocityHeatmap: return "Velocity Heatmap"
        case .NodalLineGlow: return "Nodal Line Glow"
        case .MetallicSand: return "Metallic Sand"
        case .CyberPhosphor: return "Cyber Phosphor"
        case .CustomGradient: return "Custom Gradient"
        }
    }

    var shaderCode: UInt32 {
        switch self {
        case .VelocityHeatmap: return 0
        case .NodalLineGlow: return 1
        case .MetallicSand: return 2
        case .CyberPhosphor: return 3
        case .CustomGradient: return 4
        }
    }
}

enum EdgeBoundaryCodable: String, Codable, CaseIterable, Identifiable {
    case Bounce
    case Wrap
    case RespawnRandom

    var id: String { rawValue }

    var label: String {
        switch self {
        case .Bounce: return "Bounce"
        case .Wrap: return "Wrap"
        case .RespawnRandom: return "Respawn Random"
        }
    }

    var shaderCode: UInt32 {
        switch self {
        case .Bounce: return 0
        case .Wrap: return 1
        case .RespawnRandom: return 2
        }
    }
}

struct AudioSettingsModel: Codable {
    var source_mode: String = "InternalSynth"
    var input_gain: Float = 2.2
    var noise_gate_threshold: Float = 0.005
    var fft_size: Int = 1024
    var tracking_mode: FrequencyTrackingCodable = .TriBandSuperposition
    var attack_speed: Float = 0.45
    var release_speed: Float = 0.12
    var selected_device_name: String?
    var selected_output_device_name: String?
    var target_process_name: String?
    var target_process_pid: UInt32?
}

struct PhysicsSettingsModel: Codable {
    var geometry: PlateGeometryCodable = .Square
    var solver: ModalSolverCodable = .ClassicSymmetric
    var manual_override: Bool = false
    var m: Float = 3.0
    var n: Float = 5.0
    var a: Float = 1.0
    var b: Float = 1.0
    var mapping_curve: FrequencyMappingCodable = .LogarithmicOctaves
    var kick_force: Float = 0.0048
    var friction: Float = 0.065
    var brownian_jitter: Float = 0.0012
    var boundary_mode: EdgeBoundaryCodable = .Bounce
    var drive_amplitude: Float = 1.0
    var use_screen_borders: Bool = true
}

struct VisualSettingsModel: Codable {
    var particle_count: Int = 200_000
    var particle_size: Float = 2.2
    var color_mode: ColorMappingCodable = .MetallicSand
    var trail_persistence: Float = 0.88
    var show_nodal_lines: Bool = true
    var nodal_line_intensity: Float = 0.35
    var custom_color_low: [Float] = [0.1, 0.4, 0.9]
    var custom_color_high: [Float] = [1.0, 0.7, 0.2]
}

struct SynthSettingsModel: Codable {
    var enabled: Bool = false
    var frequency_hz: Float = 440.0
    var sweep_enabled: Bool = false
    var sweep_speed: Float = 15.0
    var sweep_min_hz: Float = 60.0
    var sweep_max_hz: Float = 3500.0
    var volume: Float = 0.35
}

struct AppPresetModel: Codable, Identifiable {
    var name: String
    var audio: AudioSettingsModel
    var physics: PhysicsSettingsModel
    var visual: VisualSettingsModel
    var synth: SynthSettingsModel

    var id: String { name }
}

@MainActor
final class TelemetryState: ObservableObject {
    @Published var fps: Float = 60.0
    @Published var frameTimeMs: Float = 16.6
    @Published var canvasWidthPx: Int = 0
    @Published var canvasHeightPx: Int = 0
    @Published var detectedFrequency: Float = 440.0
    @Published var activeM: Float = 3.0
    @Published var activeN: Float = 5.0
    @Published var vuLevel: Float = 0.0
}

@MainActor
final class VisualizerState: ObservableObject {
    let audioEngine = IOSAudioEngine()
    let telemetry = TelemetryState()
    weak var renderer: MetalChladniRenderer?

    @Published var audioSource: IOSAudioSourceMode = .internalSynth {
        didSet {
            guard oldValue != audioSource else { return }
            audioEngine.switchSource(to: audioSource)
            syncAll()
        }
    }

    @Published var audioSettings = AudioSettingsModel() { didSet { syncAll() } }
    @Published var physicsSettings = PhysicsSettingsModel() { didSet { syncAll() } }
    @Published var visualSettings = VisualSettingsModel() { didSet { syncAll() } }
    @Published var synthSettings = SynthSettingsModel() { didSet { syncAll() } }
    @Published var muteSynthSpeakers: Bool = false { didSet { syncAll() } }

    @Published var unlockedParticleCap: Bool = false
    @Published var targetFps: Int = 60
    @Published var presets: [AppPresetModel] = []
    @Published var presetSaveName: String = "My iPhone Preset"
    @Published var statusMessage: String?

    private var statusClearTask: Task<Void, Never>?

    init() {
        self.presets = Self.loadPresetsFromDisk()
        self.audioEngine.switchSource(to: audioSource)
        syncAll()
    }

    func attachRenderer(_ renderer: MetalChladniRenderer) {
        self.renderer = renderer
        renderer.sampleRateProvider = { [weak audioEngine] in
            // AudioEngine updates currentSampleRate on MainActor; snapshot atomically via safe fallback
            MainActor.assumeIsolated {
                audioEngine?.currentSampleRate ?? 48_000
            }
        }
        renderer.onTelemetry = { [weak telemetry = self.telemetry] update in
            MainActor.assumeIsolated {
                telemetry?.fps = update.fps
                telemetry?.frameTimeMs = update.frameTimeMs
                telemetry?.canvasWidthPx = update.canvasWidthPx
                telemetry?.canvasHeightPx = update.canvasHeightPx
                telemetry?.detectedFrequency = update.detectedFrequency
                telemetry?.activeM = update.m
                telemetry?.activeN = update.n
                telemetry?.vuLevel = update.vuLevel
            }
        }
        syncAll()
    }

    func syncAll() {
        audioEngine.updateSynthParams(
            frequencyHz: synthSettings.frequency_hz,
            sweepEnabled: synthSettings.sweep_enabled,
            sweepSpeed: synthSettings.sweep_speed,
            sweepMinHz: synthSettings.sweep_min_hz,
            sweepMaxHz: synthSettings.sweep_max_hz,
            volume: synthSettings.volume,
            muteSpeakerOutput: muteSynthSpeakers
        )
        renderer?.updateSettings(makeRenderSnapshot())
    }

    func makeRenderSnapshot() -> RenderSettingsSnapshot {
        let low = visualSettings.custom_color_low
        let high = visualSettings.custom_color_high
        let lowTuple: (Float, Float, Float) = (
            low.indices.contains(0) ? low[0] : 0.1,
            low.indices.contains(1) ? low[1] : 0.4,
            low.indices.contains(2) ? low[2] : 0.9
        )
        let highTuple: (Float, Float, Float) = (
            high.indices.contains(0) ? high[0] : 1.0,
            high.indices.contains(1) ? high[1] : 0.7,
            high.indices.contains(2) ? high[2] : 0.2
        )

        return RenderSettingsSnapshot(
            particleCount: visualSettings.particle_count,
            particleSize: visualSettings.particle_size,
            colorMode: visualSettings.color_mode.shaderCode,
            showNodalLines: visualSettings.show_nodal_lines ? 1 : 0,
            nodalIntensity: visualSettings.nodal_line_intensity,
            geometry: physicsSettings.geometry.shaderCode,
            solver: physicsSettings.solver.shaderCode,
            boundaryMode: physicsSettings.boundary_mode.shaderCode,
            m: physicsSettings.m,
            n: physicsSettings.n,
            a: physicsSettings.a,
            b: physicsSettings.b,
            kickForce: physicsSettings.kick_force,
            friction: physicsSettings.friction,
            brownianJitter: physicsSettings.brownian_jitter,
            driveAmplitude: physicsSettings.drive_amplitude,
            trailPersistence: visualSettings.trail_persistence,
            customLow: lowTuple,
            customHigh: highTuple,
            useScreenBorders: physicsSettings.use_screen_borders ? 1 : 0,
            dspConfig: ChladniDspConfig(
                input_gain: audioSettings.input_gain,
                noise_gate_threshold: audioSettings.noise_gate_threshold,
                fft_size: UInt32(audioSettings.fft_size),
                tracking_mode: audioSettings.tracking_mode.ffiCode,
                attack_speed: audioSettings.attack_speed,
                release_speed: audioSettings.release_speed,
                mapping_curve: physicsSettings.mapping_curve.ffiCode,
                manual_override: physicsSettings.manual_override ? 1 : 0,
                manual_m: physicsSettings.m,
                manual_n: physicsSettings.n,
                manual_a: physicsSettings.a,
                manual_b: physicsSettings.b
            )
        )
    }

    func setStatus(_ msg: String) {
        statusMessage = msg
        statusClearTask?.cancel()
        statusClearTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled else { return }
            self?.statusMessage = nil
        }
    }

    func triggerBeatKick(_ strength: Float) {
        renderer?.triggerBeatKick(strength)
    }

    func applyPreset(_ preset: AppPresetModel) {
        let keepScreenBorders = physicsSettings.use_screen_borders
        audioSettings = preset.audio
        var nextPhysics = preset.physics
        nextPhysics.use_screen_borders = keepScreenBorders
        physicsSettings = nextPhysics
        visualSettings = preset.visual
        unlockedParticleCap = visualSettings.particle_count > DEFAULT_PARTICLE_CAP
        synthSettings = preset.synth
        triggerBeatKick(1.4)
        setStatus("Applied preset: \(preset.name)")
    }

    func saveCurrentPreset() {
        let trimmed = presetSaveName.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = trimmed.isEmpty ? "Custom Preset" : trimmed
        let newPreset = AppPresetModel(
            name: name,
            audio: audioSettings,
            physics: physicsSettings,
            visual: visualSettings,
            synth: synthSettings
        )
        if let idx = presets.firstIndex(where: { $0.name == name }) {
            presets[idx] = newPreset
        } else {
            presets.append(newPreset)
        }
        persistPresets(statusOnSuccess: "Saved preset: \(name)")
    }

    func removePreset(at index: Int) {
        guard presets.indices.contains(index) else { return }
        let removed = presets.remove(at: index)
        persistPresets(statusOnSuccess: "Removed preset: \(removed.name)")
    }

    func restoreDefaultPresets() {
        for def in Self.loadBuiltInPresets() where !presets.contains(where: { $0.name == def.name }) {
            presets.append(def)
        }
        persistPresets(statusOnSuccess: "Restored built-in presets")
    }

    // MARK: - Color Helpers

    func colorBinding(forHigh: Bool) -> Binding<Color> {
        Binding<Color>(
            get: {
                let arr = forHigh ? self.visualSettings.custom_color_high : self.visualSettings.custom_color_low
                let r = Double(arr.indices.contains(0) ? arr[0] : 1.0)
                let g = Double(arr.indices.contains(1) ? arr[1] : 1.0)
                let b = Double(arr.indices.contains(2) ? arr[2] : 1.0)
                return Color(red: r, green: g, blue: b)
            },
            set: { newColor in
                let ui = UIColor(newColor)
                var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
                if ui.getRed(&r, green: &g, blue: &b, alpha: &a) {
                    let vals = [Float(r), Float(g), Float(b)]
                    if forHigh {
                        self.visualSettings.custom_color_high = vals
                    } else {
                        self.visualSettings.custom_color_low = vals
                    }
                }
            }
        )
    }

    // MARK: - Rust FFI Preset Storage

    private static func presetsFilePath() -> String {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base
            .appendingPathComponent("ChladniVisualizer", isDirectory: true)
            .appendingPathComponent("presets.json")
            .path
    }

    private static func loadPresetsFromDisk() -> [AppPresetModel] {
        let path = presetsFilePath()
        let loaded = path.withCString { cPath -> [AppPresetModel]? in
            guard let ptr = chladni_presets_load_json(cPath) else { return nil }
            defer { chladni_string_free(ptr) }
            let jsonStr = String(cString: ptr)
            guard let data = jsonStr.data(using: .utf8) else { return nil }
            return try? JSONDecoder().decode([AppPresetModel].self, from: data)
        }
        return loaded ?? loadBuiltInPresets()
    }

    private static func loadBuiltInPresets() -> [AppPresetModel] {
        guard let ptr = chladni_presets_built_in_json() else { return [] }
        defer { chladni_string_free(ptr) }
        let jsonStr = String(cString: ptr)
        guard let data = jsonStr.data(using: .utf8),
              let decoded = try? JSONDecoder().decode([AppPresetModel].self, from: data)
        else {
            return []
        }
        return decoded
    }

    private func persistPresets(statusOnSuccess: String) {
        guard let data = try? JSONEncoder().encode(presets),
              let jsonStr = String(data: data, encoding: .utf8)
        else {
            setStatus("Failed to encode presets.")
            return
        }
        let path = Self.presetsFilePath()
        let code = path.withCString { cPath in
            jsonStr.withCString { cJson in
                chladni_presets_save_json(cPath, cJson)
            }
        }
        if code == 0 {
            setStatus(statusOnSuccess)
        } else {
            setStatus("Failed to save presets (code \(code)).")
        }
    }
}
