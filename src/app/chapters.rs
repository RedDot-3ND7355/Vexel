//! Chapters: a glass panel listing every chapter with a thumbnail, plus PgUp/PgDn jumps.

use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, Order, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::{VexelApp, fmt_time};
use crate::icons::{self, Icon};
use crate::theme::{self, *};

/// Paints `tex` into `rect` with rounded corners, cover-cropped.
pub(super) fn paint_thumb(p: &egui::Painter, rect: Rect, tex: &egui::TextureHandle, radius: u8) {
    let [tw, th] = tex.resolution().map(|v| v as f32);
    let (aspect, want) = (tw / th.max(1.0), rect.width() / rect.height().max(1.0));
    let uv = if aspect > want {
        let k = want / aspect;
        Rect::from_min_max(pos2((1.0 - k) / 2.0, 0.0), pos2((1.0 + k) / 2.0, 1.0))
    } else {
        let k = aspect / want;
        Rect::from_min_max(pos2(0.0, (1.0 - k) / 2.0), pos2(1.0, (1.0 + k) / 2.0))
    };
    p.add(egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::WHITE).with_texture(tex.id(), uv));
}

impl VexelApp {
    fn chapter_index(&self) -> Option<usize> {
        self.s.chapters.iter().rposition(|(t, _)| *t <= self.s.time + 0.25)
    }

    fn chapter_name(&self, i: usize) -> String {
        let n = &self.s.chapters[i].1;
        if n.is_empty() { format!("Chapter {}", i + 1) } else { n.clone() }
    }

    /// Next (+1) / previous (−1) chapter. "Previous" first rewinds to the start of the
    /// current chapter when you're more than a few seconds into it.
    pub(super) fn chapter_step(&mut self, dir: i32) {
        if self.s.chapters.is_empty() {
            return;
        }
        let cur = self.chapter_index().unwrap_or(0) as i32;
        let target = if dir > 0 {
            cur + 1
        } else if self.s.time - self.s.chapters[cur as usize].0 > 4.0 {
            cur
        } else {
            cur - 1
        };
        if target >= self.s.chapters.len() as i32 {
            self.toast("Last chapter");
            return;
        }
        self.jump_to_chapter(target.max(0) as usize);
    }

    pub(super) fn jump_to_chapter(&mut self, i: usize) {
        let t = self.s.chapters[i].0;
        self.cmd(&["seek", &format!("{t:.3}"), "absolute+exact"]);
        self.s.time = t;
        self.toast(format!("{}  ·  {}", i + 1, self.chapter_name(i)));
    }

    pub(super) fn chapters_panel(&mut self, ctx: &egui::Context, bar: Rect, vis: f32) {
        let pop = self.pop("chapters", self.chapters_open);
        if !self.chapters_open {
            return;
        }
        if self.s.chapters.is_empty() || !self.has_media() {
            self.chapters_open = false;
            return;
        }
        let w = 380.0;
        let row_h = 66.0;
        let max_list = (bar.top() - 12.0 - 72.0 - 52.0).max(70.0);
        let current = self.chapter_index();
        let mut jump = None;
        let resp = egui::Area::new(Id::unique("vexel_chapters"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(pos2(bar.right(), bar.top() - 12.0 + (1.0 - pop) * 14.0))
            .show(ctx, |ui| {
                ui.set_opacity(vis.max(0.6) * pop);
                Frame::new()
                    .fill(GLASS)
                    .stroke(Stroke::new(1.0, GLASS_EDGE))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(w);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Chapters").font(theme::bold(16.0)).color(TEXT));
                            ui.label(egui::RichText::new(format!("{}", self.s.chapters.len())).font(theme::font(14.0)).color(MUTED));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new("PgUp / PgDn").font(theme::font(12.0)).color(MUTED));
                            });
                        });
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical().max_height(max_list).auto_shrink([false, true]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for i in 0..self.s.chapters.len() {
                                if self.chapter_row(ui, i, row_h, current == Some(i)) {
                                    jump = Some(i);
                                }
                            }
                        });
                    });
            });
        if let Some(i) = jump {
            self.jump_to_chapter(i);
        }
        // Click anywhere else closes it (the chapters button toggles it itself).
        let panel = resp.response.rect;
        if let Some(p) = ctx.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }) {
            if !panel.contains(p) && !self.chapters_button.contains(p) {
                self.chapters_open = false;
            }
        }
    }

    fn chapter_row(&mut self, ui: &mut Ui, i: usize, h: f32, current: bool) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
        let start = self.s.chapters[i].0;
        let end = self.s.chapters.get(i + 1).map(|c| c.0).unwrap_or(self.s.duration);
        let name = self.chapter_name(i);
        let p = ui.painter().clone();
        let fill = if current { VIOLET.gamma_multiply(0.16 + 0.08 * hover) } else { Color32::from_white_alpha((14.0 * hover) as u8) };
        p.rect_filled(rect, CornerRadius::same(12), fill);
        if current {
            p.rect_filled(Rect::from_min_size(rect.left_top() + vec2(0.0, 14.0), vec2(3.0, h - 28.0)), CornerRadius::same(2), CYAN);
        }
        let thumb = Rect::from_min_size(pos2(rect.left() + 10.0, rect.center().y - 27.0), vec2(96.0, 54.0));
        match self.previews.chapter(i, start, end) {
            Some(tex) => paint_thumb(&p, thumb, tex, 8),
            None => {
                p.rect_filled(thumb, CornerRadius::same(8), Color32::from_rgb(20, 22, 34));
                icons::draw(&p, Rect::from_center_size(thumb.center(), Vec2::splat(20.0)), Icon::Film, MUTED);
            }
        }
        p.rect_stroke(thumb, CornerRadius::same(8), theme::hairline(), StrokeKind::Inside);
        let text_x = thumb.right() + 14.0;
        let text_w = rect.right() - text_x - 10.0;
        let mut job = egui::text::LayoutJob::simple_singleline(format!("{}. {name}", i + 1), theme::bold(14.5), if current { Color32::WHITE } else { TEXT });
        job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
        let title = ui.fonts_mut(|f| f.layout_job(job));
        p.galley(pos2(text_x, rect.center().y - 19.0), title, TEXT);
        let len = (end - start).max(0.0);
        let sub = if len >= 60.0 { format!("{}  ·  {} min", fmt_time(start), (len / 60.0).round() as i64) } else { format!("{}  ·  {} s", fmt_time(start), len.round() as i64) };
        p.text(pos2(text_x, rect.center().y + 11.0), Align2::LEFT_CENTER, sub, theme::font(12.5), if current { CYAN } else { DIM });
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }
}
