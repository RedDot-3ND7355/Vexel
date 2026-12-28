//! The Settings page: a modal over the player / library with a section sidebar.
//! Every change applies immediately (to mpv where it matters) and is saved.

use eframe::egui::{self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Order, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

use super::VexelApp;
use super::studio::{section, small_button, toggle};
use crate::icons::{self, Icon};
use crate::library::{self, Settings};
use crate::mpv::Mpv;
use crate::theme::{self, *};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    General,
    Video,
    Audio,
    Subtitles,
    Library,
    Shortcuts,
    About,
}

const PAGES: [(Page, &str); 7] = [
    (Page::General, "General"),
    (Page::Video, "Video"),
    (Page::Audio, "Audio"),
    (Page::Subtitles, "Subtitles"),
    (Page::Library, "Library"),
    (Page::Shortcuts, "Shortcuts"),
    (Page::About, "About"),
];

pub const DECODERS: [(&str, &str); 6] = [
    ("auto-safe", "Automatic (recommended)"),
    ("d3d11va", "GPU · Direct3D 11"),
    ("dxva2", "GPU · DXVA2 (older GPUs)"),
    ("vulkan", "GPU · Vulkan"),
    ("nvdec", "GPU · NVIDIA NVDEC"),
    ("no", "CPU · software decoding"),
];

pub const LANGS: [(&str, &str); 16] = [
    ("", "Whatever the file prefers"),
    ("eng,en", "English"),
    ("jpn,ja", "Japanese"),
    ("fre,fra,fr", "French"),
    ("ger,deu,de", "German"),
    ("spa,es", "Spanish"),
    ("ita,it", "Italian"),
    ("por,pt", "Portuguese"),
    ("rus,ru", "Russian"),
    ("kor,ko", "Korean"),
    ("chi,zho,zh", "Chinese"),
    ("dut,nld,nl", "Dutch"),
    ("pol,pl", "Polish"),
    ("swe,sv", "Swedish"),
    ("ara,ar", "Arabic"),
    ("hin,hi", "Hindi"),
];

/// mpv scaler settings for the three picture-quality levels.
fn quality_opts(q: u8) -> [(&'static str, &'static str); 3] {
    match q {
        0 => [("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear")],
        2 => [("scale", "ewa_lanczossharp"), ("cscale", "ewa_lanczossharp"), ("dscale", "mitchell")],
        _ => [("scale", "lanczos"), ("cscale", "lanczos"), ("dscale", "hermite")],
    }
}

/// Human name for mpv's `hwdec-current`.
pub fn decoder_name(current: &str) -> String {
    match current {
        "" | "no" => "CPU (software)".into(),
        s if s.starts_with("d3d11va") => "GPU · Direct3D 11".into(),
        s if s.starts_with("dxva2") => "GPU · DXVA2".into(),
        s if s.starts_with("vulkan") => "GPU · Vulkan".into(),
        s if s.starts_with("nvdec") || s.starts_with("cuda") => "GPU · NVIDIA NVDEC".into(),
        s => format!("GPU · {s}"),
    }
}

/// Audio outputs as (mpv name, description); "auto" first.
pub fn audio_devices(m: &Mpv) -> Vec<(String, String)> {
    let n = m.get_f64("audio-device-list/count").unwrap_or(0.0) as usize;
    let mut out: Vec<(String, String)> = (0..n)
        .filter_map(|i| {
            let name = m.get_str(&format!("audio-device-list/{i}/name"))?;
            let desc = m.get_str(&format!("audio-device-list/{i}/description")).unwrap_or_else(|| name.clone());
            Some((name, desc))
        })
        // WASAPI endpoints only: mpv also lists other backends ("openal") that just
        // repeat the default device.
        .filter(|(name, _)| name.starts_with("wasapi/"))
        .collect();
    out.insert(0, ("auto".into(), "System default".into()));
    out
}

/// Pushes settings into mpv: everything (`old` = None) or only what changed.
pub fn apply(m: &Mpv, old: Option<&Settings>, s: &Settings) {
    let changed = |f: fn(&Settings) -> String| old.is_none_or(|o| f(o) != f(s));
    if changed(|s| s.hwdec.clone()) {
        m.set("hwdec", &s.hwdec);
    }
    if changed(|s| s.quality.to_string()) {
        for (k, v) in quality_opts(s.quality) {
            m.set(k, v);
        }
    }
    if changed(|s| s.deband.to_string()) {
        m.set("deband", if s.deband { "yes" } else { "no" });
    }
    if changed(|s| s.volume_max.to_string()) {
        m.set("volume-max", &format!("{}", s.volume_max));
    }
    if changed(|s| s.alang.clone()) {
        m.set("alang", &s.alang);
    }
    if changed(|s| s.slang.clone()) {
        m.set("slang", &s.slang);
    }
    if changed(|s| s.folder_art.to_string()) {
        m.set("cover-art-whitelist", library::cover_whitelist(s.folder_art));
    }
    if changed(|s| s.sub_files.to_string()) {
        m.set("sub-auto", if s.sub_files { "fuzzy" } else { "no" });
    }
    if changed(|s| s.exclusive.to_string()) {
        m.set("audio-exclusive", if s.exclusive { "yes" } else { "no" });
    }
    if changed(|s| s.audio_device.clone()) {
        // A device that's gone (unplugged headset) falls back to the default until it's back.
        let present = s.audio_device == "auto" || audio_devices(m).iter().any(|(n, _)| *n == s.audio_device);
        m.set("audio-device", if present { &s.audio_device } else { "auto" });
    }
    m.set("screenshot-jpeg-quality", "92");
}

impl Page {
    /// Debug builds: `VEXEL_SETTINGS=<page>` opens Settings there (for screenshots).
    #[cfg(debug_assertions)]
    pub fn from_name(name: &str) -> Option<Page> {
        PAGES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(p, _)| *p)
    }
}

impl VexelApp {
    pub(super) fn open_settings(&mut self) {
        self.close_panels();
        self.settings_open = true;
        // Nothing behind the modal (the library search box) keeps the keyboard.
        self.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.confirm_clear = -10.0;
        if let Some(m) = &self.mpv {
            self.audio_devices = audio_devices(m);
        }
    }

    pub(super) fn settings_page(&mut self, ctx: &egui::Context, screen: Rect) {
        let pop = self.pop("settings", self.settings_open);
        if !self.settings_open {
            return;
        }
        let before = self.lib.settings.clone();
        let mut close = false;
        // Dim everything below; a click outside the card closes it.
        egui::Area::new(Id::unique("vexel_settings_dim")).order(Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((160.0 * pop) as u8));
            close |= resp.clicked();
        });
        let top = screen.top() + 66.0;
        let size = vec2((screen.width() - 48.0).min(900.0), (screen.bottom() - top - 20.0).min(640.0)).max(vec2(320.0, 240.0));
        let card = Rect::from_min_size(pos2(screen.center().x - size.x / 2.0, top + ((screen.bottom() - top - 20.0 - size.y) / 2.0).max(0.0) + (1.0 - pop) * 18.0), size);
        let logo = self.logo(ctx);
        egui::Area::new(Id::unique("vexel_settings")).order(Order::Foreground).fixed_pos(card.min).show(ctx, |ui| {
            ui.set_opacity(pop);
            let p = ui.painter().clone();
            p.rect_filled(card.translate(vec2(0.0, 10.0)).expand(4.0), CornerRadius::same(24), Color32::from_black_alpha(90));
            p.rect_filled(card, CornerRadius::same(20), Color32::from_rgb(11, 13, 22));
            p.rect_stroke(card, CornerRadius::same(20), Stroke::new(1.0, GLASS_EDGE), StrokeKind::Inside);
            theme::glow(&p, card.left_top() + vec2(60.0, 40.0), 160.0, VIOLET, 0.35);
            ui.allocate_rect(card, Sense::hover());

            // Sidebar.
            let side_w = if card.width() < 620.0 { 150.0 } else { 200.0 };
            let side = Rect::from_min_size(card.min + vec2(14.0, 16.0), vec2(side_w - 14.0, card.height() - 32.0));
            let mut s = ui.new_child(UiBuilder::new().max_rect(side).layout(Layout::top_down(Align::Min)));
            s.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(egui::Image::new(&logo).fit_to_exact_size(Vec2::splat(22.0)));
                ui.label(egui::RichText::new("Settings").font(theme::bold(19.0)).color(TEXT));
            });
            s.add_space(14.0);
            for (page, name) in PAGES {
                if nav_row(&mut s, name, page == self.settings_page) {
                    self.settings_page = page;
                    self.confirm_clear = -10.0;
                    if page == Page::Audio {
                        if let Some(m) = &self.mpv {
                            self.audio_devices = audio_devices(m);
                        }
                    }
                }
            }
            p.line_segment([pos2(card.left() + side_w + 8.0, card.top() + 16.0), pos2(card.left() + side_w + 8.0, card.bottom() - 16.0)], Stroke::new(1.0, GLASS_EDGE));

            // Close button.
            let x = Rect::from_center_size(pos2(card.right() - 28.0, card.top() + 28.0), Vec2::splat(30.0));
            let xr = ui.interact(x, Id::unique("vexel_settings_close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Close (Esc)");
            if xr.hovered() {
                p.circle_filled(x.center(), 15.0, Color32::from_white_alpha(18));
            }
            icons::draw(&p, x.shrink(8.0), Icon::Close, if xr.hovered() { TEXT } else { DIM });
            close |= xr.clicked();

            // Page.
            let body = Rect::from_min_max(pos2(card.left() + side_w + 28.0, card.top() + 18.0), pos2(card.right() - 52.0, card.bottom() - 12.0));
            let mut b = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt(("vexel_settings_scroll", self.settings_page as u8)).auto_shrink([false, false]).show(&mut b, |ui| {
                ui.set_width(body.width() - 10.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                match self.settings_page {
                    Page::General => self.page_general(ui),
                    Page::Video => self.page_video(ui),
                    Page::Audio => self.page_audio(ui),
                    Page::Subtitles => self.page_subtitles(ui),
                    Page::Library => self.page_library(ui),
                    Page::Shortcuts => self.page_shortcuts(ui),
                    Page::About => self.page_about(ui, &logo),
                }
                ui.add_space(16.0);
            });
        });
        if close {
            self.settings_open = false;
        }
        self.settings_changed(&before);
    }

    fn settings_changed(&mut self, old: &Settings) {
        if *old == self.lib.settings {
            return;
        }
        let new = self.lib.settings.clone();
        self.thumbs.set_folder_art(new.folder_art);
        if let Some(m) = &self.mpv {
            apply(m, Some(old), &new);
            if old.exclusive != new.exclusive && self.has_media() {
                let _ = m.command(&["ao-reload"]);
            }
        }
        if self.s.volume > new.volume_max {
            self.set("volume", &format!("{}", new.volume_max));
        }
        self.lib.save();
    }

    fn page_general(&mut self, ui: &mut Ui) {
        heading(ui, "General", "How Vexel behaves while you watch.");
        let st = &mut self.lib.settings;
        section(ui, "PLAYBACK");
        toggle(ui, "Resume where you left off", "Pick up at the same spot next time you open a file", &mut st.resume);
        toggle(ui, "Full screen when a video starts", "Jump straight to full screen whenever you open something", &mut st.fullscreen_on_play);
        toggle(ui, "Play the next file automatically", "When an episode ends, count down and play the next one in its folder", &mut st.autoplay_next);
        if let Some(i) = chips_row(ui, "When a video ends", "When there's nothing up next", &["Stay on last frame", "Back to library"], st.home_at_end as usize) {
            st.home_at_end = i == 1;
        }
        let steps = [5.0, 10.0, 15.0, 30.0];
        if let Some(i) = chips_row(ui, "Arrow keys skip", "← and → (Shift for a whole minute)", &["5 s", "10 s", "15 s", "30 s"], pick(&steps, st.seek_step)) {
            st.seek_step = steps[i];
        }
        section(ui, "INTERFACE");
        let hides = [1.5, 2.5, 4.0, 6.0];
        if let Some(i) = chips_row(ui, "Hide controls after", "While playing, with the mouse still", &["1.5 s", "2.5 s", "4 s", "6 s"], pick(&hides, st.hide_after)) {
            st.hide_after = hides[i];
        }
        toggle(ui, "Show time remaining", "−0:42 instead of the total length (or click the time)", &mut st.show_remaining);
        toggle(ui, "Open files in this window", "Opening a file from Explorer while Vexel runs plays it here, not in a new window", &mut st.one_window);
        toggle(ui, "Timeline previews", "Thumbnails when you hover the timeline (a little CPU in the background)", &mut st.previews);
    }

    fn page_video(&mut self, ui: &mut Ui) {
        heading(ui, "Video", "Decoding, picture quality and screenshots.");
        section(ui, "DECODING");
        let current = self.lib.settings.hwdec.clone();
        if let Some(v) = dropdown_row(ui, "Video decoder", "Graphics card (GPU) or processor (CPU)", "hwdec", &DECODERS.map(|(k, v)| (k.to_string(), v.to_string())), &current, 250.0) {
            self.lib.settings.hwdec = v;
        }
        let now = if self.has_media() && self.s.width > 0.0 {
            let cur = self.mpv.as_ref().and_then(|m| m.get_str("hwdec-current")).unwrap_or_default();
            format!("Decoding this video with: {}", decoder_name(&cur))
        } else {
            "Applies to what's playing right away.".into()
        };
        note(ui, &now);
        note(ui, "CPU decoding keeps the GPU free (handy for games or streaming on a strong CPU); GPU decoding is lightest overall.");
        section(ui, "PICTURE");
        let st = &mut self.lib.settings;
        if let Some(i) = chips_row(ui, "Scaling quality", "Fast is lightest on the GPU, High is sharpest", &["Fast", "Balanced", "High"], st.quality.min(2) as usize) {
            st.quality = i as u8;
        }
        toggle(ui, "Smooth colour banding", "Removes stair-step bands in skies and dark scenes", &mut st.deband);
        section(ui, "SCREENSHOTS");
        let fmt = if st.shot_format == "jpg" { 1 } else { 0 };
        if let Some(i) = chips_row(ui, "Format", "PNG is lossless, JPEG is much smaller", &["PNG", "JPEG"], fmt) {
            st.shot_format = if i == 1 { "jpg".into() } else { "png".into() };
        }
        let dir = self.shot_dir();
        let custom = self.lib.settings.shot_dir.is_some();
        let mut action = 0;
        row(ui, "Folder", &dir.to_string_lossy(), if custom { 190.0 } else { 110.0 }, |ui| {
            if small_button(ui, Icon::Open, "Change…").clicked() {
                action = 1;
            }
            if custom && small_button(ui, Icon::Close, "Reset").clicked() {
                action = 2;
            }
        });
        match action {
            1 => {
                if let Some(d) = rfd::FileDialog::new().set_title("Save screenshots to").set_directory(&dir).pick_folder() {
                    self.lib.settings.shot_dir = Some(d.to_string_lossy().into_owned());
                }
            }
            2 => self.lib.settings.shot_dir = None,
            _ => {}
        }
    }

    fn page_audio(&mut self, ui: &mut Ui) {
        heading(ui, "Audio", "Where the sound goes and how it's picked.");
        section(ui, "OUTPUT");
        let mut devices = self.audio_devices.clone();
        let cur = self.lib.settings.audio_device.clone();
        if !devices.iter().any(|(n, _)| *n == cur) {
            devices.push((cur.clone(), "Saved device (not connected)".into()));
        }
        if let Some(v) = dropdown_row(ui, "Output device", "Speakers, headphones, HDMI…", "audio-device", &devices, &cur, 300.0) {
            self.lib.settings.audio_device = v;
        }
        let st = &mut self.lib.settings;
        toggle(ui, "Exclusive mode", "Bit-perfect output: Vexel takes over the device, other apps go quiet", &mut st.exclusive);
        let maxes = [100.0, 150.0, 200.0];
        if let Some(i) = chips_row(ui, "Volume boost limit", "How far past 100% the volume can go", &["100%", "150%", "200%"], pick(&maxes, st.volume_max)) {
            st.volume_max = maxes[i];
        }
        section(ui, "LANGUAGE & SOUND");
        let langs = LANGS.map(|(k, v)| (k.to_string(), v.to_string()));
        let cur = st.alang.clone();
        if let Some(v) = dropdown_row(ui, "Preferred audio language", "Picked automatically when a file starts", "alang", &langs, &cur, 230.0) {
            self.lib.settings.alang = v;
        }
        let mut pitch = self.lib.pitch_correction;
        if toggle(ui, "Keep voice pitch", "No chipmunks when fast, no growl when slow", &mut pitch) {
            self.lib.pitch_correction = pitch;
            self.set("audio-pitch-correction", if pitch { "yes" } else { "no" });
            self.lib.save();
        }
        section(ui, "MUSIC");
        toggle(
            ui,
            "Use folder pictures as album art",
            "Songs without their own art use the folder's cover.jpg / folder.jpg",
            &mut self.lib.settings.folder_art,
        );
    }

    fn page_subtitles(&mut self, ui: &mut Ui) {
        heading(ui, "Subtitles", "Which subtitles show up on their own.");
        section(ui, "AUTOMATIC");
        let st = &mut self.lib.settings;
        toggle(ui, "Show subtitles automatically", "Off: subtitles only appear when you pick a track (V)", &mut st.subs_on);
        toggle(ui, "Load matching subtitle files", "Movie.srt next to Movie.mkv is added by itself", &mut st.sub_files);
        let langs = LANGS.map(|(k, v)| (k.to_string(), v.to_string()));
        let cur = st.slang.clone();
        if let Some(v) = dropdown_row(ui, "Preferred subtitle language", "Picked automatically when a file starts", "slang", &langs, &cur, 230.0) {
            self.lib.settings.slang = v;
        }
        section(ui, "LOOK & TIMING");
        note(ui, "Size, style, position and timing live in the Subtitle & audio studio: press T while a video plays.");
    }

    fn page_library(&mut self, ui: &mut Ui) {
        heading(ui, "Library", "Your folders and what Vexel remembers.");
        section(ui, "FOLDERS");
        let mut remove = None;
        if self.lib.folders.is_empty() {
            note(ui, "No folders yet. Add the folders where your movies and shows live.");
        }
        for (i, f) in self.lib.folders.iter().enumerate() {
            let name = std::path::Path::new(f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone());
            row(ui, &name, f, 100.0, |ui| {
                if ui.push_id(i, |ui| small_button(ui, Icon::Close, "Remove")).inner.clicked() {
                    remove = Some(f.clone());
                }
            });
        }
        if let Some(f) = remove {
            self.lib.folders.retain(|x| *x != f);
            self.lib.save();
            self.rescan();
        }
        ui.add_space(4.0);
        if small_button(ui, Icon::FolderPlus, "Add folder").clicked() {
            self.add_folder();
        }
        section(ui, "HISTORY");
        let n = self.lib.entries.len();
        let now = ui.input(|i| i.time);
        let confirming = now - self.confirm_clear < 4.0;
        let desc = format!("{n} file{} — progress, Continue Watching and remembered tracks", if n == 1 { "" } else { "s" });
        let mut clicked = false;
        row(ui, "Watch history", &desc, 190.0, |ui| {
            ui.add_enabled_ui(n > 0, |ui| {
                clicked = small_button(ui, Icon::Close, if confirming { "Click again to clear" } else { "Clear history" }).clicked();
            });
        });
        if clicked {
            if confirming {
                self.lib.entries.clear();
                self.lib.save();
                self.confirm_clear = -10.0;
                self.toast("Watch history cleared");
            } else {
                self.confirm_clear = now;
            }
        }
        if confirming {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
        section(ui, "STORAGE");
        if let Some(d) = library::data_dir() {
            let mut open = false;
            row(ui, "Data folder", &d.to_string_lossy(), 100.0, |ui| open = small_button(ui, Icon::Open, "Open").clicked());
            if open {
                let _ = std::fs::create_dir_all(&d);
                let _ = std::process::Command::new("explorer.exe").arg(&d).spawn();
            }
        }
    }

    fn page_shortcuts(&mut self, ui: &mut Ui) {
        heading(ui, "Shortcuts", "Everything you can do without the mouse (and a few things with it).");
        let step = format!("Skip {} s", self.lib.settings.seek_step);
        let groups: [(&str, Vec<(&str, &str)>); 5] = [
            ("PLAYBACK", vec![("Space  /  K", "Play / pause"), ("←  →", &step), ("Shift + ←  →", "Skip 1 minute"), ("J  /  L", "Skip 10 s"), (",  .", "Previous / next frame"), ("PgUp  /  PgDn", "Previous / next chapter")]),
            ("SPEED & LOOPS", vec![("[  ]", "Slower / faster"), ("=", "Normal speed"), ("Hold on video", "Play at 2× while held"), ("Ctrl + wheel", "Change speed"), ("A", "A-B loop: start, end, clear"), ("R", "Repeat this file")]),
            ("SOUND & SUBTITLES", vec![("↑  ↓  /  wheel", "Volume"), ("M", "Mute"), ("V  /  B", "Next subtitle / audio track"), ("G  /  H", "Subtitle delay −/+ 100 ms"), ("Shift + G  /  H", "Audio delay −/+ 100 ms")]),
            ("SCREENS & PANELS", vec![("F  /  Enter", "Full screen (or double-click)"), ("Esc", "Close panel / leave full screen"), ("C", "Chapters"), ("T", "Subtitle & audio studio"), ("P", "Playback panel"), ("Ctrl + ,", "Settings")]),
            ("FILES", vec![("O  /  Ctrl + O", "Open a file"), ("Ctrl + U", "Open a stream link"), ("Ctrl + V", "Play a copied link"), ("S  /  Shift + S", "Screenshot (without subtitles)"), ("Shift + wheel", "Seek (or scroll sideways)"), ("N  /  Shift + N", "Next / previous file in the folder"), ("Backspace", "Back to the library"), ("Drop files", "Play them, or add subtitles")]),
        ];
        for (title, keys) in groups {
            section(ui, title);
            for (k, what) in keys {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                let p = ui.painter();
                let g = p.layout_no_wrap(k.to_string(), theme::bold(12.5), TEXT);
                let chip = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - 11.0), vec2(g.size().x + 18.0, 22.0));
                p.rect_filled(chip, CornerRadius::same(6), Color32::from_white_alpha(14));
                p.rect_stroke(chip, CornerRadius::same(6), Stroke::new(1.0, GLASS_EDGE), StrokeKind::Inside);
                p.galley(chip.center() - g.size() / 2.0, g, TEXT);
                p.text(pos2(rect.left() + 170.0_f32.max(chip.width() + 18.0), rect.center().y), Align2::LEFT_CENTER, what, theme::font(13.5), DIM);
            }
        }
    }

    fn page_about(&mut self, ui: &mut Ui, logo: &egui::TextureHandle) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(56.0)));
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(egui::RichText::new("VEXEL").font(theme::bold(24.0)).color(TEXT).extra_letter_spacing(3.0));
                ui.label(egui::RichText::new(format!("Version {}  ·  a media player from the future", env!("CARGO_PKG_VERSION"))).font(theme::font(13.0)).color(DIM));
            });
        });
        section(ui, "UPDATES");
        toggle(ui, "Check for updates", "Asks GitHub for a newer Vexel at start and every few hours (sends only the version you have)", &mut self.lib.settings.check_updates);
        let state = self.updater.state.clone();
        let (text, color) = match &state {
            crate::update::State::Idle => ("Not checked yet".to_string(), MUTED),
            crate::update::State::Checking => ("Checking…".to_string(), DIM),
            crate::update::State::UpToDate => (format!("You have the latest version ({})", env!("CARGO_PKG_VERSION")), CYAN),
            crate::update::State::Failed { release: None, error } => (error.clone(), AMBER),
            crate::update::State::Installed => ("Installed: restarting…".to_string(), GREEN),
            _ => (format!("Vexel {} is available", self.updater.release().map(|r| r.version.as_str()).unwrap_or("")), GREEN),
        };
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(text).font(theme::font(13.5)).color(color)).wrap());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.updater.release().is_some() {
                    if small_button(ui, Icon::Update, "See what's new").clicked() {
                        self.settings_open = false;
                        self.update_open = true;
                    }
                } else if !matches!(state, crate::update::State::Checking | crate::update::State::Installed) && small_button(ui, Icon::Update, "Check now").clicked() {
                    self.updater.check();
                }
            });
        });
        section(ui, "ENGINE");
        let get = |k: &str| self.mpv.as_ref().and_then(|m| m.get_str(k)).unwrap_or_else(|| "—".into());
        let decoder = if self.has_media() && self.s.width > 0.0 { decoder_name(&get("hwdec-current")) } else { "Nothing playing".into() };
        for (k, v) in [("Playback", get("mpv-version")), ("Codecs", format!("FFmpeg {}", get("ffmpeg-version"))), ("Decoder", decoder), ("Rendering", "OpenGL".into())] {
            info_row(ui, k, &v);
        }
        section(ui, "FILES");
        if let Some(d) = library::data_dir() {
            info_row(ui, "Library", &d.join("library.json").to_string_lossy());
        }
        if let Some(d) = library::cache_dir() {
            info_row(ui, "Thumbnails", &d.to_string_lossy());
        }
        info_row(ui, "Screenshots", &self.shot_dir().to_string_lossy());
    }
}

fn pick(options: &[f64], v: f64) -> usize {
    options.iter().position(|o| (o - v).abs() < 1e-6).unwrap_or(usize::MAX)
}

fn heading(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title).font(theme::bold(22.0)).color(TEXT));
    ui.label(egui::RichText::new(sub).font(theme::font(13.5)).color(DIM));
    ui.add_space(4.0);
}

fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).font(theme::font(12.5)).color(MUTED)).wrap());
    ui.add_space(4.0);
}

fn info_row(ui: &mut Ui, key: &str, value: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let p = ui.painter();
    p.text(pos2(rect.left() + 4.0, rect.center().y), Align2::LEFT_CENTER, key, theme::font(13.5), DIM);
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_string(), theme::font(13.5), TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 120.0);
    p.galley(pos2(rect.left() + 116.0, rect.center().y - 9.0), ui.fonts_mut(|f| f.layout_job(job)), TEXT);
}

fn nav_row(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(10), VIOLET.gamma_multiply(0.2));
        let bar = Rect::from_min_size(pos2(rect.left() + 3.0, rect.top() + 10.0), vec2(3.0, 18.0));
        p.rect_filled(bar, CornerRadius::same(2), CYAN);
    } else {
        p.rect_filled(rect, CornerRadius::same(10), Color32::from_white_alpha((12.0 * hover) as u8));
    }
    p.text(pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, text, if selected { theme::bold(14.5) } else { theme::font(14.5) }, if selected { Color32::WHITE } else { DIM });
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A setting row: label (+ description) on the left, controls laid out right-to-left.
fn row(ui: &mut Ui, label: &str, desc: &str, ctrl_w: f32, add: impl FnOnce(&mut Ui)) {
    let h = if desc.is_empty() { 42.0 } else { 52.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let text_w = (rect.width() - ctrl_w - 16.0).max(60.0);
    let p = ui.painter();
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), theme::bold(14.0), TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let ly = if desc.is_empty() { rect.center().y } else { rect.top() + 16.0 };
    p.galley(pos2(rect.left() + 4.0, ly - g.size().y / 2.0), g, TEXT);
    if !desc.is_empty() {
        let mut job = egui::text::LayoutJob::simple_singleline(desc.to_string(), theme::font(12.0), DIM);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        p.galley(pos2(rect.left() + 4.0, rect.top() + 27.0), ui.fonts_mut(|f| f.layout_job(job)), DIM);
    }
    // Ends where the toggle switches end, so every control lines up on the right.
    let ctrl = Rect::from_min_max(pos2(rect.right() - 5.0 - ctrl_w, rect.top()), pos2(rect.right() - 5.0, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(ctrl).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = 6.0;
    add(&mut child);
}

/// Chips on the right of a row; returns the index clicked.
fn chips_row(ui: &mut Ui, label: &str, desc: &str, options: &[&str], current: usize) -> Option<usize> {
    let widths: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap(o.to_string(), theme::bold(13.5), TEXT).size().x + 26.0).collect();
    let total = widths.iter().sum::<f32>() + 6.0 * options.len().saturating_sub(1) as f32;
    let mut out = None;
    row(ui, label, desc, total + 2.0, |ui| {
        for (i, o) in options.iter().enumerate().rev() {
            if ui.push_id((label, i), |ui| super::studio::chip(ui, o, i == current)).inner.clicked() && i != current {
                out = Some(i);
            }
        }
    });
    out
}

/// A drop-down on the right of a row; returns the newly chosen key.
fn dropdown_row(ui: &mut Ui, label: &str, desc: &str, id: &str, options: &[(String, String)], current: &str, width: f32) -> Option<String> {
    let shown = options.iter().find(|(k, _)| k == current).map(|(_, v)| v.clone()).unwrap_or_else(|| current.to_string());
    let mut out = None;
    row(ui, label, desc, width + 4.0, |ui| {
        let w = &mut ui.visuals_mut().widgets;
        for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            s.corner_radius = CornerRadius::same(10);
        }
        w.inactive.weak_bg_fill = Color32::from_white_alpha(12);
        w.inactive.bg_stroke = Stroke::new(1.0, GLASS_EDGE);
        w.hovered.weak_bg_fill = Color32::from_white_alpha(22);
        w.hovered.bg_stroke = Stroke::new(1.0, VIOLET);
        w.open.weak_bg_fill = Color32::from_white_alpha(22);
        w.open.bg_stroke = Stroke::new(1.0, VIOLET);
        ui.spacing_mut().button_padding = vec2(12.0, 7.0);
        let r = egui::ComboBox::from_id_salt(("vexel_dd", id)).width(width).height(320.0).selected_text(egui::RichText::new(shown).font(theme::font(13.5)).color(TEXT)).show_ui(ui, |ui| {
            ui.set_min_width(width);
            for (k, v) in options {
                if ui.add(egui::Button::selectable(k == current, egui::RichText::new(v).font(theme::font(13.5)))).clicked() && k != current {
                    out = Some(k.clone());
                }
            }
        });
        // Debug builds: VEXEL_DROPDOWN=<id> opens that drop-down once (for screenshots).
        #[cfg(debug_assertions)]
        {
            static OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if std::env::var("VEXEL_DROPDOWN").is_ok_and(|d| d == id) && !OPENED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                egui::Popup::open_id(ui.ctx(), r.response.id.with("popup"));
            }
        }
        #[cfg(not(debug_assertions))]
        let _ = r;
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_names_and_picks() {
        assert_eq!(decoder_name("no"), "CPU (software)");
        assert_eq!(decoder_name("d3d11va-copy"), "GPU · Direct3D 11");
        assert_eq!(decoder_name("nvdec"), "GPU · NVIDIA NVDEC");
        assert_eq!(pick(&[5.0, 10.0], 10.0), 1);
        assert_eq!(pick(&[5.0, 10.0], 7.0), usize::MAX);
        // Old library.json files (no "settings") load with the defaults.
        let lib: library::Library = serde_json::from_str(r#"{"entries":[],"folders":[]}"#).unwrap();
        assert_eq!(lib.settings, Settings::default());
        let s: Settings = serde_json::from_str(r#"{"hwdec":"no"}"#).unwrap();
        assert_eq!((s.hwdec.as_str(), s.seek_step), ("no", 5.0));
    }
}
