# Notes for Claude

Rust Wallpaper: a video as the Windows desktop wallpaper, playing behind the
desktop icons, looped and silent. Rust, libmpv (libmpv2 crate 7.x) drawing
straight into the wallpaper window (Direct3D 11, hardware decoding), eframe/egui
0.38 for the settings window. The owner is Kyle. Sister project:
https://github.com/kbc8090/rust-mediaplayer (same build setup and habits).

## Working with Kyle

- **No programming background assumed.** Explain what a change does and why
  in plain words, not code. Keep answers short and concrete.
- **How changes get to him:** Claude commits straight to `main` and pushes.
  GitHub Actions builds it (about 5 minutes) and publishes the result as the
  `latest` release:
  https://github.com/kbc8090/rust-wallpaper-engine/releases/download/latest/RustWallpaper-windows.zip
  Don't watch the build (it costs usage): tell him it's pushed. If he reports
  a failed build, check it then (`gh run list`, `gh run view --log-failed`).
  He has no Rust toolchain and little disk space, so he never builds locally.
- **Check before pushing:** `cargo clippy --target x86_64-pc-windows-msvc`
  (`rustup target add x86_64-pc-windows-msvc` once; checking needs no
  Windows linker) and `cargo test` (the hotkey tests run on Linux too).
- **Mockups first** for anything visual (icons, layout, colours): show
  options and let him pick before building. The settings window can be
  screenshotted on Linux with a stubbed copy under Xvfb (needs
  `libxkbcommon-x11-0`).
- **He tests on:** Windows 10, AMD Radeon RX 570, 1080p 144 Hz screen.
- **Don't add:** a log file or any history (privacy), or extra files beside
  the .exe unless needed. Light on CPU, GPU and memory comes first: it runs
  all day.
- He is tired of chasing bugs: find the real cause (measure, reproduce, read
  logs) rather than sending guesses one after another.

## How it works

- **Two processes, one .exe.** Plain start = the engine (`engine.rs`): a
  hidden window, the tray icon, the shortcut, the players. `--ui` = the
  settings window (`ui.rs`), started by the engine when the tray icon is
  left-clicked and gone when closed, so egui/OpenGL cost nothing while it's
  shut. They share `settings.txt` and talk through window messages
  (`MSG_*` / `STATE_*` in `win.rs`, sent with SendMessageTimeout to the
  engine's window, found by its class name).
- **Behind the icons** (`desktop.rs`): message 0x052C to Progman splits the
  wallpaper into a WorkerW behind the icons. Windows 10: the WorkerW after
  the top-level window holding SHELLDLL_DefView. Windows 11 24H2+: a WorkerW
  child of Progman (not yet tested on a real 24H2 machine). One child window
  per monitor goes in it; Explorer restarting (TaskbarCreated) or screens
  changing (WM_DISPLAYCHANGE) rebuilds them.
- **Players** (`player.rs`): one mpv per screen, `wid` = that window,
  `vo=gpu`, `gpu-api=d3d11`, `hwdec=auto-safe`, `profile=fast`, no audio
  (`aid=no`, `ao=null`), `loop-file=inf`, `stop-screensaver=no`. Scaling:
  Fill = panscan 1, Fit = panscan 0, Stretch = keepaspect no, Center =
  video-unscaled downscale-big.
- **Pause when covered:** every second, the foreground window is checked; if
  it's maximized or covers its whole screen, that screen's player pauses.
- **The Windows wallpaper** (`wallpaper.rs`) is never replaced: the video
  covers it. At start its path is saved (and the picture copied to
  `%APPDATA%\rust-wallpaper-engine\saved-wallpaper.*`); on quit it's set
  again, which also makes Windows repaint the desktop (otherwise the last
  video frame can stick). If he picked a new picture meanwhile, that stays.
- **Shortcut:** RegisterHotKey on the engine window; the settings window
  sends MSG_HOTKEY_OFF while a new one is typed, then MSG_RELOAD.
- **Preview:** `thumb.rs` has mpv save one frame (10% in) as a PNG with
  `vo=image` in a temp folder, deleted straight after.
- `build.rs`: icon (resource id 1, also the tray icon) and the libmpv
  delay-load, as in the media player.
- `.github/workflows/build.yaml`: downloads the newest libmpv (SourceForge,
  falling back to shinchiro's GitHub builds), runs the tests, builds, zips
  `RustWallpaper.exe` + `libmpv-2.dll`, publishes as `latest`.

## Settings file

`%APPDATA%\rust-wallpaper-engine\settings.txt`: `video`, `scale`
(fill/fit/stretch/center), `hotkey` (e.g. `Alt+F12`, empty = none),
`pause_when_covered` (1/0), `saved_wallpaper`. "Start with Windows" is the
`RustWallpaper` value in HKCU\...\CurrentVersion\Run.
