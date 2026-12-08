//! The engine: the part that keeps running in the background. It has no
//! visible window, only the tray icon. It plays the video behind the desktop
//! icons (one mpv per screen), answers the play/pause shortcut, pauses while
//! a window covers the desktop, and opens the settings window (a separate,
//! short-lived process, see ui.rs) when the tray icon is clicked.

use crate::desktop::{self, screen_names};
use crate::player::{Player, Span};
use crate::settings::{Scale, Settings};
use crate::win::*;
use crate::{autostart, wallpaper};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU32, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, GetStockObject, MonitorFromWindow, BLACK_BRUSH, HBRUSH, MONITORINFO, MONITOR_DEFAULTTONULL,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::core::GUID;
use windows_sys::Win32::System::Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY, POWERBROADCAST_SETTING};
use windows_sys::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Tray icon clicks arrive as this message
const MSG_TRAY: u32 = WM_APP + 1;
/// Every 5 seconds, a safety net: Explorer still there, the video playing,
/// and what covers the screens (in case Windows didn't announce a change)
const TIMER_CHECK: usize = 1;
/// A moment after Windows announced a window change: what covers the screens now
const TIMER_COVER: usize = 3;
/// Rebuild the video windows a moment after the screens changed (they often
/// change several times in a row)
const TIMER_REBUILD: usize = 2;
const HOTKEY_ID: i32 = 1;
const VIDEO_CLASS: &str = "RustWallpaperEngine.Video";

// Tray menu
const ID_OPEN: usize = 1;
const ID_TOGGLE: usize = 2;
const ID_COVER: usize = 3;
const ID_AUTOSTART: usize = 4;
const ID_QUIT: usize = 5;
const ID_SCALE: usize = 10;

/// The "TaskbarCreated" message: Explorer restarted, so the tray icon and the
/// wallpaper windows (which were inside Explorer's desktop) are gone
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// "The screens turned off / on" (from Windows' SDK; windows-sys keeps it in a
/// module this program doesn't otherwise need)
const GUID_CONSOLE_DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

/// The engine's window, for `window_changed` (which Windows calls without one)
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// A covering check is already on its way (TIMER_COVER is set)
static COVER_PENDING: AtomicBool = AtomicBool::new(false);
/// The PC is locked (Win+L, or the lock screen after waking). Kept outside the
/// engine so the news is never lost while the engine is busy.
static LOCKED: AtomicBool = AtomicBool::new(false);
/// Windows turned the screens off (they sleep, the PC doesn't)
static SCREENS_OFF: AtomicBool = AtomicBool::new(false);
/// The hook for windows moving and resizing, kept on the foreground program
/// only (see `follow_foreground`), and that program's process id
static LOCATION_HOOK: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());
static FOLLOWED_PID: AtomicU32 = AtomicU32::new(0);

struct Screen {
    /// The screen, in desktop pixels
    rect: RECT,
    /// Our window behind the desktop icons, that mpv draws in
    window: HWND,
    player: Option<Player>,
    /// A full-screen or maximized window is in front of it, and the video
    /// rests for it (never set while "pause when covered" is off)
    covered: bool,
}

struct Engine {
    hwnd: HWND,
    /// Explorer's window our video windows sit in
    host: HWND,
    screens: Vec<Screen>,
    settings: Settings,
    /// The video the players have open
    playing: String,
    /// Paused with the shortcut or the menu
    user_paused: bool,
    hotkey_ok: bool,
    icon: HICON,
    /// The settings window's process, while it's open
    ui: Option<std::process::Child>,
    /// Windows' window-change notifications (see `watch_windows`)
    hooks: Vec<HWINEVENTHOOK>,
    /// Asked Windows to say when the screens turn off and on
    display_note: HPOWERNOTIFY,
    /// Shut down already (the wallpaper was put back)
    done: bool,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

/// Run `f` on the engine. None if it's busy: a window message arrived while
/// it was in the middle of something (Windows can deliver messages from
/// inside some calls), or it's gone.
fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|e| e.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn run() {
    unsafe {
        // Real pixels on every screen, whatever its scaling
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Only one engine. Starting the .exe again opens the settings instead.
        let _mutex = CreateMutexW(null(), 0, wide("Local\\RustWallpaperEngine").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = engine_window();
            if !other.is_null() {
                AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(other, MSG_SHOW_UI, 0, 0);
            }
            return;
        }
        if !libmpv_loads(true) {
            return;
        }

        // Remember the Windows wallpaper (and keep a copy of it) before anything else
        wallpaper::save();

        let hinst = GetModuleHandleW(null());
        let main_class = wide(MAIN_CLASS);
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(main_proc);
        wc.hInstance = hinst;
        wc.lpszClassName = main_class.as_ptr();
        RegisterClassExW(&wc);

        let video_class = wide(VIDEO_CLASS);
        let mut vc: WNDCLASSEXW = std::mem::zeroed();
        vc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        vc.lpfnWndProc = Some(DefWindowProcW);
        vc.hInstance = hinst;
        vc.hbrBackground = GetStockObject(BLACK_BRUSH) as HBRUSH;
        vc.lpszClassName = video_class.as_ptr();
        RegisterClassExW(&vc);

        // Hidden, but a real top-level window (not a message-only one): only those
        // hear about screen changes and Explorer restarting
        let title = wide(APP_NAME);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW, main_class.as_ptr(), title.as_ptr(), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), hinst, null(),
        );
        if hwnd.is_null() {
            error_box("Couldn't start (no window).");
            return;
        }
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        MAIN_WINDOW.store(hwnd as isize, Ordering::Relaxed);

        let settings = Settings::load();
        let no_video = settings.video.is_empty();
        ENGINE.with(|e| {
            *e.borrow_mut() = Some(Engine {
                hwnd,
                host: null_mut(),
                screens: Vec::new(),
                settings,
                playing: String::new(),
                user_paused: false,
                hotkey_ok: true,
                icon: load_icon(),
                ui: None,
                hooks: Vec::new(),
                display_note: 0,
                done: false,
            })
        });
        with(|e| {
            e.add_tray();
            e.register_hotkey();
            e.rebuild();
            // First time: straight to choosing a video
            if no_video {
                e.open_ui();
            }
        });
        // Locking/unlocking, and the screens turning off/on (Windows says
        // at once whether they're on now)
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let note = RegisterPowerSettingNotification(hwnd as _, &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        with(|e| e.display_note = note);
        SetTimer(hwnd, TIMER_CHECK, 5000, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        with(|e| e.shutdown());
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            MSG_TRAY => {
                match lp as u32 & 0xFFFF {
                    WM_LBUTTONUP => {
                        with(|e| e.open_ui());
                    }
                    WM_RBUTTONUP => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_HOTKEY => {
                with(|e| e.toggle());
                0
            }
            WM_TIMER => {
                if wp == TIMER_REBUILD {
                    KillTimer(hwnd, TIMER_REBUILD);
                    with(|e| e.rebuild());
                } else if wp == TIMER_COVER {
                    KillTimer(hwnd, TIMER_COVER);
                    COVER_PENDING.store(false, Ordering::Relaxed);
                    with(|e| e.update_covered());
                } else if wp == TIMER_CHECK {
                    with(|e| e.tick());
                }
                0
            }
            WM_DISPLAYCHANGE => {
                SetTimer(hwnd, TIMER_REBUILD, 1500, None);
                0
            }
            MSG_RELOAD => with(|e| {
                e.reload();
                e.state()
            })
            .unwrap_or(0),
            MSG_TOGGLE => with(|e| {
                e.toggle();
                e.state()
            })
            .unwrap_or(0),
            MSG_STATE => with(|e| {
                e.check_players();
                e.state()
            })
            .unwrap_or(0),
            MSG_POSITION => with(|e| e.position().map_or(-1, |t| (t * 1000.0) as isize)).unwrap_or(-1),
            MSG_SCREENS => with(|e| e.screens_state()).unwrap_or(0),
            MSG_DURATION => with(|e| e.duration().map_or(-1, |d| (d * 1000.0) as isize)).unwrap_or(-1),
            MSG_SEEK => with(|e| {
                e.seek(wp as f64 / 1000.0, lp != 0);
                STATE_ALIVE
            })
            .unwrap_or(0),
            // Going to sleep: remember where the video is, in case it never wakes.
            // The screens turning off or on: pause or play.
            WM_POWERBROADCAST => {
                if wp == 4 {
                    // PBT_APMSUSPEND
                    with(|e| e.save_position());
                } else if wp == PBT_POWERSETTINGCHANGE as usize && lp != 0 {
                    let note = &*(lp as *const POWERBROADCAST_SETTING);
                    let (g, d) = (&note.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE);
                    if (g.data1, g.data2, g.data3, g.data4) == (d.data1, d.data2, d.data3, d.data4) {
                        // 0 off, 1 on, 2 dimmed (still on)
                        SCREENS_OFF.store(note.Data[0] == 0, Ordering::Relaxed);
                        recheck();
                    }
                }
                1
            }
            // Locked or unlocked: pause or play
            WM_WTSSESSION_CHANGE => {
                if wp == WTS_SESSION_LOCK as usize || wp == WTS_SESSION_UNLOCK as usize {
                    LOCKED.store(wp == WTS_SESSION_LOCK as usize, Ordering::Relaxed);
                    recheck();
                }
                0
            }
            MSG_HOTKEY_OFF => {
                with(|e| UnregisterHotKey(e.hwnd, HOTKEY_ID));
                STATE_ALIVE
            }
            MSG_SHOW_UI => {
                with(|e| e.open_ui());
                0
            }
            MSG_QUIT => {
                DestroyWindow(hwnd);
                0
            }
            // Windows is shutting down or signing out: put the wallpaper back now
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION => {
                if wp != 0 {
                    with(|e| e.shutdown());
                }
                0
            }
            WM_DESTROY => {
                // (while the window still exists: the tray icon is removed by it)
                with(|e| e.shutdown());
                PostQuitMessage(0);
                0
            }
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                with(|e| e.add_tray());
                SetTimer(hwnd, TIMER_REBUILD, 1500, None);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

impl Engine {
    fn paused_for(&self, covered: bool) -> bool {
        self.user_paused
            || LOCKED.load(Ordering::Relaxed)
            || SCREENS_OFF.load(Ordering::Relaxed)
            || covered
    }

    /// Close every video window
    fn clear(&mut self) {
        for s in self.screens.drain(..) {
            // mpv first: it closes its own drawing window inside ours
            drop(s.player);
            unsafe { DestroyWindow(s.window) };
        }
    }

    /// Where the first screen's video is now (seconds)
    /// Where the video is: on a screen that plays if there is one (a resting
    /// screen's video stands still, and the seek bar would keep jumping back
    /// to it), else on the main screen
    fn position(&self) -> Option<f64> {
        let playing = self.screens.iter().filter(|s| !self.paused_for(s.covered));
        playing.chain(&self.screens).find_map(|s| s.player.as_ref()?.position())
    }

    fn duration(&self) -> Option<f64> {
        self.screens.iter().find_map(|s| s.player.as_ref()?.duration())
    }

    fn seek(&mut self, secs: f64, exact: bool) {
        // Kept inside the looped part (mpv only loops when it passes the end)
        let (a, b) = self.settings.loop_range(self.duration().unwrap_or(f64::MAX));
        let t = secs.clamp(a, (b - 0.05).max(a));
        for s in &self.screens {
            if let Some(p) = &s.player {
                p.seek(t, exact);
            }
        }
    }

    /// Where to start: `now` (the screens are being remade while it plays), the
    /// position it had when it last stopped ("continue where it left off"), or
    /// the start of the looped part
    fn span(&self, now: Option<f64>) -> Span {
        let s = &self.settings;
        let saved = (s.resume && s.position > 0.0).then_some(s.position);
        let want = now.or(saved).unwrap_or(s.loop_start);
        let outside = want < s.loop_start || (s.loop_end > 0.0 && want >= s.loop_end - 0.1);
        Span { start: if outside { s.loop_start } else { want }, loop_start: s.loop_start, loop_end: s.loop_end }
    }

    /// Remember where the video is, for "continue where it left off"
    fn save_position(&self) {
        if let (true, Some(t)) = (self.settings.resume, self.position()) {
            Settings::update(|s| s.position = t);
        }
    }

    /// (Re)make the video windows: one per screen, behind the desktop icons
    fn rebuild(&mut self) {
        let had_video = !self.screens.is_empty();
        // Still the same video: it carries on from where it is
        let now = if self.playing == self.settings.video { self.position() } else { None };
        self.clear();
        if self.settings.video.is_empty() {
            if had_video {
                wallpaper::restore();
            }
            return;
        }
        let host = desktop::find_host();
        if host.is_null() {
            return;
        }
        self.host = host;
        let class = wide(VIDEO_CLASS);
        // A screen already covered starts paused (it doesn't play for a moment first)
        let covered = if self.settings.pause_when_covered { covered_screens() } else { Vec::new() };
        let span = self.span(now);
        self.playing = self.settings.video.clone();
        for rect in desktop::monitors() {
            let r = desktop::to_host(host, rect);
            let window = unsafe {
                CreateWindowExW(
                    // (NOPARENTNOTIFY: Explorer isn't asked anything when it's made)
                    WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                    class.as_ptr(),
                    null(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_DISABLED,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    host,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
            if window.is_null() {
                continue;
            }
            let c = covered.iter().any(|&m| same_rect(m, rect));
            let player = Player::new(window, &self.settings.video, self.settings.scale, self.paused_for(c), span);
            self.screens.push(Screen { rect, window, player, covered: c });
        }
        self.sync_hooks();
        self.update_tip();
    }

    /// Every 5 seconds (a safety net: changes to windows are announced by
    /// Windows, see `watch_windows`)
    fn tick(&mut self) {
        // Explorer restarted (or the desktop was rebuilt) without telling us,
        // or a video is chosen but nothing shows yet (Explorer wasn't ready): try again
        if !self.screens.is_empty() && unsafe { IsWindow(self.host) } == 0
            || self.screens.is_empty() && !self.settings.video.is_empty()
        {
            self.rebuild();
            return;
        }
        self.check_players();
        self.update_covered();
    }

    /// What mpv has to say: did the video fail, who decodes it
    fn check_players(&mut self) {
        for s in &mut self.screens {
            if let Some(p) = &mut s.player {
                p.check();
            }
        }
    }

    /// Pause the screens a window covers, play the others
    fn update_covered(&mut self) {
        let changed = self.find_covered();
        self.apply_pause();
        if changed {
            self.update_tip();
        }
    }

    /// Which screens a window covers now; true if that changed
    fn find_covered(&mut self) -> bool {
        let covered = if self.settings.pause_when_covered && !self.screens.is_empty() { covered_screens() } else { Vec::new() };
        let mut changed = false;
        for s in &mut self.screens {
            let c = covered.iter().any(|&r| same_rect(r, s.rect));
            changed |= c != s.covered;
            s.covered = c;
        }
        changed
    }

    /// Watch windows only while it matters: "pause when covered" is on and a
    /// video shows
    fn sync_hooks(&mut self) {
        let want = self.settings.pause_when_covered && !self.screens.is_empty();
        if want && self.hooks.is_empty() {
            self.hooks = watch_windows();
            unsafe { follow_foreground(GetForegroundWindow()) };
        } else if !want && !self.hooks.is_empty() {
            self.unhook();
        }
    }

    fn unhook(&mut self) {
        for h in self.hooks.drain(..) {
            unsafe { UnhookWinEvent(h) };
        }
        let old = LOCATION_HOOK.swap(null_mut(), Ordering::Relaxed);
        if !old.is_null() {
            unsafe { UnhookWinEvent(old) };
        }
        FOLLOWED_PID.store(0, Ordering::Relaxed);
    }

    fn toggle(&mut self) {
        if self.settings.video.is_empty() {
            return;
        }
        self.user_paused = !self.user_paused;
        self.apply_pause();
        self.update_tip();
    }

    fn apply_pause(&mut self) {
        for i in 0..self.screens.len() {
            let paused = self.paused_for(self.screens[i].covered);
            if let Some(p) = &mut self.screens[i].player {
                p.set_pause(paused);
            }
        }
    }

    /// The settings file changed (the settings window or the tray menu)
    fn reload(&mut self) {
        let new = Settings::load();
        let old = std::mem::replace(&mut self.settings, new);
        self.register_hotkey();
        if old.video != self.settings.video {
            // A new video plays (even if the old one was paused)
            self.user_paused = false;
            if self.screens.is_empty() || self.settings.video.is_empty() {
                self.rebuild();
            } else {
                let span = self.span(None);
                self.playing = self.settings.video.clone();
                for s in &mut self.screens {
                    if let Some(p) = &mut s.player {
                        p.failed = false;
                        p.load(&self.settings.video, span);
                    }
                }
            }
        } else if (old.loop_start, old.loop_end) != (self.settings.loop_start, self.settings.loop_end) {
            for s in &self.screens {
                if let Some(p) = &s.player {
                    p.set_loop(self.settings.loop_start, self.settings.loop_end);
                }
            }
            // Outside the new looped part: jump into it
            if let Some(t) = self.position() {
                let (a, b) = self.settings.loop_range(f64::MAX);
                if t < a || t >= b {
                    self.seek(a, true);
                }
            }
        }
        if old.scale != self.settings.scale {
            for s in &self.screens {
                if let Some(p) = &s.player {
                    p.set_scale(self.settings.scale);
                }
            }
        }
        self.sync_hooks();
        self.find_covered();
        self.apply_pause();
        self.update_tip();
    }

    fn register_hotkey(&mut self) {
        unsafe {
            UnregisterHotKey(self.hwnd, HOTKEY_ID);
            self.hotkey_ok = match self.settings.hotkey {
                Some(h) => RegisterHotKey(self.hwnd, HOTKEY_ID, h.mods | MOD_NOREPEAT, h.vk) != 0,
                None => true,
            };
        }
    }

    fn state(&self) -> isize {
        let mut s = STATE_ALIVE;
        if self.user_paused {
            s |= STATE_PAUSED;
        }
        if !self.hotkey_ok {
            s |= STATE_HOTKEY_TAKEN;
        }
        if self.screens.iter().any(|s| s.player.as_ref().is_some_and(|p| p.failed)) {
            s |= STATE_VIDEO_FAILED;
        }
        if !self.screens.is_empty() && self.screens.iter().all(|s| s.covered) {
            s |= STATE_COVERED;
        }
        if self.screens.iter().any(|s| s.player.as_ref().is_some_and(|p| p.hw)) {
            s |= STATE_GPU_DECODING;
        }
        s
    }

    /// See `MSG_SCREENS`: for each monitor (as `desktop::monitors` lists them
    /// now, the settings window lists them the same way), 1 plays, 2 rests, 0
    /// no video window on it
    fn screens_state(&self) -> isize {
        let mut s = 1;
        for (i, m) in desktop::monitors().into_iter().take(30).enumerate() {
            let v = match self.screens.iter().find(|s| same_rect(s.rect, m)) {
                None => 0,
                Some(s) if s.covered => 2,
                Some(_) => 1,
            };
            s |= v << (1 + 2 * i);
        }
        s
    }

    // ── Tray icon ────────────────────────────────────────────────────────────

    fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = self.hwnd;
        d.uID = 1;
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = MSG_TRAY;
        d.hIcon = self.icon;
        let tip = if self.settings.video.is_empty() {
            format!("{APP_NAME}: no video chosen")
        } else {
            let name = std::path::Path::new(&self.settings.video)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let covered = self.screens.iter().filter(|s| s.covered).count();
            if self.user_paused {
                format!("{APP_NAME}\nPaused: {name}")
            } else if covered > 0 && covered < self.screens.len() {
                // Which screen does what (names as in the settings window)
                let names = screen_names(&self.screens.iter().map(|s| s.rect).collect::<Vec<_>>());
                let each: Vec<String> = self
                    .screens
                    .iter()
                    .zip(names)
                    .map(|(s, n)| format!("{n}: {}", if s.covered { "resting" } else { "playing" }))
                    .collect();
                // (the list before the name: the tip is cut at 127 characters)
                format!("{APP_NAME}\n{}\n{name}", each.join(", "))
            } else if covered > 0 {
                format!("{APP_NAME}\nResting while a window covers the desktop: {name}")
            } else {
                format!("{APP_NAME}\nPlaying: {name}")
            }
        };
        let tip: Vec<u16> = tip.encode_utf16().take(d.szTip.len() - 1).collect();
        d.szTip[..tip.len()].copy_from_slice(&tip);
        d
    }

    fn add_tray(&self) {
        let d = self.tray_data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            Shell_NotifyIconW(NIM_ADD, &d);
        }
    }

    fn update_tip(&self) {
        let d = self.tray_data();
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    // ── Settings window ──────────────────────────────────────────────────────

    fn open_ui(&mut self) {
        if let Some(child) = &mut self.ui {
            if matches!(child.try_wait(), Ok(None)) {
                bring_to_front(child.id());
                return;
            }
        }
        let Ok(exe) = std::env::current_exe() else { return };
        if let Ok(child) = std::process::Command::new(exe).arg("--ui").spawn() {
            unsafe { AllowSetForegroundWindow(child.id()) };
            self.ui = Some(child);
        }
    }

    /// Stop everything and put the Windows wallpaper back
    fn shutdown(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        self.save_position();
        let had_video = !self.screens.is_empty();
        self.clear();
        let d = self.tray_data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            UnregisterHotKey(self.hwnd, HOTKEY_ID);
            WTSUnRegisterSessionNotification(self.hwnd);
            if self.display_note != 0 {
                UnregisterPowerSettingNotification(self.display_note);
            }
        }
        self.unhook();
        if let Some(mut child) = self.ui.take() {
            let _ = child.kill();
        }
        if had_video {
            wallpaper::restore();
        }
    }
}

/// The tray menu. Runs outside `with`: the menu waits for a click, and window
/// messages that arrive meanwhile need to reach the engine.
fn show_menu(hwnd: HWND) {
    let Some((settings, paused)) = with(|e| (e.settings.clone(), e.user_paused)) else { return };
    unsafe {
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            let t = wide(text);
            AppendMenuW(menu, flags, id, t.as_ptr());
        };
        add(MF_STRING, ID_OPEN, "Settings…");
        SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
        let mut toggle = if paused { "Play".to_owned() } else { "Pause".to_owned() };
        if let Some(h) = settings.hotkey {
            toggle = format!("{toggle}\t{h}");
        }
        add(if settings.video.is_empty() { MF_STRING | MF_GRAYED } else { MF_STRING }, ID_TOGGLE, &toggle);
        add(MF_SEPARATOR, 0, "");
        for (i, scale) in Scale::ALL.into_iter().enumerate() {
            add(MF_STRING, ID_SCALE + i, scale.name());
        }
        let current = Scale::ALL.iter().position(|&s| s == settings.scale).unwrap_or(0);
        CheckMenuRadioItem(menu, ID_SCALE as u32, (ID_SCALE + 3) as u32, (ID_SCALE + current) as u32, MF_BYCOMMAND);
        add(MF_SEPARATOR, 0, "");
        let check = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        add(check(settings.pause_when_covered), ID_COVER, "Pause when a window covers the desktop");
        add(check(autostart::is_on()), ID_AUTOSTART, "Start with Windows");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, ID_QUIT, "Quit (puts your wallpaper back)");

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // (without this the menu doesn't close when clicking elsewhere)
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, null()) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);

        match cmd {
            ID_OPEN => {
                with(|e| e.open_ui());
            }
            ID_TOGGLE => {
                with(|e| e.toggle());
            }
            ID_COVER => {
                Settings::update(|s| s.pause_when_covered = !s.pause_when_covered);
                with(|e| e.reload());
            }
            ID_AUTOSTART => autostart::set(!autostart::is_on()),
            ID_QUIT => {
                DestroyWindow(hwnd);
            }
            id if (ID_SCALE..ID_SCALE + Scale::ALL.len()).contains(&id) => {
                Settings::update(|s| s.scale = Scale::ALL[id - ID_SCALE]);
                with(|e| e.reload());
            }
            _ => {}
        }
    }
}

/// Ask Windows to tell us when a window comes to the front, is minimized or
/// restored, appears, disappears, or is cloaked. Each is a few narrow ranges:
/// the in-between events (text changes, focus inside a window, ...) are far
/// more frequent and say nothing here. Moving and resizing (maximizing, going
/// full screen) is watched for the foreground program only (`follow_foreground`):
/// system-wide it also fires for every move of the mouse pointer and caret.
/// A background window that maximizes by itself is caught by the 5-second check.
fn watch_windows() -> Vec<HWINEVENTHOOK> {
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];
    ranges
        .iter()
        .filter_map(|&(from, to)| {
            // (OUTOFCONTEXT: delivered through this program's own message loop)
            let h = unsafe { SetWinEventHook(from, to, null_mut(), Some(window_changed), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
            (!h.is_null()).then_some(h)
        })
        .collect()
}

/// Windows says a window changed. Only whole top-level windows count (not
/// the caret, cursor, or controls inside a window). The first of a burst is
/// checked right away, then once more 100 ms later: the window may still be
/// on its way (minimizing, a game leaving full screen after Alt+Tab), and
/// dragging a window sends dozens a second, which that one later check covers.
unsafe extern "system" fn window_changed(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if event == EVENT_SYSTEM_FOREGROUND {
        unsafe { follow_foreground(hwnd) };
    }
    if object != OBJID_WINDOW || child != CHILDID_SELF as i32 || hwnd.is_null() {
        return;
    }
    // (a window that's already gone by now, closed or destroyed, counts too:
    // it may have been the one covering a screen)
    if unsafe { IsWindow(hwnd) != 0 && GetAncestor(hwnd, GA_ROOT) != hwnd } {
        return;
    }
    recheck();
}

/// Move the moving/resizing hook to the program that owns `hwnd` (now in front)
unsafe fn follow_foreground(hwnd: HWND) {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 || pid == FOLLOWED_PID.swap(pid, Ordering::Relaxed) {
        return;
    }
    let range = (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE);
    let new = unsafe { SetWinEventHook(range.0, range.1, null_mut(), Some(window_changed), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
    let old = LOCATION_HOOK.swap(new, Ordering::Relaxed);
    if !old.is_null() {
        unsafe { UnhookWinEvent(old) };
    }
}

/// Check what covers the screens (and pause or play) now, and once more 100 ms
/// later (see `window_changed`)
fn recheck() {
    if !COVER_PENDING.swap(true, Ordering::Relaxed) {
        unsafe { SetTimer(MAIN_WINDOW.load(Ordering::Relaxed) as HWND, TIMER_COVER, 100, None) };
        // (skipped if the engine is busy right now: the later check covers it)
        with(|e| e.update_covered());
    }
}

/// The screens hidden behind a window: one that's maximized there, or covers
/// it entirely (full screen). Every window counts, not only the one in front:
/// with a full-screen browser on each monitor, both screens are hidden.
///
/// Not counted: minimized and hidden windows; "cloaked" ones (Windows 10 keeps
/// closed Store apps and other virtual desktops' windows "visible" but
/// cloaked); click-through overlays (game/driver overlays, WS_EX_TRANSPARENT),
/// fully see-through layered windows and tool windows; the desktop, taskbars
/// and this program's own windows.
fn covered_screens() -> Vec<RECT> {
    struct Found {
        me: u32,
        screens: Vec<RECT>,
    }
    unsafe extern "system" fn each(w: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let f = &mut *(lp as *mut Found);
            if IsWindowVisible(w) == 0 || IsIconic(w) != 0 {
                return 1;
            }
            let ex = GetWindowLongW(w, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW) != 0 {
                return 1;
            }
            // A layered window made fully see-through hides nothing
            if ex & WS_EX_LAYERED != 0 {
                let (mut alpha, mut flags) = (255u8, 0u32);
                if GetLayeredWindowAttributes(w, null_mut(), &mut alpha, &mut flags) != 0 && flags & LWA_ALPHA != 0 && alpha == 0 {
                    return 1;
                }
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut _, 4) == 0 && cloaked != 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(w, &mut pid);
            if pid == f.me {
                return 1;
            }
            let mut class = [0u16; 64];
            let n = GetClassNameW(w, class.as_mut_ptr(), class.len() as i32);
            let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
            if ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str()) {
                return 1;
            }
            let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
            if mon.is_null() {
                return 1;
            }
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut info) == 0 {
                return 1;
            }
            // The window's visible edges: its rectangle also counts an invisible
            // ~7 px resize border, so a window a little short of the screen's
            // edges would look like it covers it
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            let size = std::mem::size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut r as *mut RECT as *mut _, size) != 0 {
                GetWindowRect(w, &mut r);
            }
            let m = info.rcMonitor;
            let full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
            if (full || IsZoomed(w) != 0) && !f.screens.iter().any(|&s| same_rect(s, m)) {
                f.screens.push(m);
            }
        }
        1
    }
    let mut f = Found { me: unsafe { GetCurrentProcessId() }, screens: Vec::new() };
    unsafe { EnumWindows(Some(each), &mut f as *mut Found as LPARAM) };
    f.screens
}

fn same_rect(a: RECT, b: RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

/// The app's icon (from the .exe), tray-sized
fn load_icon() -> HICON {
    unsafe {
        let icon = LoadImageW(
            GetModuleHandleW(null()),
            1 as _, // the icon's resource id (see build.rs)
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        if icon.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { icon as HICON }
    }
}

/// Bring a process's window to the front (the settings window, already open)
fn bring_to_front(pid: u32) {
    struct Find {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(w: HWND, lp: LPARAM) -> BOOL {
        unsafe {
            let f = &mut *(lp as *mut Find);
            let mut p = 0u32;
            GetWindowThreadProcessId(w, &mut p);
            if p == f.pid && IsWindowVisible(w) != 0 {
                f.found = w;
                return 0;
            }
        }
        1
    }
    let mut f = Find { pid, found: null_mut() };
    unsafe {
        EnumWindows(Some(each), &mut f as *mut Find as LPARAM);
        if !f.found.is_null() {
            if IsIconic(f.found) != 0 {
                ShowWindow(f.found, SW_RESTORE);
            }
            SetForegroundWindow(f.found);
        }
    }
}
