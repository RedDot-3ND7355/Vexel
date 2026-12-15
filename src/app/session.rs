//! The things around playback: keeping the screen awake, remembering the window,
//! files handed over by a second launch, next / previous in the folder and "Up next".

use eframe::egui::{self, Align2, Color32, CornerRadius, Id, Order, Rect, Sense, Stroke, StrokeKind, ViewportCommand, pos2, vec2};

use super::VexelApp;
use super::chapters::paint_thumb;
use crate::library::{self, WindowState};
use crate::theme::{self, *};

/// Seconds the "Up next" card counts down before playing the next file.
pub const UP_NEXT_AFTER: f64 = 6.0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}
const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x1;
const ES_DISPLAY_REQUIRED: u32 = 0x2;

impl VexelApp {
    /// Once per frame: the bookkeeping that doesn't draw anything.
    pub(super) fn session_tick(&mut self, ctx: &egui::Context) {
        // Keep Windows awake while something plays (mpv can't when it's embedded):
        // the display for video, just the system for music.
        let playing = self.has_media() && !self.s.paused && !self.s.eof && !self.s.loading;
        let awake = if !playing { 0 } else if self.s.width > 0.0 { 2 } else { 1 };
        if awake != self.awake {
            self.awake = awake;
            let flags = ES_CONTINUOUS | if awake >= 1 { ES_SYSTEM_REQUIRED } else { 0 } | if awake == 2 { ES_DISPLAY_REQUIRED } else { 0 };
            // SAFETY: plain Win32 call; ES_CONTINUOUS state belongs to this (UI) thread.
            unsafe { SetThreadExecutionState(flags) };
        }

        // Window placement, remembered at exit (the normal rect survives maximise / full screen).
        let (outer, inner, max, fs, min) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.fullscreen.unwrap_or(false), v.minimized.unwrap_or(false))
        });
        if !fs && !min {
            self.window_max = max;
            if let (false, Some(o), Some(i)) = (max, outer, inner) {
                self.window_rect = Some(WindowState { x: o.min.x, y: o.min.y, w: i.width(), h: i.height(), maximized: false });
            }
        }

        // Files from a second launch (Explorer "Open with" while we're running).
        while let Ok(msg) = self.instance_rx.try_recv() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            if !msg.is_empty() && (std::path::Path::new(&msg).is_file() || crate::library::is_url(&msg)) {
                self.open(&msg);
            }
        }

        // "Up next" only lives while we're sitting at the end of the file.
        if self.up_next.is_some() && (!self.s.eof || !self.has_media()) {
            self.up_next = None;
        }
        // Settings hides the card: its countdown starts over once Settings closes.
        if self.settings_open {
            let now = ctx.input(|i| i.time);
            if let Some((_, since)) = &mut self.up_next {
                *since = now;
            }
        }
    }

    pub(super) fn window_state(&self) -> Option<WindowState> {
        self.window_rect.map(|w| WindowState { maximized: self.window_max, ..w })
    }

    /// A file just ended (not looping): count down to the next one in the folder, or go
    /// back to the library if that's the setting.
    pub(super) fn file_ended(&mut self) {
        let next = if self.lib.settings.autoplay_next && !self.s.path.contains("://") { library::siblings(&self.s.path).1 } else { None };
        if let Some(n) = next {
            self.up_next = Some((n, self.ctx.input(|i| i.time)));
        } else if self.lib.settings.home_at_end {
            self.go_home();
        }
    }

    /// N / Shift+N: the next / previous media file in the same folder.
    pub(super) fn play_sibling(&mut self, dir: i32) {
        if !self.has_media() || self.s.path.contains("://") {
            return;
        }
        let (prev, next) = library::siblings(&self.s.path);
        match if dir > 0 { next } else { prev } {
            Some(f) => self.open(&f),
            None => self.toast(if dir > 0 { "That's the last file in this folder" } else { "That's the first file in this folder" }),
        }
    }

    pub(super) fn up_next_card(&mut self, ctx: &egui::Context, bar: Rect, now: f64) {
        let Some((path, since)) = self.up_next.clone() else { return };
        let left = (UP_NEXT_AFTER - (now - since)).max(0.0);
        if left <= 0.0 {
            self.up_next = None;
            self.open(&path);
            return;
        }
        let t = ((now - since) / 0.25).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - t).powi(3);
        let title = library::clean_title(&library::file_name(&path));
        let thumb = self.thumbs.get(&path, false).cloned();
        let (mut play, mut cancel) = (false, false);
        let size = vec2(420.0, 124.0);
        egui::Area::new(Id::unique("vexel_up_next"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(pos2(bar.right(), bar.top() - 12.0 + (1.0 - ease) * 16.0))
            .show(ctx, |ui| {
                ui.set_opacity(ease);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let p = ui.painter().clone();
                p.rect_filled(rect.translate(vec2(0.0, 6.0)).expand(2.0), CornerRadius::same(20), Color32::from_black_alpha(80));
                p.rect_filled(rect, CornerRadius::same(18), GLASS);
                p.rect_stroke(rect, CornerRadius::same(18), Stroke::new(1.0, VIOLET.gamma_multiply(0.5)), StrokeKind::Inside);
                // Thumbnail (or a glowing placeholder until it's made).
                let img = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(176.0, 100.0));
                match &thumb {
                    Some(tex) => paint_thumb(&p, img, tex, 12),
                    None => {
                        p.rect_filled(img, CornerRadius::same(12), Color32::from_rgb(20, 22, 36));
                        theme::glow(&p, img.center(), 60.0, VIOLET, 0.5);
                    }
                }
                // Countdown ring over the thumbnail.
                let c = img.center();
                p.circle_filled(c, 22.0, Color32::from_black_alpha(150));
                let frac = (left / UP_NEXT_AFTER) as f32;
                let n = 48;
                let pts: Vec<_> = (0..=n)
                    .map(|i| {
                        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac * i as f32 / n as f32;
                        pos2(c.x + 19.0 * a.cos(), c.y + 19.0 * a.sin())
                    })
                    .collect();
                p.add(egui::Shape::line(pts, Stroke::new(3.0, CYAN)));
                p.text(c, Align2::CENTER_CENTER, format!("{}", left.ceil() as i64), theme::bold(16.0), TEXT);

                let x = img.right() + 14.0;
                p.text(pos2(x, rect.top() + 22.0), Align2::LEFT_CENTER, "UP NEXT", theme::bold(11.5), CYAN);
                let mut job = egui::text::LayoutJob::simple(title.clone(), theme::bold(15.0), TEXT, rect.right() - x - 12.0);
                job.wrap.max_rows = 2;
                let g = ui.fonts_mut(|f| f.layout_job(job));
                p.galley(pos2(x, rect.top() + 34.0), g, TEXT);
                let row = Rect::from_min_max(pos2(x, rect.bottom() - 46.0), pos2(rect.right() - 10.0, rect.bottom() - 6.0));
                let mut r = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)));
                r.spacing_mut().item_spacing.x = 6.0;
                r.scope(|ui| {
                    ui.set_height(34.0);
                    play = super::studio::chip(ui, "Play now", true).clicked();
                    cancel = super::studio::chip(ui, "Cancel", false).clicked();
                });
            });
        if play {
            self.up_next = None;
            self.open(&path);
        } else if cancel {
            self.up_next = None;
        } else {
            ctx.request_repaint();
        }
    }
}
