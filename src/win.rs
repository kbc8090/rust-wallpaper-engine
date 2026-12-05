//! Small Windows helpers shared by the engine and the settings window, and the
//! messages the two processes talk with.

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, SendMessageTimeoutW, MB_ICONERROR, SMTO_ABORTIFHUNG, WM_APP,
};

pub const APP_NAME: &str = "Rusty Wallpaper Engine";

/// Window class of the engine's hidden window (the settings window finds the
/// engine by it)
pub const MAIN_CLASS: &str = "RustWallpaperEngine.Main";

// Messages the settings window (and a second copy of the .exe) send the engine.
/// The settings file changed: reload it. Returns `STATE_*` bits.
pub const MSG_RELOAD: u32 = WM_APP + 10;
/// Play/pause. Returns `STATE_*` bits.
pub const MSG_TOGGLE: u32 = WM_APP + 11;
/// Returns `STATE_*` bits
pub const MSG_STATE: u32 = WM_APP + 12;
/// Let go of the shortcut while a new one is being typed (`MSG_RELOAD` takes it back)
pub const MSG_HOTKEY_OFF: u32 = WM_APP + 13;
/// Open the settings window
pub const MSG_SHOW_UI: u32 = WM_APP + 14;
/// Stop and put the Windows wallpaper back
pub const MSG_QUIT: u32 = WM_APP + 15;
/// Where the video is now, in milliseconds (-1: unknown)
pub const MSG_POSITION: u32 = WM_APP + 16;
/// The video's length, in milliseconds (-1: unknown)
pub const MSG_DURATION: u32 = WM_APP + 17;
/// Jump to `wparam` milliseconds; `lparam` 1: to that very frame, 0: the
/// nearest keyframe (quick, while dragging)
pub const MSG_SEEK: u32 = WM_APP + 18;
/// Which screens play and which rest: bit 0 = answered, bits 1–6 = how many
/// screens (main screen first, as `desktop::monitors`), bit 8 + i = screen i
/// is covered by a window
pub const MSG_SCREENS: u32 = WM_APP + 19;

/// The engine answered (0 means it didn't)
pub const STATE_ALIVE: isize = 1;
pub const STATE_PAUSED: isize = 2;
/// The shortcut couldn't be registered (another program has it)
pub const STATE_HOTKEY_TAKEN: isize = 4;
/// The video couldn't be played
pub const STATE_VIDEO_FAILED: isize = 8;
/// Paused by itself, because windows cover every screen
pub const STATE_COVERED: isize = 16;
/// The graphics card decodes the video (not the processor)
pub const STATE_GPU_DECODING: isize = 32;

/// UTF-16 with the closing 0, for Windows
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A UTF-16 buffer up to its first 0
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn error_box(text: &str) {
    let (text, title) = (wide(text), wide(APP_NAME));
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// The running engine's hidden window (null if it isn't running)
pub fn engine_window() -> HWND {
    let class = wide(MAIN_CLASS);
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

/// Send the engine a message and wait (up to 2 s) for its answer. 0 if the
/// engine isn't running or didn't answer.
pub fn ask_engine(msg: u32, wparam: WPARAM) -> isize {
    ask_engine_with(msg, wparam, 0)
}

/// `ask_engine` with an `lparam` too
pub fn ask_engine_with(msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    let hwnd = engine_window();
    if hwnd.is_null() {
        return 0;
    }
    let mut result: usize = 0;
    let ok = unsafe { SendMessageTimeoutW(hwnd, msg, wparam, lparam, SMTO_ABORTIFHUNG, 2000, &mut result) };
    if ok == 0 { 0 } else { result as isize }
}

/// Load libmpv's DLL from the program's folder. If it can't be loaded, say why
/// (if `tell`) and return false.
pub fn libmpv_loads(tell: bool) -> bool {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let name = option_env!("MPV_DLL_NAME").unwrap_or("libmpv-2.dll");
    if !unsafe { LoadLibraryW(wide(name).as_ptr()) }.is_null() {
        return true;
    }
    if tell {
        let there = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|d| d.join(name)))
            .is_some_and(|p| p.is_file());
        error_box(&if there {
            format!(
                "{name} is in the program's folder but Windows couldn't load it. It may be damaged.\n\n\
                 Download Rusty Wallpaper Engine again, and keep {name} in the same folder as RustWallpaper.exe."
            )
        } else {
            format!(
                "{name} is missing.\n\nRusty Wallpaper Engine plays videos with libmpv, which comes as {name} in \
                 the same download. Put it back in the same folder as RustWallpaper.exe and start it again."
            )
        });
    }
    false
}

/// The Windows accent colour (r, g, b), if one is set
pub fn accent_color() -> Option<(u8, u8, u8)> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key = wide("Software\\Microsoft\\Windows\\DWM");
    let name = wide("AccentColor");
    let mut v: u32 = 0;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v as *mut u32 as *mut _, &mut len)
    };
    // Stored as 0xAABBGGRR
    (r == 0).then_some(((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8))
}
