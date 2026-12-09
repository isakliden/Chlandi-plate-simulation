import SwiftUI
import UIKit

@main
struct ChladniVisualizerApp: App {
    @StateObject private var state = VisualizerState()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            ContentView(state: state, telemetry: state.telemetry, audioEngine: state.audioEngine)
                .preferredColorScheme(.dark)
                .onAppear {
                    UIApplication.shared.isIdleTimerDisabled = true
                }
                .onChange(of: scenePhase) { _, newPhase in
                    UIApplication.shared.isIdleTimerDisabled = (newPhase == .active)
                }
        }
    }
}
