//! One mpv per screen, drawing straight into its wallpaper window.
//!
//! Unlike Rust Media Player (where mpv draws into the player's own OpenGL
//! picture, to put controls and effects over it), here mpv gets the window
//! itself (the "wid" option) and draws with Direct3D 11 and the graphics card's
//! video decoder. Nothing else is drawn, so it's about as light as video gets.

use crate::settings::Scale;
use libmpv2::events::Event;
use libmpv2::Mpv;
use windows_sys::Win32::Foundation::HWND;

pub struct Player {
    mpv: Mpv,
    paused: bool,
    /// The video couldn't be played (missing, or not a video mpv can read)
    pub failed: bool,
}

impl Player {
    pub fn new(window: HWND, video: &str, scale: Scale, paused: bool) -> Option<Player> {
        let mpv = Mpv::with_initializer(|init| {
            init.set_option("wid", window as i64)?;
            for (k, v) in [
                // Direct3D 11 output, decoded on the graphics card where it can be
                ("vo", "gpu"),
                ("gpu-api", "d3d11"),
                ("hwdec", "auto-safe"),
                // Cheap scaling: it's a wallpaper, not a film
                ("profile", "fast"),
                // No sound: the audio isn't even decoded, and no sound device is opened
                ("aid", "no"),
                ("ao", "null"),
                ("sid", "no"),
                ("loop-file", "inf"),
                // Must not keep the screen awake (mpv does that while playing by default)
                ("stop-screensaver", "no"),
                // A wallpaper takes no keys, mouse or on-screen messages
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("input-cursor", "no"),
                ("cursor-autohide", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                // Stays up when the file can't be read, instead of shutting down
                ("idle", "yes"),
                ("keep-open", "yes"),
                ("force-window", "yes"),
                // Little memory: a few seconds of read-ahead is plenty for a local
                // file, and a short loop jumps back without reading it again
                ("cache", "no"),
                ("demuxer-max-bytes", "32MiB"),
                ("demuxer-max-back-bytes", "16MiB"),
                // None of mpv's built-in scripts (stats, console, menus, links)
                ("load-scripts", "no"),
                ("ytdl", "no"),
                ("load-stats-overlay", "no"),
                ("load-osd-console", "no"),
                ("load-auto-profiles", "no"),
                ("load-select", "no"),
                ("load-positioning", "no"),
                ("load-commands", "no"),
                ("load-context-menu", "no"),
            ] {
                // (an option an older mpv doesn't know is refused harmlessly)
                let _ = init.set_option(k, v);
            }
            let _ = init.set_option("pause", if paused { "yes" } else { "no" });
            Ok(())
        })
        .ok()?;
        let p = Player { mpv, paused, failed: false };
        p.set_scale(scale);
        p.load(video);
        Some(p)
    }

    pub fn load(&self, video: &str) {
        let _ = self.mpv.command("loadfile", &[video, "replace"]);
    }

    pub fn set_scale(&self, scale: Scale) {
        let (keepaspect, panscan, unscaled) = match scale {
            Scale::Fill => ("yes", 1.0, "no"),
            Scale::Fit => ("yes", 0.0, "no"),
            Scale::Stretch => ("no", 0.0, "no"),
            Scale::Center => ("yes", 0.0, "downscale-big"),
        };
        let _ = self.mpv.set_property("keepaspect", keepaspect);
        let _ = self.mpv.set_property("panscan", panscan);
        let _ = self.mpv.set_property("video-unscaled", unscaled);
    }

    pub fn set_pause(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            let _ = self.mpv.set_property("pause", paused);
        }
    }

    /// Read what mpv has to say (without waiting): notes whether the file failed
    pub fn check(&mut self) {
        while let Some(ev) = self.mpv.wait_event(0.0) {
            match ev {
                Ok(Event::FileLoaded) | Ok(Event::PlaybackRestart) => self.failed = false,
                Err(_) => self.failed = true,
                _ => {}
            }
        }
    }
}
