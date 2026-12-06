//! The settings window: choose the video, how it fills the screen, the
//! play/pause shortcut and a couple of switches.
//!
//! It runs as its own process (the same .exe with `--ui`), started by the
//! engine when the tray icon is clicked, and ends when it's closed. So its
//! window, fonts and graphics take no memory while you aren't using them.
//! It changes settings.txt and tells the engine to reload it (see win.rs).

use crate::hotkey::Hotkey;
use crate::settings::{Scale, Settings};
use crate::thumb::Thumb;
use crate::win::*;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontData, FontFamily, FontId, Rect, Sense, Shape,
    Stroke, StrokeKind, TextureHandle, TextureOptions,
};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WIDTH: f32 = 860.0;
const PAD: f32 = 24.0;
/// The left column (the video); the right one (settings) takes the rest
const LEFT_W: f32 = 440.0;
const GAP: f32 = 40.0;

const BG: Color32 = Color32::from_rgb(24, 24, 27);
const CARD: Color32 = Color32::from_rgb(36, 36, 41);
const CARD_HOVER: Color32 = Color32::from_rgb(47, 47, 53);
const SCREEN: Color32 = Color32::from_rgb(12, 12, 14);
const BORDER: Color32 = Color32::from_rgb(58, 58, 65);
const TEXT: Color32 = Color32::from_rgb(242, 242, 246);
const DIM: Color32 = Color32::from_rgb(168, 168, 178);
const FAINT: Color32 = Color32::from_rgb(118, 118, 128);
const GREEN: Color32 = Color32::from_rgb(70, 214, 130);
const AMBER: Color32 = Color32::from_rgb(245, 180, 70);
const RED: Color32 = Color32::from_rgb(240, 96, 96);

pub fn run() {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([WIDTH, 560.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_drag_and_drop(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let _ = eframe::run_native("rust-wallpaper", options, Box::new(|cc| Ok(Box::new(SettingsApp::new(cc)))));
}

#[derive(Clone, Copy)]
enum Weight {
    Regular,
    Medium,
    SemiBold,
}

fn font(size: f32, w: Weight) -> FontId {
    FontId::new(
        size,
        match w {
            Weight::Regular => FontFamily::Proportional,
            Weight::Medium => FontFamily::Name("medium".into()),
            Weight::SemiBold => FontFamily::Name("semibold".into()),
        },
    )
}

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("poppins", &include_bytes!("../assets/fonts/Poppins-Regular.ttf")[..]),
        ("poppins-medium", &include_bytes!("../assets/fonts/Poppins-Medium.ttf")[..]),
        ("poppins-semibold", &include_bytes!("../assets/fonts/Poppins-SemiBold.ttf")[..]),
    ] {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    // egui's own fonts stay behind Poppins, for symbols Poppins doesn't have
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: &str| std::iter::once(first.to_owned()).chain(fallback.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, family("poppins"));
    fonts.families.insert(FontFamily::Name("medium".into()), family("poppins-medium"));
    fonts.families.insert(FontFamily::Name("semibold".into()), family("poppins-semibold"));
    ctx.set_fonts(fonts);
}

struct SettingsApp {
    s: Settings,
    /// The engine's `STATE_*` bits (0: not running)
    state: isize,
    /// Each screen, left to right: its name and whether a window covers it
    /// (only filled with more than one screen)
    screens: Vec<(String, bool)>,
    autostart: bool,
    last_poll: Instant,
    /// Waiting for the new shortcut to be pressed
    recording: bool,
    accent: Color32,
    thumb: Option<(TextureHandle, [u32; 2], f64)>,
    /// The video the preview is for (or is being made for)
    thumb_for: String,
    /// Asks the preview helper (one background thread, `thumb_helper`) for a
    /// picture: (request number, video, where)
    thumb_tx: Sender<ThumbAsk>,
    thumb_rx: Receiver<ThumbDone>,
    /// The last request sent, and the one whose picture is shown
    thumb_asked: u64,
    thumb_got: u64,
    /// The main screen's size, for the Center preview
    screen: [f32; 2],
    /// Window height the layout needed last time
    height: f32,
    /// Where the engine said the video was, and when it said so
    pos: Option<(f64, Instant)>,
    /// The video's length (seconds, 0: unknown)
    duration: f64,
    /// Something on the seek bar is being dragged
    drag: Option<Drag>,
    /// When the last seek was sent while dragging (they're spaced out)
    last_seek: Instant,
}

/// What's being dragged on the seek bar, and where it is (seconds)
#[derive(Clone, Copy)]
enum Drag {
    Head(f64),
    LoopStart(f64),
    LoopEnd(f64),
}

impl SettingsApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        load_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let accent = accent_color()
            .map(|(r, g, b)| Color32::from_rgb(r, g, b))
            .filter(|c| {
                // Too dark to read on (some accent colours are nearly black)
                let [r, g, b, _] = c.to_array();
                (r as u32 * 3 + g as u32 * 6 + b as u32) / 10 > 60
            })
            .unwrap_or(Color32::from_rgb(124, 92, 255));
        let screen = unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
            [GetSystemMetrics(SM_CXSCREEN).max(1) as f32, GetSystemMetrics(SM_CYSCREEN).max(1) as f32]
        };
        let (thumb_tx, thumb_rx) = thumb_helper(cc.egui_ctx.clone());
        let mut app = SettingsApp {
            s: Settings::load(),
            state: ask_engine(MSG_STATE, 0),
            screens: read_screens().unwrap_or_default(),
            autostart: crate::autostart::is_on(),
            last_poll: Instant::now(),
            recording: false,
            accent,
            thumb: None,
            thumb_for: String::new(),
            thumb_tx,
            thumb_rx,
            thumb_asked: 0,
            thumb_got: 0,
            screen,
            height: 560.0,
            pos: None,
            duration: 0.0,
            drag: None,
            last_seek: Instant::now(),
        };
        app.read_position();
        // The preview shows what's on the desktop now
        let at = app.pos.map(|(p, _)| p);
        app.refresh_thumb(at, false);
        app
    }

    fn read_position(&mut self) {
        let p = ask_engine(MSG_POSITION, 0);
        self.pos = (p >= 0).then(|| (p as f64 / 1000.0, Instant::now()));
        let d = ask_engine(MSG_DURATION, 0);
        if d > 0 {
            self.duration = d as f64 / 1000.0;
        }
    }

    fn playing(&self) -> bool {
        self.state & STATE_ALIVE != 0 && self.state & (STATE_PAUSED | STATE_COVERED | STATE_VIDEO_FAILED) == 0 && !self.s.video.is_empty()
    }

    /// Where the video is now: the engine's last answer, moved on by the time
    /// since (it's asked once a second; the bar moves smoothly in between)
    fn position_now(&self) -> Option<f64> {
        let (p, at) = self.pos?;
        if !self.playing() || self.duration <= 0.0 {
            return Some(p);
        }
        let (a, b) = self.s.loop_range(self.duration);
        let mut t = p + at.elapsed().as_secs_f64();
        if t >= b && b > a {
            t = a + (t - b) % (b - a);
        }
        Some(t.min(self.duration))
    }

    /// Change a setting: saved, and the engine told
    fn apply(&mut self, change: impl FnOnce(&mut Settings)) {
        self.s = Settings::update(change);
        self.state = ask_engine(MSG_RELOAD, 0);
    }

    fn set_video(&mut self, path: String) {
        // A new video plays from its start, all of it
        self.apply(|s| {
            s.video = path;
            s.loop_start = 0.0;
            s.loop_end = 0.0;
            s.position = 0.0;
        });
        self.pos = None;
        self.duration = 0.0;
        self.refresh_thumb(None, false);
    }

    /// Make the preview: for a new video (unless `again`: then for the same one,
    /// at `at` seconds, after a seek). The old picture stays until the new one is ready.
    fn refresh_thumb(&mut self, at: Option<f64>, again: bool) {
        if self.thumb_for == self.s.video && !again {
            return;
        }
        if self.thumb_for != self.s.video {
            self.thumb = None;
        }
        self.thumb_for = self.s.video.clone();
        if self.s.video.is_empty() {
            // (nothing to wait for: a picture still on its way is dropped)
            self.thumb_got = self.thumb_asked;
            return;
        }
        self.thumb_asked += 1;
        let _ = self.thumb_tx.send((self.thumb_asked, self.s.video.clone(), at));
    }

    fn choose_video(&mut self) {
        if let Some(path) = open_dialog(&self.s.video) {
            self.set_video(path);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, video, t)) = self.thumb_rx.try_recv() {
            // (an older request's picture, finished after a newer one was asked for)
            if id < self.thumb_asked {
                continue;
            }
            self.thumb_got = id;
            if video == self.s.video {
                if let Some(t) = t {
                    if self.duration <= 0.0 {
                        self.duration = t.duration;
                    }
                    let img = egui::ColorImage::from_rgba_unmultiplied(t.size, &t.rgba);
                    self.thumb = Some((ctx.load_texture("thumb", img, TextureOptions::LINEAR), t.video_size, t.duration));
                }
            }
        }
        // Once a second: what the engine is doing, and settings changed from the tray
        if self.last_poll.elapsed() >= Duration::from_millis(900) {
            self.last_poll = Instant::now();
            self.state = ask_engine(MSG_STATE, 0);
            if let Some(list) = read_screens() {
                self.screens = list;
            }
            self.autostart = crate::autostart::is_on();
            if self.drag.is_none() {
                self.read_position();
            }
            if !self.recording && self.drag.is_none() {
                self.s = Settings::load();
                self.refresh_thumb(None, false);
            }
        }
        // Smooth seek bar while it plays; otherwise just the once-a-second check
        let next = if self.playing() { 100 } else { 1000 };
        ctx.request_repaint_after(Duration::from_millis(next));
    }

    fn record_hotkey(&mut self, ctx: &egui::Context) {
        if !self.recording {
            return;
        }
        let (events, focused) = ctx.input(|i| (i.events.clone(), i.focused));
        if !focused {
            self.stop_recording(None);
            return;
        }
        for e in events {
            if let egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } = e {
                if key == egui::Key::Escape {
                    self.stop_recording(None);
                } else if let Some(h) = Hotkey::from_egui(key, modifiers) {
                    self.stop_recording(Some(h));
                }
                return;
            }
        }
    }

    fn stop_recording(&mut self, new: Option<Hotkey>) {
        self.recording = false;
        match new {
            Some(h) => self.apply(|s| s.hotkey = Some(h)),
            // (the engine takes the old shortcut back)
            None => self.state = ask_engine(MSG_RELOAD, 0),
        }
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.record_hotkey(&ctx);

        // A video dropped on the window
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()));
        if let Some(p) = dropped {
            self.set_video(p.to_string_lossy().into_owned());
        }
        let hovering_file = ctx.input(|i| !i.raw.hovered_files.is_empty());

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, BG);
        let left = full.left() + PAD;
        let w = WIDTH - PAD * 2.0;
        let mut y = full.top() + PAD;
        let accent = self.accent;

        // ── Header ──
        ui.painter().text(pos2(left, y), Align2::LEFT_TOP, APP_NAME, font(22.0, Weight::SemiBold), TEXT);
        let (status, dot) = self.status();
        let g = ui.painter().layout_no_wrap(status, font(12.0, Weight::Medium), DIM);
        let pill = Rect::from_min_size(pos2(left + w - g.size().x - 30.0, y + 3.0), vec2(g.size().x + 30.0, 26.0));
        ui.painter().rect_filled(pill, 13.0, CARD);
        ui.painter().circle_filled(pos2(pill.left() + 14.0, pill.center().y), 4.0, dot);
        ui.painter().galley(pos2(pill.left() + 23.0, pill.center().y - g.size().y / 2.0), g, DIM);
        y += 48.0;

        // ── Preview: how the video fills the main screen ──
        let top = y;
        let w = LEFT_W;
        let card = Rect::from_min_size(pos2(left, y), vec2(w, (w * self.screen[1] / self.screen[0]).clamp(w * 0.4, w * 0.75)));
        let r = ui.interact(card, ui.scope_id().with("card"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().rect_filled(card, 12.0, SCREEN);
        if let Some((tex, vsize, _)) = &self.thumb {
            let tsize = tex.resolution_vec2();
            let v = if vsize[0] > 0 && vsize[1] > 0 { vec2(vsize[0] as f32, vsize[1] as f32) } else { tsize };
            let (rect, uv) = place(card, v, self.s.scale, self.screen);
            let radius = if rect == card { 12 } else { 3 };
            egui::Image::new((tex.id(), rect.size())).uv(uv).corner_radius(CornerRadius::same(radius)).paint_at(ui, rect);
        } else {
            let msg = if self.s.video.is_empty() {
                "Choose a video, or drop one here"
            } else if self.thumb_got < self.thumb_asked {
                "Loading preview…"
            } else {
                "No preview for this video"
            };
            ui.painter().text(card.center(), Align2::CENTER_CENTER, msg, font(14.0, Weight::Medium), FAINT);
        }
        let edge = if hovering_file { Stroke::new(2.0, accent) } else if r.hovered() { Stroke::new(1.0, BORDER.gamma_multiply(1.6)) } else { Stroke::new(1.0, BORDER) };
        ui.painter().rect_stroke(card, 12.0, edge, StrokeKind::Inside);
        if r.clicked() {
            self.choose_video();
        }
        y = card.bottom() + 10.0;

        // ── Name and details ──
        if !self.s.video.is_empty() {
            let path = std::path::Path::new(&self.s.video);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut parts = Vec::new();
            if let Some((_, [vw, vh], _)) = &self.thumb {
                if *vw > 0 {
                    parts.push(format!("{vw} × {vh}"));
                }
            }
            // Who decodes it: the graphics card (light) or, if it can't, the processor
            if self.playing() {
                parts.push(if self.state & STATE_GPU_DECODING != 0 { "GPU decoding".into() } else { "CPU decoding".into() });
            }
            let details = parts.join(" · ");
            let dg = ui.painter().layout_no_wrap(details, font(12.0, Weight::Regular), FAINT);
            let name_w = w - dg.size().x - 12.0;
            let ng = one_line(ui, name, font(14.0, Weight::Medium), TEXT, name_w);
            ui.painter().galley(pos2(left, y), ng, TEXT);
            ui.painter().galley(pos2(left + w - dg.size().x, y + 2.0), dg, FAINT);
            y += 24.0;
            // Some screens play, others rest: which is which
            if self.screens_differ() {
                let mut x = left;
                for (n, c) in &self.screens {
                    let (t, dot) = if *c { ("Resting", self.accent) } else { ("Playing", GREEN) };
                    ui.painter().circle_filled(pos2(x + 4.0, y + 8.5), 3.5, dot);
                    let g = ui.painter().layout_no_wrap(format!("{n}: {t}"), font(12.0, Weight::Regular), DIM);
                    let gw = g.size().x;
                    ui.painter().galley(pos2(x + 13.0, y), g, DIM);
                    x += 13.0 + gw + 22.0;
                }
                y += 22.0;
            }
            if self.state & STATE_VIDEO_FAILED != 0 {
                ui.painter().text(pos2(left, y), Align2::LEFT_TOP, "This video couldn't be played.", font(12.0, Weight::Regular), RED);
                y += 20.0;
            }
            if self.duration > 0.0 && self.state & STATE_ALIVE != 0 {
                y = self.seek_bar(ui, &ctx, left, y + 2.0, w);
            }
        }
        y += 6.0;

        // ── Buttons ──
        let bw = ((w - 10.0) * 0.58).round();
        let choose = Rect::from_min_size(pos2(left, y), vec2(bw, 40.0));
        if button(ui, choose, "choose", "Choose video…", Icon::None, true, accent) {
            self.choose_video();
        }
        let second = Rect::from_min_max(pos2(choose.right() + 10.0, y), pos2(left + w, y + 40.0));
        if self.state == 0 {
            if button(ui, second, "start", "Start", Icon::Play, false, accent) {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
                self.last_poll = Instant::now() - Duration::from_millis(500);
            }
        } else {
            let paused = self.state & STATE_PAUSED != 0;
            let (label, icon) = if paused { ("Play", Icon::Play) } else { ("Pause", Icon::Pause) };
            if button(ui, second, "toggle", label, icon, false, accent) && !self.s.video.is_empty() {
                self.state = ask_engine(MSG_TOGGLE, 0);
            }
        }
        let left_end = y + 40.0;

        // ── Right column: settings ──
        let left = full.left() + PAD + LEFT_W + GAP;
        let w = WIDTH - PAD * 2.0 - LEFT_W - GAP;
        let mut y = top + 2.0;

        // ── Scaling ──
        label(ui, pos2(left, y), "Scaling");
        y += 26.0;
        let seg = Rect::from_min_size(pos2(left, y), vec2(w, 38.0));
        ui.painter().rect_filled(seg, 10.0, CARD);
        let n = Scale::ALL.len() as f32;
        let sw = (w - 8.0) / n;
        let cur = Scale::ALL.iter().position(|&m| m == self.s.scale).unwrap_or(0) as f32;
        let x = ctx.animate_value_with_time(ui.scope_id().with("seg"), cur, 0.12);
        let knob = Rect::from_min_size(pos2(seg.left() + 4.0 + x * sw, seg.top() + 4.0), vec2(sw, 30.0));
        ui.painter().rect_filled(knob, 7.0, accent);
        for (i, mode) in Scale::ALL.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(seg.left() + 4.0 + i as f32 * sw, seg.top() + 4.0), vec2(sw, 30.0));
            let resp = ui.interact(r, ui.scope_id().with(("scale", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = mode == self.s.scale;
            if resp.hovered() && !on {
                ui.painter().rect_filled(r, 7.0, CARD_HOVER);
            }
            let c = if on { Color32::WHITE } else { DIM };
            ui.painter().text(r.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, mode.name(), font(13.0, Weight::Medium), c);
            if resp.clicked() && !on {
                self.apply(|s| s.scale = mode);
            }
        }
        y += 38.0 + 8.0;
        let hint = ui.painter().layout(self.s.scale.hint().to_owned(), font(12.0, Weight::Regular), FAINT, w);
        let hh = hint.size().y;
        ui.painter().galley(pos2(left, y), hint, FAINT);
        y += hh + 22.0;

        // ── Shortcut ──
        label(ui, pos2(left, y), "Play/pause shortcut");
        y += 26.0;
        let cap = Rect::from_min_size(pos2(left, y), vec2(w * 0.62, 38.0));
        let resp = ui.interact(cap, ui.scope_id().with("hotkey"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().rect_filled(cap, 10.0, if resp.hovered() || self.recording { CARD_HOVER } else { CARD });
        let stroke = if self.recording { Stroke::new(1.5, accent) } else { Stroke::new(1.0, BORDER) };
        ui.painter().rect_stroke(cap, 10.0, stroke, StrokeKind::Inside);
        if self.recording {
            ui.painter().text(cap.left_center() + vec2(14.0, 1.0), Align2::LEFT_CENTER, "Press the keys…", font(13.0, Weight::Medium), accent);
        } else if let Some(h) = self.s.hotkey {
            keycaps(ui, cap.left_center() + vec2(10.0, 0.0), &h.to_string());
        } else {
            ui.painter().text(cap.left_center() + vec2(14.0, 1.0), Align2::LEFT_CENTER, "None (click to set)", font(13.0, Weight::Regular), FAINT);
        }
        if resp.clicked() {
            if self.recording {
                self.stop_recording(None);
            } else {
                self.recording = true;
                // So pressing the current shortcut reaches this window, not the engine
                ask_engine(MSG_HOTKEY_OFF, 0);
            }
        }
        let side = pos2(cap.right() + 14.0, cap.center().y);
        let side_text = if self.recording { "Esc to cancel" } else if self.s.hotkey.is_some() { "Remove" } else { "" };
        if !side_text.is_empty() {
            let g = ui.painter().layout_no_wrap(side_text.to_owned(), font(12.0, Weight::Medium), FAINT);
            let rr = Rect::from_min_size(pos2(side.x, side.y - g.size().y / 2.0), g.size());
            let resp = ui.interact(rr.expand(4.0), ui.scope_id().with("side"), Sense::click());
            let c = if resp.hovered() && !self.recording { TEXT } else { FAINT };
            if !self.recording {
                resp.clone().on_hover_cursor(CursorIcon::PointingHand);
            }
            ui.painter().galley(rr.min, g, c);
            if resp.clicked() && !self.recording {
                self.apply(|s| s.hotkey = None);
            }
        }
        y += 38.0;
        if self.state & STATE_HOTKEY_TAKEN != 0 && !self.recording && self.s.hotkey.is_some() {
            y += 6.0;
            let g = ui.painter().layout(
                "Another program is already using this shortcut. Click it to choose a different one.".to_owned(),
                font(12.0, Weight::Regular),
                RED,
                w,
            );
            let h = g.size().y;
            ui.painter().galley(pos2(left, y), g, RED);
            y += h;
        }
        y += 20.0;

        // ── Switches ──
        let cover = self.s.pause_when_covered;
        let (clicked, h) = switch_row(ui, pos2(left, y), w, "cover", "Pause behind full-screen apps", "Saves power while a game or a maximized window is in front.", cover, accent);
        if clicked {
            self.apply(|s| s.pause_when_covered = !cover);
        }
        y += h + 14.0;
        let resume = self.s.resume;
        let (clicked, h) = switch_row(ui, pos2(left, y), w, "resume", "Continue where it left off", "After a restart the video picks up from the same spot.", resume, accent);
        if clicked {
            self.apply(|s| s.resume = !resume);
        }
        y += h + 14.0;
        let auto = self.autostart;
        let (clicked, h) = switch_row(ui, pos2(left, y), w, "auto", "Start with Windows", "Your video wallpaper comes back after a restart.", auto, accent);
        if clicked {
            crate::autostart::set(!auto);
            self.autostart = crate::autostart::is_on();
        }
        y += h;
        let right_end = y;

        // ── Footer, across both columns ──
        let left = full.left() + PAD;
        let w = WIDTH - PAD * 2.0;
        let mut y = left_end.max(right_end) + 24.0;
        // (the line between the two columns)
        ui.painter().vline(left + LEFT_W + GAP / 2.0, top..=left_end.max(right_end), Stroke::new(1.0, Color32::from_rgb(40, 40, 46)));
        ui.painter().hline(left..=left + w, y, Stroke::new(1.0, Color32::from_rgb(44, 44, 50)));
        y += 14.0;
        let note = ui.painter().layout("Closing this window keeps the video playing.".to_owned(), font(11.5, Weight::Regular), FAINT, LEFT_W);
        let nh = note.size().y;
        ui.painter().galley(pos2(left, y + (34.0 - nh) / 2.0), note, FAINT);
        let quit = Rect::from_min_max(pos2(left + w - 230.0, y - 2.0), pos2(left + w, y + 36.0));
        if self.state != 0 && quit_button(ui, quit, "quit", "Quit & restore wallpaper") {
            ask_engine(MSG_QUIT, 0);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        y += 34.0 + PAD;

        // The window is as tall as what's in it
        let needed = (y - full.top()).ceil();
        if (needed - self.height).abs() > 0.5 {
            self.height = needed;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(WIDTH, needed)));
        }
    }
}

impl SettingsApp {
    /// The seek bar under the preview, with the two loop handles on it.
    /// Returns the y under it.
    ///
    /// - Click or drag the bar: the wallpaper moves to that moment.
    /// - Drag one of the two handles (small upright capsules): only the part
    ///   between them loops.
    fn seek_bar(&mut self, ui: &egui::Ui, ctx: &egui::Context, left: f32, y: f32, w: f32) -> f32 {
        let dur = self.duration;
        let accent = self.accent;
        let (a, b) = self.s.loop_range(dur);
        // While a marker is dragged it shows where it's going
        let (a, b) = match self.drag {
            Some(Drag::LoopStart(t)) => (t, b),
            Some(Drag::LoopEnd(t)) => (a, t),
            _ => (a, b),
        };
        let head = match self.drag {
            Some(Drag::Head(t)) => t,
            _ => self.position_now().unwrap_or(a),
        };
        let x_of = |t: f64| left + (t / dur).clamp(0.0, 1.0) as f32 * w;
        let t_of = |x: f32| ((x - left) / w).clamp(0.0, 1.0) as f64 * dur;

        let area = Rect::from_min_size(pos2(left - 8.0, y), vec2(w + 16.0, 26.0));
        let line_y = y + 12.0;
        let resp = ui.interact(area, ui.scope_id().with("seek"), Sense::click_and_drag());
        let pointer = resp.interact_pointer_pos().or(resp.hover_pos());
        // The handle under the pointer, if any: (start handle?). A handle wins
        // when the pointer is close to it and closer to it than to the playhead
        // (so the playhead can still be grabbed where the two meet).
        let handle_at = |p: egui::Pos2| -> Option<bool> {
            let (da, db, dh) = ((p.x - x_of(a)).abs(), (p.x - x_of(b)).abs(), (p.x - x_of(head)).abs());
            let (start, d) = if da <= db { (true, da) } else { (false, db) };
            (d < 7.0 && d < dh).then_some(start)
        };
        if let Some(p) = resp.hover_pos() {
            let over_handle = self.drag.is_none() && handle_at(p).is_some() || matches!(self.drag, Some(Drag::LoopStart(_) | Drag::LoopEnd(_)));
            ctx.set_cursor_icon(if over_handle { CursorIcon::ResizeHorizontal } else { CursorIcon::PointingHand });
        }

        // Start dragging
        if resp.drag_started() {
            if let Some(p) = pointer {
                self.drag = Some(match handle_at(p) {
                    Some(true) => Drag::LoopStart(a),
                    Some(false) => Drag::LoopEnd(b),
                    None => Drag::Head(t_of(p.x).clamp(a, b)),
                });
            }
        }
        // Dragging
        if let (Some(d), Some(p)) = (self.drag, pointer) {
            let t = t_of(p.x);
            let min_len = (dur * 0.02).clamp(0.5, 2.0);
            self.drag = Some(match d {
                Drag::Head(_) => {
                    let t = t.clamp(a, b);
                    if self.last_seek.elapsed() >= Duration::from_millis(80) {
                        self.last_seek = Instant::now();
                        ask_engine(MSG_SEEK, (t * 1000.0) as usize);
                    }
                    Drag::Head(t)
                }
                Drag::LoopStart(_) => Drag::LoopStart(t.clamp(0.0, (b - min_len).max(0.0))),
                Drag::LoopEnd(_) => Drag::LoopEnd(t.clamp((a + min_len).min(dur), dur)),
            });
        }
        // Let go
        if resp.drag_stopped() {
            match self.drag.take() {
                Some(Drag::Head(t)) => self.seek_to(t),
                // Right at the start / end means none (the whole video)
                Some(Drag::LoopStart(t)) => self.apply(|s| s.loop_start = if t < 0.1 { 0.0 } else { t }),
                Some(Drag::LoopEnd(t)) => self.apply(|s| s.loop_end = if t > dur - 0.1 { 0.0 } else { t }),
                None => {}
            }
            self.read_position();
        } else if resp.clicked() {
            if let Some(p) = pointer.filter(|p| handle_at(*p).is_none()) {
                self.seek_to(t_of(p.x).clamp(a, b));
            }
        }

        // ── Drawing ──
        let p = ui.painter();
        let (xa, xb, xh) = (x_of(a), x_of(b), x_of(head));
        let track = |x0: f32, x1: f32, c: Color32| {
            p.rect_filled(Rect::from_min_max(pos2(x0, line_y - 2.0), pos2(x1.max(x0), line_y + 2.0)), 2.0, c);
        };
        track(left, left + w, Color32::from_rgb(46, 46, 52));
        track(xa, xb, Color32::from_rgb(78, 78, 88));
        track(xa, xh.clamp(xa, xb), accent);
        // The loop handles: small upright capsules on the line (dimmer while the
        // whole video loops, white while grabbed or under the pointer)
        let looped = self.s.loop_start > 0.0 || self.s.loop_end > 0.0 || matches!(self.drag, Some(Drag::LoopStart(_) | Drag::LoopEnd(_)));
        let hovered_handle = if self.drag.is_none() && resp.hovered() { resp.hover_pos().and_then(handle_at) } else { None };
        for (x, start) in [(xa, true), (xb, false)] {
            let hot = hovered_handle == Some(start)
                || matches!((self.drag, start), (Some(Drag::LoopStart(_)), true) | (Some(Drag::LoopEnd(_)), false));
            let c = if hot { Color32::WHITE } else if looped { Color32::from_rgb(215, 215, 222) } else { Color32::from_rgb(140, 140, 150) };
            let cap = Rect::from_min_max(pos2(x - 3.0, line_y - 10.0), pos2(x + 3.0, line_y + 10.0));
            p.rect_filled(cap, 3.0, c);
            p.rect_stroke(cap, 3.0, Stroke::new(1.0, Color32::from_black_alpha(90)), StrokeKind::Outside);
        }
        // The playhead
        let grabbed = matches!(self.drag, Some(Drag::Head(_)));
        let r = if grabbed || hovered_handle.is_none() && resp.hovered() { 7.0 } else { 6.0 };
        p.circle_filled(pos2(xh, line_y), r, Color32::WHITE);
        p.circle_stroke(pos2(xh, line_y), r, Stroke::new(1.0, Color32::from_black_alpha(80)));

        // ── Times under it ──
        let ty = y + 30.0;
        let small = font(11.5, Weight::Medium);
        p.text(pos2(left, ty), Align2::LEFT_TOP, fmt_time(head), small.clone(), DIM);
        p.text(pos2(left + w, ty), Align2::RIGHT_TOP, fmt_time(dur), small.clone(), FAINT);
        let middle = match self.drag {
            Some(Drag::LoopStart(t)) => format!("Loop from {}", fmt_time(t)),
            Some(Drag::LoopEnd(t)) => format!("Loop until {}", fmt_time(t)),
            _ if looped => format!("Looping {} – {}", fmt_time(a), fmt_time(b)),
            _ => "Drag the handles to loop just a part".to_owned(),
        };
        let mg = p.layout_no_wrap(middle, font(11.5, Weight::Regular), FAINT);
        let reset_w = if looped && self.drag.is_none() { 52.0 } else { 0.0 };
        let mx = left + (w - mg.size().x - reset_w) / 2.0;
        let mw = mg.size().x;
        p.galley(pos2(mx, ty), mg, FAINT);
        if reset_w > 0.0 {
            let rr = Rect::from_min_size(pos2(mx + mw + 10.0, ty - 2.0), vec2(42.0, 18.0));
            let rresp = ui.interact(rr, ui.scope_id().with("loop-reset"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let c = if rresp.hovered() { TEXT } else { accent };
            ui.painter().text(pos2(rr.left(), ty), Align2::LEFT_TOP, "Reset", font(11.5, Weight::SemiBold), c);
            if rresp.clicked() {
                self.apply(|s| {
                    s.loop_start = 0.0;
                    s.loop_end = 0.0;
                });
            }
        }
        ty + 24.0
    }

    /// Move the wallpaper to `t` seconds, and the preview with it
    fn seek_to(&mut self, t: f64) {
        // (1: exactly there, not the nearest keyframe)
        ask_engine_with(MSG_SEEK, (t * 1000.0) as usize, 1);
        self.pos = Some((t, Instant::now()));
        self.refresh_thumb(Some(t), true);
    }

    /// Some screens play and others rest (then each is listed under the
    /// video's name)
    fn screens_differ(&self) -> bool {
        self.state & STATE_ALIVE != 0
            && self.state & (STATE_PAUSED | STATE_VIDEO_FAILED) == 0
            && self.screens.iter().any(|s| s.1) && self.screens.iter().any(|s| !s.1)
    }

    /// The header's status pill
    fn status(&self) -> (String, Color32) {
        let (text, color) = if self.state == 0 {
            ("Not running", RED)
        } else if self.s.video.is_empty() {
            ("No video", FAINT)
        } else if self.state & STATE_VIDEO_FAILED != 0 {
            ("Can't play", RED)
        } else if self.state & STATE_PAUSED != 0 {
            ("Paused", AMBER)
        } else if self.screens_differ() {
            let n = self.screens.iter().filter(|s| !s.1).count();
            return (format!("Playing on {n} of {}", self.screens.len()), GREEN);
        } else if self.state & STATE_COVERED != 0 {
            ("Resting", self.accent)
        } else {
            ("Playing", GREEN)
        };
        (text.to_owned(), color)
    }
}

/// A preview request: (request number, video, where; None = the wallpaper's spot)
type ThumbAsk = (u64, String, Option<f64>);
/// Its answer: (request number, video, picture)
type ThumbDone = (u64, String, Option<Thumb>);

/// The preview helper: one background thread making preview pictures, one at a
/// time. When several requests are waiting (dragging the seek bar again and
/// again) only the newest is made, so a pile of mpv copies never runs at once.
fn thumb_helper(ctx: egui::Context) -> (Sender<ThumbAsk>, Receiver<ThumbDone>) {
    let (ask_tx, ask_rx) = channel::<ThumbAsk>();
    let (done_tx, done_rx) = channel();
    std::thread::spawn(move || {
        while let Ok(mut job) = ask_rx.recv() {
            while let Ok(newer) = ask_rx.try_recv() {
                job = newer;
            }
            let (id, video, at) = job;
            let t = crate::thumb::make(&video, at);
            if done_tx.send((id, video, t)).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    (ask_tx, done_rx)
}

/// Which screens play and which rest (see `MSG_SCREENS`), left to right.
/// None if the engine didn't answer (keep what was shown); empty with one
/// screen, or if the engine has no video window on one of them (no video, or
/// the screens just changed and it hasn't caught up yet).
fn read_screens() -> Option<Vec<(String, bool)>> {
    let r = ask_engine(MSG_SCREENS, 0);
    if r & 1 == 0 {
        return None;
    }
    let rects = crate::desktop::monitors();
    if rects.len() < 2 {
        return Some(Vec::new());
    }
    let mut list = Vec::new();
    for (i, (rect, name)) in rects.iter().zip(crate::desktop::screen_names(&rects)).enumerate().take(30) {
        match (r >> (1 + 2 * i)) & 3 {
            1 => list.push((rect.left, name, false)),
            2 => list.push((rect.left, name, true)),
            _ => return Some(Vec::new()),
        }
    }
    list.sort_by_key(|s| s.0);
    Some(list.into_iter().map(|(_, n, c)| (n, c)).collect())
}

/// Where the video goes in the preview `card` for a scaling mode, and the part
/// of the picture shown (Fill crops)
fn place(card: Rect, v: egui::Vec2, scale: Scale, screen: [f32; 2]) -> (Rect, Rect) {
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let (ca, va) = (card.width() / card.height(), v.x / v.y.max(1.0));
    let fit = || {
        let size = if va > ca { vec2(card.width(), card.width() / va) } else { vec2(card.height() * va, card.height()) };
        Rect::from_center_size(card.center(), size)
    };
    match scale {
        Scale::Stretch => (card, full_uv),
        Scale::Fit => (fit(), full_uv),
        Scale::Fill => {
            // Same rectangle as the card; the picture's middle part
            let uv = if va > ca {
                let k = ca / va;
                Rect::from_min_max(pos2((1.0 - k) / 2.0, 0.0), pos2((1.0 + k) / 2.0, 1.0))
            } else {
                let k = va / ca;
                Rect::from_min_max(pos2(0.0, (1.0 - k) / 2.0), pos2(1.0, (1.0 + k) / 2.0))
            };
            (card, uv)
        }
        Scale::Center => {
            let k = card.width() / screen[0];
            let size = v * k;
            if size.x > card.width() || size.y > card.height() {
                (fit(), full_uv)
            } else {
                (Rect::from_center_size(card.center(), size), full_uv)
            }
        }
    }
}

fn fmt_time(secs: f64) -> String {
    let s = secs.round() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Text cut short with "…" to fit `max_w`
fn one_line(ui: &egui::Ui, text: String, font: FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(text, egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

fn label(ui: &egui::Ui, at: egui::Pos2, text: &str) {
    ui.painter().text(at, Align2::LEFT_TOP, text, font(13.0, Weight::Medium), DIM);
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    None,
    Play,
    Pause,
}

/// A button; true when clicked
fn button(ui: &egui::Ui, rect: Rect, id: &str, text: &str, icon: Icon, primary: bool, accent: Color32) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let fill = match (primary, resp.hovered()) {
        (true, false) => accent,
        (true, true) => accent.lerp_to_gamma(Color32::WHITE, 0.12),
        (false, false) => CARD,
        (false, true) => CARD_HOVER,
    };
    let p = ui.painter();
    p.rect_filled(rect, 10.0, fill);
    if !primary {
        p.rect_stroke(rect, 10.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    }
    let color = if primary { Color32::WHITE } else { TEXT };
    let g = p.layout_no_wrap(text.to_owned(), font(14.0, Weight::SemiBold), color);
    let icon_w = if icon == Icon::None { 0.0 } else { 20.0 };
    let x0 = rect.center().x - (g.size().x + icon_w) / 2.0;
    let cy = rect.center().y;
    match icon {
        Icon::Play => {
            let pts = vec![pos2(x0 + 2.0, cy - 6.0), pos2(x0 + 2.0, cy + 6.0), pos2(x0 + 12.0, cy)];
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_size(pos2(x0 + 2.0, cy - 6.0), vec2(3.5, 12.0)), 1.0, color);
            p.rect_filled(Rect::from_min_size(pos2(x0 + 8.5, cy - 6.0), vec2(3.5, 12.0)), 1.0, color);
        }
        Icon::None => {}
    }
    p.galley(pos2(x0 + icon_w, cy - g.size().y / 2.0 + 1.0), g, color);
    resp.clicked()
}

/// The footer's Quit: a grey button like Pause, its text turning red on hover
fn quit_button(ui: &egui::Ui, rect: Rect, id: &str, text: &str) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(rect, 10.0, if resp.hovered() { CARD_HOVER } else { CARD });
    p.rect_stroke(rect, 10.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let c = if resp.hovered() { RED } else { TEXT };
    p.text(rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER, text, font(13.0, Weight::SemiBold), c);
    resp.clicked()
}

/// "Alt+F12" drawn as little keys
fn keycaps(ui: &egui::Ui, left_center: egui::Pos2, combo: &str) {
    let p = ui.painter();
    let mut x = left_center.x;
    // (no key name contains "+": that key is called "=")
    let keys: Vec<&str> = combo.split('+').collect();
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            p.text(pos2(x + 4.0, left_center.y + 1.0), Align2::LEFT_CENTER, "+", font(13.0, Weight::Regular), FAINT);
            x += 16.0;
        }
        let g = p.layout_no_wrap((*k).to_owned(), font(12.5, Weight::SemiBold), TEXT);
        let r = Rect::from_min_size(pos2(x, left_center.y - 12.0), vec2(g.size().x + 16.0, 24.0));
        p.rect_filled(r, 6.0, Color32::from_rgb(58, 58, 66));
        p.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0), r.max), CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, Color32::from_rgb(44, 44, 50));
        p.galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, TEXT);
        x = r.right();
    }
}

/// A row with a title, a smaller line under it (wrapped) and an on/off
/// switch. Returns (clicked anywhere on the row, the row's height).
#[allow(clippy::too_many_arguments)]
fn switch_row(ui: &egui::Ui, at: egui::Pos2, w: f32, id: &str, title: &str, sub: &str, on: bool, accent: Color32) -> (bool, f32) {
    let text_w = w - 60.0;
    let sg = ui.painter().layout(sub.to_owned(), font(12.0, Weight::Regular), FAINT, text_w);
    let h = 24.0 + sg.size().y;
    let row = Rect::from_min_size(at, vec2(w, h));
    let resp = ui.interact(row, ui.scope_id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let tg = one_line(ui, title.to_owned(), font(14.0, Weight::Medium), TEXT, text_w);
    p.galley(at + vec2(0.0, 2.0), tg, TEXT);
    p.galley(at + vec2(0.0, 24.0), sg, FAINT);
    let t = ui.ctx().animate_bool_with_time(ui.scope_id().with((id, "anim")), on, 0.12);
    let track = Rect::from_min_size(pos2(row.right() - 42.0, row.top() + 12.0), vec2(42.0, 22.0));
    let off_fill = if resp.hovered() { Color32::from_rgb(70, 70, 78) } else { Color32::from_rgb(60, 60, 68) };
    p.rect_filled(track, 11.0, off_fill.lerp_to_gamma(accent, t));
    let kx = track.left() + 11.0 + t * 20.0;
    p.circle_filled(pos2(kx, track.center().y), 8.0, Color32::WHITE);
    (resp.clicked(), h)
}

/// Windows' Open dialog for a video (None if cancelled)
fn open_dialog(current: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    let filter: Vec<u16> = "Videos\0*.mp4;*.mkv;*.webm;*.mov;*.avi;*.wmv;*.m4v;*.mpg;*.mpeg;*.ts;*.m2ts;*.flv;*.gif;*.ogv\0All files\0*.*\0\0"
        .encode_utf16()
        .collect();
    let dir = std::path::Path::new(current).parent().map(|d| wide(&d.to_string_lossy()));
    let title = wide("Choose a video for your wallpaper");
    let mut file = vec![0u16; 4096];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = unsafe { GetActiveWindow() };
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    if let Some(d) = &dir {
        ofn.lpstrInitialDir = d.as_ptr();
    }
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    Some(from_wide(&file))
}
