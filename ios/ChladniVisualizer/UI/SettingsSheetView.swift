import SwiftUI
import UniformTypeIdentifiers

enum SettingsTab: String, CaseIterable, Identifiable {
    case audio = "Audio"
    case physics = "Physics"
    case visuals = "Visuals"
    case presets = "Presets"

    var id: String { rawValue }
}

struct SettingsSheetView: View {
    @ObservedObject var state: VisualizerState
    @ObservedObject var audioEngine: IOSAudioEngine

    @State private var selectedTab: SettingsTab = .audio
    @State private var showFileImporter = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                Picker("Section", selection: $selectedTab) {
                    ForEach(SettingsTab.allCases) { tab in
                        Text(tab.rawValue).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal)
                .padding(.vertical, 10)

                Form {
                    switch selectedTab {
                    case .audio:
                        audioSection
                    case .physics:
                        physicsSection
                    case .visuals:
                        visualsSection
                    case .presets:
                        presetsSection
                    }
                }
                .scrollContentBackground(.hidden)
            }
            .navigationTitle("Chladni Cymatics")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button {
                        state.triggerBeatKick(1.6)
                    } label: {
                        Label("Pulse", systemImage: "burst.fill")
                    }
                }
            }
            .fileImporter(
                isPresented: $showFileImporter,
                allowedContentTypes: [.audio],
                allowsMultipleSelection: false
            ) { result in
                switch result {
                case .success(let urls):
                    if let first = urls.first {
                        audioEngine.loadAudioFile(from: first)
                        state.audioSource = .audioFile
                    }
                case .failure(let error):
                    state.setStatus("File import failed: \(error.localizedDescription)")
                }
            }
        }
    }

    // MARK: - Audio Tab

    @ViewBuilder
    private var audioSection: some View {
        Section("Audio Source") {
            Picker("Input Source", selection: $state.audioSource) {
                ForEach(IOSAudioSourceMode.allCases) { mode in
                    Label(mode.title, systemImage: mode.systemImage).tag(mode)
                }
            }
            .pickerStyle(.segmented)

            if state.audioSource == .microphone {
                if audioEngine.micPermissionDenied {
                    Button("Open iOS Microphone Settings") {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            UIApplication.shared.open(url)
                        }
                    }
                    .foregroundStyle(.orange)
                } else {
                    Text("Capturing live room / speaker audio via iPhone microphone.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            if state.audioSource == .audioFile {
                Button {
                    showFileImporter = true
                } label: {
                    Label(
                        audioEngine.loadedFileName ?? "Choose Audio File (.mp3, .m4a, .wav)",
                        systemImage: "folder.badge.plus"
                    )
                }

                if audioEngine.loadedFileName != nil {
                    HStack(spacing: 14) {
                        Button {
                            audioEngine.toggleFilePlayPause()
                        } label: {
                            Label(
                                audioEngine.isPlayingFile ? "Pause" : "Play",
                                systemImage: audioEngine.isPlayingFile ? "pause.circle.fill" : "play.circle.fill"
                            )
                        }
                        .buttonStyle(.borderedProminent)

                        Toggle("Loop", isOn: Binding(
                            get: { audioEngine.isLoopingFile },
                            set: { audioEngine.setLooping($0) }
                        ))
                    }

                    if audioEngine.fileDurationSeconds > 0 {
                        let prog = audioEngine.filePositionSeconds / audioEngine.fileDurationSeconds
                        VStack(alignment: .leading, spacing: 4) {
                            Slider(
                                value: Binding(
                                    get: { prog },
                                    set: { audioEngine.seekFile(progress: $0) }
                                ),
                                in: 0...1
                            )
                            HStack {
                                Text(formatTime(audioEngine.filePositionSeconds))
                                Spacer()
                                Text(formatTime(audioEngine.fileDurationSeconds))
                            }
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.secondary)
                        }
                    }
                }
            }

            if state.audioSource == .internalSynth {
                sliderRow(
                    title: "Frequency",
                    value: $state.synthSettings.frequency_hz,
                    range: 20...4000,
                    format: "%.0f Hz"
                )
                Toggle("Frequency Sweep", isOn: $state.synthSettings.sweep_enabled)
                if state.synthSettings.sweep_enabled {
                    sliderRow(
                        title: "Sweep Speed",
                        value: $state.synthSettings.sweep_speed,
                        range: 1...60,
                        format: "%.1f"
                    )
                    sliderRow(
                        title: "Sweep Min",
                        value: $state.synthSettings.sweep_min_hz,
                        range: 20...1000,
                        format: "%.0f Hz"
                    )
                    sliderRow(
                        title: "Sweep Max",
                        value: $state.synthSettings.sweep_max_hz,
                        range: 500...12000,
                        format: "%.0f Hz"
                    )
                }
                sliderRow(
                    title: "Synth Volume",
                    value: $state.synthSettings.volume,
                    range: 0...1,
                    format: "%.2f"
                )
                Toggle("Mute Speaker (Visualize Only)", isOn: $state.muteSynthSpeakers)
            }
        }

        Section("DSP & Bass Tracking") {
            sliderRow(
                title: "Pre-Amp Gain",
                value: $state.audioSettings.input_gain,
                range: 0.1...10.0,
                format: "%.2fx"
            )
            sliderRow(
                title: "Noise Gate",
                value: $state.audioSettings.noise_gate_threshold,
                range: 0.0...0.08,
                format: "%.4f"
            )
            Picker("FFT Size", selection: $state.audioSettings.fft_size) {
                ForEach([512, 1024, 2048, 4096], id: \.self) { size in
                    Text("\(size) samples").tag(size)
                }
            }
            Picker("Tracking Mode", selection: $state.audioSettings.tracking_mode) {
                ForEach(FrequencyTrackingCodable.allCases) { mode in
                    Text(mode.label).tag(mode)
                }
            }
            sliderRow(
                title: "Attack",
                value: $state.audioSettings.attack_speed,
                range: 0.05...1.0,
                format: "%.2f"
            )
            sliderRow(
                title: "Release",
                value: $state.audioSettings.release_speed,
                range: 0.01...0.5,
                format: "%.2f"
            )
        }
    }

    // MARK: - Physics Tab

    @ViewBuilder
    private var physicsSection: some View {
        Section("Plate & Borders") {
            Toggle("Use Screen as Borders", isOn: Binding(
                get: { state.physicsSettings.use_screen_borders },
                set: { enabled in
                    let turnedOn = enabled && !state.physicsSettings.use_screen_borders
                    state.physicsSettings.use_screen_borders = enabled
                    if turnedOn {
                        state.triggerBeatKick(1.8)
                    }
                }
            ))

            Picker("Geometry", selection: $state.physicsSettings.geometry) {
                ForEach(PlateGeometryCodable.allCases) { g in
                    Text(g.label).tag(g)
                }
            }

            Picker("Modal Solver", selection: $state.physicsSettings.solver) {
                ForEach(ModalSolverCodable.allCases) { s in
                    Text(s.label).tag(s)
                }
            }

            Picker("Freq-to-Mode Mapping", selection: $state.physicsSettings.mapping_curve) {
                ForEach(FrequencyMappingCodable.allCases) { c in
                    Text(c.label).tag(c)
                }
            }

            Picker("Edge Boundary", selection: $state.physicsSettings.boundary_mode) {
                ForEach(EdgeBoundaryCodable.allCases) { b in
                    Text(b.label).tag(b)
                }
            }
        }

        Section("Particle Dynamics") {
            Toggle("Manual Modal Override", isOn: $state.physicsSettings.manual_override)
            if state.physicsSettings.manual_override {
                sliderRow(title: "Modal m", value: $state.physicsSettings.m, range: 1...12, format: "%.2f")
                sliderRow(title: "Modal n", value: $state.physicsSettings.n, range: 1...14, format: "%.2f")
                sliderRow(title: "Mixing a", value: $state.physicsSettings.a, range: 0...2, format: "%.2f")
                sliderRow(title: "Mixing b", value: $state.physicsSettings.b, range: 0...2, format: "%.2f")
            }
            sliderRow(title: "Kick Force", value: $state.physicsSettings.kick_force, range: 0.001...0.02, format: "%.4f")
            sliderRow(title: "Surface Friction", value: $state.physicsSettings.friction, range: 0.01...0.25, format: "%.3f")
            sliderRow(title: "Brownian Jitter", value: $state.physicsSettings.brownian_jitter, range: 0.0001...0.005, format: "%.4f")
        }
    }

    // MARK: - Visuals Tab

    @ViewBuilder
    private var visualsSection: some View {
        Section("Particle Budget") {
            let maxCap = state.unlockedParticleCap ? MAX_GPU_PARTICLES : DEFAULT_PARTICLE_CAP
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Particle Count")
                    Spacer()
                    Text("\(state.visualSettings.particle_count.formatted())")
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { Double(state.visualSettings.particle_count) },
                        set: { state.visualSettings.particle_count = Int(($0 / 5000.0).rounded() * 5000.0) }
                    ),
                    in: 10_000...Double(maxCap),
                    step: 5_000
                )
            }

            if !state.unlockedParticleCap {
                Button {
                    state.unlockedParticleCap = true
                    state.setStatus("Unlocked 1,000,000 max particle cap (Warning: High GPU load)")
                } label: {
                    Label("⚠ Unlock 1,000,000 Particle Cap", systemImage: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                }
                Text("Warning: Above 250k particles heavily increases iPhone GPU compute & thermal load and may reduce FPS.")
                    .font(.caption2)
                    .foregroundStyle(.orange.opacity(0.9))
            } else {
                Text("⚠ 1,000,000 Particle Cap Unlocked — High GPU / Thermal Load")
                    .font(.caption2)
                    .foregroundStyle(.orange)
                Button {
                    state.visualSettings.particle_count = min(state.visualSettings.particle_count, DEFAULT_PARTICLE_CAP)
                    state.unlockedParticleCap = false
                } label: {
                    Label("🔒 Reset Cap to 250,000", systemImage: "lock.fill")
                }
            }
        }

        Section("Rendering & Glow") {
            sliderRow(title: "Particle Size", value: $state.visualSettings.particle_size, range: 0.8...5.0, format: "%.2f")
            Picker("Color Mode", selection: $state.visualSettings.color_mode) {
                ForEach(ColorMappingCodable.allCases) { m in
                    Text(m.label).tag(m)
                }
            }
            if state.visualSettings.color_mode == .CustomGradient {
                ColorPicker("Low Energy Color", selection: state.colorBinding(forHigh: false), supportsOpacity: false)
                ColorPicker("High Energy Color", selection: state.colorBinding(forHigh: true), supportsOpacity: false)
            }
            sliderRow(title: "Motion Trails", value: $state.visualSettings.trail_persistence, range: 0.5...0.98, format: "%.2f")
            Toggle("Show Nodal Line Overlay", isOn: $state.visualSettings.show_nodal_lines)
            if state.visualSettings.show_nodal_lines {
                sliderRow(title: "Nodal Brightness", value: $state.visualSettings.nodal_line_intensity, range: 0.05...1.0, format: "%.2f")
            }
            Picker("Frame Rate Target", selection: $state.targetFps) {
                Text("60 FPS").tag(60)
                Text("120 FPS (ProMotion)").tag(120)
            }
        }
    }

    // MARK: - Presets Tab

    @ViewBuilder
    private var presetsSection: some View {
        Section("Save Current Preset") {
            HStack {
                TextField("Preset name", text: $state.presetSaveName)
                    .textFieldStyle(.roundedBorder)
                Button("Save") {
                    state.saveCurrentPreset()
                }
                .buttonStyle(.borderedProminent)
            }
            Button("↺ Restore Default Presets") {
                state.restoreDefaultPresets()
            }
        }

        Section("Saved & Built-in Presets") {
            ForEach(Array(state.presets.enumerated()), id: \.offset) { idx, preset in
                HStack {
                    Button {
                        state.applyPreset(preset)
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(preset.name)
                                .foregroundStyle(.primary)
                            Text("\(preset.physics.geometry.label) · \(preset.visual.particle_count.formatted()) particles")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                    }
                    Spacer()
                    Button(role: .destructive) {
                        state.removePreset(at: idx)
                    } label: {
                        Image(systemName: "trash")
                    }
                    .buttonStyle(.borderless)
                }
            }
        }
    }

    private func sliderRow(
        title: String,
        value: Binding<Float>,
        range: ClosedRange<Float>,
        format: String
    ) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                Spacer()
                Text(String(format: format, value.wrappedValue))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { Double(value.wrappedValue) },
                    set: { value.wrappedValue = Float($0) }
                ),
                in: Double(range.lowerBound)...Double(range.upperBound)
            )
        }
    }

    private func formatTime(_ secs: Double) -> String {
        let total = max(Int(secs.rounded(.down)), 0)
        return String(format: "%d:%02d", total / 60, total % 60)
    }
}
