//! "Update available": the green top-bar button's dialog (changelog, download, restart).

use std::time::Duration;

use eframe::egui::{self, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Order, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand, pos2, vec2};

use super::VexelApp;
use super::home::pill;
use crate::icons::{self, Icon};
use crate::theme::{self, *};
use crate::update::{self, Line, State};

/// How often a running Vexel looks again.
const RECHECK: f64 = 6.0 * 3600.0;

impl VexelApp {
    /// Every frame: results from the update thread, the periodic check, and the restart
    /// once the new files are in place.
    pub(super) fn update_tick(&mut self, ctx: &egui::Context) {
        self.updater.poll();
        if self.lib.settings.check_updates {
            let now = ctx.input(|i| i.time);
            if now >= self.next_update_check {
                self.next_update_check = now + RECHECK;
                self.updater.check();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(self.next_update_check - now));
            }
        }
        if self.updater.state == State::Installed && !self.restart {
            // Closing saves the library and where you are; on_exit then starts the new version.
            self.restart = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Starts the freshly installed Vexel on whatever was playing, at the same moment.
    pub(super) fn restart_new_version(&self) {
        let Some(exe) = self.updater.exe() else { return };
        let playing = self.has_media() && !self.s.path.is_empty();
        let resume = update::Resume {
            start: (playing && !self.s.eof && self.s.time > 0.0).then_some(self.s.time),
            paused: self.s.paused,
            fullscreen: self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)),
        };
        let args = resume.args(std::process::id(), playing.then_some(self.s.path.as_str()));
        let _ = std::process::Command::new(exe).args(args).spawn();
    }

    pub(super) fn update_page(&mut self, ctx: &egui::Context, screen: Rect) {
        let pop = self.pop("update", self.update_open);
        if !self.update_open {
            return;
        }
        let Some(release) = self.updater.release().cloned() else {
            // Installed (restarting now) or the offer went away.
            if self.updater.state != State::Installed {
                self.update_open = false;
            }
            return;
        };
        let busy = self.updater.busy();
        let mut close = false;
        let mut install = false;
        egui::Area::new(Id::unique("vexel_update_dim")).order(Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha((160.0 * pop) as u8));
            close |= resp.clicked() && !busy;
        });
        let size = vec2((screen.width() - 48.0).min(600.0), (screen.height() - 60.0).min(470.0));
        let card = Rect::from_center_size(screen.center() - vec2(0.0, 10.0 - (1.0 - pop) * 18.0), size);
        egui::Area::new(Id::unique("vexel_update")).order(Order::Foreground).fixed_pos(card.min).show(ctx, |ui| {
            ui.set_opacity(pop);
            let p = ui.painter().clone();
            p.rect_filled(card.translate(vec2(0.0, 10.0)).expand(4.0), CornerRadius::same(24), Color32::from_black_alpha(90));
            p.rect_filled(card, CornerRadius::same(20), Color32::from_rgb(11, 13, 22));
            p.rect_stroke(card, CornerRadius::same(20), Stroke::new(1.0, GLASS_EDGE), StrokeKind::Inside);
            theme::glow(&p, card.left_top() + vec2(70.0, 40.0), 170.0, GREEN, 0.25);
            ui.allocate_rect(card, Sense::hover());

            if !busy {
                let x = Rect::from_center_size(pos2(card.right() - 28.0, card.top() + 28.0), Vec2::splat(30.0));
                let xr = ui.interact(x, Id::unique("vexel_update_close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Later (Esc)");
                if xr.hovered() {
                    p.circle_filled(x.center(), 15.0, Color32::from_white_alpha(18));
                }
                icons::draw(&p, x.shrink(8.0), Icon::Close, if xr.hovered() { TEXT } else { DIM });
                close |= xr.clicked();
            }

            let body = card.shrink2(vec2(28.0, 22.0));
            let mut b = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            b.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                icons::draw(ui.painter(), r, Icon::Update, GREEN);
                ui.label(egui::RichText::new(format!("Vexel {} is available", release.version)).font(theme::bold(20.0)).color(TEXT));
            });
            b.add_space(2.0);
            b.label(
                egui::RichText::new(format!("You have {}. Vexel restarts by itself and carries on with what you're watching.", env!("CARGO_PKG_VERSION")))
                    .font(theme::font(13.5))
                    .color(DIM),
            );
            b.add_space(12.0);

            // What's new, scrolling if long; the status and buttons keep the bottom.
            let footer = 104.0;
            let notes_h = (body.bottom() - footer - b.cursor().top()).max(60.0);
            let notes = Rect::from_min_size(b.cursor().min, vec2(body.width(), notes_h));
            p.rect_filled(notes, CornerRadius::same(14), Color32::from_rgb(15, 17, 28));
            p.rect_stroke(notes, CornerRadius::same(14), Stroke::new(1.0, GLASS_EDGE), StrokeKind::Inside);
            b.allocate_rect(notes, Sense::hover());
            let mut n = b.new_child(UiBuilder::new().max_rect(notes.shrink2(vec2(16.0, 12.0))).layout(Layout::top_down(Align::Min)));
            egui::ScrollArea::vertical().id_salt("vexel_update_notes").auto_shrink([false, false]).show(&mut n, |ui| {
                changelog(ui, &release.notes);
            });

            // Status line.
            let status = Rect::from_min_max(pos2(body.left(), body.bottom() - footer + 12.0), pos2(body.right(), body.bottom() - 52.0));
            let mut s = ui.new_child(UiBuilder::new().max_rect(status).layout(Layout::top_down(Align::Min)));
            match &self.updater.state {
                State::Downloading { done, total, .. } => {
                    let mb = |v: u64| v as f64 / 1_048_576.0;
                    progress(&mut s, *done as f32 / (*total).max(1) as f32);
                    s.label(egui::RichText::new(format!("Downloading… {:.1} of {:.1} MB", mb(*done), mb(*total))).font(theme::font(13.0)).color(DIM));
                }
                State::Installing(_) | State::Installed => {
                    progress(&mut s, 1.0);
                    s.label(egui::RichText::new("Installing… Vexel restarts in a moment").font(theme::font(13.0)).color(DIM));
                }
                State::Failed { error, .. } => {
                    s.add(egui::Label::new(egui::RichText::new(error).font(theme::font(13.0)).color(RED)).wrap());
                    let link = s.add(egui::Label::new(egui::RichText::new("Open the release page").font(theme::bold(13.0)).color(VIOLET).underline()).sense(Sense::click()));
                    if link.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        s.ctx().open_url(egui::OpenUrl::new_tab(&release.page));
                    }
                }
                _ => {
                    let mb = release.size as f64 / 1_048_576.0;
                    s.label(egui::RichText::new(format!("{mb:.0} MB download, checked before anything is replaced.")).font(theme::font(13.0)).color(MUTED));
                }
            }

            // Buttons.
            let row = Rect::from_min_max(pos2(body.left(), body.bottom() - 42.0), body.max);
            let mut r = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
            r.spacing_mut().item_spacing.x = 10.0;
            if !busy {
                let label = if matches!(self.updater.state, State::Failed { .. }) { "Try again" } else { "Update & restart" };
                install |= pill(&mut r, Icon::Update, label, true).clicked();
                close |= pill(&mut r, Icon::Close, "Later", false).clicked();
            }
        });
        if install {
            self.updater.install();
        } else if close {
            self.update_open = false;
        }
    }
}

fn changelog(ui: &mut Ui, notes: &str) {
    let lines = update::changelog(notes);
    if lines.is_empty() {
        ui.label(egui::RichText::new("No notes for this release.").font(theme::font(13.5)).color(MUTED));
    }
    for (i, (kind, text)) in lines.iter().enumerate() {
        match kind {
            Line::Heading => {
                if i > 0 {
                    ui.add_space(8.0);
                }
                ui.label(egui::RichText::new(text).font(theme::bold(14.5)).color(TEXT));
                ui.add_space(2.0);
            }
            Line::Bullet => {
                ui.horizontal_top(|ui| {
                    ui.add_space(2.0);
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                    ui.painter().circle_filled(pos2(r.center().x, r.top() + 9.0), 2.5, GREEN);
                    ui.add(egui::Label::new(egui::RichText::new(text).font(theme::font(13.5)).color(DIM)).wrap());
                });
                ui.add_space(3.0);
            }
            Line::Text => {
                ui.add(egui::Label::new(egui::RichText::new(text).font(theme::font(13.5)).color(DIM)).wrap());
                ui.add_space(3.0);
            }
        }
    }
}

fn progress(ui: &mut Ui, f: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), Color32::from_white_alpha(18));
    let fill = Rect::from_min_size(rect.min, vec2(rect.width() * f.clamp(0.0, 1.0), rect.height()));
    if fill.width() > 1.0 {
        ui.painter().rect_filled(fill, CornerRadius::same(3), GREEN);
    }
    ui.add_space(6.0);
}
