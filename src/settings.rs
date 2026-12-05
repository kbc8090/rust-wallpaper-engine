//! settings.txt in %APPDATA%\rust-wallpaper-engine: one `key=value` per line.
//!
//! Both the background engine and the settings window read and write it. Each
//! change goes load, change one thing, save (see `update`), so neither side
//! overwrites what the other just changed with a stale copy.

use crate::hotkey::Hotkey;
use std::path::PathBuf;

/// How the video fills each screen
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scale {
    /// Covers the whole screen, keeps its shape, edges cropped
    Fill,
    /// Whole video visible, keeps its shape, black bars where it doesn't fit
    Fit,
    /// Covers the whole screen, pulled out of shape to fit
    Stretch,
    /// Its own size, in the middle of the screen (shrunk if it's bigger)
    Center,
}

impl Scale {
    pub const ALL: [Scale; 4] = [Scale::Fill, Scale::Fit, Scale::Stretch, Scale::Center];

    pub fn name(self) -> &'static str {
        match self {
            Scale::Fill => "Fill",
            Scale::Fit => "Fit",
            Scale::Stretch => "Stretch",
            Scale::Center => "Center",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Scale::Fill => "Covers the screen and keeps its shape; the edges may be cut off.",
            Scale::Fit => "Shows the whole video and keeps its shape; black bars fill the rest.",
            Scale::Stretch => "Covers the screen exactly; the video is pulled out of shape to fit.",
            Scale::Center => "Its own size in the middle of the screen (shrunk if it's bigger).",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Scale::Fill => "fill",
            Scale::Fit => "fit",
            Scale::Stretch => "stretch",
            Scale::Center => "center",
        }
    }

    fn from_key(s: &str) -> Option<Scale> {
        Scale::ALL.into_iter().find(|m| m.key() == s)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    /// The video playing as the wallpaper (empty: none chosen yet)
    pub video: String,
    pub scale: Scale,
    /// Play/pause shortcut (None: no shortcut)
    pub hotkey: Option<Hotkey>,
    /// Pause while a full-screen or maximized window hides the desktop
    pub pause_when_covered: bool,
    /// The Windows wallpaper from before the video, put back on quitting
    /// (see wallpaper.rs; empty: a plain colour)
    pub saved_wallpaper: String,
    /// Loop only part of the video: from `loop_start` to `loop_end` seconds
    /// (0 and 0: the whole video; `loop_end` 0: to the end)
    pub loop_start: f64,
    pub loop_end: f64,
    /// Continue where it left off after a restart
    pub resume: bool,
    /// Where it was when the engine last stopped (seconds), for `resume`
    pub position: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            video: String::new(),
            scale: Scale::Fill,
            hotkey: Hotkey::parse("Alt+F12"),
            pause_when_covered: true,
            saved_wallpaper: String::new(),
            loop_start: 0.0,
            loop_end: 0.0,
            resume: true,
            position: 0.0,
        }
    }
}

/// %APPDATA%\rust-wallpaper-engine (made if missing)
pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = base.join("rust-wallpaper-engine");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn file() -> PathBuf {
    dir().join("settings.txt")
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(file()) else { return s };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "video" => s.video = v.to_owned(),
                "scale" => s.scale = Scale::from_key(v).unwrap_or(s.scale),
                "hotkey" => s.hotkey = if v.is_empty() { None } else { Hotkey::parse(v) },
                "pause_when_covered" => s.pause_when_covered = v == "1",
                "saved_wallpaper" => s.saved_wallpaper = v.to_owned(),
                "loop_start" => s.loop_start = secs(v),
                "loop_end" => s.loop_end = secs(v),
                "resume" => s.resume = v == "1",
                "position" => s.position = secs(v),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let text = format!(
            "video={}\nscale={}\nhotkey={}\npause_when_covered={}\nsaved_wallpaper={}\nloop_start={:.3}\nloop_end={:.3}\nresume={}\nposition={:.3}\n",
            self.video,
            self.scale.key(),
            self.hotkey.map(|h| h.to_string()).unwrap_or_default(),
            if self.pause_when_covered { "1" } else { "0" },
            self.saved_wallpaper,
            self.loop_start,
            self.loop_end,
            if self.resume { "1" } else { "0" },
            self.position,
        );
        // Written beside it and then swapped in, so the other process never
        // reads a half-written file
        let path = file();
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Where the loop starts and ends (seconds); `duration` stands in for "to the end"
    pub fn loop_range(&self, duration: f64) -> (f64, f64) {
        let end = if self.loop_end > 0.0 { self.loop_end } else { duration };
        (self.loop_start.max(0.0), end)
    }

    /// Load the newest settings, change them, save them; returns the result
    pub fn update(change: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = Settings::load();
        change(&mut s);
        s.save();
        s
    }
}

/// A number of seconds from the file (0 if it isn't one)
fn secs(v: &str) -> f64 {
    v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0).unwrap_or(0.0)
}
