import MetalKit
import SwiftUI

struct MetalChladniView: UIViewRepresentable {
    @ObservedObject var state: VisualizerState
    var isPaused: Bool
    var preferredFps: Int

    final class Coordinator {
        var renderer: MetalChladniRenderer?
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> MTKView {
        let view = MTKView()
        view.enableSetNeedsDisplay = false
        view.isPaused = isPaused
        view.preferredFramesPerSecond = preferredFps
        view.backgroundColor = UIColor(red: 0.015, green: 0.018, blue: 0.026, alpha: 1.0)

        if let renderer = MetalChladniRenderer(
            metalView: view,
            audioRing: state.audioEngine.ringBuffer
        ) {
            context.coordinator.renderer = renderer
            view.delegate = renderer
            state.attachRenderer(renderer)
        }

        return view
    }

    func updateUIView(_ uiView: MTKView, context: Context) {
        if uiView.isPaused != isPaused {
            uiView.isPaused = isPaused
        }
        if uiView.preferredFramesPerSecond != preferredFps {
            uiView.preferredFramesPerSecond = preferredFps
        }
    }
}

struct ContentView: View {
    @ObservedObject var state: VisualizerState
    @ObservedObject var telemetry: TelemetryState
    @ObservedObject var audioEngine: IOSAudioEngine
    @Environment(\.scenePhase) private var scenePhase

    @State private var hudVisible = true
    @State private var showSettingsSheet = false

    var body: some View {
        ZStack {
            MetalChladniView(
                state: state,
                isPaused: scenePhase != .active,
                preferredFps: state.targetFps
            )
            .ignoresSafeArea()
            .contentShape(Rectangle())
            .onTapGesture {
                withAnimation(.easeInOut(duration: 0.2)) {
                    hudVisible.toggle()
                }
            }

            if hudVisible {
                VStack {
                    topBar
                    if let banner = state.statusMessage ?? audioEngine.statusBanner {
                        Text(banner)
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.yellow)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(.ultraThinMaterial, in: Capsule())
                            .padding(.top, 4)
                    }
                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.top, 8)
                .transition(.opacity)
            }
        }
        .statusBarHidden(!hudVisible)
        .sheet(isPresented: $showSettingsSheet) {
            SettingsSheetView(state: state, audioEngine: audioEngine)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        }
    }

    private var topBar: some View {
        HStack(spacing: 10) {
            // Left Telemetry & Quick Transport Pill
            HStack(spacing: 8) {
                Image(systemName: audioEngine.activeSource.systemImage)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.mint)

                // VU Bar
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule()
                            .fill(Color.white.opacity(0.15))
                        Capsule()
                            .fill(LinearGradient(
                                colors: [.mint, .cyan, .orange],
                                startPoint: .leading,
                                endPoint: .trailing
                            ))
                            .frame(width: geo.size.width * CGFloat(min(telemetry.vuLevel * 3.0, 1.0)))
                    }
                }
                .frame(width: 46, height: 6)

                if audioEngine.activeSource == .audioFile, audioEngine.loadedFileName != nil {
                    Button {
                        audioEngine.toggleFilePlayPause()
                    } label: {
                        Image(systemName: audioEngine.isPlayingFile ? "pause.fill" : "play.fill")
                            .font(.caption.weight(.bold))
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                Text("\(Int(telemetry.fps.rounded())) FPS · \(Int(telemetry.detectedFrequency.rounded())) Hz")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.white.opacity(0.88))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(.ultraThinMaterial, in: Capsule())

            Spacer()

            // Right Settings Button
            Button {
                showSettingsSheet = true
            } label: {
                Image(systemName: "gearshape.fill")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 38, height: 38)
                    .background(.ultraThinMaterial, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Open Settings")
        }
    }
}
