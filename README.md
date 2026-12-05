<div align="center">

<img src="assets/icon.png" width="96" alt="">

# Rusty Wallpaper Engine

**A video as your Windows desktop wallpaper. Light, silent, looping, built on mpv.**

[![Build](https://github.com/kbc8090/rust-wallpaper-engine/actions/workflows/build.yaml/badge.svg)](https://github.com/kbc8090/rust-wallpaper-engine/actions/workflows/build.yaml)

<!-- SCREENSHOT: the settings window with a video chosen (the preview, seek bar
     and switches showing). Just the window, PNG, saved as docs/settings-window.png. -->
<img src="docs/settings-window.png" width="860" alt="The settings window: a preview of the video, the seek bar, scaling and the shortcut">

</div>

---

## Download

[**RustWallpaper-windows.zip**](https://github.com/kbc8090/rust-wallpaper-engine/releases/download/latest/RustWallpaper-windows.zip)
(the newest build). Unzip it anywhere and run `RustWallpaper.exe`. Keep `libmpv-2.dll` in the
same folder.

## What it does

- **Any video as the wallpaper**, playing behind your desktop icons, on every screen.
  It loops forever with no sound.
- **Fill, Fit, Stretch or Center**, to choose how the video fills the screen.
- **A seek bar** in the settings window: drag it and the wallpaper jumps there. Two markers
  under it loop just part of the video (the file itself is never changed).
- **Continues where it left off** after a restart, instead of from the beginning.
- **Tray icon.** Left-click opens the settings, right-click opens a quick menu: pause, scaling,
  start with Windows, quit.
- **A play/pause shortcut** (Alt+F12 to start with). Choose any other in the settings.
- **Light on your PC.** The graphics card decodes and draws the video, and nothing else runs
  each frame. It pauses by itself while a game or a maximized window covers the desktop.
- **Your normal wallpaper is kept safe.** The video plays over it without replacing it, and a
  copy of the picture is kept. Quitting puts it back.

## Settings

Kept in `%APPDATA%\rust-wallpaper-engine`. Nothing else is stored: no history, no log, no
telemetry.

## Building

GitHub Actions builds it on every push to `main` (see `.github/workflows/build.yaml`). It
downloads the newest libmpv, builds the .exe and publishes the zip above.

Font: [Poppins](https://fonts.google.com/specimen/Poppins) (SIL Open Font License, see
`assets/fonts/OFL.txt`).
