# Notes for Claude

Rusty Wallpaper Engine: a video as the Windows desktop wallpaper, playing behind the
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
- **Pause when covered:** Windows tells the engine when a window comes to
  the front, is minimized/restored, shown/hidden, moved/resized or cloaked
  (SetWinEventHook, `watch_windows`, a few narrow event ranges, out of
  context; moves/resizes only for the foreground program, `follow_foreground`,
  since system-wide they fire on every mouse move; hooks only while "pause
  when covered" is on and a video shows). Then every top-level window is checked (`covered_screens`): right
  away, and once more 100 ms later (the window may still be changing; a drag
  sends dozens of events, one later check covers them). A screen with a
  maximized or full-screen window on it pauses ("resting"). A 5-second timer checks again as a safety net (and
  that Explorer and the video are fine). Kyle asked for this over the old
  once-a-second check (Dec 2026). The settings window lists each screen
  ("Main", others named by side: `desktop::screen_names`) under the video's
  name when some play and others rest (MSG_SCREENS: 2 bits per monitor, matched by rectangle; Kyle picked this, "B",
  over a pill per screen); the header pill then says "Playing on 1 of 2". Not only the foreground one: Kyle had full-screen browsers on both
  monitors and the unfocused one kept playing (20% GPU). A window's visible edges count
  (DWMWA_EXTENDED_FRAME_BOUNDS), not its ~7 px invisible resize border. On
  a rebuild, covered screens start paused. Skipped: minimized,
  cloaked (DWM), click-through (WS_EX_TRANSPARENT), see-through layered and
  tool windows, the shell's own windows, ours.
- **Pause when locked or the screens are off** (Kyle's ask, Dec 2026):
  WM_WTSSESSION_CHANGE (lock/unlock, WTSRegisterSessionNotification) and
  GUID_CONSOLE_DISPLAY_STATE (RegisterPowerSettingNotification: 0 off, 1 on,
  2 dimmed = on), kept in statics (`LOCKED`, `SCREENS_OFF`) so they're never
  lost while the engine is borrowed. `paused_for` combines these with his own
  pause and covering.
- **The Windows wallpaper** (`wallpaper.rs`) is never replaced: the video
  covers it. At start its path is saved (and the picture copied to
  `%APPDATA%\rust-wallpaper-engine\saved-wallpaper.*`); on quit it's set
  again, which also makes Windows repaint the desktop (otherwise the last
  video frame can stick). If he picked a new picture meanwhile, that stays.
- **Shortcut:** RegisterHotKey on the engine window; the settings window
  sends MSG_HOTKEY_OFF while a new one is typed, then MSG_RELOAD.
- **Settings window layout** (Kyle's ask, Dec 2026: one column got too
  tall): 860 px wide, two columns. Left (440 px): preview, name, seek bar,
  Choose / Pause. Right: scaling, shortcut, the three switches. Footer
  across both (note + Quit). The height follows the content.
- **Seek bar** (settings window, `ui.rs` `seek_bar`): above the line = seek
  (keyframe seeks every 80 ms while dragging, an exact one on release, then a
  new preview at that spot); the two loop handles = small upright capsules on the line (Kyle's pick, "A",
  from four mockups, Dec 2026; a handle is grabbed when the pointer is within
  7 px of it and nearer to it than to the playhead) = the loop (mpv
  `ab-loop-a`/`ab-loop-b`, settings `loop_start`/`loop_end`, 0 = file
  start/end). Seeks are kept inside the loop (mpv only loops when it *passes*
  B). The engine answers MSG_POSITION / MSG_DURATION in ms; the window asks
  once a second and moves the head on by itself in between.
- **Continue where it left off:** the engine saves `position` on quit, on
  sign-out/shutdown (WM_ENDSESSION) and on sleep (PBT_APMSUSPEND), and starts
  there with mpv's `start` (set before each loadfile; loops still go back to
  the loop's / file's start). Screens changing or Explorer restarting keep
  the current spot. A new video resets position and loop.
- **Memory:** `demuxer-readahead-secs=1`, `demuxer-max-bytes=16MiB`,
  `demuxer-max-back-bytes=0` (a back buffer only helps loops shorter than it;
  a 344 MB file never fits). The details line says "GPU decoding" or "CPU
  decoding" (`hwdec-current`): CPU decoding costs more memory and CPU, so
  check it first when usage looks high. Kyle measured ~160 MB with a 1080p
  Pexels clip before the buffer change, 73.5 MB after (Dec 2026).
- **Icon:** "Sunset" (Kyle's pick from six mockups, Dec 2026): a landscape
  in orange/pink with a cream sun and purple mountains. Drawn by a Pillow
  script (not in the repo); `assets/icon.ico` has 16–256 px.
- **Preview:** `thumb.rs` has mpv save one frame (where the wallpaper is
  now, or 10% in) as a PNG with `vo=image` in a temp folder, deleted
  straight after. One helper thread (`thumb_helper`) makes them one at a time and
  only the newest waiting request, so scrubbing never starts a pile of mpv
  copies.
- `build.rs`: icon (resource id 1, also the tray icon) and the libmpv
  delay-load, as in the media player.
- `.github/workflows/build.yaml`: downloads the newest libmpv (SourceForge,
  falling back to shinchiro's GitHub builds), runs the tests, builds, zips
  `RustWallpaper.exe` + `libmpv-2.dll`, publishes as `latest`.

## Settings file

`%APPDATA%\rust-wallpaper-engine\settings.txt`: `video`, `scale`
(fill/fit/stretch/center), `hotkey` (e.g. `Alt+F12`, empty = none),
`pause_when_covered` (1/0), `saved_wallpaper`, `loop_start`, `loop_end`,
`resume` (1/0), `position` (seconds). "Start with Windows" is the
`RustWallpaper` value in HKCU\...\CurrentVersion\Run.
