//! The ordinary Windows wallpaper (the picture), kept safe while a video plays.
//!
//! The video never replaces the Windows wallpaper: it plays in a window laid
//! over it, behind the desktop icons. So quitting would normally just uncover
//! it again. Two things can still go wrong, and this guards against both:
//!  - Windows doesn't always redraw the desktop when the video window goes, so
//!    the last video frame can stay stuck there. Setting the wallpaper again
//!    makes Windows redraw it.
//!  - The picture file itself may be moved or deleted while the video plays.
//!    So a copy of it is kept in %APPDATA%\rust-wallpaper-engine.

use crate::settings::Settings;
use crate::win::{from_wide, wide};
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER,
};

/// The wallpaper picture Windows has set now (empty: a plain colour, or a slideshow
/// Windows doesn't name)
pub fn current() -> String {
    let mut buf = [0u16; 1024];
    let ok = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, buf.as_mut_ptr().cast(), 0) };
    if ok == 0 { String::new() } else { from_wide(&buf) }
}

fn backup_base() -> PathBuf {
    crate::settings::dir().join("saved-wallpaper")
}

/// The kept copy, whatever its extension (None if there isn't one)
fn backup() -> Option<PathBuf> {
    let dir = crate::settings::dir();
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_stem().is_some_and(|s| s == "saved-wallpaper") && p.is_file()
    })
}

/// Remember the wallpaper Windows has now (when the engine starts), and keep a
/// copy of its picture
pub fn save() {
    let path = current();
    Settings::update(|s| s.saved_wallpaper = path.clone());
    // Windows keeps its own copy of the picture it's showing; it's the one to use
    // if the original is gone
    let source = if !path.is_empty() && Path::new(&path).is_file() {
        Some(PathBuf::from(&path))
    } else {
        std::env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Themes\\TranscodedWallpaper"))
            .filter(|p| p.is_file() && !path.is_empty())
    };
    let Some(source) = source else { return };
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "heic", "avif", "jxl"].contains(&e.as_str()))
        .unwrap_or_else(|| "jpg".into());
    if let Some(old) = backup() {
        let _ = std::fs::remove_file(old);
    }
    let _ = std::fs::copy(&source, backup_base().with_extension(ext));
}

/// Put the Windows wallpaper back (when quitting, or when the video is turned
/// off). If you chose a new picture in Windows' settings meanwhile, that one stays.
pub fn restore() {
    let saved = Settings::load().saved_wallpaper;
    let now = current();
    let pick = if !now.is_empty() && now != saved && Path::new(&now).is_file() {
        now
    } else if saved.is_empty() || Path::new(&saved).is_file() {
        saved
    } else {
        backup().map(|p| p.to_string_lossy().into_owned()).unwrap_or(saved)
    };
    let mut file = wide(&pick);
    unsafe {
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, file.as_mut_ptr().cast(), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE);
    }
}
