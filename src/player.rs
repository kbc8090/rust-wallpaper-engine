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
    /// The graphics card is decoding it (not the processor)
    pub hw: bool,
}

/// Where to start and which part to loop (seconds; `loop_end` 0: to the end)
#[derive(Clone, Copy, PartialEq)]
pub struct Span {
    pub start: f64,
    pub loop_start: f64,
    pub loop_end: f64,
}

impl Player {
    pub fn new(window: HWND, video: &str, scale: Scale, paused: bool, span: Span) -> Option<Player> {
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
                // Memory: mpv keeps the video's compressed data in memory ahead
                // of (and behind) where it's playing. For a file on the PC one
                // second ahead is plenty (its readahead default), capped at
                // 16 MiB for very high-bitrate files. Nothing is kept behind: it
                // only helps a loop shorter than what fits, and reading the start
                // of the file again at each loop costs nothing noticeable.
                ("cache", "no"),
                ("demuxer-readahead-secs", "1"),
                ("demuxer-max-bytes", "16MiB"),
                ("demuxer-max-back-bytes", "0"),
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
        let p = Player { mpv, paused, failed: false, hw: false };
        p.set_scale(scale);
        p.load(video, span);
        Some(p)
    }

    pub fn load(&self, video: &str, span: Span) {
        // Where the file starts playing ("start" only counts when a file is
        // opened: each loop goes back to the loop's start, or the file's)
        let start = if span.start > 0.0 { format!("{:.3}", span.start) } else { "none".to_owned() };
        let _ = self.mpv.set_property("start", start);
        self.set_loop(span.loop_start, span.loop_end);
        let _ = self.mpv.command("loadfile", &[video, "replace"]);
    }

    /// Loop only from `a` to `b` seconds (0: the file's start / end)
    pub fn set_loop(&self, a: f64, b: f64) {
        let t = |x: f64| if x > 0.0 { format!("{x:.3}") } else { "no".to_owned() };
        let _ = self.mpv.set_property("ab-loop-a", t(a));
        let _ = self.mpv.set_property("ab-loop-b", t(b));
    }

    /// Jump to `secs`. `exact` lands on that very frame; otherwise the nearest
    /// keyframe (much quicker, for dragging the seek bar)
    pub fn seek(&self, secs: f64, exact: bool) {
        let how = if exact { "absolute+exact" } else { "absolute+keyframes" };
        let _ = self.mpv.command("seek", &[&format!("{secs:.3}"), how]);
    }

    /// Where it's playing now (seconds)
    pub fn position(&self) -> Option<f64> {
        self.mpv.get_property::<f64>("time-pos").ok().filter(|t| t.is_finite())
    }

    /// The video's length (seconds)
    pub fn duration(&self) -> Option<f64> {
        self.mpv.get_property::<f64>("duration").ok().filter(|d| d.is_finite() && *d > 0.0)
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

    /// Read what mpv has to say (without waiting): notes whether the file failed,
    /// and whether the graphics card decodes it
    pub fn check(&mut self) {
        self.hw = self.mpv.get_property::<String>("hwdec-current").is_ok_and(|h| !h.is_empty() && h != "no");
        while let Some(ev) = self.mpv.wait_event(0.0) {
            match ev {
                Ok(Event::FileLoaded) | Ok(Event::PlaybackRestart) => self.failed = false,
                Err(_) => self.failed = true,
                _ => {}
            }
        }
    }
}
