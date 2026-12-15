//! Subtitle & audio studio: track pickers, live sync, subtitle styling and audio
//! effects in one glass panel. Track and delay choices are remembered per file;
//! style and effects apply everywhere.

use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, Order, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::VexelApp;
use crate::icons::{self, Icon};
use crate::library::{self, AudioFx, SubStyle};
use crate::mpv::Mpv;
use crate::theme::{self, *};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Subtitles,
    Audio,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub codec: String,
    pub external: bool,
    pub file: String,
    pub selected: bool,
    pub default: bool,
    pub forced: bool,
    pub channels: i64,
}

pub fn read_tracks(m: &Mpv) -> Vec<Track> {
    let n = m.get_str("track-list/count").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    (0..n)
        .filter_map(|i| {
            let g = |f: &str| m.get_str(&format!("track-list/{i}/{f}")).unwrap_or_default();
            let yes = |f: &str| g(f) == "yes";
            Some(Track {
                id: g("id").parse().ok()?,
                kind: g("type"),
                title: g("title"),
                lang: g("lang"),
                codec: g("codec"),
                external: yes("external"),
                file: g("external-filename"),
                selected: yes("selected"),
                default: yes("default"),
                forced: yes("forced"),
                channels: g("demux-channel-count").parse().unwrap_or(0),
            })
        })
        .collect()
}

pub fn lang_name(code: &str) -> Option<&'static str> {
    Some(match code.to_ascii_lowercase().as_str() {
        "en" | "eng" => "English",
        "fr" | "fre" | "fra" => "French",
        "de" | "ger" | "deu" => "German",
        "es" | "spa" => "Spanish",
        "it" | "ita" => "Italian",
        "pt" | "por" => "Portuguese",
        "ru" | "rus" => "Russian",
        "ja" | "jpn" => "Japanese",
        "ko" | "kor" => "Korean",
        "zh" | "chi" | "zho" => "Chinese",
        "ar" | "ara" => "Arabic",
        "nl" | "dut" | "nld" => "Dutch",
        "sv" | "swe" => "Swedish",
        "no" | "nor" | "nob" => "Norwegian",
        "da" | "dan" => "Danish",
        "fi" | "fin" => "Finnish",
        "pl" | "pol" => "Polish",
        "cs" | "cze" | "ces" => "Czech",
        "hu" | "hun" => "Hungarian",
        "el" | "gre" | "ell" => "Greek",
        "tr" | "tur" => "Turkish",
        "he" | "heb" => "Hebrew",
        "hi" | "hin" => "Hindi",
        "th" | "tha" => "Thai",
        "vi" | "vie" => "Vietnamese",
        "id" | "ind" => "Indonesian",
        "uk" | "ukr" => "Ukrainian",
        "ro" | "rum" | "ron" => "Romanian",
        _ => return None,
    })
}

fn codec_name(c: &str) -> String {
    match c {
        "subrip" => "SRT".into(),
        "ass" => "ASS".into(),
        "ssa" => "SSA".into(),
        "webvtt" => "WebVTT".into(),
        "hdmv_pgs_subtitle" => "PGS".into(),
        "dvd_subtitle" => "VobSub".into(),
        "dvb_subtitle" => "DVB".into(),
        "mov_text" => "Text".into(),
        "aac" => "AAC".into(),
        "ac3" => "Dolby Digital".into(),
        "eac3" => "Dolby Digital+".into(),
        "truehd" => "Dolby TrueHD".into(),
        "dts" => "DTS".into(),
        "mp3" => "MP3".into(),
        "flac" => "FLAC".into(),
        "opus" => "Opus".into(),
        "vorbis" => "Vorbis".into(),
        c if c.starts_with("pcm") => "PCM".into(),
        c => c.to_uppercase(),
    }
}

fn channels_name(n: i64) -> Option<String> {
    Some(match n {
        0 => return None,
        1 => "Mono".into(),
        2 => "Stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        n => format!("{n} ch"),
    })
}

impl Track {
    /// ("English", "SRT · Forced") style labels.
    pub fn labels(&self) -> (String, String) {
        let lang = lang_name(&self.lang).map(str::to_string).or_else(|| (!self.lang.is_empty()).then(|| self.lang.clone()));
        // Subtitles that came with a stream: the site's name for the track up front ("English
        // [CC]"), its file below ("eng-2.vtt") to tell same-language tracks apart.
        if self.external && crate::library::is_url(&self.file) && !self.title.is_empty() {
            let mut sub = vec![crate::library::url_file_name(&self.file)];
            if let Some(l) = lang.filter(|l| !self.title.to_lowercase().contains(&l.to_lowercase())) {
                sub.push(l);
            }
            if !self.codec.is_empty() {
                sub.push(codec_name(&self.codec));
            }
            sub.retain(|s| !s.is_empty());
            return (self.title.clone(), sub.join("  ·  "));
        }
        // External files: mpv's title is often just a fragment of the name ("srt").
        let primary = if self.external && !self.file.is_empty() {
            std::path::Path::new(&self.file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
        } else if !self.title.is_empty() {
            self.title.clone()
        } else {
            lang.clone().unwrap_or_else(|| format!("Track {}", self.id))
        };
        let mut sub = Vec::new();
        if let Some(l) = lang.filter(|l| *l != primary) {
            sub.push(l);
        }
        if !self.codec.is_empty() {
            sub.push(codec_name(&self.codec));
        }
        if let Some(c) = channels_name(self.channels).filter(|_| self.kind == "audio") {
            sub.push(c);
        }
        if self.forced {
            sub.push("Forced".into());
        }
        if self.external {
            sub.push("External".into());
        }
        (primary, sub.join("  ·  "))
    }
}

pub const PRESETS: [&str; 4] = ["Clean", "Boxed", "Cinema", "Soft"];

/// Pushes the subtitle look to mpv (global, survives file changes).
pub fn apply_sub_style(m: &Mpv, st: &SubStyle) {
    // (text colour, outline size, outline colour, shadow offset, shadow colour, boxed)
    let (color, outline, outline_color, shadow, shadow_color, boxed) = match st.preset {
        1 => ("#FFFFFFFF", 3.0, "#A0000000", 0.0, "#00000000", true),
        2 => ("#FFFFE14D", 2.4, "#FF000000", 1.0, "#80000000", false),
        3 => ("#FFFFFFFF", 1.2, "#C0000000", 2.5, "#A0000000", false),
        _ => ("#FFFFFFFF", 2.4, "#FF000000", 1.0, "#80000000", false),
    };
    m.set("sub-font", if st.preset == 3 { "Segoe UI" } else { "Segoe UI Semibold" });
    m.set("sub-color", color);
    for (new, old) in [("sub-outline-size", "sub-border-size"), ("sub-outline-color", "sub-border-color")] {
        let v = if new.ends_with("size") { format!("{outline}") } else { outline_color.to_string() };
        if !m.try_set(new, &v) {
            m.set(old, &v);
        }
    }
    m.set("sub-shadow-offset", &format!("{shadow}"));
    m.set("sub-shadow-color", shadow_color);
    if boxed {
        m.set("sub-back-color", "#A0000000");
        if !m.try_set("sub-border-style", "background-box") {
            m.set("sub-border-style", "opaque-box");
        }
    } else {
        m.set("sub-border-style", "outline-and-shadow");
    }
    m.set("sub-scale", &format!("{:.3}", st.scale));
    m.set("sub-pos", &format!("{:.1}", 100.0 - st.raise));
    m.set("sub-ass-override", if st.override_ass { "force" } else { "scale" });
}

/// Returns false when mpv rejected the filter (Night mode then stays off).
pub fn apply_audio_fx(m: &Mpv, fx: &AudioFx) -> bool {
    m.set("audio-channels", if fx.stereo { "stereo" } else { "auto-safe" });
    let ok = m.try_set("af", if fx.night { "lavfi=[dynaudnorm=f=150:g=15:p=0.9:m=8]" } else { "" });
    if !ok {
        m.set("af", "");
    }
    ok
}

enum Step {
    None,
    By(f64),
    Reset,
}

impl VexelApp {
    fn tracks_of(&self, kind: &str) -> Vec<Track> {
        self.tracks.iter().filter(|t| t.kind == kind).cloned().collect()
    }

    /// Selects a subtitle (`kind` "sub") or audio track; None = off.
    pub(super) fn select_track(&mut self, kind: &str, track: Option<&Track>) {
        let prop = if kind == "sub" { "sid" } else { "aid" };
        let value = track.map_or("no".to_string(), |t| t.id.to_string());
        self.set(prop, &value);
        if kind == "sub" {
            // A hand-loaded file gets new ids each time: remember it by file instead.
            let is_loaded_file = track.is_some_and(|t| t.external && self.prefs.sub_file.as_deref().is_some_and(|f| library::key(f) == library::key(&t.file)));
            self.prefs.sid = if is_loaded_file { None } else { Some(value) };
        } else {
            self.prefs.aid = Some(value);
        }
        self.remember_prefs();
    }

    /// V / B: next subtitle (including off) or audio track.
    pub(super) fn cycle_track(&mut self, kind: &str) {
        if !self.has_media() {
            return;
        }
        let list = self.tracks_of(kind);
        if list.is_empty() {
            self.toast(if kind == "sub" { "No subtitles" } else { "No audio tracks" });
            return;
        }
        let cur = list.iter().position(|t| t.selected);
        let mut options: Vec<Option<&Track>> = list.iter().map(Some).collect();
        if kind == "sub" {
            options.push(None);
        }
        let next = cur.map_or(0, |i| (i + 1) % options.len());
        let pick = options[next].cloned();
        self.select_track(kind, pick.as_ref());
        let label = match &pick {
            Some(t) => t.labels().0,
            None => "Off".into(),
        };
        self.toast(format!("{}: {label}", if kind == "sub" { "Subtitles" } else { "Audio" }));
    }

    pub(super) fn nudge_delay(&mut self, sub: bool, delta: f64) {
        if !self.has_media() {
            return;
        }
        let cur = if sub { self.s.sub_delay } else { self.s.audio_delay };
        self.set_delay(sub, ((cur + delta) * 1000.0).round() / 1000.0);
    }

    fn set_delay(&mut self, sub: bool, v: f64) {
        let v = v.clamp(-60.0, 60.0);
        self.set(if sub { "sub-delay" } else { "audio-delay" }, &format!("{v:.3}"));
        if sub {
            self.s.sub_delay = v;
            self.prefs.sub_delay = v;
        } else {
            self.s.audio_delay = v;
            self.prefs.audio_delay = v;
        }
        self.remember_prefs();
        self.toast(format!("{} delay {}", if sub { "Subtitle" } else { "Audio" }, fmt_delay(v)));
    }

    pub(super) fn remember_prefs(&mut self) {
        if !self.s.path.is_empty() && library::key(&self.s.path) == library::key(&self.prefs_for) {
            let (path, prefs) = (self.s.path.clone(), self.prefs.clone());
            self.lib.set_prefs(&path, &prefs);
        }
    }

    pub(super) fn add_subtitle(&mut self, path: &str) {
        match self.mpv.as_ref().map(|m| m.command(&["sub-add", path, "select"])) {
            Some(Ok(())) => {
                self.prefs.sub_file = Some(path.to_string());
                self.prefs.sid = None;
                self.remember_prefs();
                self.toast(format!("Subtitles: {}", std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()));
            }
            Some(Err(e)) => self.toast(format!("Couldn't load subtitles: {e}")),
            None => {}
        }
    }

    fn load_sub_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title("Load subtitles").add_filter("Subtitles", library::SUB_EXTS).pick_file() {
            self.add_subtitle(&p.to_string_lossy());
        }
    }

    fn load_audio_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new().set_title("Load an audio track").add_filter("Audio", library::AUDIO_EXTS).pick_file() {
            let path = p.to_string_lossy().into_owned();
            match self.mpv.as_ref().map(|m| m.command(&["audio-add", &path, "select"])) {
                Some(Ok(())) => self.toast("Audio track added"),
                Some(Err(e)) => self.toast(format!("Couldn't load audio: {e}")),
                None => {}
            }
        }
    }

    fn style_changed(&mut self) {
        if let Some(m) = &self.mpv {
            apply_sub_style(m, &self.lib.sub_style);
        }
    }

    fn fx_changed(&mut self) {
        let ok = self.mpv.as_ref().is_none_or(|m| apply_audio_fx(m, &self.lib.audio_fx));
        if !ok {
            self.lib.audio_fx.night = false;
            self.toast("Night mode isn't available in this build of libmpv");
        } else if self.lib.audio_fx.night {
            self.toast("Night mode on");
        }
    }

    pub(super) fn studio_panel(&mut self, ctx: &egui::Context, bar: Rect, vis: f32) {
        let pop = self.pop("studio", self.studio_open);
        if !self.studio_open {
            return;
        }
        if !self.has_media() {
            self.studio_open = false;
            return;
        }
        let w = 400.0;
        // Stays below the top bar even in a small window.
        let max_h = (bar.top() - 12.0 - 72.0).max(120.0);
        let resp = egui::Area::new(Id::unique("vexel_studio"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(pos2(bar.right(), bar.top() - 12.0 + (1.0 - pop) * 14.0))
            .show(ctx, |ui| {
                ui.set_opacity(vis.max(0.6) * pop);
                Frame::new().fill(GLASS).stroke(Stroke::new(1.0, GLASS_EDGE)).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (tab, label) in [(Tab::Subtitles, "Subtitles"), (Tab::Audio, "Audio")] {
                            if chip(ui, label, self.studio_tab == tab).clicked() {
                                self.studio_tab = tab;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("T").font(theme::font(12.0)).color(MUTED));
                        });
                    });
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(max_h - 60.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        match self.studio_tab {
                            Tab::Subtitles => self.subtitles_tab(ui),
                            Tab::Audio => self.audio_tab(ui),
                        }
                    });
                });
            });
        let panel = resp.response.rect;
        if let Some(p) = ctx.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }) {
            if !panel.contains(p) && !self.studio_button.contains(p) {
                self.studio_open = false;
            }
        }
    }

    fn subtitles_tab(&mut self, ui: &mut Ui) {
        section(ui, "TRACK");
        let subs = self.tracks_of("sub");
        let none_selected = !subs.iter().any(|t| t.selected);
        if track_row(ui, "Off", "", none_selected, "sub-off") {
            self.select_track("sub", None);
        }
        for t in &subs {
            let (a, b) = t.labels();
            if track_row(ui, &a, &b, t.selected, &format!("sub-{}", t.id)) {
                self.select_track("sub", Some(t));
            }
        }
        ui.add_space(4.0);
        if small_button(ui, Icon::Open, "Load subtitle file…").clicked() {
            self.load_sub_dialog();
        }

        section(ui, "SYNC");
        match stepper(ui, "Delay", self.s.sub_delay, "G / H") {
            Step::By(d) => self.nudge_delay(true, d),
            Step::Reset => self.set_delay(true, 0.0),
            Step::None => {}
        }

        section(ui, "STYLE");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, name) in PRESETS.iter().enumerate() {
                if chip(ui, name, self.lib.sub_style.preset == i).clicked() {
                    self.lib.sub_style.preset = i;
                    self.style_changed();
                }
            }
        });
        ui.add_space(4.0);
        let mut st = self.lib.sub_style.clone();
        let mut changed = slider(ui, "Size", &mut st.scale, 0.5, 2.5, |v| format!("{:.0}%", v * 100.0));
        changed |= slider(ui, "Height", &mut st.raise, 0.0, 40.0, |v| if v < 0.5 { "Bottom".into() } else { format!("+{v:.0}%") });
        changed |= toggle(ui, "Restyle styled subtitles", "Apply this look to ASS/SSA (anime) subtitles too", &mut st.override_ass);
        if changed {
            self.lib.sub_style = st;
            self.style_changed();
        }
        if self.lib.sub_style != SubStyle::default() && small_button(ui, Icon::Close, "Reset style").clicked() {
            self.lib.sub_style = SubStyle::default();
            self.style_changed();
        }
    }

    fn audio_tab(&mut self, ui: &mut Ui) {
        section(ui, "TRACK");
        let tracks = self.tracks_of("audio");
        if tracks.is_empty() {
            ui.label(egui::RichText::new("This file has no audio.").color(DIM));
        }
        for t in &tracks {
            let (a, b) = t.labels();
            if track_row(ui, &a, &b, t.selected, &format!("audio-{}", t.id)) {
                self.select_track("audio", Some(t));
            }
        }
        ui.add_space(4.0);
        if small_button(ui, Icon::Open, "Load audio file…").clicked() {
            self.load_audio_dialog();
        }

        section(ui, "SYNC");
        match stepper(ui, "Delay", self.s.audio_delay, "Shift + G / H") {
            Step::By(d) => self.nudge_delay(false, d),
            Step::Reset => self.set_delay(false, 0.0),
            Step::None => {}
        }

        section(ui, "EFFECTS");
        let mut fx = self.lib.audio_fx.clone();
        let mut changed = toggle(ui, "Night mode", "Tames loud scenes and lifts quiet dialogue", &mut fx.night);
        changed |= toggle(ui, "Stereo downmix", "Folds surround sound into two speakers or headphones", &mut fx.stereo);
        if changed {
            self.lib.audio_fx = fx;
            self.fx_changed();
        }
    }
}

pub fn fmt_delay(v: f64) -> String {
    if v.abs() < 0.0005 { "0 ms".into() } else if v.abs() < 1.0 { format!("{:+.0} ms", v * 1000.0) } else { format!("{v:+.2} s") }
}

pub(super) fn section(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(text).font(theme::bold(11.5)).color(DIM).extra_letter_spacing(1.4));
    ui.add_space(2.0);
}

pub(super) fn chip(ui: &mut Ui, text: &str, on: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::bold(13.5), TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 30.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let p = ui.painter();
    if on {
        theme::gradient_bar(p, rect, rect, 1.0);
    } else {
        p.rect_filled(rect, CornerRadius::same(15), Color32::from_white_alpha((10.0 + 14.0 * hover) as u8));
    }
    p.galley(rect.center() - galley.size() / 2.0, galley, if on { Color32::WHITE } else { TEXT });
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn small_button(ui: &mut Ui, icon: Icon, text: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::font(13.5), TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 44.0, 32.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha((8.0 + 14.0 * hover) as u8));
    p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, theme::lerp_color(GLASS_EDGE, VIOLET, hover)), StrokeKind::Inside);
    icons::draw(p, Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(15.0)), icon, CYAN);
    p.galley(pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn track_row(ui: &mut Ui, primary: &str, secondary: &str, selected: bool, id: &str) -> bool {
    let h = if secondary.is_empty() { 36.0 } else { 46.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(Id::unique(("vexel_track", id)), resp.hovered(), 0.12);
    let p = ui.painter();
    let fill = if selected { VIOLET.gamma_multiply(0.16 + 0.08 * hover) } else { Color32::from_white_alpha((12.0 * hover) as u8) };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    let dot = pos2(rect.left() + 18.0, rect.center().y);
    if selected {
        p.circle_filled(dot, 7.0, CYAN);
        p.circle_filled(dot, 2.6, Color32::from_rgb(10, 12, 20));
    } else {
        p.circle_stroke(dot, 6.5, Stroke::new(1.5, MUTED));
    }
    let x = rect.left() + 36.0;
    let w = rect.right() - x - 10.0;
    let mut job = egui::text::LayoutJob::simple_singleline(primary.to_string(), theme::bold(14.0), if selected { Color32::WHITE } else { TEXT });
    job.wrap = egui::text::TextWrapping::truncate_at_width(w);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    if secondary.is_empty() {
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, TEXT);
    } else {
        p.galley(pos2(x, rect.top() + 6.0), g, TEXT);
        let mut job = egui::text::LayoutJob::simple_singleline(secondary.to_string(), theme::font(12.0), DIM);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(pos2(x, rect.top() + 25.0), g, DIM);
    }
    resp.clicked()
}

fn stepper(ui: &mut Ui, label: &str, value: f64, keys: &str) -> Step {
    let mut out = Step::None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let p = ui.painter().clone();
    p.text(pos2(rect.left() + 4.0, rect.center().y - 7.0), Align2::LEFT_CENTER, label, theme::bold(14.0), TEXT);
    p.text(pos2(rect.left() + 4.0, rect.center().y + 10.0), Align2::LEFT_CENTER, keys, theme::font(11.5), MUTED);
    let btn = |ui: &mut Ui, r: Rect, text: &str, id: &str| -> bool {
        let resp = ui.interact(r, Id::unique(("vexel_step", label, id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(9), Color32::from_white_alpha(if resp.hovered() { 26 } else { 12 }));
        p.text(r.center(), Align2::CENTER_CENTER, text, theme::bold(15.0), TEXT);
        resp.clicked()
    };
    let plus = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(34.0, 30.0));
    let value_r = Rect::from_center_size(pos2(plus.left() - 50.0, rect.center().y), vec2(88.0, 30.0));
    let minus = Rect::from_center_size(pos2(value_r.left() - 20.0, rect.center().y), vec2(34.0, 30.0));
    if btn(ui, minus, "−", "m") {
        out = Step::By(-0.05);
    }
    if btn(ui, plus, "+", "p") {
        out = Step::By(0.05);
    }
    let zero = value.abs() < 0.0005;
    p.text(value_r.center(), Align2::CENTER_CENTER, fmt_delay(value), theme::bold(14.0), if zero { DIM } else { CYAN });
    if !zero {
        let reset = Rect::from_center_size(pos2(minus.left() - 30.0, rect.center().y), vec2(44.0, 26.0));
        let r = ui.interact(reset, Id::unique(("vexel_step_reset", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        p.text(reset.center(), Align2::CENTER_CENTER, "Reset", theme::font(12.5), if r.hovered() { TEXT } else { DIM });
        if r.clicked() {
            out = Step::Reset;
        }
    }
    out
}

fn slider(ui: &mut Ui, label: &str, value: &mut f64, min: f64, max: f64, fmt: impl Fn(f64) -> String) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let track = Rect::from_min_max(pos2(rect.left() + 86.0, rect.center().y - 2.0), pos2(rect.right() - 74.0, rect.center().y + 2.0));
    let hit = track.expand2(vec2(8.0, 12.0));
    let resp = ui.interact(hit, Id::unique(("vexel_slider", label)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked() || resp.drag_started()) {
        let f = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
        let v = min + f * (max - min);
        if (v - *value).abs() > 1e-4 {
            *value = v;
            changed = true;
        }
    }
    let p = ui.painter();
    p.text(pos2(rect.left() + 4.0, rect.center().y), Align2::LEFT_CENTER, label, theme::bold(14.0), TEXT);
    p.rect_filled(track, CornerRadius::same(2), Color32::from_white_alpha(28));
    let frac = ((*value - min) / (max - min)).clamp(0.0, 1.0) as f32;
    let x = track.left() + track.width() * frac;
    theme::gradient_bar(p, Rect::from_min_max(track.min, pos2(x, track.bottom())), track, 1.0);
    let hot = resp.hovered() || resp.dragged();
    p.circle_filled(pos2(x, track.center().y), if hot { 7.5 } else { 6.0 }, TEXT);
    p.text(pos2(rect.right() - 4.0, rect.center().y), Align2::RIGHT_CENTER, fmt(*value), theme::font(13.0), DIM);
    changed
}

pub(super) fn toggle(ui: &mut Ui, label: &str, desc: &str, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let p = ui.painter();
    p.text(pos2(rect.left() + 4.0, rect.top() + 14.0), Align2::LEFT_CENTER, label, theme::bold(14.0), TEXT);
    let mut job = egui::text::LayoutJob::simple_singleline(desc.to_string(), theme::font(12.0), DIM);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 70.0);
    p.galley(pos2(rect.left() + 4.0, rect.top() + 25.0), ui.fonts_mut(|f| f.layout_job(job)), DIM);
    let sw = Rect::from_center_size(pos2(rect.right() - 26.0, rect.center().y), vec2(42.0, 24.0));
    if t > 0.01 {
        theme::gradient_bar(p, sw, sw, t);
    }
    p.rect_filled(sw, CornerRadius::same(12), Color32::from_white_alpha((34.0 * (1.0 - t)) as u8));
    let knob = pos2(sw.left() + 12.0 + (sw.width() - 24.0) * t, sw.center().y);
    p.circle_filled(knob, 9.0, Color32::WHITE);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_labels_read_like_a_human_wrote_them() {
        let t = Track { id: 2, kind: "audio".into(), title: "Director's commentary".into(), lang: "jpn".into(), codec: "ac3".into(), channels: 6, ..Default::default() };
        assert_eq!(t.labels(), ("Director's commentary".into(), "Japanese  ·  Dolby Digital  ·  5.1".into()));
        let t = Track { id: 1, kind: "sub".into(), lang: "eng".into(), codec: "subrip".into(), forced: true, ..Default::default() };
        assert_eq!(t.labels(), ("English".into(), "SRT  ·  Forced".into()));
        let t = Track { id: 3, kind: "sub".into(), title: "srt".into(), codec: "subrip".into(), external: true, file: "C:\\Films\\Movie.en.srt".into(), ..Default::default() };
        assert_eq!(t.labels().0, "Movie.en.srt");
        let t = Track { id: 4, kind: "sub".into(), ..Default::default() };
        assert_eq!(t.labels().0, "Track 4");
        // From a stream: the site's name big, the file small.
        let t = Track { id: 5, kind: "sub".into(), title: "English [CC]".into(), lang: "en".into(), codec: "webvtt".into(), external: true, file: "https://cc.example.net/subs/eng%20full-2.vtt?t=9".into(), ..Default::default() };
        assert_eq!(t.labels(), ("English [CC]".into(), "eng full-2.vtt  ·  WebVTT".into()));
        let t = Track { id: 6, kind: "sub".into(), title: "Subtitles 2".into(), lang: "es".into(), codec: "webvtt".into(), external: true, file: "https://cc.example.net/a1b2.vtt".into(), ..Default::default() };
        assert_eq!(t.labels().1, "a1b2.vtt  ·  Spanish  ·  WebVTT");
    }

    #[test]
    fn delays() {
        assert_eq!(fmt_delay(0.0), "0 ms");
        assert_eq!(fmt_delay(0.3), "+300 ms");
        assert_eq!(fmt_delay(-0.05), "-50 ms");
        assert_eq!(fmt_delay(1.5), "+1.50 s");
    }
}
