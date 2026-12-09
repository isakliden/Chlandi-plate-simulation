import AVFAudio
import Foundation
import os

enum IOSAudioSourceMode: Int, CaseIterable, Identifiable {
    case microphone = 0
    case audioFile = 1
    case internalSynth = 2

    var id: Int { rawValue }

    var title: String {
        switch self {
        case .microphone: return "Microphone"
        case .audioFile: return "Audio File"
        case .internalSynth: return "Test Synth"
        }
    }

    var systemImage: String {
        switch self {
        case .microphone: return "mic.fill"
        case .audioFile: return "music.note"
        case .internalSynth: return "waveform.path.ecg"
        }
    }
}

struct SynthParameters: Sendable {
    var frequencyHz: Float = 440.0
    var sweepEnabled: Bool = false
    var sweepSpeed: Float = 15.0
    var sweepMinHz: Float = 60.0
    var sweepMaxHz: Float = 3500.0
    var volume: Float = 0.35
    var muteSpeakerOutput: Bool = false
    var phase: Float = 0.0
    var elapsed: Double = 0.0
}

@MainActor
final class IOSAudioEngine: ObservableObject {
    let ringBuffer = AudioRingBuffer(capacity: 32_768)

    @Published private(set) var activeSource: IOSAudioSourceMode = .internalSynth
    @Published private(set) var currentSampleRate: UInt32 = 48_000
    @Published private(set) var micPermissionDenied: Bool = false
    @Published private(set) var isPlayingFile: Bool = false
    @Published private(set) var isLoopingFile: Bool = true
    @Published private(set) var loadedFileName: String?
    @Published private(set) var fileDurationSeconds: Double = 0
    @Published private(set) var filePositionSeconds: Double = 0
    @Published private(set) var statusBanner: String?

    private var engine: AVAudioEngine?
    private var playerNode: AVAudioPlayerNode?
    private var audioFile: AVAudioFile?
    private var localTempFileURL: URL?
    private var seekFrameOffset: AVAudioFramePosition = 0
    private var scheduleToken: UInt64 = 0
    private var configObserver: NSObjectProtocol?
    private var interruptionObserver: NSObjectProtocol?
    private var routeObserver: NSObjectProtocol?
    private var positionTimer: Timer?

    private let synthLock = OSAllocatedUnfairLock(initialState: SynthParameters())

    init() {
        registerNotifications()
        startPositionTimer()
    }

    deinit {
        if let o = configObserver { NotificationCenter.default.removeObserver(o) }
        if let o = interruptionObserver { NotificationCenter.default.removeObserver(o) }
        if let o = routeObserver { NotificationCenter.default.removeObserver(o) }
        positionTimer?.invalidate()
        if let url = localTempFileURL {
            try? FileManager.default.removeItem(at: url)
        }
    }

    func updateSynthParams(
        frequencyHz: Float,
        sweepEnabled: Bool,
        sweepSpeed: Float,
        sweepMinHz: Float,
        sweepMaxHz: Float,
        volume: Float,
        muteSpeakerOutput: Bool
    ) {
        synthLock.withLock { s in
            s.frequencyHz = frequencyHz
            s.sweepEnabled = sweepEnabled
            s.sweepSpeed = sweepSpeed
            s.sweepMinHz = sweepMinHz
            s.sweepMaxHz = sweepMaxHz
            s.volume = volume
            s.muteSpeakerOutput = muteSpeakerOutput
        }
    }

    func switchSource(to mode: IOSAudioSourceMode) {
        activeSource = mode
        statusBanner = nil

        switch mode {
        case .microphone:
            Task { @MainActor in
                await startMicrophoneMode()
            }
        case .audioFile:
            startAudioFileGraph()
        case .internalSynth:
            startSynthMode()
        }
    }

    func stopAll() {
        scheduleToken &+= 1
        playerNode?.stop()
        engine?.stop()
        engine = nil
        playerNode = nil
        isPlayingFile = false
    }

    private func teardownEngine() {
        if let obs = configObserver {
            NotificationCenter.default.removeObserver(obs)
            configObserver = nil
        }
        scheduleToken &+= 1
        playerNode?.stop()
        engine?.stop()
        engine = nil
        playerNode = nil
        isPlayingFile = false
        ringBuffer.clear()
    }

    // MARK: - Microphone Mode

    private func startMicrophoneMode() async {
        teardownEngine()

        let granted = await AVAudioApplication.requestRecordPermission()
        guard activeSource == .microphone else { return }

        if !granted {
            micPermissionDenied = true
            statusBanner = "Microphone permission denied. Enable in iOS Settings > ChladniVisualizer."
            return
        }
        micPermissionDenied = false

        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(
                .playAndRecord,
                mode: .measurement,
                options: [.defaultToSpeaker, .allowBluetoothA2DP, .mixWithOthers]
            )
            try session.setPreferredIOBufferDuration(0.01)
            try session.setActive(true)

            let newEngine = AVAudioEngine()
            let inputNode = newEngine.inputNode
            let format = inputNode.outputFormat(forBus: 0)
            guard format.sampleRate > 0 && format.channelCount > 0 else {
                statusBanner = "Microphone input format unavailable."
                return
            }

            currentSampleRate = UInt32(format.sampleRate.rounded())
            let ring = self.ringBuffer

            inputNode.installTap(onBus: 0, bufferSize: 1024, format: nil) { buffer, _ in
                Self.pushPCMBufferMono(buffer, into: ring)
            }

            newEngine.prepare()
            try newEngine.start()
            self.engine = newEngine
            observeEngineConfigChange(for: newEngine)
        } catch {
            statusBanner = "Mic audio error: \(error.localizedDescription)"
        }
    }

    // MARK: - Test Synth Mode

    private func startSynthMode() {
        teardownEngine()

        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
            try session.setActive(true)

            let newEngine = AVAudioEngine()
            let mixerFormat = newEngine.mainMixerNode.outputFormat(forBus: 0)
            let sr = mixerFormat.sampleRate > 0 ? mixerFormat.sampleRate : 48_000.0
            currentSampleRate = UInt32(sr.rounded())

            guard let monoFormat = AVAudioFormat(
                commonFormat: .pcmFormatFloat32,
                sampleRate: sr,
                channels: 1,
                interleaved: false
            ) else {
                statusBanner = "Failed to configure synth format."
                return
            }

            let synthBox = self.synthLock
            let ring = self.ringBuffer

            let sourceNode = AVAudioSourceNode(format: monoFormat) { _, _, frameCount, audioBufferList -> OSStatus in
                let abl = UnsafeMutableAudioBufferListPointer(audioBufferList)
                guard let firstBuf = abl.first,
                      let outPtr = firstBuf.mData?.assumingMemoryBound(to: Float.self)
                else {
                    return noErr
                }

                let count = Int(frameCount)
                let sampleRateF = Float(sr)

                let mute = synthBox.withLock { s -> Bool in
                    let currentHz: Float
                    if s.sweepEnabled {
                        let range = max(s.sweepMaxHz - s.sweepMinHz, 1.0)
                        let cycle = Float(sin(s.elapsed * Double(s.sweepSpeed) * 0.1)) * 0.5 + 0.5
                        currentHz = s.sweepMinHz + cycle * range
                    } else {
                        currentHz = s.frequencyHz
                    }

                    let phaseInc = (currentHz * Float.pi * 2.0) / sampleRateF
                    for i in 0..<count {
                        let sample = sin(s.phase) * s.volume
                        s.phase = (s.phase + phaseInc).truncatingRemainder(dividingBy: Float.pi * 2.0)
                        outPtr[i] = sample
                    }
                    s.elapsed += Double(count) / sr
                    return s.muteSpeakerOutput
                }

                ring.push(samples: UnsafeBufferPointer(start: outPtr, count: count))

                if mute {
                    for i in 0..<count {
                        outPtr[i] = 0.0
                    }
                }
                return noErr
            }

            newEngine.attach(sourceNode)
            newEngine.connect(sourceNode, to: newEngine.mainMixerNode, format: monoFormat)
            newEngine.prepare()
            try newEngine.start()

            self.engine = newEngine
            observeEngineConfigChange(for: newEngine)
        } catch {
            statusBanner = "Synth audio error: \(error.localizedDescription)"
        }
    }

    // MARK: - Audio File Player Mode

    func loadAudioFile(from securityScopedURL: URL) {
        let accessed = securityScopedURL.startAccessingSecurityScopedResource()
        defer {
            if accessed {
                securityScopedURL.stopAccessingSecurityScopedResource()
            }
        }

        do {
            tearDownTempFile()
            let ext = securityScopedURL.pathExtension.isEmpty ? "m4a" : securityScopedURL.pathExtension
            let tempURL = FileManager.default.temporaryDirectory
                .appendingPathComponent("chladni_input_\(UUID().uuidString)")
                .appendingPathExtension(ext)
            try FileManager.default.copyItem(at: securityScopedURL, to: tempURL)

            let openedFile = try AVAudioFile(forReading: tempURL)
            self.localTempFileURL = tempURL
            self.audioFile = openedFile
            self.loadedFileName = securityScopedURL.lastPathComponent
            self.seekFrameOffset = 0
            self.filePositionSeconds = 0
            self.fileDurationSeconds = Double(openedFile.length) / max(openedFile.fileFormat.sampleRate, 1.0)
            self.activeSource = .audioFile
            self.statusBanner = nil

            startAudioFileGraph()
            playLoadedFile(fromFrame: 0)
        } catch {
            statusBanner = "Could not open audio file: \(error.localizedDescription)"
        }
    }

    private func startAudioFileGraph() {
        teardownEngine()

        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
            try session.setActive(true)

            let newEngine = AVAudioEngine()
            let player = AVAudioPlayerNode()
            newEngine.attach(player)

            if let file = audioFile {
                newEngine.connect(player, to: newEngine.mainMixerNode, format: file.processingFormat)
            } else {
                newEngine.connect(player, to: newEngine.mainMixerNode, format: nil)
            }

            let mixerFormat = newEngine.mainMixerNode.outputFormat(forBus: 0)
            let sr = mixerFormat.sampleRate > 0 ? mixerFormat.sampleRate : 48_000.0
            currentSampleRate = UInt32(sr.rounded())

            let ring = self.ringBuffer
            newEngine.mainMixerNode.installTap(onBus: 0, bufferSize: 1024, format: nil) { buffer, _ in
                Self.pushPCMBufferMono(buffer, into: ring)
            }

            newEngine.prepare()
            try newEngine.start()

            self.engine = newEngine
            self.playerNode = player
            observeEngineConfigChange(for: newEngine)
        } catch {
            statusBanner = "File player error: \(error.localizedDescription)"
        }
    }

    func toggleFilePlayPause() {
        guard activeSource == .audioFile, let player = playerNode, audioFile != nil else { return }
        if isPlayingFile {
            let current = computeCurrentFramePosition()
            seekFrameOffset = current
            player.pause()
            isPlayingFile = false
        } else {
            if engine?.isRunning != true {
                startAudioFileGraph()
            }
            if player.isPlaying {
                player.play()
                isPlayingFile = true
            } else {
                playLoadedFile(fromFrame: seekFrameOffset)
            }
        }
    }

    func seekFile(progress: Double) {
        guard let file = audioFile else { return }
        let clamped = min(max(progress, 0.0), 0.999)
        let targetFrame = AVAudioFramePosition(Double(file.length) * clamped)
        seekFrameOffset = targetFrame
        filePositionSeconds = Double(targetFrame) / max(file.fileFormat.sampleRate, 1.0)
        if activeSource == .audioFile {
            let wasPlaying = isPlayingFile
            playLoadedFile(fromFrame: targetFrame)
            if !wasPlaying {
                playerNode?.pause()
                isPlayingFile = false
            }
        }
    }

    func setLooping(_ looping: Bool) {
        isLoopingFile = looping
    }

    private func playLoadedFile(fromFrame startFrame: AVAudioFramePosition) {
        guard let file = audioFile, let player = playerNode, let eng = engine else { return }
        if !eng.isRunning {
            try? eng.start()
        }

        let totalFrames = file.length
        let clampedStart = min(max(startFrame, 0), max(totalFrames - 1, 0))
        let remaining = AVAudioFrameCount(max(totalFrames - clampedStart, 0))
        guard remaining > 0 else { return }

        scheduleToken &+= 1
        let expectedToken = scheduleToken

        player.stop()
        seekFrameOffset = clampedStart
        player.scheduleSegment(file, startingFrame: clampedStart, frameCount: remaining, at: nil) { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.scheduleToken == expectedToken else { return }
                if self.isLoopingFile && self.isPlayingFile && self.activeSource == .audioFile {
                    self.playLoadedFile(fromFrame: 0)
                } else {
                    self.isPlayingFile = false
                    self.seekFrameOffset = 0
                    self.filePositionSeconds = 0
                }
            }
        }
        player.play()
        isPlayingFile = true
    }

    private func computeCurrentFramePosition() -> AVAudioFramePosition {
        guard let file = audioFile,
              let player = playerNode,
              let nodeTime = player.lastRenderTime,
              let playerTime = player.playerTime(forNodeTime: nodeTime)
        else {
            return seekFrameOffset
        }
        let srRatio = file.fileFormat.sampleRate / max(playerTime.sampleRate, 1.0)
        let played = AVAudioFramePosition(Double(playerTime.sampleTime) * srRatio)
        return min(max(seekFrameOffset + played, 0), file.length)
    }

    private func tearDownTempFile() {
        audioFile = nil
        if let url = localTempFileURL {
            try? FileManager.default.removeItem(at: url)
            localTempFileURL = nil
        }
    }

    // MARK: - Notifications & Sample Extraction

    private func observeEngineConfigChange(for targetEngine: AVAudioEngine) {
        configObserver = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange,
            object: targetEngine,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.rebuildActiveGraph()
            }
        }
    }

    private func registerNotifications() {
        interruptionObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: nil,
            queue: .main
        ) { [weak self] notif in
            let typeVal = notif.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            let optionsVal = notif.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt
            Task { @MainActor [weak self] in
                guard let self, let typeVal,
                      let type = AVAudioSession.InterruptionType(rawValue: typeVal)
                else { return }
                if type == .began {
                    if self.isPlayingFile {
                        self.toggleFilePlayPause()
                    }
                    self.engine?.pause()
                } else if type == .ended {
                    let options = AVAudioSession.InterruptionOptions(rawValue: optionsVal ?? 0)
                    if options.contains(.shouldResume) || self.activeSource != .audioFile {
                        self.rebuildActiveGraph()
                    }
                }
            }
        }

        routeObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] notif in
            let reasonVal = notif.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            Task { @MainActor [weak self] in
                guard let self, let reasonVal,
                      let reason = AVAudioSession.RouteChangeReason(rawValue: reasonVal)
                else { return }
                if reason == .newDeviceAvailable || reason == .oldDeviceUnavailable {
                    self.rebuildActiveGraph()
                }
            }
        }
    }

    private func rebuildActiveGraph() {
        let resumeFrame = isPlayingFile ? computeCurrentFramePosition() : seekFrameOffset
        let shouldResumeFile = isPlayingFile
        switch activeSource {
        case .microphone:
            Task { @MainActor in
                await startMicrophoneMode()
            }
        case .internalSynth:
            startSynthMode()
        case .audioFile:
            startAudioFileGraph()
            if shouldResumeFile {
                playLoadedFile(fromFrame: resumeFrame)
            }
        }
    }

    private func startPositionTimer() {
        positionTimer = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self,
                      self.activeSource == .audioFile,
                      self.isPlayingFile,
                      let file = self.audioFile
                else { return }
                let posFrames = self.computeCurrentFramePosition()
                self.filePositionSeconds = Double(posFrames) / max(file.fileFormat.sampleRate, 1.0)
            }
        }
    }

    nonisolated private static func pushPCMBufferMono(_ buffer: AVAudioPCMBuffer, into ring: AudioRingBuffer) {
        let frames = Int(buffer.frameLength)
        let channels = Int(buffer.format.channelCount)
        guard frames > 0, channels > 0, let channelData = buffer.floatChannelData else { return }

        if channels == 1 {
            ring.push(samples: UnsafeBufferPointer(start: channelData[0], count: frames))
        } else {
            let invChannels = 1.0 / Float(channels)
            for i in 0..<frames {
                var sum: Float = 0.0
                for ch in 0..<channels {
                    sum += channelData[ch][i]
                }
                ring.push(sample: sum * invChannels)
            }
        }
    }
}
