//! Rusty Wallpaper Engine: a video as the Windows desktop wallpaper.
//!
//! One .exe, run two ways:
//! - plain: the engine (engine.rs), which stays in the background with a tray
//!   icon and plays the video behind the desktop icons;
//! - with `--ui`: the settings window (ui.rs), opened from the tray icon.

// No console window
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// (on Linux only the tests build: most of the code is Windows-only)
#![cfg_attr(not(windows), allow(dead_code))]

mod hotkey;
mod settings;

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod player;
#[cfg(windows)]
mod thumb;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod wallpaper;
#[cfg(windows)]
mod win;

#[cfg(windows)]
fn main() {
    let settings_window = std::env::args().any(|a| a == "--ui");
    // If anything ever panics, say so instead of vanishing silently (no log file).
    // The engine also puts the Windows wallpaper back first.
    std::panic::set_hook(Box::new(move |info| {
        if !settings_window {
            wallpaper::restore();
        }
        win::error_box(&format!("Rusty Wallpaper Engine hit an error and has to close:\n\n{info}"));
    }));
    if settings_window {
        ui::run();
    } else {
        engine::run();
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Rusty Wallpaper Engine runs on Windows only.");
}
