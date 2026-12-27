# Chladni

Sand on a vibrating plate, driven by the bass of whatever is playing. A native Windows app written in Rust; everything is computed on the graphics card.

## Start

```powershell
cargo build --release
```

Then run `target\release\chladni.exe`. It is a single file and can be copied anywhere. Play music and it moves; nothing has to be set up.

Move the mouse to bring up the controls. They fade out again after about two seconds.

| Key | Does |
|---|---|
| `F11` or double-click | Full screen |
| `Left` / `Right` | Previous / next preset |
| `S` | Auto-shuffle on or off |
| `R` | Start or stop recording |
| `W` | Desktop wallpaper on or off |
| `P` | Performance mode on or off |
| `Tab` | Settings panel |
| `Esc` | Close a menu, then leave full screen |

Double-click a slider to reset it.

## Good to know

- **Source.** *Auto* follows whichever output has sound. You can also pick one app, one output or a microphone. Some virtual outputs hide their sound from other programs; Auto notices and moves on.
- **Volume does not matter.** Levels are automatic. *Sensitivity* is only taste.
- **Bluetooth headphones** play late. Raise *Sync delay* until kicks and picture meet, usually 100 to 250 ms.
- **Several monitors.** Wallpaper and full screen both offer one picture across the whole desktop. The wallpaper can also show the same picture on every screen, each filled at its own size. `F11` repeats the last choice. In full screen the controls follow the mouse from monitor to monitor.
- **Wallpaper.** Close the window and only the wallpaper stays, with an icon next to the clock.
- **Tray.** The minimise button hides the window next to the clock. Right-click the icon for the wallpaper, auto-shuffle, performance mode and the next preset. Can be switched off on the *App* page.
- **Nothing is drawn unseen.** The window and each screen's wallpaper stop while other windows hide them, in the tray, with the screens off or the PC locked. After ten seconds listening stops too, so the PC can go to sleep. A recording keeps everything going.
- **Open when Windows starts** (*App* page) starts it in the tray, and a wallpaper that was on comes back.
- **Pause for full-screen apps** (*App* page, off at first) also stops the wallpaper on the other screens while a game or video fills one.
- **Performance mode** (the lightning bolt) looks nearly the same for a fraction of the work. On fast monitors the sand moves only every second or later refresh, but never fewer than 60 times a second; once the music has stopped, about 30. In between, the last picture is shown again. Grains and glow are drawn more cheaply. The gain is largest on fast monitors and across several. Seen from very close the sand is a little coarser.
- **Recording** goes to `Videos\Chladni` as MP4 with sound, without the controls in the picture. 1440p takes roughly 350 MB a minute, because fine grain compresses badly.
- **Settings and presets** are in `%APPDATA%\Chladni`. On the first start, presets of the old ChladniVisualizer are read once and translated; its own files are never changed.

## How it works

```
sound ──> analysis ──> motion ──> field ──> grains ──> trails ──> glow ──> window, wallpaper, video
```

- `src/audio/capture.rs` finds and records the sound. `analysis.rs` splits it into kicks, bass, mids and highs, and finds the bass note. It runs on its own thread, independent of frame rate.
- `src/sim/motion.rs` turns that and the settings (`look.rs`) into the numbers for one frame. The sand always moves in steps of 1/120 s, so it looks the same on any monitor.
- `src/render/scene.rs` runs the shaders. The plate's vibration is drawn once per frame into a texture and every grain reads it, which is why millions of grains are cheap.
  Performance mode packs light and heat of a pixel into one number, sets two dots per grain instead of sharing it between four pixels, and stores the glow in half the memory.
- `src/ui` is the overlay, `src/presets` saved looks and the import, `src/shuffle.rs`, `src/wallpaper.rs`, `src/tray.rs`, `src/startup.rs` and `src/record.rs` what their names say. `src/sight.rs` works out whether anybody can see the picture.
- `src/app.rs` ties it together.

## Testing

```powershell
cargo test
```

`chladni.exe --test <what>` works without a window and writes to `test-output`:

| What | Does |
|---|---|
| `look`, `patterns` | Pictures of a generated track |
| `ui` | Pictures of every settings page |
| `checks` | How much the sand moves at different volumes and frame rates, with hi-hats only, kicks only and silence |
| `cost` | What each part of a frame takes |
| `performance` | Graphics card time with performance mode off and on |
| `modes` | Pictures of the same moments with performance mode off and on |
| `startup` | Adds the entry for opening with Windows and removes it again |
| `speed` | Graphics card time at 1, 2 and 4 million grains |

More switches: `--play-test <seconds> <volume> [output]` plays the generated track, `--listen <seconds> [app.exe]` prints what is heard, `--probe` lists every source, `--data-dir <folder>` uses separate settings, `--stats` prints measurements while running, `--never-pause` keeps drawing when nothing can be seen, `--startup` starts in the tray.
