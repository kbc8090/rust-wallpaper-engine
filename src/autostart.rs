//! "Start with Windows": an entry in the current user's Run key.

use crate::win::{from_wide, wide};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_SZ, RRF_RT_REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE: &str = "RustWallpaper";

fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\"", exe.to_string_lossy()))
}

/// On, and pointing at this copy of the .exe
pub fn is_on() -> bool {
    let (key, name) = (wide(RUN_KEY), wide(VALUE));
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    r == 0 && command().is_some_and(|c| c.eq_ignore_ascii_case(&from_wide(&buf)))
}

pub fn set(on: bool) {
    let key_name = wide(RUN_KEY);
    let name = wide(VALUE);
    unsafe {
        if !on {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key_name.as_ptr(), name.as_ptr());
            return;
        }
        let Some(cmd) = command() else { return };
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return;
        }
        let v = wide(&cmd);
        RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32);
        RegCloseKey(key);
    }
}
