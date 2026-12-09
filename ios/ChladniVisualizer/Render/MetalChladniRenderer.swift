import Foundation
import Metal
import MetalKit
import os

public let MAX_GPU_PARTICLES: Int = 1_000_000
public let DEFAULT_PARTICLE_CAP: Int = 250_000

struct RenderSettingsSnapshot {
    var particleCount: Int = 200_000
    var particleSize: Float = 2.2
    var colorMode: UInt32 = 2
    var showNodalLines: UInt32 = 1
    var nodalIntensity: Float = 0.35
    var geometry: UInt32 = 0
    var solver: UInt32 = 0
    var boundaryMode: UInt32 = 0
    var m: Float = 3.0
    var n: Float = 5.0
    var a: Float = 1.0
    var b: Float = 1.0
    var kickForce: Float = 0.0048
    var friction: Float = 0.065
    var brownianJitter: Float = 0.0012
    var driveAmplitude: Float = 1.0
    var trailPersistence: Float = 0.88
    var customLow: (Float, Float, Float) = (0.1, 0.4, 0.9)
    var customHigh: (Float, Float, Float) = (1.0, 0.7, 0.2)
    var useScreenBorders: UInt32 = 1

    var dspConfig: ChladniDspConfig = ChladniDspConfig(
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
        manual_b: 1.0
    )
}

struct TelemetryUpdate {
    var fps: Float
    var frameTimeMs: Float
    var canvasWidthPx: Int
    var canvasHeightPx: Int
    var detectedFrequency: Float
    var m: Float
    var n: Float
    var vuLevel: Float
}

final class MetalChladniRenderer: NSObject, MTKViewDelegate {
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue

    private let computePipeline: MTLComputePipelineState
    private let bgPipeline: MTLRenderPipelineState
    private let particlePipeline: MTLRenderPipelineState
    private let blitPipeline: MTLRenderPipelineState

    private let maxInFlightFrames = 3
    private let inFlightSemaphore: DispatchSemaphore
    private var uniformBuffers: [MTLBuffer] = []
    private var currentFrameIdx = 0

    private let particleBuffer: MTLBuffer
    private var trailTextures: [MTLTexture] = []
    private var trailSize: (width: Int, height: Int) = (0, 0)
    private var pingPongIdx = 0
    private var clearTrailsCountdown = 2

    private let dspHandle: OpaquePointer?
    private let audioRing: AudioRingBuffer
    private var scratchSamples: [Float] = []

    private let settingsLock = OSAllocatedUnfairLock(initialState: RenderSettingsSnapshot())
    private let startTime = CFAbsoluteTimeGetCurrent()
    private var lastFrameTime = CFAbsoluteTimeGetCurrent()
    private var smoothedFps: Float = 60.0
    private var smoothedFrameMs: Float = 16.6
    private var lastTelemetryReportTime: CFAbsoluteTime = 0

    var sampleRateProvider: () -> UInt32 = { 48_000 }
    var onTelemetry: ((TelemetryUpdate) -> Void)?

    init?(metalView: MTKView, audioRing: AudioRingBuffer) {
        guard let dev = metalView.device ?? MTLCreateSystemDefaultDevice(),
              let queue = dev.makeCommandQueue(),
              let library = dev.makeDefaultLibrary()
        else {
            return nil
        }

        assert(MemoryLayout<ShaderUniforms>.stride == 160, "ShaderUniforms stride mismatch")
        assert(MemoryLayout<ChladniParticle>.stride == 24, "ChladniParticle stride mismatch")

        self.device = dev
        self.commandQueue = queue
        self.audioRing = audioRing
        self.inFlightSemaphore = DispatchSemaphore(value: maxInFlightFrames)

        metalView.device = dev
        metalView.colorPixelFormat = .bgra8Unorm_srgb
        metalView.framebufferOnly = true
        metalView.clearColor = MTLClearColor(red: 0.015, green: 0.018, blue: 0.026, alpha: 1.0)

        guard let csFn = library.makeFunction(name: "cs_main"),
              let vsBgFn = library.makeFunction(name: "vs_bg"),
              let fsBgFn = library.makeFunction(name: "fs_bg"),
              let vsPartFn = library.makeFunction(name: "vs_particles"),
              let fsPartFn = library.makeFunction(name: "fs_particles"),
              let fsBlitFn = library.makeFunction(name: "fs_blit")
        else {
            return nil
        }

        do {
            self.computePipeline = try dev.makeComputePipelineState(function: csFn)

            let bgDesc = MTLRenderPipelineDescriptor()
            bgDesc.vertexFunction = vsBgFn
            bgDesc.fragmentFunction = fsBgFn
            bgDesc.colorAttachments[0].pixelFormat = .rgba16Float
            bgDesc.colorAttachments[0].isBlendingEnabled = false
            self.bgPipeline = try dev.makeRenderPipelineState(descriptor: bgDesc)

            let partDesc = MTLRenderPipelineDescriptor()
            partDesc.vertexFunction = vsPartFn
            partDesc.fragmentFunction = fsPartFn
            let partAtt = partDesc.colorAttachments[0]!
            partAtt.pixelFormat = .rgba16Float
            partAtt.isBlendingEnabled = true
            partAtt.rgbBlendOperation = .add
            partAtt.alphaBlendOperation = .add
            partAtt.sourceRGBBlendFactor = .one
            partAtt.destinationRGBBlendFactor = .one
            partAtt.sourceAlphaBlendFactor = .one
            partAtt.destinationAlphaBlendFactor = .one
            self.particlePipeline = try dev.makeRenderPipelineState(descriptor: partDesc)

            let blitDesc = MTLRenderPipelineDescriptor()
            blitDesc.vertexFunction = vsBgFn
            blitDesc.fragmentFunction = fsBlitFn
            blitDesc.colorAttachments[0].pixelFormat = .bgra8Unorm_srgb
            blitDesc.colorAttachments[0].isBlendingEnabled = false
            self.blitPipeline = try dev.makeRenderPipelineState(descriptor: blitDesc)
        } catch {
            return nil
        }

        let particleBytes = MAX_GPU_PARTICLES * MemoryLayout<ChladniParticle>.stride
        guard let pBuffer = dev.makeBuffer(length: particleBytes, options: .storageModeShared) else {
            return nil
        }
        let ptr = pBuffer.contents().bindMemory(to: ChladniParticle.self, capacity: MAX_GPU_PARTICLES)
        chladni_fill_initial_particles(ptr, MAX_GPU_PARTICLES)
        self.particleBuffer = pBuffer

        for _ in 0..<maxInFlightFrames {
            guard let uBuf = dev.makeBuffer(
                length: MemoryLayout<ShaderUniforms>.stride,
                options: .storageModeShared
            ) else {
                return nil
            }
            self.uniformBuffers.append(uBuf)
        }

        self.dspHandle = chladni_dsp_create(1024)
        self.scratchSamples.reserveCapacity(8192)

        super.init()
        ensureTrailTextures(width: 720, height: 1280)
    }

    deinit {
        if let handle = dspHandle {
            chladni_dsp_destroy(handle)
        }
    }

    func updateSettings(_ snapshot: RenderSettingsSnapshot) {
        settingsLock.withLock { state in
            state = snapshot
        }
    }

    func triggerBeatKick(_ strength: Float) {
        if let handle = dspHandle {
            chladni_dsp_trigger_kick(handle, strength)
        }
    }

    private func ensureTrailTextures(width: Int, height: Int) {
        let w = min(max(width, 1), 8192)
        let h = min(max(height, 1), 8192)
        if trailSize.width == w && trailSize.height == h && trailTextures.count == 2 {
            return
        }

        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba16Float,
            width: w,
            height: h,
            mipmapped: false
        )
        desc.usage = [.renderTarget, .shaderRead]
        desc.storageMode = .private

        if let tex0 = device.makeTexture(descriptor: desc),
           let tex1 = device.makeTexture(descriptor: desc)
        {
            trailTextures = [tex0, tex1]
            trailSize = (w, h)
            pingPongIdx = 0
            clearTrailsCountdown = 2
        }
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        let w = Int(size.width.rounded())
        let h = Int(size.height.rounded())
        ensureTrailTextures(width: w, height: h)
    }

    func draw(in view: MTKView) {
        if view.isPaused {
            return
        }

        let now = CFAbsoluteTimeGetCurrent()
        let rawDt = Float(now - lastFrameTime)
        lastFrameTime = now
        let dt = min(max(rawDt, 0.0005), 0.05)

        if rawDt > 0.0001 {
            let instFps = 1.0 / rawDt
            let instMs = rawDt * 1000.0
            smoothedFps = smoothedFps * 0.9 + instFps * 0.1
            smoothedFrameMs = smoothedFrameMs * 0.9 + instMs * 0.1
        }

        let drawablePx = view.drawableSize
        let widthPx = max(Int(drawablePx.width.rounded()), 1)
        let heightPx = max(Int(drawablePx.height.rounded()), 1)
        ensureTrailTextures(width: widthPx, height: heightPx)

        guard trailTextures.count == 2,
              let drawable = view.currentDrawable,
              let renderPassDesc = view.currentRenderPassDescriptor
        else {
            return
        }

        _ = inFlightSemaphore.wait(timeout: .distantFuture)

        guard let commandBuffer = commandQueue.makeCommandBuffer() else {
            inFlightSemaphore.signal()
            return
        }

        commandBuffer.addCompletedHandler { [weak self] _ in
            self?.inFlightSemaphore.signal()
        }

        let snapshot = settingsLock.withLock { $0 }
        let sampleRate = max(sampleRateProvider(), 8000)

        scratchSamples.removeAll(keepingCapacity: true)
        audioRing.drain(into: &scratchSamples, maxCount: 8192)

        var dspCfg = snapshot.dspConfig
        let dspOut: ChladniDspOutput
        if let handle = dspHandle {
            dspOut = scratchSamples.withUnsafeBufferPointer { bufPtr in
                chladni_dsp_process(
                    handle,
                    bufPtr.baseAddress,
                    bufPtr.count,
                    sampleRate,
                    dt,
                    &dspCfg
                )
            }
        } else {
            dspOut = ChladniDspOutput()
        }

        let activeCount = min(max(snapshot.particleCount, 0), MAX_GPU_PARTICLES)
        let persistence: Float
        if clearTrailsCountdown > 0 {
            persistence = 0.0
            clearTrailsCountdown -= 1
        } else {
            persistence = snapshot.trailPersistence
        }

        let viewSizePts = view.bounds.size
        let viewW = max(Float(viewSizePts.width), 1.0)
        let viewH = max(Float(viewSizePts.height), 1.0)
        let useTriBand: UInt32 = (dspCfg.tracking_mode == 0 && dspCfg.manual_override == 0) ? 1 : 0

        var uniforms = ShaderUniforms(
            view_width: viewW,
            view_height: viewH,
            time: Float(now - startTime),
            dt: min(max(dt, 0.001), 0.033),
            particle_size: snapshot.particleSize,
            active_particles: UInt32(activeCount),
            color_mode: snapshot.colorMode,
            show_nodal_lines: snapshot.showNodalLines,
            nodal_intensity: snapshot.nodalIntensity,
            geometry: snapshot.geometry,
            solver: snapshot.solver,
            boundary_mode: snapshot.boundaryMode,
            m: dspCfg.manual_override != 0 ? snapshot.m : dspOut.m,
            n: dspCfg.manual_override != 0 ? snapshot.n : dspOut.n,
            a: dspCfg.manual_override != 0 ? snapshot.a : dspOut.a,
            b: dspCfg.manual_override != 0 ? snapshot.b : dspOut.b,
            kick_force: snapshot.kickForce,
            friction: snapshot.friction,
            brownian_jitter: snapshot.brownianJitter,
            drive_energy: dspOut.smoothed_energy * snapshot.driveAmplitude,
            bass_m: dspOut.bass_m,
            bass_n: dspOut.bass_n,
            mid_m: dspOut.mid_m,
            mid_n: dspOut.mid_n,
            treble_m: dspOut.treble_m,
            treble_n: dspOut.treble_n,
            e_bass: dspOut.e_bass,
            e_mid: dspOut.e_mid,
            e_treble: dspOut.e_treble,
            use_tri_band: useTriBand,
            beat_kick: dspOut.beat_kick,
            trail_persistence: persistence,
            custom_low_r: snapshot.customLow.0,
            custom_low_g: snapshot.customLow.1,
            custom_low_b: snapshot.customLow.2,
            swirl_strength: 0.65,
            custom_high_r: snapshot.customHigh.0,
            custom_high_g: snapshot.customHigh.1,
            custom_high_b: snapshot.customHigh.2,
            use_screen_borders: snapshot.useScreenBorders
        )

        let uBuf = uniformBuffers[currentFrameIdx]
        currentFrameIdx = (currentFrameIdx + 1) % maxInFlightFrames
        memcpy(uBuf.contents(), &uniforms, MemoryLayout<ShaderUniforms>.stride)

        // 1. GPU Compute Simulation Pass
        if activeCount > 0, let computeEncoder = commandBuffer.makeComputeCommandEncoder() {
            computeEncoder.setComputePipelineState(computePipeline)
            computeEncoder.setBuffer(uBuf, offset: 0, index: 0)
            computeEncoder.setBuffer(particleBuffer, offset: 0, index: 1)

            let tgSize = MTLSize(width: 256, height: 1, depth: 1)
            let tgCount = MTLSize(width: (activeCount + 255) / 256, height: 1, depth: 1)
            computeEncoder.dispatchThreadgroups(tgCount, threadsPerThreadgroup: tgSize)
            computeEncoder.endEncoding()
        }

        // 2. Ping-Pong Trail Decay + Additive Particles Pass
        let prevIdx = pingPongIdx
        let nextIdx = 1 - prevIdx

        let trailPass = MTLRenderPassDescriptor()
        trailPass.colorAttachments[0].texture = trailTextures[nextIdx]
        trailPass.colorAttachments[0].loadAction = .clear
        trailPass.colorAttachments[0].storeAction = .store
        trailPass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)

        if let trailEncoder = commandBuffer.makeRenderCommandEncoder(descriptor: trailPass) {
            trailEncoder.setRenderPipelineState(bgPipeline)
            trailEncoder.setFragmentBuffer(uBuf, offset: 0, index: 0)
            trailEncoder.setFragmentTexture(trailTextures[prevIdx], index: 0)
            trailEncoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)

            if activeCount > 0 {
                trailEncoder.setRenderPipelineState(particlePipeline)
                trailEncoder.setVertexBuffer(uBuf, offset: 0, index: 0)
                trailEncoder.setVertexBuffer(particleBuffer, offset: 0, index: 1)
                trailEncoder.setFragmentBuffer(uBuf, offset: 0, index: 0)
                trailEncoder.drawPrimitives(
                    type: .triangle,
                    vertexStart: 0,
                    vertexCount: 6,
                    instanceCount: activeCount
                )
            }
            trailEncoder.endEncoding()
        }

        // 3. Final Blit + Nodal Overlay to MTKView Drawable
        renderPassDesc.colorAttachments[0].loadAction = .dontCare
        if let blitEncoder = commandBuffer.makeRenderCommandEncoder(descriptor: renderPassDesc) {
            blitEncoder.setRenderPipelineState(blitPipeline)
            blitEncoder.setFragmentBuffer(uBuf, offset: 0, index: 0)
            blitEncoder.setFragmentTexture(trailTextures[nextIdx], index: 0)
            blitEncoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
            blitEncoder.endEncoding()
        }

        pingPongIdx = nextIdx
        commandBuffer.present(drawable)
        commandBuffer.commit()

        if now - lastTelemetryReportTime >= 0.065 {
            lastTelemetryReportTime = now
            onTelemetry?(TelemetryUpdate(
                fps: smoothedFps,
                frameTimeMs: smoothedFrameMs,
                canvasWidthPx: widthPx,
                canvasHeightPx: heightPx,
                detectedFrequency: dspOut.detected_frequency,
                m: uniforms.m,
                n: uniforms.n,
                vuLevel: dspOut.vu_peak
            ))
        }
    }
}
