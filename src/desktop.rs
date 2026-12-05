//! Finding the place behind the desktop icons, and the screens.
//!
//! Explorer draws the desktop in layers: the wallpaper at the back, the icons
//! (a window called SHELLDLL_DefView) in front. Sending Explorer's desktop
//! window ("Progman") the undocumented message 0x052C makes it split the
//! wallpaper off into a window of its own ("WorkerW") behind the icons. A
//! window placed inside that WorkerW shows in place of the wallpaper, with the
//! icons still on top. Wallpaper programs have done it this way since Windows 7.
//!
//! - Windows 10 (and Windows 11 before 24H2): that WorkerW is a separate
//!   top-level window, the one right after the window holding the icons.
//! - Windows 11 24H2 and later: it's a child window inside Progman instead.

use crate::win::wide;
use std::ptr::null;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MapWindowPoints, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, SendMessageTimeoutW, SMTO_NORMAL,
};

/// The window to put the video windows in (null if Explorer isn't running)
pub fn find_host() -> HWND {
    unsafe {
        let progman = FindWindowW(wide("Progman").as_ptr(), null());
        if progman.is_null() {
            return progman;
        }
        // Ask for the separate wallpaper window (does nothing if it's there already)
        let mut result = 0usize;
        SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &mut result);

        // Windows 11 24H2+: inside Progman
        let inside = FindWindowExW(progman, std::ptr::null_mut(), wide("WorkerW").as_ptr(), null());
        if !inside.is_null() {
            return inside;
        }

        // Windows 10: the WorkerW that comes right after the one holding the icons
        let mut found: HWND = std::ptr::null_mut();
        unsafe extern "system" fn each(top: HWND, out: LPARAM) -> BOOL {
            unsafe {
                let icons = FindWindowExW(top, std::ptr::null_mut(), wide("SHELLDLL_DefView").as_ptr(), null());
                if !icons.is_null() {
                    let worker = FindWindowExW(std::ptr::null_mut(), top, wide("WorkerW").as_ptr(), null());
                    if !worker.is_null() {
                        *(out as *mut HWND) = worker;
                        return 0;
                    }
                }
            }
            1
        }
        EnumWindows(Some(each), &mut found as *mut HWND as LPARAM);
        if !found.is_null() {
            return found;
        }
        // Last resort: Progman itself (the video may then cover the icons on
        // some setups, but at least it plays)
        progman
    }
}

/// Each screen's rectangle, in desktop pixels (the main screen first)
pub fn monitors() -> Vec<RECT> {
    let mut list: Vec<(bool, RECT)> = Vec::new();
    unsafe extern "system" fn each(mon: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe {
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) != 0 {
                let primary = info.dwFlags & 1 != 0; // MONITORINFOF_PRIMARY
                (*(out as *mut Vec<(bool, RECT)>)).push((primary, info.rcMonitor));
            }
        }
        1
    }
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), null(), Some(each), &mut list as *mut _ as LPARAM) };
    list.sort_by_key(|(primary, _)| !*primary);
    list.into_iter().map(|(_, r)| r).collect()
}

/// A screen rectangle in `host`'s own coordinates
pub fn to_host(host: HWND, r: RECT) -> RECT {
    let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
    unsafe { MapWindowPoints(std::ptr::null_mut(), host, pts.as_mut_ptr(), 2) };
    RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y }
}
