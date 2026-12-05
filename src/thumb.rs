//! A still picture of a video, for the settings window's preview.
//!
//! mpv plays one frame of it with its "image" output, which saves the frame as
//! a PNG (in a temporary folder that's deleted again straight after). That
//! needs no graphics card or window, so it works in the background.

use libmpv2::events::Event;
use libmpv2::Mpv;
use std::time::{Duration, Instant};

pub struct Thumb {
    /// The picture (RGBA, small)
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    /// The video's own size and length (0 if unknown)
    pub video_size: [u32; 2],
    pub duration: f64,
}

pub fn make(video: &str) -> Option<Thumb> {
    if !crate::win::libmpv_loads(false) {
        return None;
    }
    let dir = std::env::temp_dir().join(format!("rust-wallpaper-thumb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;
    let result = grab(video, &dir.to_string_lossy());
    let png = std::fs::read_dir(&dir)
        .ok()
        .and_then(|d| d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "png")))
        .and_then(|p| std::fs::read(p).ok());
    let _ = std::fs::remove_dir_all(&dir);
    let (video_size, duration) = result?;
    let img = image::load_from_memory_with_format(&png?, image::ImageFormat::Png).ok()?.to_rgba8();
    Some(Thumb {
        size: [img.width() as usize, img.height() as usize],
        rgba: img.into_raw(),
        video_size,
        duration,
    })
}

/// Plays one frame into `outdir`; returns the video's size and length
fn grab(video: &str, outdir: &str) -> Option<([u32; 2], f64)> {
    let mpv = Mpv::with_initializer(|init| {
        for (k, v) in [
            ("vo", "image"),
            ("vo-image-format", "png"),
            ("vo-image-png-compression", "0"),
            ("vo-image-outdir", outdir),
            ("frames", "1"),
            // A little way in: many videos start on a black frame
            ("start", "10%"),
            ("aid", "no"),
            ("sid", "no"),
            ("ao", "null"),
            ("hwdec", "no"),
            ("hr-seek", "no"),
            ("vf", "scale=w=640:h=-2"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("cache", "no"),
            ("idle", "yes"),
        ] {
            let _ = init.set_option(k, v);
        }
        Ok(())
    })
    .ok()?;
    mpv.command("loadfile", &[video]).ok()?;
    let mut info = None;
    let until = Instant::now() + Duration::from_secs(15);
    while Instant::now() < until {
        match mpv.wait_event(0.5) {
            Some(Ok(Event::FileLoaded)) => {
                let w = mpv.get_property::<i64>("width").unwrap_or(0).max(0) as u32;
                let h = mpv.get_property::<i64>("height").unwrap_or(0).max(0) as u32;
                let d = mpv.get_property::<f64>("duration").unwrap_or(0.0);
                info = Some(([w, h], d));
            }
            Some(Ok(Event::EndFile(_))) | Some(Ok(Event::Shutdown)) | Some(Err(_)) => break,
            _ => {}
        }
    }
    info
}
