# Chladni Plate Audio Visualizer (Desktop + iOS)

Real-time GPU-accelerated Chladni plate cymatics visualizer. Acoustic energy drives standing-wave nodal patterns across up to **1,000,000 particles** computed on the GPU with additive glow and ping-pong motion trails.

## Screenshot

> ![Chladni Plate Audio Visualizer](docs/screenshot.png)

## Features

- **GPU Compute Physics (`wgpu` WGSL on Desktop / Metal MSL on iOS):** Gradient descent (`-∇w²`), iso-contour curl/swirl, Brownian thermal agitation, and bass-transient scattering executed in 256-thread GPU compute workgroups.
- **Ping-Pong Motion Trails & Additive Bloom:** Offscreen `Rgba16Float` ping-pong targets with configurable trail persistence and highlight rolloff.
- **Shared Rust DSP Core (`src/audio/dsp.rs` & `src/ffi.rs`):** Sliding Hann-window FFT with inverted bass-weighted perceptual tilt, sub-bin peak interpolation, tri-band modal superposition, and `25–400 Hz` bass-driven `beat_kick` scatter detection.
- **Plate Geometries & Solvers:** Square, Circular, and Hexagonal plates with Classic Symmetric, Asymmetric Mixed, and Bessel Circular solvers, plus **Use Screen as Borders** edge-to-edge scaling.
- **Scalable Particle Budget & Persistent Presets:** `250,000` default particle slider cap (`200,000` initial on iOS, `150,000` on desktop) with a warning-gated unlock up to `1,000,000` particles; custom presets persist locally in JSON.

---

## iPhone / iOS Port (`ios/` + `libchladni_core.a`)

The iOS app pairs the shared **Rust DSP & Preset Core (`libchladni_core.a` via C-ABI FFI)** with a native **SwiftUI + Metal** frontend (`iOS 17.0+`, `120 Hz` ProMotion ready).

### iOS Audio Sources
- **Live Microphone:** Captures live speaker or room audio via `AVAudioEngine` (requests microphone permission cleanly when selected).
- **Audio File Player:** Pick `.mp3`, `.m4a`, `.wav`, or `.flac` from the iOS Files app with Play/Pause, Seek, Loop, and synchronized live visualization.
- **Built-in Test Synth:** Real-time sine tone and frequency sweep generator with optional mute-speaker toggle for silent visual testing.

### iOS Controls
- **Tap anywhere on the canvas** to hide/show the floating HUD (`VU`, `FPS`, detected frequency, quick Play/Pause, and `⚙` Settings).
- Tap **`⚙`** to open the live half/full-screen settings sheet (`Audio`, `Physics`, `Visuals`, `Presets`).

### Building & Sideloading the iOS `.ipa` (from Windows via GitHub Actions)
1. Push the `ios-port` branch (or trigger **Actions → Build iOS IPA → Run workflow**) on GitHub.
2. GitHub Actions (`macos-latest`) runs `cargo test --no-default-features --lib`, compiles `libchladni_core.a` for `aarch64-apple-ios`, generates `ios/ChladniVisualizer.xcodeproj` via **XcodeGen**, builds with Metal + `xcodebuild`, and packages `ChladniVisualizer-unsigned.ipa`.
3. Download the `ChladniVisualizer-unsigned-ipa` artifact zip and extract `ChladniVisualizer-unsigned.ipa`.
4. Sideload onto your iPhone from Windows using **AltStore**, **SideStore**, or **Sideloadly** (using your Apple ID to sign it).

---

## Desktop Prerequisites & Build

- **Rust toolchain** (stable `1.80+`, Edition `2021`) via [rustup](https://rustup.rs/).
- A GPU supporting **DirectX 12** (Windows), **Vulkan** (Windows/Linux), or **Metal** (macOS/iOS).
- **Linux:** Install ALSA development headers (`libasound2-dev`) and Vulkan/Wayland/X11 system libraries.

```bash
# Desktop: build & run in release mode
cargo run --release

# Test iOS Rust DSP & C-ABI FFI core (zero desktop dependencies)
cargo test --no-default-features --lib -- --nocapture

# Test full desktop + WGSL validation + FFI suite
cargo test --release -- --nocapture

# Lint both iOS core and desktop targets strictly
cargo clippy --no-default-features --lib -- -D warnings
cargo clippy --all-targets -- -D warnings
```

## License

Licensed under the [MIT License](LICENSE).
