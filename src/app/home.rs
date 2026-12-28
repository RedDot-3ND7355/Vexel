//! Library home: Continue Watching, recently played and the user's folders
//! (their videos, and their music in its own section), as thumbnail cards on
//! the same dark, glowing stage as the player.

use eframe::egui::{self, Color32, CornerRadius, CursorIcon, Id, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::{VexelApp, fmt_time};
use crate::icons::{self, Icon};
use crate::library::{self, now_secs};
use crate::theme::{self, *};

const GAP: f32 = 18.0;

/// "3 h ago", "yesterday", "Dec 2".
fn ago(ts: i64) -> String {
    let d = (now_secs() - ts).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", d / 86_400),
    }
}

fn mins(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{} min", m.max(1)) }
}

struct CardInfo<'a> {
    section: &'static str,
    path: &'a str,
    title: String,
    subtitle: String,
    progress: Option<f32>,
    resume_thumb: bool,
    removable: bool,
    /// A square tile (a song's art) instead of 16:9.
    square: bool,
}

enum CardAction {
    None,
    Open,
    Remove,
}

impl VexelApp {
    /// True when there's something to show besides the empty-state hero.
    pub(super) fn library_has_content(&self) -> bool {
        !self.lib.entries.is_empty() || !self.lib.folders.is_empty()
    }

    pub(super) fn add_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().set_title("Add a media folder").pick_folder() {
            let d = dir.to_string_lossy().into_owned();
            if !self.lib.folders.iter().any(|f| library::key(f) == library::key(&d)) {
                self.lib.folders.push(d);
                self.lib.save();
                self.rescan();
            }
        }
    }

    pub(super) fn rescan(&self) {
        library::scan(self.lib.folders.clone(), self.scan.clone(), self.ctx.clone());
    }

    pub(super) fn library_home(&mut self, ui: &mut Ui, screen: Rect) {
        let p = ui.painter().clone();
        theme::glow(&p, pos2(screen.left() + screen.width() * 0.2, screen.top() + 80.0), 520.0, VIOLET, 0.7);
        theme::glow(&p, pos2(screen.right() - 160.0, screen.bottom() - 120.0), 460.0, CYAN, 0.45);

        let content = Rect::from_min_max(pos2(screen.left() + 36.0, screen.top() + 70.0), pos2(screen.right() - 24.0, screen.bottom()));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_max_width(content.width() - 14.0);
            ui.add_space(14.0);
            self.header(ui);
            ui.add_space(22.0);
            self.continue_section(ui);
            self.recent_section(ui);
            self.folders_section(ui);
            ui.add_space(40.0);
        });
    }

    fn header(&mut self, ui: &mut Ui) {
        let (videos, songs) = {
            let s = self.scan.lock().unwrap();
            let songs = s.files.iter().filter(|m| library::is_audio(std::path::Path::new(&m.path))).count();
            (s.files.len() - songs, songs)
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(egui::RichText::new("Your library").font(theme::bold(30.0)).color(TEXT));
                let mut sub = Vec::new();
                if videos > 0 {
                    sub.push(format!("{videos} video{}", if videos == 1 { "" } else { "s" }));
                }
                if songs > 0 {
                    sub.push(format!("{songs} song{}", if songs == 1 { "" } else { "s" }));
                }
                if !self.lib.folders.is_empty() {
                    sub.push(format!("{} folder{}", self.lib.folders.len(), if self.lib.folders.len() == 1 { "" } else { "s" }));
                }
                if !self.lib.entries.is_empty() {
                    sub.push(format!("{} played", self.lib.entries.len()));
                }
                ui.label(egui::RichText::new(sub.join("  ·  ")).font(theme::font(14.0)).color(DIM));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if pill(ui, Icon::FolderPlus, "Add folder", false).clicked() {
                    self.add_folder();
                }
                ui.add_space(8.0);
                if pill(ui, Icon::Globe, "Open link", false).clicked() {
                    self.open_url_dialog();
                }
                ui.add_space(8.0);
                if pill(ui, Icon::Open, "Open media", true).clicked() {
                    self.open_dialog();
                }
            });
        });
    }

    fn section_title(ui: &mut Ui, text: &str) {
        ui.label(egui::RichText::new(text).font(theme::bold(12.5)).color(DIM).extra_letter_spacing(1.6));
        ui.add_space(10.0);
    }

    fn continue_section(&mut self, ui: &mut Ui) {
        let items: Vec<library::Entry> = self.lib.continue_watching().into_iter().cloned().collect();
        if items.is_empty() {
            return;
        }
        Self::section_title(ui, "CONTINUE WATCHING");
        let w = 300.0;
        let cols = columns(ui.available_width(), w);
        let infos: Vec<CardInfo> = items
            .iter()
            .take(cols)
            .map(|e| CardInfo {
                section: "continue",
                path: &e.path,
                title: if e.title.is_empty() { library::file_name(&e.path) } else { library::clean_title(&e.title) },
                subtitle: format!("{} left  ·  {}", mins(e.remaining()), ago(e.last_played)),
                progress: Some(e.progress()),
                resume_thumb: true,
                removable: true,
                square: false,
            })
            .collect();
        self.card_rows(ui, &infos, w, cols);
        ui.add_space(26.0);
    }

    fn recent_section(&mut self, ui: &mut Ui) {
        let items: Vec<library::Entry> = self.lib.entries.iter().filter(|e| !e.resumable()).take(24).cloned().collect();
        if items.is_empty() {
            return;
        }
        Self::section_title(ui, "RECENTLY PLAYED");
        let w = 220.0;
        let cols = columns(ui.available_width(), w);
        let infos: Vec<CardInfo> = items
            .iter()
            .take(cols * 2)
            .map(|e| CardInfo {
                section: "recent",
                path: &e.path,
                title: if e.title.is_empty() { library::file_name(&e.path) } else { library::clean_title(&e.title) },
                subtitle: if e.finished { format!("Watched  ·  {}", ago(e.last_played)) } else { format!("{}  ·  {}", fmt_time(e.duration), ago(e.last_played)) },
                progress: (!e.finished && e.progress() > 0.01).then(|| e.progress()),
                resume_thumb: false,
                removable: true,
                square: false,
            })
            .collect();
        self.card_rows(ui, &infos, w, cols);
        ui.add_space(26.0);
    }

    fn folders_section(&mut self, ui: &mut Ui) {
        let (files, busy) = {
            let s = self.scan.lock().unwrap();
            (s.files.clone(), s.busy)
        };
        if self.lib.folders.is_empty() {
            Self::section_title(ui, "YOUR FOLDERS");
            ui.label(egui::RichText::new("Add the folders where your movies, shows and music live — Vexel builds a thumbnail grid and keeps it up to date.").color(DIM));
            ui.add_space(8.0);
            if pill(ui, Icon::FolderPlus, "Add folder", true).clicked() {
                self.add_folder();
            }
            return;
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("YOUR FOLDERS").font(theme::bold(12.5)).color(DIM).extra_letter_spacing(1.6));
            if busy {
                ui.add_space(6.0);
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                search_box(ui, &mut self.search);
            });
        });
        ui.add_space(8.0);
        // Folder chips with a remove button each.
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for f in &self.lib.folders {
                let name = std::path::Path::new(f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone());
                if chip(ui, &name, f).clicked() {
                    remove = Some(f.clone());
                }
            }
        });
        if let Some(f) = remove {
            self.lib.folders.retain(|x| x != &f);
            self.lib.save();
            self.rescan();
            self.toast(format!("Removed {}", std::path::Path::new(&f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(f)));
        }
        ui.add_space(14.0);

        let q = self.search.trim().to_lowercase();
        let shown: Vec<&library::MediaFile> = files.iter().filter(|m| q.is_empty() || m.name.to_lowercase().contains(&q) || m.folder.to_lowercase().contains(&q)).collect();
        if shown.is_empty() {
            let msg = if busy { "Scanning…" } else if q.is_empty() { "No videos or music found in these folders yet." } else { "Nothing matches that search." };
            ui.label(egui::RichText::new(msg).color(DIM));
            return;
        }
        let (mut songs, videos): (Vec<&library::MediaFile>, Vec<&library::MediaFile>) = shown.into_iter().partition(|m| library::is_audio(std::path::Path::new(&m.path)));
        // Songs by folder (album), then in track order.
        songs.sort_by(|a, b| a.folder.to_lowercase().cmp(&b.folder.to_lowercase()).then_with(|| library::natural_cmp(&a.name, &b.name)));
        let both = !videos.is_empty() && !songs.is_empty();
        if !videos.is_empty() {
            if both {
                Self::sub_title(ui, "VIDEOS", videos.len());
            }
            let infos = self.folder_cards(&videos, false);
            let w = 220.0;
            self.card_rows(ui, &infos, w, columns(ui.available_width(), w));
        }
        if !songs.is_empty() {
            if both {
                ui.add_space(18.0);
                Self::sub_title(ui, "MUSIC", songs.len());
            }
            let infos = self.folder_cards(&songs, true);
            let w = 170.0;
            self.card_rows(ui, &infos, w, columns(ui.available_width(), w));
        }
    }

    /// A heading inside Your Folders ("MUSIC  40").
    fn sub_title(ui: &mut Ui, text: &str, n: usize) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(text).font(theme::bold(11.5)).color(MUTED).extra_letter_spacing(1.4));
            ui.label(egui::RichText::new(n.to_string()).font(theme::font(11.5)).color(MUTED));
        });
        ui.add_space(8.0);
    }

    fn folder_cards<'a>(&self, files: &[&'a library::MediaFile], square: bool) -> Vec<CardInfo<'a>> {
        files
            .iter()
            .map(|m| {
                let watched = self.lib.get(&m.path);
                let dur = watched.map(|e| e.duration).filter(|d| *d > 0.0).or_else(|| self.thumbs.duration(&m.path));
                let mut sub = m.folder.clone();
                if let Some(d) = dur {
                    sub = format!("{}  ·  {sub}", fmt_time(d));
                }
                CardInfo {
                    section: "folders",
                    path: &m.path,
                    title: m.name.clone(),
                    subtitle: if watched.is_some_and(|e| e.finished) { format!("Watched  ·  {sub}") } else { sub },
                    progress: watched.filter(|e| !e.finished && e.progress() > 0.01).map(|e| e.progress()),
                    resume_thumb: false,
                    removable: false,
                    square,
                }
            })
            .collect()
    }

    /// Lays cards out in rows; rows outside the viewport only reserve space (no drawing,
    /// no thumbnail work), so big folders stay fast.
    fn card_rows(&mut self, ui: &mut Ui, cards: &[CardInfo], w: f32, cols: usize) {
        let h = if cards.first().is_some_and(|c| c.square) { w } else { w * 9.0 / 16.0 } + 48.0;
        let mut action: Option<(String, CardAction)> = None;
        for row in cards.chunks(cols.max(1)) {
            let (row_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            if ui.is_rect_visible(row_rect) {
                for (i, c) in row.iter().enumerate() {
                    let r = Rect::from_min_size(row_rect.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, h));
                    match self.card(ui, r, c) {
                        CardAction::None => {}
                        a => action = Some((c.path.to_string(), a)),
                    }
                }
            }
            ui.add_space(GAP * 0.6);
        }
        match action {
            Some((path, CardAction::Open)) => {
                if library::is_url(&path) || std::path::Path::new(&path).exists() {
                    self.open(&path);
                } else {
                    self.toast("That file isn't there anymore (moved or deleted?)");
                }
            }
            Some((path, CardAction::Remove)) => {
                self.lib.forget(&path);
                self.lib.save();
                self.toast("Removed from history");
            }
            _ => {}
        }
    }

    fn card(&mut self, ui: &mut Ui, rect: Rect, c: &CardInfo) -> CardAction {
        let want = if c.square { 1.0 } else { 16.0 / 9.0 };
        let thumb_rect = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width() / want));
        let id = Id::unique(("vexel_card", c.section, c.path));
        let x_rect = Rect::from_center_size(thumb_rect.right_top() + vec2(-18.0, 18.0), Vec2::splat(26.0));
        let (resp, xr, hover) = card_hits(ui, rect, x_rect, id, c.removable);
        let x_hot = xr.as_ref().is_some_and(|r| r.hovered());
        let p = ui.painter();
        let radius = CornerRadius::same(12);

        // Thumbnail (cover-cropped to 16:9, or square for a song) or a placeholder tile.
        match self.thumbs.get(c.path, c.resume_thumb) {
            Some(tex) => {
                let [tw, th] = tex.resolution().map(|v| v as f32);
                let aspect = tw / th.max(1.0);
                let uv = if aspect > want {
                    let k = want / aspect;
                    Rect::from_min_max(pos2((1.0 - k) / 2.0, 0.0), pos2((1.0 + k) / 2.0, 1.0))
                } else {
                    let k = aspect / want;
                    Rect::from_min_max(pos2(0.0, (1.0 - k) / 2.0), pos2(1.0, (1.0 + k) / 2.0))
                };
                egui::Image::new((tex.id(), thumb_rect.size())).uv(uv).corner_radius(radius).paint_at(ui, thumb_rect);
            }
            None => {
                p.rect_filled(thumb_rect, radius, Color32::from_rgb(16, 18, 30));
                theme::glow(p, thumb_rect.center(), thumb_rect.width() * 0.45, VIOLET, 0.35);
                let icon = if library::is_audio(std::path::Path::new(c.path)) { Icon::Music } else { Icon::Film };
                icons::draw(p, Rect::from_center_size(thumb_rect.center(), Vec2::splat(thumb_rect.height() * 0.32)), icon, MUTED);
            }
        }
        // Hover: violet edge, play disc; progress line along the bottom.
        if hover > 0.01 {
            p.rect_filled(thumb_rect, radius, Color32::from_black_alpha((70.0 * hover) as u8));
            p.rect_stroke(thumb_rect, radius, Stroke::new(2.0, VIOLET.gamma_multiply(hover)), StrokeKind::Inside);
            let disc = Rect::from_center_size(thumb_rect.center(), Vec2::splat(46.0));
            theme::gradient_bar(p, disc, disc, hover);
            icons::draw(p, Rect::from_center_size(disc.center() + vec2(1.5, 0.0), Vec2::splat(20.0)), Icon::Play, Color32::WHITE.gamma_multiply(hover));
        } else {
            p.rect_stroke(thumb_rect, radius, theme::hairline(), StrokeKind::Inside);
        }
        if let Some(pr) = c.progress {
            let track = Rect::from_min_max(pos2(thumb_rect.left() + 10.0, thumb_rect.bottom() - 9.0), pos2(thumb_rect.right() - 10.0, thumb_rect.bottom() - 5.0));
            p.rect_filled(track, CornerRadius::same(2), Color32::from_black_alpha(150));
            theme::gradient_bar(p, Rect::from_min_max(track.min, pos2(track.left() + track.width() * pr, track.bottom())), track, 1.0);
        }
        // Title + subtitle under the image.
        let text_w = rect.width() - 4.0;
        let mut job = egui::text::LayoutJob::simple_singleline(c.title.clone(), theme::bold(14.5), TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        p.galley(pos2(rect.left() + 2.0, thumb_rect.bottom() + 8.0), ui.fonts_mut(|f| f.layout_job(job)), TEXT);
        let mut sub = egui::text::LayoutJob::simple_singleline(c.subtitle.clone(), theme::font(12.5), DIM);
        sub.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        p.galley(pos2(rect.left() + 2.0, thumb_rect.bottom() + 28.0), ui.fonts_mut(|f| f.layout_job(sub)), DIM);

        // Remove (×) in the corner on hover.
        if let Some(xr) = &xr {
            if hover > 0.01 {
                let fill = if x_hot { RED.gamma_multiply(0.9) } else { Color32::from_black_alpha(160) };
                p.circle_filled(x_rect.center(), 13.0, fill.gamma_multiply(hover));
                icons::draw(p, x_rect.shrink(6.0), Icon::Close, TEXT.gamma_multiply(hover));
            }
            if xr.clicked() {
                return CardAction::Remove;
            }
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(c.path).clicked() {
            return CardAction::Open;
        }
        CardAction::None
    }
}

/// Card + remove (×) hit testing. The × is always registered (after the card, so it sits on
/// top), and hovering it counts as hovering the card. Before, the × only existed while the card
/// was hovered, so hovering the × un-hovered the card, the × vanished, and the two flickered
/// back and forth — eating clicks.
fn card_hits(ui: &mut Ui, rect: Rect, x_rect: Rect, id: Id, removable: bool) -> (egui::Response, Option<egui::Response>, f32) {
    let resp = ui.interact(rect, id, Sense::click());
    let xr = removable.then(|| {
        ui.interact(x_rect, id.with("x"), Sense::click())
            .on_hover_text("Remove from history")
            .on_hover_cursor(CursorIcon::PointingHand)
    });
    let hot = resp.hovered() || xr.as_ref().is_some_and(|r| r.hovered());
    let hover = ui.ctx().animate_bool_with_time(id, hot, 0.14);
    (resp, xr, hover)
}

fn columns(width: f32, card_w: f32) -> usize {
    (((width + GAP) / (card_w + GAP)).floor() as usize).max(1)
}

/// Rounded pill button: gradient when `primary`, glass otherwise.
pub(super) fn pill(ui: &mut Ui, icon: Icon, text: &str, primary: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::bold(14.5), TEXT);
    let size = vec2(galley.size().x + 58.0, 42.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.14);
    let p = ui.painter();
    if primary {
        theme::glow(p, rect.center(), rect.width() * 0.6, VIOLET, 0.3 + 0.5 * hover);
        theme::gradient_bar(p, rect, rect, 1.0);
    } else {
        p.rect_filled(rect, CornerRadius::same(21), theme::lerp_color(GLASS, Color32::from_rgb(30, 32, 48), hover));
        p.rect_stroke(rect, CornerRadius::same(21), Stroke::new(1.0, theme::lerp_color(GLASS_EDGE, VIOLET, hover)), StrokeKind::Inside);
    }
    let fg = if primary { Color32::WHITE } else { TEXT };
    icons::draw(p, Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(20.0)), icon, fg);
    p.galley(pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Folder chip; returns the click on its remove (×) part.
fn chip(ui: &mut Ui, name: &str, full: &str) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(name.to_string(), theme::font(13.5), TEXT);
    let size = vec2(galley.size().x + 52.0, 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(16), GLASS);
    p.rect_stroke(rect, CornerRadius::same(16), theme::hairline(), StrokeKind::Inside);
    icons::draw(p, Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), Vec2::splat(16.0)), Icon::Open, CYAN);
    p.galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
    resp.on_hover_text(full);
    let x = Rect::from_center_size(pos2(rect.right() - 6.0, rect.top() + 6.0), Vec2::splat(18.0));
    let xr = ui.interact(x, Id::unique(("vexel_chip_x", full)), Sense::click());
    let hot = xr.hovered();
    p.circle_filled(x.center(), 8.0, if hot { RED } else { Color32::from_rgb(40, 42, 58) });
    icons::draw(p, x.shrink(4.0), Icon::Close, TEXT);
    xr.on_hover_text("Remove this folder").on_hover_cursor(CursorIcon::PointingHand)
}

fn search_box(ui: &mut Ui, text: &mut String) {
    let (rect, _) = ui.allocate_exact_size(vec2(260.0, 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(17), GLASS);
    p.rect_stroke(rect, CornerRadius::same(17), theme::hairline(), StrokeKind::Inside);
    icons::draw(p, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(16.0)), Icon::Search, DIM);
    let edit = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top() + 4.0), pos2(rect.right() - 12.0, rect.bottom() - 4.0));
    ui.put(edit, egui::TextEdit::singleline(text).hint_text("Search your library").frame(egui::Frame::NONE).align(egui::Align2::LEFT_CENTER));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one frame with `events`; returns (card clicked, × hovered, × clicked, hover amount).
    fn frame(ctx: &egui::Context, t: f64, events: Vec<egui::Event>) -> (bool, bool, bool, f32) {
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(220.0, 172.0));
        let x_rect = Rect::from_center_size(pos2(rect.right() - 18.0, rect.top() + 18.0), Vec2::splat(26.0));
        let input = egui::RawInput {
            time: Some(t),
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut out = (false, false, false, 0.0);
        let mut frame = ctx.run_ui(input, |ui| {
            let (resp, xr, hover) = card_hits(ui, rect, x_rect, Id::unique("test_card"), true);
            let xr = xr.unwrap();
            out = (resp.clicked(), xr.hovered(), xr.clicked(), hover);
        });
        // No renderer here: egui 0.38 asserts that texture updates are handled.
        frame.textures_delta.clear();
        out
    }

    #[test]
    fn remove_button_stays_hovered_and_clicks() {
        let ctx = egui::Context::default();
        let x = pos2(240.0 - 18.0, 20.0 + 18.0);
        let mut t = 0.0;
        frame(&ctx, t, vec![egui::Event::PointerMoved(x)]);
        // Pointer rests on the ×: it must stay hovered and the card stays lit (no flicker).
        for _ in 0..40 {
            t += 1.0 / 60.0;
            let (_, x_hot, _, hover) = frame(&ctx, t, vec![]);
            assert!(x_hot, "× lost hover");
            assert!(hover > 0.0, "card hover faded while on the ×");
        }
        let press = |pressed| egui::Event::PointerButton { pos: x, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        t += 1.0 / 60.0;
        frame(&ctx, t, vec![press(true)]);
        t += 1.0 / 60.0;
        let (card_clicked, _, x_clicked, _) = frame(&ctx, t, vec![press(false)]);
        assert!(x_clicked, "× click not registered");
        assert!(!card_clicked, "click went through to the card (would open the video)");
    }
}
