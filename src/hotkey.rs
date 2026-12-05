//! The play/pause shortcut: modifier keys plus one key, e.g. Alt+F12.
//! Stored as text ("Ctrl+Shift+P") and registered with Windows by its
//! virtual-key code.

use eframe::egui::{Key, Modifiers};
use std::fmt;

pub const MOD_ALT: u32 = 0x1;
pub const MOD_CONTROL: u32 = 0x2;
pub const MOD_SHIFT: u32 = 0x4;
pub const MOD_WIN: u32 = 0x8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    /// MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN
    pub mods: u32,
    /// Windows virtual-key code
    pub vk: u32,
}

/// Name shown for a virtual-key code (None: not a key we offer)
fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk)?.to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x20 => "Space".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x13 => "Pause".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        _ => return None,
    })
}

impl Hotkey {
    /// "Ctrl+Alt+F12" and the like (None if it isn't one)
    pub fn parse(s: &str) -> Option<Hotkey> {
        let mut mods = 0;
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        // "+" itself can't be a key here ("=" is the same key), so a trailing
        // empty part means the text was malformed
        let (key, modifiers) = parts.split_last()?;
        for m in modifiers {
            mods |= match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => MOD_CONTROL,
                "alt" => MOD_ALT,
                "shift" => MOD_SHIFT,
                "win" => MOD_WIN,
                _ => return None,
            };
        }
        let vk = (0..=0xFF).find(|&vk| key_name(vk).is_some_and(|n| n.eq_ignore_ascii_case(key)))?;
        Some(Hotkey { mods, vk })
    }

    /// The key pressed in the settings window, as a shortcut. Needs Ctrl, Alt or
    /// Shift with it, except for the F keys, Pause and Insert, which work alone.
    pub fn from_egui(key: Key, m: Modifiers) -> Option<Hotkey> {
        let vk = egui_vk(key)?;
        let mut mods = 0;
        if m.ctrl {
            mods |= MOD_CONTROL;
        }
        if m.alt {
            mods |= MOD_ALT;
        }
        if m.shift {
            mods |= MOD_SHIFT;
        }
        let alone_ok = matches!(vk, 0x70..=0x87 | 0x13 | 0x2D);
        if mods == 0 && !alone_ok {
            return None;
        }
        // Shift + a letter alone would take that capital letter away from typing
        if mods == MOD_SHIFT && !alone_ok {
            return None;
        }
        Some(Hotkey { mods, vk })
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")] {
            if self.mods & bit != 0 {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", key_name(self.vk).unwrap_or_else(|| format!("#{}", self.vk)))
    }
}

/// egui's key → Windows virtual-key code
fn egui_vk(key: Key) -> Option<u32> {
    use Key::*;
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    if let Some(i) = letters.iter().position(|&k| k == key) {
        return Some(0x41 + i as u32);
    }
    let digits = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
    if let Some(i) = digits.iter().position(|&k| k == key) {
        return Some(0x30 + i as u32);
    }
    let fkeys = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24];
    if let Some(i) = fkeys.iter().position(|&k| k == key) {
        return Some(0x70 + i as u32);
    }
    Some(match key {
        Space => 0x20,
        PageUp => 0x21,
        PageDown => 0x22,
        End => 0x23,
        Home => 0x24,
        ArrowLeft => 0x25,
        ArrowUp => 0x26,
        ArrowRight => 0x27,
        ArrowDown => 0x28,
        Insert => 0x2D,
        Delete => 0x2E,
        Semicolon => 0xBA,
        Equals | Plus => 0xBB,
        Comma => 0xBC,
        Minus => 0xBD,
        Period => 0xBE,
        Slash => 0xBF,
        Backtick => 0xC0,
        OpenBracket => 0xDB,
        Backslash => 0xDC,
        CloseBracket => 0xDD,
        Quote => 0xDE,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for s in ["Alt+F12", "Ctrl+Shift+P", "F9", "Ctrl+Alt+Space", "Alt+=", "Ctrl+\\"] {
            let h = Hotkey::parse(s).unwrap_or_else(|| panic!("{s} didn't parse"));
            assert_eq!(h.to_string(), s);
        }
        assert_eq!(Hotkey::parse("alt+f12"), Hotkey::parse("Alt+F12"));
        assert_eq!(Hotkey::parse("Alt+F12"), Some(Hotkey { mods: MOD_ALT, vk: 0x7B }));
        assert!(Hotkey::parse("Hyper+F1").is_none());
        assert!(Hotkey::parse("Alt+").is_none());
        assert!(Hotkey::parse("").is_none());
    }

    #[test]
    fn needs_a_modifier() {
        let none = Modifiers::NONE;
        let alt = Modifiers { alt: true, ..Modifiers::NONE };
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        assert!(Hotkey::from_egui(Key::P, none).is_none());
        assert!(Hotkey::from_egui(Key::P, shift).is_none());
        assert_eq!(Hotkey::from_egui(Key::F12, alt).map(|h| h.to_string()).as_deref(), Some("Alt+F12"));
        assert_eq!(Hotkey::from_egui(Key::F9, none).map(|h| h.to_string()).as_deref(), Some("F9"));
    }
}
