//! Streams: the "Open a stream" dialog (Ctrl+U) and paste-a-link-anywhere (Ctrl+V).
//! mpv plays direct links (.mp4, HLS, DASH, rtmp, …) itself; web pages such as YouTube or
//! Twitch go through yt-dlp when it's next to vexel.exe or on PATH.

use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, Id, Key, Layout, Order, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};

use super::VexelApp;
use super::home::pill;
use crate::icons::{self, Icon};
use crate::library;
use crate::theme::{self, *};

const YTDL_DOWNLOAD: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest";
const URL_FIELD: &str = "vexel_url_field";

impl VexelApp {
    pub(super) fn open_url_dialog(&mut self) {
        self.close_panels();
        self.settings_open = false;
        self.url_open = true;
        self.url_focus = true;
        self.url_text.clear();
        // yt-dlp may have been installed since Vexel started.
        self.refresh_ytdl();
    }

    /// Re-checks for yt-dlp and tells mpv where it is.
    fn refresh_ytdl(&mut self) {
        let found = crate::mpv::find_ytdl();
        if let (Some(_), Some(m)) = (&found, &self.mpv) {
            m.set("script-opts", &crate::mpv::ytdl_script_opts(found.as_deref()));
        }
        self.ytdl = found.is_some();
    }

    /// Plays a link (from the dialog or a paste).
    pub(super) fn open_stream(&mut self, url: &str) {
        self.url_open = false;
        let target = library::parse_vexel_link(url).map_or(url.to_string(), |l| l.url);
        let needs = library::needs_ytdl(&target);
        if needs && !self.ytdl {
            self.refresh_ytdl();
        }
        self.open(url);
        if needs && !self.ytdl {
            self.toast("This site needs yt-dlp: press Ctrl+U to see how to add it");
        }
    }

    /// Subtitles a stream from the browser came with (sites serve them as separate files):
    /// added as named tracks once it has loaded, showing the preferred language, else
    /// the one the page showed. mpv fetches them with the stream's headers.
    pub(super) fn add_stream_subs(&self) {
        let Some(info) = &self.stream else { return };
        if info.subs.is_empty() {
            return;
        }
        let st = &self.lib.settings;
        let names: Vec<&str> = super::settings::LANGS.iter().filter(|(code, _)| !code.is_empty() && *code == st.slang).map(|(_, n)| *n).collect();
        let wanted = match self.prefs.sid.as_deref() {
            Some("no") => None,
            None if !st.subs_on => None,
            _ => library::pick_sub(&info.subs, &st.slang, &names),
        };
        for (i, s) in info.subs.iter().enumerate() {
            let title = if s.title.is_empty() { format!("Subtitles {}", i + 1) } else { s.title.clone() };
            let flag = if Some(i) == wanted { "select" } else { "auto" };
            self.cmd(&["sub-add", &s.url, flag, &title, &s.lang]);
        }
    }

    /// Ctrl+V outside a text field: a link plays right away, so does a path to a file.
    pub(super) fn paste(&mut self, text: &str) {
        if let Some(url) = library::normalize_url(text) {
            self.open_stream(&url);
            return;
        }
        let path = text.trim().trim_matches('"');
        if std::path::Path::new(path).is_file() {
            self.open(path);
        } else {
            self.toast("Paste a video link (or a file path) to play it");
        }
    }

    pub(super) fn url_page(&mut self, ctx: &egui::Context, screen: Rect) {
        let pop = self.pop("url", self.url_open);
        if !self.url_open {
            return;
        }
        let mut close = false;
        let mut play: Option<String> = None;
        egui::Area::new(Id::unique("vexel_url_dim")).order(Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((160.0 * pop) as u8));
            close |= resp.clicked();
        });
        let size = vec2((screen.width() - 48.0).min(640.0), 318.0);
        let card = Rect::from_center_size(screen.center() - vec2(0.0, 30.0 - (1.0 - pop) * 18.0), size);
        let parsed = library::normalize_url(&self.url_text);
        egui::Area::new(Id::unique("vexel_url")).order(Order::Foreground).fixed_pos(card.min).show(ctx, |ui| {
            ui.set_opacity(pop);
            let p = ui.painter().clone();
            p.rect_filled(card.translate(vec2(0.0, 10.0)).expand(4.0), CornerRadius::same(24), Color32::from_black_alpha(90));
            p.rect_filled(card, CornerRadius::same(20), Color32::from_rgb(11, 13, 22));
            p.rect_stroke(card, CornerRadius::same(20), Stroke::new(1.0, GLASS_EDGE), StrokeKind::Inside);
            theme::glow(&p, card.left_top() + vec2(70.0, 40.0), 170.0, CYAN, 0.3);
            ui.allocate_rect(card, Sense::hover());

            let x = Rect::from_center_size(pos2(card.right() - 28.0, card.top() + 28.0), Vec2::splat(30.0));
            let xr = ui.interact(x, Id::unique("vexel_url_close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Close (Esc)");
            if xr.hovered() {
                p.circle_filled(x.center(), 15.0, Color32::from_white_alpha(18));
            }
            icons::draw(&p, x.shrink(8.0), Icon::Close, if xr.hovered() { TEXT } else { DIM });
            close |= xr.clicked();

            let body = card.shrink2(vec2(28.0, 22.0));
            let mut b = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            b.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                icons::draw(ui.painter(), r, Icon::Globe, CYAN);
                ui.label(egui::RichText::new("Open a stream").font(theme::bold(20.0)).color(TEXT));
            });
            b.add_space(2.0);
            b.label(egui::RichText::new("Paste a video link and press Enter. Ctrl+V anywhere in Vexel plays a copied link too.").font(theme::font(13.5)).color(DIM));
            b.add_space(14.0);

            // The link field.
            let field = Rect::from_min_size(b.cursor().min, vec2(body.width(), 46.0));
            b.allocate_rect(field, Sense::hover());
            let fid = Id::unique(URL_FIELD);
            let focused = b.memory(|m| m.has_focus(fid));
            let edge = if focused { VIOLET } else { GLASS_EDGE };
            p.rect_filled(field, CornerRadius::same(14), Color32::from_rgb(17, 19, 31));
            p.rect_stroke(field, CornerRadius::same(14), Stroke::new(if focused { 1.5 } else { 1.0 }, edge), StrokeKind::Inside);
            let edit = Rect::from_min_max(field.min + vec2(16.0, 6.0), field.max - vec2(16.0, 6.0));
            let resp = b.put(
                edit,
                egui::TextEdit::singleline(&mut self.url_text)
                    .id(fid)
                    .hint_text("https://…")
                    .font(theme::font(15.5))
                    .frame(egui::Frame::NONE)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(edit.width()),
            );
            if std::mem::take(&mut self.url_focus) {
                resp.request_focus();
            }
            let enter = resp.lost_focus() && b.input(|i| i.key_pressed(Key::Enter));
            b.add_space(8.0);

            // What this link will need.
            let (msg, color) = match &parsed {
                None if self.url_text.trim().is_empty() => ("", DIM),
                None => ("That doesn't look like a link (it should start with https:// or www.)", RED),
                Some(u) if library::needs_ytdl(u) && !self.ytdl => ("This is a web page (YouTube, Twitch, …): it needs yt-dlp, see below", AMBER),
                Some(u) if library::needs_ytdl(u) => ("Web page: yt-dlp will find the video", CYAN),
                Some(_) => ("Direct stream: plays as-is", CYAN),
            };
            b.label(egui::RichText::new(msg).font(theme::font(13.0)).color(color));
            b.add_space(10.0);

            info_row(&mut b, CYAN, "Direct links: .mp4, .mkv, .webm, HLS (.m3u8), DASH (.mpd), rtmp://, rtsp://, srt://");
            if self.ytdl {
                info_row(&mut b, CYAN, "yt-dlp found: YouTube, Twitch and 1,000+ other sites work");
            } else {
                b.horizontal(|ui| {
                    dot(ui, AMBER);
                    ui.label(egui::RichText::new("YouTube, Twitch and other sites need yt-dlp.").font(theme::font(13.0)).color(DIM));
                    let link = ui.add(egui::Label::new(egui::RichText::new("Get yt-dlp").font(theme::bold(13.0)).color(VIOLET).underline()).sense(Sense::click()));
                    if link.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(YTDL_DOWNLOAD).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(YTDL_DOWNLOAD));
                    }
                });
                b.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.label(egui::RichText::new("Put yt-dlp.exe next to vexel.exe, or run: winget install yt-dlp").font(theme::font(12.5)).color(MUTED));
                });
            }

            // Buttons.
            let row = Rect::from_min_max(pos2(body.left(), body.bottom() - 42.0), body.max);
            let mut r = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
            r.spacing_mut().item_spacing.x = 10.0;
            let go = pill(&mut r, Icon::Play, "Play", parsed.is_some()).clicked();
            close |= pill(&mut r, Icon::Close, "Cancel", false).clicked();
            if (go || enter) && parsed.is_some() {
                play = parsed.clone();
            }
        });
        if let Some(u) = play {
            self.open_stream(&u);
        } else if close {
            self.url_open = false;
        }
    }
}

fn dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 3.0, color);
}

fn info_row(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        dot(ui, color);
        ui.label(egui::RichText::new(text).font(theme::font(13.0)).color(DIM));
    });
}
