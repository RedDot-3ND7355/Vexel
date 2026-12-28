//! The player window: video fills the whole frameless window; a floating top bar
//! (title + window buttons) and a floating control capsule fade in on activity
//! and get out of the way while you watch.

mod chapters;
mod home;
mod session;
mod settings;
mod stream;
mod studio;
mod tools;
mod updates;

use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Margin, Modifiers, Order, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, TextureHandle, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use eframe::glow;

use crate::icons::{self, Icon};
use crate::library::{self, Library, SharedScan, Thumbs, TrackPrefs};
use crate::mpv::{Event, Mpv, Renderer, Value};
use crate::preview::Previews;
use crate::update::{self, Updater};
use crate::theme::{self, *};

/// Progress is written to the library this often while playing.
const SAVE_EVERY: f64 = 5.0;
/// "Where you left off" snapshot for Continue Watching, refreshed this often while playing.
const SNAPSHOT_EVERY: f64 = 90.0;
/// Async command id for Continue Watching snapshots.
const SNAPSHOT_REPLY: u64 = 1;

#[derive(Default)]
struct State {
    time: f64,
    duration: f64,
    paused: bool,
    volume: f64,
    mute: bool,
    title: String,
    path: String,
    idle: bool,
    eof: bool,
    buffering: bool,
    seeking: bool,
    loading: bool,
    speed: f64,
    width: f64,
    cache_time: f64,
    chapters: Vec<(f64, String)>,
    sub_delay: f64,
    audio_delay: f64,
    ab_a: Option<f64>,
    ab_b: Option<f64>,
    loop_file: bool,
}

pub struct VexelApp {
    mpv: Option<Mpv>,
    error: Option<String>,
    renderer: Option<Renderer>,
    gl: Option<std::sync::Arc<glow::Context>>,
    s: State,
    logo: Option<TextureHandle>,
    last_input: f64,
    last_pointer: Option<Pos2>,
    /// Timeline position while dragging (seconds), and when we last sent a seek.
    seek_drag: Option<f64>,
    last_drag_seek: f64,
    osd: Option<(String, f64)>,
    on_top: bool,
    chapters_dirty: bool,
    window_title: String,
    /// File from the command line, opened once the video renderer exists (mpv disables
    /// video for a file that starts before there's a render context).
    pending_open: Option<String>,
    ctx: egui::Context,
    lib: Library,
    thumbs: Thumbs,
    scan: SharedScan,
    search: String,
    last_save: f64,
    last_snapshot: f64,
    /// Position we resumed at, and when the "Start over" chip appeared (0 = not yet shown).
    resumed: Option<(f64, f64)>,
    previews: Previews,
    /// Path the preview engine has loaded ("" = none).
    preview_for: String,
    chapters_open: bool,
    chapters_button: Rect,
    /// File whose resume snapshot is being written in the background.
    snapshot_for: Option<String>,
    tracks: Vec<studio::Track>,
    tracks_dirty: bool,
    studio_open: bool,
    studio_tab: studio::Tab,
    studio_button: Rect,
    /// Track / delay choices for the open file (remembered per file).
    prefs: TrackPrefs,
    /// Hand-loaded subtitle file to re-add once the file has loaded.
    pending_sub_file: Option<String>,
    /// Current `sub-margin-y` (subtitles lift above the controls while they show).
    sub_margin: i32,
    /// File `prefs` belong to.
    prefs_for: String,
    tools_open: bool,
    tools_button: Rect,
    /// When a frame step was asked for: the next position update (within a second)
    /// shows the exact time.
    frame_toast: f64,
    shot_pending: Option<std::path::PathBuf>,
    shot_chip: Option<(std::path::PathBuf, f64)>,
    flash_at: f64,
    hold_start: Option<f64>,
    /// Speed to go back to when a press-and-hold 2× ends.
    hold_speed: Option<f64>,
    wheel_seek: f64,
    wheel_speed: f64,
    settings_open: bool,
    /// New versions from GitHub, and the "Update available" dialog.
    updater: Updater,
    update_open: bool,
    next_update_check: f64,
    /// Restart into the new version on exit (after an update was installed).
    restart: bool,
    /// From an update's restart: where to pick up the first file.
    launch: update::Resume,
    /// "Open a stream" dialog.
    url_open: bool,
    url_text: String,
    url_focus: bool,
    /// yt-dlp is available (web pages like YouTube play).
    ytdl: bool,
    /// When we last changed the volume ourselves (egui time).
    volume_set_at: f64,
    /// Headers the playing stream needs (it came from the browser extension).
    stream: Option<library::StreamInfo>,
    settings_page: settings::Page,
    audio_devices: Vec<(String, String)>,
    /// When "Clear history" was first clicked (a second click within 4 s confirms).
    confirm_clear: f64,
    /// Files handed over by later launches (one window).
    instance_rx: std::sync::mpsc::Receiver<String>,
    /// What we've asked Windows to keep awake: 0 nothing, 1 system, 2 display.
    awake: u8,
    window_rect: Option<library::WindowState>,
    window_max: bool,
    /// Next file in the folder and when its countdown started.
    up_next: Option<(String, f64)>,
}

fn fmt_time(secs: f64) -> String {
    let t = secs.max(0.0) as u64;
    let (h, m, s) = (t / 3600, (t / 60) % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

impl VexelApp {
    /// `mpv_opts`: `--mpv-<option>=<value>` pass-throughs from the command line (applied before the file loads).
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<String>, mpv_opts: Vec<(String, String)>, launch: update::Resume) -> Self {
        theme::apply(&cc.egui_ctx);
        let (mpv, error) = match Mpv::new(&cc.egui_ctx) {
            Ok(m) => (Some(m), None),
            Err(e) => (None, Some(e)),
        };
        let lib = Library::load();
        let app = VexelApp {
            mpv,
            error,
            renderer: None,
            gl: cc.gl.clone(),
            s: State { idle: true, volume: 100.0, speed: 1.0, ..Default::default() },
            logo: None,
            last_input: 0.0,
            last_pointer: None,
            seek_drag: None,
            last_drag_seek: 0.0,
            osd: None,
            on_top: false,
            chapters_dirty: false,
            window_title: String::new(),
            pending_open: file,
            ctx: cc.egui_ctx.clone(),
            thumbs: {
                let mut t = Thumbs::new(&cc.egui_ctx);
                t.set_folder_art(lib.settings.folder_art);
                t
            },
            scan: SharedScan::default(),
            lib,
            search: String::new(),
            last_save: 0.0,
            last_snapshot: 0.0,
            resumed: None,
            previews: Previews::new(&cc.egui_ctx),
            preview_for: String::new(),
            chapters_open: false,
            chapters_button: Rect::NOTHING,
            snapshot_for: None,
            tracks: Vec::new(),
            tracks_dirty: false,
            studio_open: false,
            studio_tab: studio::Tab::default(),
            studio_button: Rect::NOTHING,
            prefs: TrackPrefs::default(),
            pending_sub_file: None,
            sub_margin: -1,
            prefs_for: String::new(),
            tools_open: false,
            tools_button: Rect::NOTHING,
            frame_toast: -10.0,
            shot_pending: None,
            shot_chip: None,
            flash_at: -10.0,
            hold_start: None,
            hold_speed: None,
            wheel_seek: 0.0,
            wheel_speed: 0.0,
            settings_open: false,
            updater: Updater::new(&cc.egui_ctx),
            update_open: false,
            next_update_check: 5.0,
            restart: false,
            launch,
            url_open: false,
            url_text: String::new(),
            url_focus: false,
            ytdl: crate::mpv::find_ytdl().is_some(),
            stream: None,
            volume_set_at: -10.0,
            settings_page: settings::Page::default(),
            audio_devices: Vec::new(),
            confirm_clear: -10.0,
            instance_rx: crate::instance::listen(cc.egui_ctx.clone()),
            awake: 0,
            window_rect: None,
            window_max: false,
            up_next: None,
        };
        if let Some(m) = &app.mpv {
            settings::apply(m, None, &app.lib.settings);
            if let Some(v) = app.lib.volume {
                m.set("volume", &format!("{}", v.min(app.lib.settings.volume_max)));
            }
            if app.lib.muted {
                m.set("mute", "yes");
            }
            studio::apply_sub_style(m, &app.lib.sub_style);
            m.set("audio-pitch-correction", if app.lib.pitch_correction { "yes" } else { "no" });
            let fx_ok = studio::apply_audio_fx(m, &app.lib.audio_fx);
            #[cfg(debug_assertions)]
            if std::env::var_os("VEXEL_DEBUG").is_some() {
                eprintln!("[fx] audio effects applied: {fx_ok}");
            }
            let _ = fx_ok;
            for (k, v) in &mpv_opts {
                m.set(k, v);
            }
        }
        app.rescan();
        #[cfg(debug_assertions)]
        let mut app = app;
        #[cfg(debug_assertions)]
        if let Some(page) = std::env::var("VEXEL_SETTINGS").ok().and_then(|p| settings::Page::from_name(&p)) {
            app.open_settings();
            app.settings_page = page;
        }
        // Debug builds: `VEXEL_URL=<text>` opens the stream dialog with that text (for screenshots).
        #[cfg(debug_assertions)]
        if let Ok(text) = std::env::var("VEXEL_URL") {
            app.open_url_dialog();
            app.url_text = text;
        }
        app
    }

    /// Opens `path` (a file, a link, or a `vexel://` link from the browser extension),
    /// resuming where you left off last time.
    fn open(&mut self, path: &str) {
        if library::is_vexel_link(path) {
            match library::parse_vexel_link(path) {
                Some(link) => self.open_with(&link.url, Some(link.info), link.start),
                None => self.toast("That Vexel link doesn't point to a video stream"),
            }
        } else {
            self.open_with(path, None, None);
        }
    }

    /// `info`: headers for a stream (else the ones remembered for it); `start`: where to begin.
    fn open_with(&mut self, path: &str, info: Option<library::StreamInfo>, start: Option<f64>) {
        self.leave_current();
        let info = info.or_else(|| self.lib.stream(path)).filter(|i| !i.is_empty() && library::is_url(path));
        let resume = start.or_else(|| if self.lib.settings.resume { self.lib.resume_point(path) } else { None });
        let prefs = self.lib.prefs(path);
        let Some(m) = &self.mpv else { return };
        // Per-file options (reset by mpv when the file ends): resume point, remembered
        // tracks and delays. Always set, so nothing carries over from the previous file.
        let mut opts = vec![
            format!("sid={}", prefs.sid.as_deref().unwrap_or(if self.lib.settings.subs_on { "auto" } else { "no" })),
            format!("aid={}", prefs.aid.as_deref().unwrap_or("auto")),
            format!("sub-delay={:.3}", prefs.sub_delay),
            format!("audio-delay={:.3}", prefs.audio_delay),
        ];
        if let Some(pos) = resume {
            opts.push(format!("start={pos:.3}"));
        }
        // A stream from the browser: ask for it the way the page did.
        let q = crate::mpv::quote;
        if let Some(i) = &info {
            if !i.referer.is_empty() {
                opts.push(format!("referrer={}", q(&i.referer)));
            }
            if !i.user_agent.is_empty() {
                opts.push(format!("user-agent={}", q(&i.user_agent)));
            }
            if !i.origin.is_empty() && !i.origin.contains(',') {
                opts.push(format!("http-header-fields={}", q(&format!("Origin: {}", i.origin))));
            }
            if !i.title.is_empty() {
                opts.push(format!("force-media-title={}", q(&i.title)));
            }
        }
        // mpv pauses at the end of a file (keep-open) and re-pauses if told otherwise while
        // still there, so the next file (Up next, or from the library) starts playing this way.
        if self.s.paused && (self.s.eof || self.s.idle) {
            opts.push("pause=no".into());
        }
        // loadfile <url> <flags> <index> <per-file options>
        let result = m.command(&["loadfile", path, "replace", "-1", &opts.join(",")]).or_else(|_| m.command(&["loadfile", path]));
        match result {
            Ok(()) => {
                self.settings_open = false;
                self.up_next = None;
                self.pending_sub_file = prefs.sub_file.clone().filter(|f| std::path::Path::new(f).exists());
                self.prefs = prefs;
                self.prefs_for = path.to_string();
                self.stream = info;
                self.s.loading = true;
                self.s.path = path.to_string();
                self.resumed = resume.map(|p| (p, 0.0));
                self.last_snapshot = self.ctx.input(|i| i.time);
                if self.lib.settings.fullscreen_on_play {
                    self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
                }
            }
            Err(e) => self.toast(format!("Couldn't open: {e}")),
        }
    }

    /// Saves progress (and a "where you stopped" snapshot) for the file that's playing.
    fn leave_current(&mut self) {
        self.leave_current_with(false);
    }

    /// `wait`: write the snapshot before returning (on exit, when mpv is about to go away).
    fn leave_current_with(&mut self, wait: bool) {
        if self.s.path.is_empty() || self.s.idle || self.s.duration <= 0.0 {
            return;
        }
        self.snapshot(wait);
        let pos = if self.s.eof { self.s.duration } else { self.s.time };
        self.lib.record(&self.s.path.clone(), &self.s.title.clone(), self.s.duration, pos);
        if let Some(info) = self.stream.clone() {
            self.lib.set_stream(&self.s.path.clone(), &info);
        }
        self.remember_prefs();
        self.lib.save();
    }

    /// Screenshot of the current frame for the Continue Watching card. Encoding a 4K
    /// frame takes a while, so it runs on mpv's side; the card refreshes on its reply.
    fn snapshot(&mut self, wait: bool) {
        if self.s.width <= 0.0 || self.s.path.is_empty() {
            return;
        }
        let (Some(out), Some(m)) = (library::thumb_path(&self.s.path, true, false), &self.mpv) else { return };
        if let Some(dir) = out.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let file = out.to_string_lossy().into_owned();
        if wait {
            let _ = m.command(&["screenshot-to-file", &file, "video"]);
        } else if m.command_async(SNAPSHOT_REPLY, &["screenshot-to-file", &file, "video"]).is_ok() {
            self.snapshot_for = Some(self.s.path.clone());
        }
    }

    /// Back to the library.
    fn go_home(&mut self) {
        self.leave_current();
        self.cmd(&["stop"]);
        self.resumed = None;
    }

    fn open_dialog(&mut self) {
        let mut exts: Vec<&str> = library::VIDEO_EXTS.to_vec();
        exts.extend_from_slice(library::AUDIO_EXTS);
        let picked = rfd::FileDialog::new().set_title("Open media").add_filter("Media", &exts).add_filter("All files", &["*"]).pick_file();
        if let Some(p) = picked {
            self.open(&p.to_string_lossy());
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.osd = Some((text.into(), 0.0));
    }

    /// Fire-and-forget: mpv runs these in order on its own thread, so a busy engine
    /// (a stream buffering, a seek) never stalls the interface.
    fn cmd(&self, args: &[&str]) {
        if let Some(m) = &self.mpv {
            let _ = m.command_async(0, args);
        }
    }

    fn set(&self, name: &str, value: &str) {
        self.cmd(&["set", name, value]);
    }

    fn pump_events(&mut self) {
        let Some(m) = &self.mpv else { return };
        let mut toast = None;
        let mut snapshot_done = false;
        let mut file_loaded = false;
        let mut path_changed = false;
        let mut shot_done = false;
        let mut time_moved = false;
        let was_paused = self.s.paused;
        let was_eof = self.s.eof;
        let (old_vol, old_mute) = (self.s.volume, self.s.mute);
        for ev in m.events() {
            #[cfg(debug_assertions)]
            if std::env::var_os("VEXEL_DEBUG").is_some() {
                eprintln!("[mpv] {ev:?}");
            }
            match ev {
                Event::StartFile => {
                    // Nothing from the previous file may leak into this one (history, previews).
                    self.s.loading = true;
                    self.s.chapters.clear();
                    self.s.time = 0.0;
                    self.s.duration = 0.0;
                    self.s.title.clear();
                    self.s.eof = false;
                    self.s.width = 0.0;
                    self.s.cache_time = 0.0;
                    // A-B loop and repeat belong to the file they were set on.
                    self.s.ab_a = None;
                    self.s.ab_b = None;
                    self.s.loop_file = false;
                    m.set("ab-loop-a", "no");
                    m.set("ab-loop-b", "no");
                    m.set("loop-file", "no");
                }
                Event::CommandReply(tools::SHOT_REPLY) => shot_done = true,
                Event::CommandReply(SNAPSHOT_REPLY) => snapshot_done = true,
                Event::FileLoaded => {
                    self.s.loading = false;
                    file_loaded = true;
                }
                Event::EndFile { reason: 0, .. } => self.s.eof = true,
                Event::EndFile { error: Some(e), .. } => {
                    self.s.loading = false;
                    toast = Some(if library::is_url(&self.s.path) { format!("Couldn't play this stream: {e}") } else { format!("Couldn't play this file: {e}") });
                }
                Event::EndFile { .. } | Event::VideoReconfig | Event::PlaybackRestart | Event::CommandReply(_) | Event::Shutdown => {}
                Event::Property(name, v) => {
                    let num = |v: &Value| if let Value::Num(n) = v { *n } else { 0.0 };
                    let flag = |v: &Value| matches!(v, Value::Flag(true));
                    match name {
                        "time-pos" => {
                            self.s.time = num(&v);
                            time_moved = true;
                        }
                        "ab-loop-a" => self.s.ab_a = if let Value::Num(n) = v { Some(n) } else { None },
                        "ab-loop-b" => self.s.ab_b = if let Value::Num(n) = v { Some(n) } else { None },
                        "loop-file" => self.s.loop_file = matches!(&v, Value::Str(s) if s != "no"),
                        "duration" => self.s.duration = num(&v),
                        "pause" => self.s.paused = flag(&v),
                        // Right after we change it ourselves, mpv's reports lag behind:
                        // taking them would yank the slider back mid-drag.
                        "volume" if self.ctx.input(|i| i.time) - self.volume_set_at > 0.5 => self.s.volume = num(&v),
                        "volume" => {}
                        "mute" => self.s.mute = flag(&v),
                        "media-title" => self.s.title = if let Value::Str(t) = v { t } else { String::new() },
                        "path" => {
                            self.s.path = if let Value::Str(t) = v { t } else { String::new() };
                            path_changed = true;
                        }
                        "idle-active" => self.s.idle = flag(&v),
                        "eof-reached" => self.s.eof = flag(&v),
                        "paused-for-cache" => self.s.buffering = flag(&v),
                        "seeking" => self.s.seeking = flag(&v),
                        "speed" => self.s.speed = num(&v),
                        "width" => self.s.width = num(&v),
                        "demuxer-cache-time" => self.s.cache_time = num(&v),
                        "chapter-list" => self.chapters_dirty = true,
                        "track-list" => self.tracks_dirty = true,
                        "sub-delay" => self.s.sub_delay = num(&v),
                        "audio-delay" => self.s.audio_delay = num(&v),
                        _ => {}
                    }
                }
            }
        }
        // A file that started on its own (playlist advance) brings its own remembered choices.
        if path_changed && !self.s.path.is_empty() && library::key(&self.s.path) != library::key(&self.prefs_for) {
            self.prefs = self.lib.prefs(&self.s.path);
            self.prefs_for = self.s.path.clone();
            self.pending_sub_file = None;
        }
        if file_loaded {
            self.add_stream_subs();
            if let Some(f) = self.pending_sub_file.take() {
                // Selected again unless another track was picked since.
                let flag = if self.prefs.sid.is_none() { "select" } else { "auto" };
                let _ = m.command(&["sub-add", &f, flag]);
            }
        }
        if self.tracks_dirty {
            self.tracks_dirty = false;
            self.tracks = studio::read_tracks(m);
        }
        if self.chapters_dirty {
            self.chapters_dirty = false;
            let n = m.get_f64("chapter-list/count").unwrap_or(0.0) as usize;
            self.s.chapters = (0..n)
                .filter_map(|i| Some((m.get_f64(&format!("chapter-list/{i}/time"))?, m.get_str(&format!("chapter-list/{i}/title")).unwrap_or_default())))
                .collect();
        }
        if let Some(t) = toast {
            self.toast(t);
        }
        if shot_done {
            self.screenshot_done();
        }
        if time_moved && self.ctx.input(|i| i.time) - self.frame_toast < 1.0 {
            self.frame_toast = -10.0;
            self.toast(format!("Frame  ·  {}", tools::fmt_time_ms(self.s.time)));
        }
        if snapshot_done {
            if let Some(p) = self.snapshot_for.take() {
                self.thumbs.refresh_resume(&p);
            }
        }
        // Pausing is a natural "I might stop here" moment: save progress + snapshot.
        if self.s.paused && !was_paused && !self.s.loading {
            self.leave_current();
        }
        if (self.s.volume - old_vol).abs() > 0.01 || self.s.mute != old_mute {
            self.lib.volume = Some(self.s.volume);
            self.lib.muted = self.s.mute;
        }
        // A file ended (a repeat or A-B loop never does): up next, or back to the library.
        if self.s.eof && !was_eof && !self.s.loop_file && self.s.ab_b.is_none() && self.has_media() {
            self.file_ended();
        }
    }

    /// Open animation for a panel: 0 → 1 over a fifth of a second, eased out.
    fn pop(&self, name: &'static str, open: bool) -> f32 {
        let t = self.ctx.animate_bool_with_time(Id::unique(("vexel_pop", name)), open, 0.2);
        1.0 - (1.0 - t).powi(3)
    }

    fn has_media(&self) -> bool {
        !self.s.idle || self.s.loading
    }

    fn toggle_pause(&mut self) {
        if self.s.eof {
            self.cmd(&["seek", "0", "absolute"]);
            self.set("pause", "no");
        } else {
            self.cmd(&["cycle", "pause"]);
        }
    }

    fn seek_by(&mut self, secs: f64) {
        self.cmd(&["seek", &format!("{secs}"), "relative+exact"]);
        let sign = if secs >= 0.0 { "+" } else { "−" };
        self.toast(format!("{sign}{}s", secs.abs() as i64));
    }

    fn change_volume(&mut self, delta: f64) {
        let v = (self.s.volume + delta).clamp(0.0, self.lib.settings.volume_max).round();
        self.set("volume", &format!("{v}"));
        if self.s.mute && delta > 0.0 {
            self.set("mute", "no");
        }
        self.s.volume = v;
        self.volume_set_at = self.ctx.input(|i| i.time);
        self.toast(format!("Volume {v:.0}%{}", if v > 100.0 { " · boost" } else { "" }));
    }

    fn toggle_fullscreen(&self, ctx: &egui::Context) {
        let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fs));
    }

    fn keyboard(&mut self, ctx: &egui::Context) {
        if self.settings_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::COMMAND, Key::Comma)) {
                self.settings_open = false;
            }
            return;
        }
        if self.update_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) && !self.updater.busy() {
                self.update_open = false;
            }
            return;
        }
        if self.url_open {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::COMMAND, Key::U)) {
                self.url_open = false;
            }
            return;
        }
        if ctx.egui_wants_keyboard_input() {
            return; // typing in a text field (library search)
        }
        // Ctrl+V with a copied link (or file path): play it.
        let pasted = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(s) = e { Some(s.clone()) } else { None }));
        if let Some(text) = pasted {
            self.paste(&text);
        }
        let mut actions: Vec<fn(&mut VexelApp, &egui::Context)> = Vec::new();
        ctx.input_mut(|i| {
            let none = Modifiers::NONE;
            let mut on = |m: Modifiers, k: Key, f: fn(&mut VexelApp, &egui::Context)| {
                if i.consume_key(m, k) {
                    actions.push(f);
                }
            };
            // egui ignores extra Shift/Alt when matching, so Shift+X must come before X.
            on(Modifiers::SHIFT, Key::ArrowLeft, |a, _| a.seek_by(-60.0));
            on(Modifiers::SHIFT, Key::ArrowRight, |a, _| a.seek_by(60.0));
            on(Modifiers::SHIFT, Key::S, |a, _| a.screenshot(false));
            on(Modifiers::SHIFT, Key::N, |a, _| a.play_sibling(-1));
            on(Modifiers::SHIFT, Key::G, |a, _| a.nudge_delay(false, -0.1));
            on(Modifiers::SHIFT, Key::H, |a, _| a.nudge_delay(false, 0.1));
            on(none, Key::Space, |a, _| a.toggle_pause());
            on(none, Key::K, |a, _| a.toggle_pause());
            on(Modifiers::COMMAND, Key::Comma, |a, _| a.open_settings());
            on(none, Key::ArrowLeft, |a, _| a.seek_by(-a.lib.settings.seek_step));
            on(none, Key::ArrowRight, |a, _| a.seek_by(a.lib.settings.seek_step));
            on(none, Key::J, |a, _| a.seek_by(-10.0));
            on(none, Key::L, |a, _| a.seek_by(10.0));
            on(none, Key::ArrowUp, |a, _| a.change_volume(5.0));
            on(none, Key::ArrowDown, |a, _| a.change_volume(-5.0));
            on(none, Key::M, |a, _| {
                a.cmd(&["cycle", "mute"]);
                let now = !a.s.mute;
                a.toast(if now { "Muted" } else { "Sound on" });
            });
            on(none, Key::F, |a, c| a.toggle_fullscreen(c));
            on(none, Key::Enter, |a, c| a.toggle_fullscreen(c));
            on(none, Key::Escape, |a, c| {
                if a.up_next.is_some() {
                    a.up_next = None;
                } else if a.chapters_open || a.studio_open || a.tools_open {
                    a.close_panels();
                } else {
                    c.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                }
            });
            on(none, Key::PageDown, |a, _| a.chapter_step(1));
            on(none, Key::PageUp, |a, _| a.chapter_step(-1));
            on(none, Key::C, |a, _| {
                let open = !a.chapters_open && !a.s.chapters.is_empty();
                a.close_panels();
                a.chapters_open = open;
            });
            on(none, Key::T, |a, _| {
                let open = !a.studio_open && a.has_media();
                a.close_panels();
                a.studio_open = open;
            });
            on(none, Key::P, |a, _| {
                let open = !a.tools_open && a.has_media();
                a.close_panels();
                a.tools_open = open;
            });
            on(none, Key::S, |a, _| a.screenshot(true));
            on(none, Key::N, |a, _| a.play_sibling(1));
            on(none, Key::A, |a, _| a.ab_loop());
            on(none, Key::R, |a, _| a.toggle_repeat());
            on(none, Key::OpenBracket, |a, _| a.step_speed(-1));
            on(none, Key::CloseBracket, |a, _| a.step_speed(1));
            on(none, Key::Equals, |a, _| {
                if a.has_media() {
                    a.set_speed(1.0);
                }
            });
            on(none, Key::Comma, |a, _| a.frame_step(-1));
            on(none, Key::Period, |a, _| a.frame_step(1));
            on(none, Key::V, |a, _| a.cycle_track("sub"));
            on(none, Key::B, |a, _| a.cycle_track("audio"));
            on(none, Key::G, |a, _| a.nudge_delay(true, -0.1));
            on(none, Key::H, |a, _| a.nudge_delay(true, 0.1));
            on(none, Key::O, |a, _| a.open_dialog());
            on(none, Key::Backspace, |a, _| a.go_home());
            on(Modifiers::COMMAND, Key::O, |a, _| a.open_dialog());
            on(Modifiers::COMMAND, Key::U, |a, _| a.open_url_dialog());
        });
        for f in actions {
            f(self, ctx);
        }
    }

    // ───────────────────────────── Frame ─────────────────────────────

    fn frame(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ensure_renderer(&ctx, frame);
        if self.renderer.is_some() || self.error.is_some() {
            if let Some(f) = self.pending_open.take() {
                // After an update's restart: same spot, same pause state.
                let launch = std::mem::take(&mut self.launch);
                match launch.start {
                    Some(start) if !library::is_vexel_link(&f) => self.open_with(&f, None, Some(start)),
                    _ => self.open(&f),
                }
                if launch.paused {
                    self.set("pause", "yes");
                }
            }
        }
        self.pump_events();
        self.session_tick(&ctx);
        self.thumbs.poll(&ctx);
        self.previews.poll(&ctx);
        self.update_tick(&ctx);
        // Seek previews follow whatever video is open (local files only: no double streaming).
        // Anything else open (a stream, nothing, previews off) drops the last video's previews.
        let wanted = self.lib.settings.previews && self.has_media() && !self.s.path.contains("://");
        if self.preview_for != self.s.path || !wanted {
            if !self.preview_for.is_empty() {
                self.preview_for.clear();
                self.previews.close();
            }
            if wanted && !self.s.loading && self.s.width > 0.0 && self.s.duration > 0.0 {
                self.preview_for = self.s.path.clone();
                self.previews.open(&self.s.path, self.s.duration);
            }
        }
        let screen = ctx.content_rect();
        let now = ctx.input(|i| i.time);
        if self.has_media() && !self.s.loading && !self.s.seeking && self.s.duration > 0.0 && !self.s.paused {
            if now - self.last_save > SAVE_EVERY {
                self.last_save = now;
                let pos = if self.s.eof { self.s.duration } else { self.s.time };
                self.lib.record(&self.s.path.clone(), &self.s.title.clone(), self.s.duration, pos);
                self.remember_prefs();
                self.lib.save();
            }
            if now - self.last_snapshot > SNAPSHOT_EVERY {
                self.last_snapshot = now;
                self.snapshot(false);
            }
            ctx.request_repaint_after(Duration::from_secs_f64(SAVE_EVERY));
        }

        // Window title follows the media.
        let title = if self.has_media() && !self.s.title.is_empty() { format!("{} — Vexel", self.s.title) } else { "Vexel".into() };
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        // Activity: any pointer movement, click or key shows the bars again.
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let active = ctx.input(|i| i.pointer.any_down() || i.events.iter().any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::MouseWheel { .. })));
        if pointer != self.last_pointer || active {
            self.last_input = now;
            self.last_pointer = pointer;
        }

        self.keyboard(&ctx);
        self.drop_files(&ctx);

        // Bars' geometry (also used for hit-testing before they're drawn).
        let top_rect = Rect::from_min_size(screen.min + vec2(12.0, 10.0), vec2(screen.width() - 24.0, 46.0));
        let bar_w = (screen.width() - 32.0).min(1040.0);
        let bottom_rect = Rect::from_min_size(pos2(screen.center().x - bar_w / 2.0, screen.bottom() - 16.0 - 96.0), vec2(bar_w, 96.0));
        let over_bars = pointer.is_some_and(|p| top_rect.expand(6.0).contains(p) || bottom_rect.expand(6.0).contains(p));

        let idle_for = now - self.last_input;
        let hide_after = self.lib.settings.hide_after;
        let show = !self.has_media() || self.s.paused || self.s.eof || over_bars || self.seek_drag.is_some() || self.chapters_open || self.studio_open || self.tools_open || self.settings_open || idle_for < hide_after;
        let vis = ctx.animate_bool_with_time(Id::unique("vexel_bars"), show, 0.22);
        // Subtitles step up above the control bar while it shows (mpv's 720p-scaled units).
        if self.has_media() {
            let want = if show { (22.0 + (16.0 + 96.0 + 6.0) * 720.0 / screen.height().max(1.0)).round() as i32 } else { 22 };
            if want != self.sub_margin {
                self.sub_margin = want;
                self.set("sub-margin-y", &want.to_string());
            }
        }
        if show && self.has_media() && !self.s.paused {
            ctx.request_repaint_after(Duration::from_secs_f64((hide_after - idle_for).max(0.05)));
        }

        // ── Stage ──
        let painter = ui.painter().clone();
        painter.rect_filled(screen, CornerRadius::ZERO, if self.has_media() { Color32::BLACK } else { BG });
        if self.has_media() {
            self.draw_video(&ctx, &painter, screen);
        }

        let stage = ui.interact(screen, ui.scope_id().with("stage"), Sense::click());
        let resizing = self.resize_edges(&ctx, screen);
        if !resizing && self.has_media() && !self.settings_open {
            let held = self.hold_gesture(&stage, now);
            if stage.clicked() && !held {
                if self.chapters_open || self.studio_open || self.tools_open {
                    self.close_panels();
                } else {
                    self.toggle_pause();
                }
            }
            if stage.double_clicked() {
                self.toggle_fullscreen(&ctx);
            }
            if stage.hovered() && !over_bars {
                let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
                if wheel.abs() > 0.5 {
                    self.change_volume((wheel / 12.0) as f64);
                }
                self.wheel_gestures(&ctx);
            }
        }
        if !show && self.has_media() && !resizing {
            ctx.set_cursor_icon(CursorIcon::None);
        }

        if let Some(e) = self.error.clone() {
            self.error_screen(ui, screen, &e);
        } else if !self.has_media() {
            if self.library_has_content() {
                self.library_home(ui, screen);
            } else {
                self.home(ui, screen);
            }
        }

        if self.s.loading || self.s.buffering || (self.s.seeking && self.s.paused) {
            spinner(&painter, screen.center(), 26.0, now as f32);
            ctx.request_repaint();
        }

        if vis > 0.01 {
            self.top_bar(&ctx, top_rect, vis);
            if self.has_media() && !self.settings_open {
                self.control_bar(&ctx, bottom_rect, vis);
                self.chapters_panel(&ctx, bottom_rect, vis);
                self.studio_panel(&ctx, bottom_rect, vis);
                self.tools_panel(&ctx, bottom_rect, vis);
            }
        }
        self.settings_page(&ctx, screen);
        self.url_page(&ctx, screen);
        self.update_page(&ctx, screen);
        if !self.settings_open && !self.url_open && !self.update_open {
            self.up_next_card(&ctx, bottom_rect, now);
            self.resume_chip(&ctx, bottom_rect, now);
            self.tools_overlays(&ctx, screen, bottom_rect, now);
        }
        self.draw_osd(&ctx, screen, now, vis);
        self.drop_overlay(&ctx, screen);
    }

    fn ensure_renderer(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.renderer.is_some() || self.error.is_some() {
            return;
        }
        let (Some(mpv), Some(gl)) = (&self.mpv, self.gl.clone()) else { return };
        match Renderer::new(mpv, &gl, frame, ctx) {
            Ok(r) => self.renderer = Some(r),
            Err(e) => self.error = Some(e),
        }
    }

    fn draw_video(&mut self, ctx: &egui::Context, painter: &egui::Painter, screen: Rect) {
        let Some(gl) = self.gl.clone() else { return };
        let Some(r) = self.renderer.as_mut() else { return };
        let ppp = ctx.pixels_per_point();
        let size = [(screen.width() * ppp).round() as i32, (screen.height() * ppp).round() as i32];
        r.render(&gl, size);
        if self.s.width > 0.0 {
            painter.image(r.texture_id, screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else if !self.s.loading {
            // Audio only: a calm "now playing" card instead of a black void.
            let c = screen.center();
            theme::glow(painter, c, screen.height() * 0.45, VIOLET, 1.0);
            theme::glow(painter, c + vec2(80.0, 40.0), screen.height() * 0.3, CYAN, 0.7);
            let icon = Rect::from_center_size(c - vec2(0.0, 40.0), Vec2::splat(72.0));
            icons::draw(painter, icon, Icon::Volume(2), TEXT);
            painter.text(c + vec2(0.0, 30.0), Align2::CENTER_CENTER, &self.s.title, theme::bold(22.0), TEXT);
        }
    }

    // ───────────────────────────── Window chrome ─────────────────────────────

    /// Frameless window: resize from the edges. Returns true while the pointer is on an edge.
    fn resize_edges(&self, ctx: &egui::Context, screen: Rect) -> bool {
        let (max, fs) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        if max || fs {
            return false;
        }
        let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return false };
        let m = 6.0;
        let (l, r, t, b) = (p.x - screen.left() < m, screen.right() - p.x < m, p.y - screen.top() < m, screen.bottom() - p.y < m);
        use egui::ResizeDirection as D;
        let (dir, cursor) = match (l, r, t, b) {
            (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNorthWest),
            (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNorthEast),
            (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeSouthEast),
            (true, ..) => (D::West, CursorIcon::ResizeWest),
            (_, true, ..) => (D::East, CursorIcon::ResizeEast),
            (_, _, true, _) => (D::North, CursorIcon::ResizeNorth),
            (_, _, _, true) => (D::South, CursorIcon::ResizeSouth),
            _ => return false,
        };
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
        true
    }

    fn logo(&mut self, ctx: &egui::Context) -> TextureHandle {
        self.logo
            .get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::icon_art::icon_rgba(128));
                ctx.load_texture("vexel-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone()
    }

    fn top_bar(&mut self, ctx: &egui::Context, rect: Rect, vis: f32) {
        let logo = self.logo(ctx);
        let (maximized, fullscreen) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        let title = if self.has_media() && !self.s.title.is_empty() { self.s.title.clone() } else { String::new() };
        let update_ready = self.updater.release().is_some();
        let mut close = false;
        let mut go_home = false;
        let mut open_url = false;
        let (mut open_settings, mut close_settings) = (false, false);
        egui::Area::new(Id::unique("vexel_top")).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            ui.set_opacity(vis);
            glass(ui, rect, 14, |ui| {
                // Drag the window by the bar; double-click maximises.
                let bg = ui.interact(rect, Id::unique("vexel_top_drag"), Sense::click_and_drag());
                if bg.drag_started() && !fullscreen {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if bg.double_clicked() && !fullscreen {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                ui.horizontal_centered(|ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Image::new(&logo).fit_to_exact_size(Vec2::splat(24.0)));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("VEXEL").font(theme::bold(14.0)).color(TEXT).extra_letter_spacing(2.5));
                    if !title.is_empty() {
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new("·").color(MUTED));
                        ui.add_space(6.0);
                        // Room left once the buttons on the right are counted (36 px each, 2 px apart).
                        let buttons = 1 + if fullscreen { 1 } else { 2 } + 4 + usize::from(self.has_media()) + usize::from(update_ready);
                        let room = ui.available_width() - buttons as f32 * 38.0 - 6.0 - 16.0;
                        marquee(ui, &title, theme::font(14.0), DIM, room, vis > 0.0);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if window_button(ui, Icon::Close, RED).clicked() {
                            close = true;
                        }
                        if fullscreen {
                            if window_button(ui, Icon::ExitFullscreen, TEXT).on_hover_text("Exit full screen (Esc)").clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                            }
                        } else {
                            let icon = if maximized { Icon::Restore } else { Icon::Maximize };
                            if window_button(ui, icon, TEXT).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                            }
                            if window_button(ui, Icon::Minimize, TEXT).clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }
                        }
                        ui.add_space(6.0);
                        let gear = if self.settings_open { CYAN } else { DIM };
                        if window_button(ui, Icon::Settings, gear).on_hover_text("Settings (Ctrl+,)").clicked() {
                            open_settings = !self.settings_open;
                            close_settings = self.settings_open;
                        }
                        let pin_col = if self.on_top { CYAN } else { DIM };
                        if window_button(ui, Icon::Pin, pin_col).on_hover_text(if self.on_top { "Stop keeping on top" } else { "Keep on top" }).clicked() {
                            self.on_top = !self.on_top;
                            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if self.on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
                            self.toast(if self.on_top { "Kept on top" } else { "No longer on top" });
                        }
                        if window_button(ui, Icon::Open, DIM).on_hover_text("Open file (O)").clicked() {
                            self.open_dialog();
                        }
                        if let Some(r) = self.updater.release() {
                            if window_button(ui, Icon::Update, GREEN).on_hover_text(format!("Vexel {} is available", r.version)).clicked() {
                                self.update_open = true;
                            }
                        }
                        if window_button(ui, Icon::Globe, DIM).on_hover_text("Open a stream (Ctrl+U)").clicked() {
                            open_url = true;
                        }
                        if self.has_media() && window_button(ui, Icon::Home, DIM).on_hover_text("Library (Backspace)").clicked() {
                            go_home = true;
                        }
                    });
                });
            });
        });
        if close {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if go_home {
            self.settings_open = false;
            self.go_home();
        }
        if open_settings {
            self.open_settings();
        }
        if open_url {
            self.open_url_dialog();
        }
        if close_settings {
            self.settings_open = false;
        }
    }

    // ───────────────────────────── Controls ─────────────────────────────

    fn control_bar(&mut self, ctx: &egui::Context, rect: Rect, vis: f32) {
        egui::Area::new(Id::unique("vexel_controls")).order(Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            ui.set_opacity(vis);
            glass(ui, rect, 20, |ui| {
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    self.timeline(ui);
                    ui.add_space(4.0);
                    // Three zones: time on the left, transport dead-centre, volume etc. on the right.
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                    let gap = 10.0;
                    let centre = Rect::from_center_size(row.center(), vec2(34.0 * 2.0 + 48.0 + gap * 2.0, row.height()));
                    let zone = |ui: &mut Ui, r: Rect, layout: egui::Layout| ui.new_child(egui::UiBuilder::new().max_rect(r).layout(layout));

                    let mut mid = zone(ui, centre, egui::Layout::left_to_right(egui::Align::Center));
                    mid.spacing_mut().item_spacing.x = gap;
                    if icon_button(&mut mid, Icon::Back10, 34.0, TEXT).on_hover_text("Back 10 s (J)").clicked() {
                        self.seek_by(-10.0);
                    }
                    if play_button(&mut mid, self.s.paused || self.s.eof).on_hover_text("Play / pause (Space)").clicked() {
                        self.toggle_pause();
                    }
                    if icon_button(&mut mid, Icon::Forward10, 34.0, TEXT).on_hover_text("Forward 10 s (L)").clicked() {
                        self.seek_by(10.0);
                    }

                    let left_r = Rect::from_min_max(pos2(row.left() + 4.0, row.top()), pos2(centre.left() - 16.0, row.bottom()));
                    let mut left = zone(ui, left_r, egui::Layout::left_to_right(egui::Align::Center));
                    left.spacing_mut().item_spacing.x = 6.0;
                    let shown = self.seek_drag.unwrap_or(self.s.time);
                    let right = if self.lib.settings.show_remaining { format!("−{}", fmt_time(self.s.duration - shown)) } else { fmt_time(self.s.duration) };
                    left.add(egui::Label::new(egui::RichText::new(fmt_time(shown)).font(theme::bold(17.0)).color(TEXT)).selectable(false));
                    let r = left.add(egui::Label::new(egui::RichText::new(format!("/  {right}")).font(theme::font(16.0)).color(DIM)).sense(Sense::click()).selectable(false));
                    if r.on_hover_text("Show remaining / total").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.lib.settings.show_remaining = !self.lib.settings.show_remaining;
                    }
                    if let Some((_, name)) = self.current_chapter().filter(|(_, n)| !n.is_empty()) {
                        left.add_space(8.0);
                        left.add(egui::Label::new(egui::RichText::new(name).font(theme::font(13.5)).color(MUTED)).truncate().selectable(false));
                    }

                    let right_r = Rect::from_min_max(pos2(centre.right() + 16.0, row.top()), pos2(row.right(), row.bottom()));
                    let mut rt = zone(ui, right_r, egui::Layout::right_to_left(egui::Align::Center));
                    rt.spacing_mut().item_spacing.x = 6.0;
                    let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                    if icon_button(&mut rt, if fs { Icon::ExitFullscreen } else { Icon::Fullscreen }, 34.0, TEXT).on_hover_text("Full screen (F)").clicked() {
                        self.toggle_fullscreen(ctx);
                    }
                    let b = icon_button(&mut rt, Icon::Subtitles, 34.0, if self.studio_open { CYAN } else { TEXT }).on_hover_text("Subtitles & audio (T)");
                    self.studio_button = b.rect;
                    if b.clicked() {
                        let open = !self.studio_open;
                        self.close_panels();
                        self.studio_open = open;
                    }
                    if !self.s.chapters.is_empty() {
                        let b = icon_button(&mut rt, Icon::Chapters, 34.0, if self.chapters_open { CYAN } else { TEXT }).on_hover_text("Chapters (C)");
                        self.chapters_button = b.rect;
                        if b.clicked() {
                            let open = !self.chapters_open;
                            self.close_panels();
                            self.chapters_open = open;
                        }
                    }
                    rt.add_space(6.0);
                    self.volume(&mut rt);
                    rt.add_space(4.0);
                    self.speed_button(&mut rt);
                });
            });
        });
    }

    fn current_chapter(&self) -> Option<(f64, String)> {
        self.s.chapters.iter().rev().find(|(t, _)| *t <= self.s.time + 0.25).cloned()
    }

    fn timeline(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click_and_drag());
        let p = ui.painter();
        let dur = self.s.duration.max(0.001);
        let hot = resp.hovered() || resp.dragged();
        let thick = if hot { 6.0 } else { 4.0 };
        let track = Rect::from_center_size(rect.center(), vec2(rect.width(), thick));
        let x_of = |t: f64| track.left() + (t / dur).clamp(0.0, 1.0) as f32 * track.width();
        let t_of = |x: f32| ((x - track.left()) / track.width()).clamp(0.0, 1.0) as f64 * dur;

        p.rect_filled(track, CornerRadius::same(3), Color32::from_white_alpha(28));
        // Buffered-ahead span (network streams / slow disks).
        if self.s.cache_time > self.s.time {
            let buf = Rect::from_min_max(pos2(x_of(self.s.time), track.top()), pos2(x_of(self.s.cache_time), track.bottom()));
            p.rect_filled(buf, CornerRadius::same(3), Color32::from_white_alpha(40));
        }
        // A-B loop: shaded span with end marks.
        if let Some(a) = self.s.ab_a {
            let (xa, xb) = (x_of(a), self.s.ab_b.map(x_of));
            if let Some(xb) = xb {
                p.rect_filled(Rect::from_min_max(pos2(xa, track.top() - 3.0), pos2(xb, track.bottom() + 3.0)), CornerRadius::same(3), CYAN.gamma_multiply(0.22));
            }
            for x in std::iter::once(xa).chain(xb) {
                p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(3.0, thick + 10.0)), CornerRadius::same(1), CYAN);
            }
        }
        let shown = self.seek_drag.unwrap_or(self.s.time);
        let filled = Rect::from_min_max(track.min, pos2(x_of(shown), track.bottom()));
        theme::gradient_bar(p, filled, track, 1.0);
        // Chapter marks: small gaps in the bar.
        for (t, _) in &self.s.chapters {
            if *t > 0.5 && *t < dur - 0.5 {
                let x = x_of(*t);
                p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(2.0, thick + 2.0)), CornerRadius::ZERO, Color32::from_black_alpha(200));
            }
        }
        if hot || self.seek_drag.is_some() {
            let knob = pos2(x_of(shown), track.center().y);
            p.circle_filled(knob, 7.0, TEXT);
            p.circle_stroke(knob, 9.0, Stroke::new(2.0, CYAN.gamma_multiply(0.5)));
        }

        // Hover readout: time (and chapter) above the pointer.
        if let Some(pos) = resp.hover_pos().or(resp.interact_pointer_pos()) {
            let t = t_of(pos.x);
            let chapter = self.s.chapters.iter().rev().find(|(ct, _)| *ct <= t).map(|(_, n)| n.clone()).filter(|n| !n.is_empty());
            let label = match chapter {
                Some(c) => format!("{}  ·  {c}", fmt_time(t)),
                None => fmt_time(t),
            };
            let fg = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("vexel_seek_tip")));
            // Hover mark on the track.
            p.rect_filled(Rect::from_center_size(pos2(pos.x.clamp(track.left(), track.right()), track.center().y), vec2(2.0, thick + 8.0)), CornerRadius::same(1), Color32::from_white_alpha(170));
            if self.previews.active() {
                // Preview card: frame + time · chapter, floating above the controls.
                let tex = self.previews.at(t).cloned();
                let (iw, ih) = tex.as_ref().map(|t| t.resolution().map(|v| v as f32)).map(|[w, h]| (w, h)).unwrap_or((16.0, 9.0));
                let k = (232.0 / iw).min(174.0 / ih);
                let img_size = vec2(iw * k, ih * k);
                let mut job = egui::text::LayoutJob::simple_singleline(label, theme::bold(13.5), TEXT);
                job.wrap = egui::text::TextWrapping::truncate_at_width(img_size.x.max(180.0));
                let galley = ui.fonts_mut(|f| f.layout_job(job));
                let card_w = img_size.x.max(galley.size().x + 16.0) + 12.0;
                let card_size = vec2(card_w, img_size.y + 12.0 + 26.0);
                let screen_r = ui.ctx().content_rect();
                let x = pos.x.clamp(screen_r.left() + 8.0 + card_size.x / 2.0, screen_r.right() - 8.0 - card_size.x / 2.0);
                let card = Rect::from_center_size(pos2(x, rect.top() - 26.0 - card_size.y / 2.0), card_size);
                fg.rect_filled(card.expand(4.0), CornerRadius::same(18), Color32::from_black_alpha(70));
                fg.rect_filled(card, CornerRadius::same(14), Color32::from_rgba_premultiplied(14, 16, 26, 242));
                let img = Rect::from_center_size(pos2(card.center().x, card.top() + 6.0 + img_size.y / 2.0), img_size);
                match &tex {
                    Some(tex) => chapters::paint_thumb(&fg, img, tex, 9),
                    None => {
                        fg.rect_filled(img, CornerRadius::same(9), Color32::from_rgb(20, 22, 34));
                        icons::draw(&fg, Rect::from_center_size(img.center(), Vec2::splat(28.0)), Icon::Film, MUTED);
                    }
                }
                fg.rect_stroke(card, CornerRadius::same(14), Stroke::new(1.0, VIOLET.gamma_multiply(0.6)), StrokeKind::Inside);
                fg.galley(pos2(card.center().x - galley.size().x / 2.0, img.bottom() + 5.0), galley, TEXT);
            } else {
                let galley = ui.painter().layout_no_wrap(label, theme::bold(13.0), TEXT);
                let size = galley.size() + vec2(18.0, 10.0);
                let x = pos.x.clamp(rect.left() + size.x / 2.0, rect.right() - size.x / 2.0);
                let bubble = Rect::from_center_size(pos2(x, rect.top() - 22.0), size);
                fg.rect_filled(bubble, CornerRadius::same(8), Color32::from_rgba_premultiplied(14, 16, 26, 235));
                fg.rect_stroke(bubble, CornerRadius::same(8), Stroke::new(1.0, VIOLET.gamma_multiply(0.6)), StrokeKind::Inside);
                fg.galley(bubble.center() - galley.size() / 2.0, galley, TEXT);
            }
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        // Scrubbing: fast keyframe seeks while dragging, exact seek on release.
        let now = ui.input(|i| i.time);
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.drag_started() {
                let t = t_of(pos.x);
                self.seek_drag = Some(t);
                if now - self.last_drag_seek > 0.08 {
                    self.last_drag_seek = now;
                    self.cmd(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
                }
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            let t = resp.interact_pointer_pos().map(|p| t_of(p.x)).or(self.seek_drag);
            if let Some(t) = t {
                self.cmd(&["seek", &format!("{t:.3}"), "absolute+exact"]);
                self.s.time = t;
            }
            self.seek_drag = None;
        }
    }

    fn volume(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(vec2(104.0, 28.0), Sense::click_and_drag());
        let p = ui.painter();
        let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 8.0, 4.0));
        let vmax = self.lib.settings.volume_max;
        let frac = (self.s.volume / vmax).clamp(0.0, 1.0) as f32;
        p.rect_filled(track, CornerRadius::same(2), Color32::from_white_alpha(28));
        // 100% mark: anything past it is boost.
        let hundred = track.left() + track.width() * (100.0 / vmax) as f32;
        if vmax > 100.0 {
            p.rect_filled(Rect::from_center_size(pos2(hundred, track.center().y), vec2(2.0, 8.0)), CornerRadius::ZERO, Color32::from_white_alpha(60));
        }
        let fill = Rect::from_min_max(track.min, pos2(track.left() + track.width() * frac, track.bottom()));
        let alpha = if self.s.mute { 0.35 } else { 1.0 };
        theme::gradient_bar(p, fill, track, alpha);
        if resp.hovered() || resp.dragged() {
            p.circle_filled(pos2(fill.right(), track.center().y), 6.0, TEXT);
        }
        // Follows the pointer from the moment it's pressed, not only once it's dragged or released.
        if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.clicked()) {
            let v = (((pos.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64 * vmax).round();
            if v != self.s.volume {
                self.set("volume", &format!("{v}"));
                self.s.volume = v;
            }
            self.volume_set_at = ui.input(|i| i.time);
            if self.s.mute {
                self.set("mute", "no");
            }
        }
        let resp = resp.on_hover_text(format!("Volume {:.0}%  (scroll or ↑/↓)", self.s.volume));
        let _ = resp;
        let icon = if self.s.mute || self.s.volume < 0.5 {
            Icon::Muted
        } else {
            Icon::Volume(if self.s.volume < 40.0 { 0 } else if self.s.volume < 90.0 { 1 } else { 2 })
        };
        if icon_button(ui, icon, 34.0, if self.s.volume > 100.0 && !self.s.mute { AMBER } else { TEXT }).on_hover_text("Mute (M)").clicked() {
            self.cmd(&["cycle", "mute"]);
        }
    }

    // ───────────────────────────── Screens & overlays ─────────────────────────────

    fn home(&mut self, ui: &mut Ui, screen: Rect) {
        let ctx = ui.ctx().clone();
        let logo = self.logo(&ctx);
        let painter = ui.painter().clone();
        let p = &painter;
        let c = screen.center() - vec2(0.0, 30.0);
        theme::glow(p, c + vec2(-120.0, -40.0), 420.0, VIOLET, 1.0);
        theme::glow(p, c + vec2(160.0, 60.0), 360.0, CYAN, 0.8);
        p.image(logo.id(), Rect::from_center_size(c - vec2(0.0, 90.0), Vec2::splat(96.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let word = p.layout_no_wrap("V E X E L".into(), theme::bold(34.0), TEXT);
        p.galley(c - vec2(word.size().x / 2.0, 20.0), word, TEXT);
        p.text(c + vec2(0.0, 40.0), Align2::CENTER_CENTER, "Drop a video anywhere, or", theme::font(15.0), DIM);

        // Two pills side by side: open a file now, or build a library from folders.
        let width_of = |t: &str| p.layout_no_wrap(t.to_string(), theme::bold(14.5), TEXT).size().x + 58.0;
        let gap = 12.0;
        let row_w = width_of("Open media") + gap + width_of("Open link") + gap + width_of("Add folder");
        let row = Rect::from_center_size(c + vec2(0.0, 92.0), vec2(row_w, 42.0));
        theme::glow(p, row.left_center() + vec2(width_of("Open media") / 2.0, 0.0), 150.0, VIOLET, 0.7);
        let (mut open, mut add, mut link) = (false, false, false);
        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
        row_ui.spacing_mut().item_spacing.x = gap;
        open |= home::pill(&mut row_ui, Icon::Open, "Open media", true).clicked();
        link |= home::pill(&mut row_ui, Icon::Globe, "Open link", false).clicked();
        add |= home::pill(&mut row_ui, Icon::FolderPlus, "Add folder", false).clicked();
        if open {
            self.open_dialog();
        }
        if add {
            self.add_folder();
        }
        if link {
            self.open_url_dialog();
        }
        p.text(c + vec2(0.0, 140.0), Align2::CENTER_CENTER, "Add the folders where your movies and shows live to build your library", theme::font(13.0), MUTED);
        let hints = "Space play / pause   ·   ← → seek   ·   ↑ ↓ volume   ·   F full screen   ·   O open   ·   Ctrl+V paste a link";
        p.text(pos2(screen.center().x, screen.bottom() - 34.0), Align2::CENTER_CENTER, hints, theme::font(12.5), MUTED);
    }

    fn error_screen(&mut self, ui: &mut Ui, screen: Rect, e: &str) {
        let p = ui.painter();
        let c = screen.center();
        p.text(c - vec2(0.0, 20.0), Align2::CENTER_CENTER, "Vexel can't start its video engine", theme::bold(22.0), TEXT);
        p.text(c + vec2(0.0, 14.0), Align2::CENTER_CENTER, e, theme::font(14.0), RED);
        p.text(c + vec2(0.0, 44.0), Align2::CENTER_CENTER, "libmpv-2.dll must sit next to vexel.exe.", theme::font(13.0), DIM);
    }

    fn draw_osd(&mut self, ctx: &egui::Context, screen: Rect, now: f64, bars: f32) {
        let Some((text, start)) = self.osd.as_mut() else { return };
        if *start == 0.0 {
            *start = now;
        }
        let age = now - *start;
        let life = 1.4;
        if age > life {
            self.osd = None;
            return;
        }
        let alpha = if age < 0.12 { age / 0.12 } else if age > life - 0.35 { (life - age) / 0.35 } else { 1.0 } as f32;
        let p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("vexel_osd")));
        let galley = p.layout_no_wrap(text.clone(), theme::bold(17.0), TEXT);
        let size = galley.size() + vec2(32.0, 16.0);
        let y = screen.top() + 10.0 + 46.0 * bars + 24.0 + size.y / 2.0;
        let r = Rect::from_center_size(pos2(screen.center().x, y), size);
        p.rect_filled(r, CornerRadius::same(12), GLASS.gamma_multiply(alpha));
        p.rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0, VIOLET.gamma_multiply(0.5 * alpha)), StrokeKind::Inside);
        p.galley(r.center() - galley.size() / 2.0, galley, TEXT.gamma_multiply(alpha));
        ctx.request_repaint();
    }

    /// "Resumed at 12:34 · Start over" for a few seconds after resuming.
    fn resume_chip(&mut self, ctx: &egui::Context, bar: Rect, now: f64) {
        let Some((pos, shown)) = self.resumed else { return };
        if self.s.loading {
            return;
        }
        if shown == 0.0 {
            self.resumed = Some((pos, now));
            return;
        }
        let age = now - shown;
        if age > 7.0 || !self.has_media() {
            self.resumed = None;
            return;
        }
        let a = ((7.0 - age) / 0.4).clamp(0.0, 1.0).min((age / 0.2).clamp(0.0, 1.0)) as f32;
        let mut start_over = false;
        egui::Area::new(Id::unique("vexel_resume")).order(Order::Foreground).fixed_pos(pos2(bar.left() + 4.0, bar.top() - 52.0)).show(ctx, |ui| {
            ui.set_opacity(a);
            Frame::new().fill(GLASS).stroke(Stroke::new(1.0, VIOLET.gamma_multiply(0.6))).corner_radius(CornerRadius::same(18)).inner_margin(Margin::symmetric(14, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Resumed at {}", fmt_time(pos))).font(theme::bold(14.0)).color(TEXT));
                    ui.add_space(6.0);
                    let b = ui.add(egui::Label::new(egui::RichText::new("Start over").font(theme::bold(14.0)).color(CYAN)).sense(Sense::click()));
                    if b.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        start_over = true;
                    }
                });
            });
        });
        ctx.request_repaint();
        if start_over {
            self.cmd(&["seek", "0", "absolute+exact"]);
            self.resumed = None;
        }
    }

    fn drop_files(&mut self, ctx: &egui::Context) {
        let mut dropped: Vec<String> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| Some(f.path().to_string_lossy().into_owned())).collect());
        // Subtitle files dropped on a playing video are loaded as subtitles.
        let (subs, rest): (Vec<String>, Vec<String>) = dropped.into_iter().partition(|p| library::is_subtitle(std::path::Path::new(p)));
        dropped = rest;
        if !subs.is_empty() {
            if self.has_media() {
                for s in &subs {
                    self.add_subtitle(s);
                }
            } else if dropped.is_empty() {
                self.toast("Open a video first, then drop subtitles onto it");
            }
        }
        if let Some(first) = dropped.first() {
            self.open(first);
            for more in &dropped[1..] {
                self.cmd(&["loadfile", more, "append"]);
            }
            if dropped.len() > 1 {
                self.toast(format!("Queued {} more", dropped.len() - 1));
            }
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context, screen: Rect) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let a = ctx.animate_bool_with_time(Id::unique("vexel_drop"), hovering, 0.15);
        if a <= 0.01 {
            return;
        }
        let p = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("vexel_drop_layer")));
        p.rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha((150.0 * a) as u8));
        let inner = screen.shrink(28.0);
        p.rect_stroke(inner, CornerRadius::same(24), Stroke::new(2.0, CYAN.gamma_multiply(a)), StrokeKind::Inside);
        p.text(inner.center(), Align2::CENTER_CENTER, "Drop to play", theme::bold(28.0), TEXT.gamma_multiply(a));
    }
}

// ───────────────────────────── Widgets ─────────────────────────────

/// Frosted glass capsule filling `rect`.
fn glass(ui: &mut Ui, rect: Rect, radius: u8, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(GLASS)
        // A faint, soft lift off the video (no hard-edged slab underneath).
        .shadow(egui::epaint::Shadow { offset: [0, 2], blur: 14, spread: 0, color: Color32::from_black_alpha(36) })
        .stroke(theme::hairline())
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(Margin::symmetric(14, 6))
        .show(ui, |ui| {
            ui.set_min_size(rect.size() - vec2(28.0, 12.0));
            ui.set_max_size(rect.size() - vec2(28.0, 12.0));
            add(ui);
        });
}

fn icon_button(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    if hover > 0.0 {
        ui.painter().circle_filled(rect.center(), size / 2.0, Color32::from_white_alpha((22.0 * hover) as u8));
    }
    icons::draw(ui.painter(), rect.shrink(size * 0.2), icon, color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// One line of text in `width`: as is when it fits, otherwise scrolling left on a loop
/// (a pause at the start of each pass, then the text slides by and follows itself round).
fn marquee(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32, width: f32, animate: bool) {
    const SPEED: f32 = 40.0; // px per second
    const PAUSE: f64 = 2.0; // seconds at rest before each pass
    const GAP: f32 = 48.0; // between the end and the next copy
    let width = width.max(0.0);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let (rect, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    if width < 8.0 {
        return;
    }
    let y = rect.center().y - galley.size().y / 2.0;
    if galley.size().x <= width {
        ui.painter().galley(pos2(rect.left(), y), galley, color);
        return;
    }
    let lap = galley.size().x + GAP;
    let cycle = PAUSE + (lap / SPEED) as f64;
    let t = ui.input(|i| i.time) % cycle;
    let offset = if t < PAUSE { 0.0 } else { ((t - PAUSE) as f32 * SPEED).min(lap) };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.galley(pos2(rect.left() - offset, y), galley.clone(), color);
    painter.galley(pos2(rect.left() - offset + lap, y), galley, color);
    if animate {
        ui.ctx().request_repaint();
    }
}

fn window_button(ui: &mut Ui, icon: Icon, accent: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 30.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    if accent == GREEN {
        // Always tinted: it's news (an update), not a tool.
        ui.painter().rect_filled(rect, CornerRadius::same(8), GREEN.gamma_multiply(0.16 + 0.14 * hover));
    } else if hover > 0.0 {
        let fill = if accent == RED { RED.gamma_multiply(0.85 * hover) } else { Color32::from_white_alpha((20.0 * hover) as u8) };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    }
    let color = if accent == RED { theme::lerp_color(DIM, Color32::WHITE, hover) } else { accent };
    icons::draw(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), icon, color);
    resp
}

fn play_button(ui: &mut Ui, paused: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let p = ui.painter();
    theme::glow(p, rect.center(), 34.0 + hover * 6.0, VIOLET, 0.7 + hover * 0.5);
    // Gradient disc: a gradient bar as tall as it is wide is a circle with round caps.
    theme::gradient_bar(p, Rect::from_center_size(rect.center(), vec2(44.0, 44.0)), rect, 1.0);
    icons::draw(p, Rect::from_center_size(rect.center() + vec2(if paused { 1.5 } else { 0.0 }, 0.0), Vec2::splat(22.0)), if paused { Icon::Play } else { Icon::Pause }, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn spinner(p: &egui::Painter, c: Pos2, r: f32, t: f32) {
    let start = t * 5.0;
    let n = 28;
    for i in 0..n {
        let k = i as f32 / n as f32;
        let a0 = start + k * 4.4;
        let a1 = start + (k + 1.0 / n as f32) * 4.4;
        let col = theme::lerp_color(VIOLET, CYAN, k).gamma_multiply(0.25 + 0.75 * k);
        p.line_segment([c + vec2(a0.cos(), a0.sin()) * r, c + vec2(a1.cos(), a1.sin()) * r], Stroke::new(3.5, col));
    }
}

impl eframe::App for VexelApp {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.frame(ui, frame);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    /// Debug builds with VEXEL_DEBUG: drop "pointer left" events. Scripted UI tests post
    /// mouse messages while the real cursor is elsewhere, and Windows answers each with
    /// an immediate WM_MOUSELEAVE that would cancel the synthetic hover/click.
    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if std::env::var_os("VEXEL_DEBUG").is_some() {
            raw.events.retain(|e| !matches!(e, egui::Event::PointerGone));
        }
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.leave_current_with(true);
        if let Some(w) = self.window_state() {
            self.lib.window = Some(w);
        }
        self.lib.save();
        if let (Some(r), Some(gl)) = (self.renderer.take(), gl) {
            r.destroy(gl);
        }
        self.mpv = None;
        if self.restart {
            self.restart_new_version();
        }
    }
}
