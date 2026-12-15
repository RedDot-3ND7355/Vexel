//! Playback power tools: speed (with pitch correction), hold-for-2×, A-B loop,
//! repeat, frame stepping, screenshots and wheel gestures — plus the Playback panel.

use std::path::PathBuf;

use eframe::egui::{self, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Margin, Order, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use super::studio::{chip, section, small_button, toggle};
use super::{VexelApp, fmt_time};
use crate::icons::Icon;
use crate::theme::{self, *};

pub const SPEEDS: [f64; 11] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];
/// Async command id for screenshots.
pub const SHOT_REPLY: u64 = 2;
/// Press-and-hold on the video for this long to play at 2×.
const HOLD_AFTER: f64 = 0.45;

pub fn fmt_speed(s: f64) -> String {
    let t = format!("{s:.2}");
    format!("{}×", t.trim_end_matches('0').trim_end_matches('.'))
}

/// "1:23.456"
pub fn fmt_time_ms(t: f64) -> String {
    let ms = ((t.fract()) * 1000.0).round().min(999.0) as i64;
    format!("{}.{ms:03}", fmt_time(t.trunc()))
}

/// The user's Pictures folder (follows OneDrive / moved libraries), + "Vexel".
fn default_screenshot_dir() -> PathBuf {
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    const FOLDERID_PICTURES: Guid = Guid(0x33E2_8130, 0x4E1E, 0x4676, [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB]);
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: *mut std::ffi::c_void, out: *mut *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoTaskMemFree(p: *mut std::ffi::c_void);
    }
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: documented call; the returned buffer is freed with CoTaskMemFree.
    let pictures = unsafe {
        let hr = SHGetKnownFolderPath(&FOLDERID_PICTURES, 0, std::ptr::null_mut(), &mut out);
        let path = (hr >= 0 && !out.is_null()).then(|| {
            let len = (0..).take_while(|&i| *out.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(out, len)))
        });
        if !out.is_null() {
            CoTaskMemFree(out as *mut _);
        }
        path
    };
    pictures.or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Pictures"))).unwrap_or_else(|| PathBuf::from(".")).join("Vexel")
}

fn safe_name(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    let mut out: String = trimmed.chars().take(80).collect();
    if out.is_empty() {
        out = "Vexel".into();
    }
    out
}

impl VexelApp {
    /// Where screenshots go: the folder picked in Settings, else Pictures\Vexel.
    pub(super) fn shot_dir(&self) -> PathBuf {
        self.lib.settings.shot_dir.as_ref().map(PathBuf::from).unwrap_or_else(default_screenshot_dir)
    }

    pub(super) fn close_panels(&mut self) {
        self.chapters_open = false;
        self.studio_open = false;
        self.tools_open = false;
    }

    pub(super) fn set_speed(&mut self, s: f64) {
        let s = s.clamp(0.1, 8.0);
        self.set("speed", &format!("{s}"));
        self.s.speed = s;
        self.toast(format!("Speed {}", fmt_speed(s)));
    }

    /// `[` / `]`: next preset down / up.
    pub(super) fn step_speed(&mut self, dir: i32) {
        if !self.has_media() {
            return;
        }
        let cur = self.s.speed;
        let next = if dir > 0 { SPEEDS.iter().copied().find(|v| *v > cur + 0.001) } else { SPEEDS.iter().rev().copied().find(|v| *v < cur - 0.001) };
        match next {
            Some(v) => self.set_speed(v),
            None => self.toast(format!("Speed {}", fmt_speed(cur))),
        }
    }

    /// A: set loop start → set loop end → clear.
    pub(super) fn ab_loop(&mut self) {
        if !self.has_media() {
            return;
        }
        let t = self.s.time;
        match (self.s.ab_a, self.s.ab_b) {
            (None, _) => {
                self.set("ab-loop-a", &format!("{t:.3}"));
                self.s.ab_a = Some(t);
                self.toast(format!("Loop from {} — press A again for the end", fmt_time(t)));
            }
            (Some(a), None) => {
                let (a, b) = if t > a { (a, t) } else { (t, a) };
                if (b - a) < 0.2 {
                    self.toast("Loop too short — move on a little first");
                    return;
                }
                self.set("ab-loop-a", &format!("{a:.3}"));
                self.set("ab-loop-b", &format!("{b:.3}"));
                self.s.ab_a = Some(a);
                self.s.ab_b = Some(b);
                self.cmd(&["seek", &format!("{a:.3}"), "absolute+exact"]);
                self.toast(format!("Looping {} → {}", fmt_time(a), fmt_time(b)));
            }
            (Some(_), Some(_)) => self.clear_loop(),
        }
    }

    pub(super) fn clear_loop(&mut self) {
        self.set("ab-loop-a", "no");
        self.set("ab-loop-b", "no");
        self.s.ab_a = None;
        self.s.ab_b = None;
        self.toast("Loop off");
    }

    pub(super) fn toggle_repeat(&mut self) {
        if !self.has_media() {
            return;
        }
        let on = !self.s.loop_file;
        self.set("loop-file", if on { "inf" } else { "no" });
        self.s.loop_file = on;
        self.toast(if on { "Repeat on" } else { "Repeat off" });
    }

    pub(super) fn frame_step(&mut self, dir: i32) {
        if !self.has_media() || self.s.width <= 0.0 {
            return;
        }
        self.cmd(&[if dir > 0 { "frame-step" } else { "frame-back-step" }]);
        self.frame_toast = self.ctx.input(|i| i.time);
    }

    /// Saves the current frame (with or without subtitles) as a PNG in Pictures\Vexel.
    pub(super) fn screenshot(&mut self, with_subs: bool) {
        if !self.has_media() || self.s.width <= 0.0 {
            return;
        }
        let dir = self.shot_dir();
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.toast(format!("Couldn't create {}: {e}", dir.display()));
            return;
        }
        let stamp = fmt_time_ms(self.s.time).replace(':', "-");
        let title = if self.s.title.is_empty() { crate::library::file_name(&self.s.path) } else { crate::library::clean_title(&self.s.title) };
        let base = format!("{} {stamp}", safe_name(&title));
        let ext = if self.lib.settings.shot_format == "jpg" { "jpg" } else { "png" };
        let mut path = dir.join(format!("{base}.{ext}"));
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{base} ({n}).{ext}"));
            n += 1;
        }
        let file = path.to_string_lossy().into_owned();
        let flags = if with_subs { "subtitles" } else { "video" };
        let ok = self.mpv.as_ref().is_some_and(|m| m.command_async(SHOT_REPLY, &["screenshot-to-file", &file, flags]).is_ok());
        if ok {
            self.shot_pending = Some(path);
            self.flash_at = self.ctx.input(|i| i.time);
        } else {
            self.toast("Couldn't take a screenshot");
        }
    }

    /// Called when mpv finishes writing the screenshot.
    pub(super) fn screenshot_done(&mut self) {
        if let Some(p) = self.shot_pending.take() {
            if p.exists() {
                self.shot_chip = Some((p, 0.0));
            } else {
                self.toast("Screenshot failed");
            }
        }
    }

    /// Press-and-hold on the video: 2× while held. Returns true on the release frame of a
    /// hold, so that release isn't also treated as a click (pause).
    pub(super) fn hold_gesture(&mut self, stage: &egui::Response, now: f64) -> bool {
        // The stage only starts a hold: egui stops reporting a click-only press after
        // ~0.8 s, so from then on follow the raw button until it's released.
        let down = self.ctx.input(|i| i.pointer.primary_down());
        if stage.is_pointer_button_down_on() && self.hold_start.is_none() {
            self.hold_start = Some(now);
        }
        if let Some(start) = self.hold_start.filter(|_| down) {
            if self.hold_speed.is_none() && now - start >= HOLD_AFTER && self.has_media() && !self.s.paused {
                self.hold_speed = Some(self.s.speed);
                self.set("speed", "2");
            }
            self.ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return false;
        }
        self.hold_start = None;
        if let Some(prev) = self.hold_speed.take() {
            self.set("speed", &format!("{prev}"));
            return true;
        }
        false
    }

    /// Horizontal scroll / Shift+wheel seeks, Ctrl+wheel changes speed.
    pub(super) fn wheel_gestures(&mut self, ctx: &egui::Context) {
        let (dx, zoom) = ctx.input(|i| (i.smooth_scroll_delta.x, i.zoom_delta()));
        self.wheel_seek += dx as f64;
        if self.wheel_seek.abs() >= 60.0 {
            let steps = (self.wheel_seek / 60.0).trunc();
            self.wheel_seek -= steps * 60.0;
            // Wheel/swipe right = forward.
            self.seek_by(-steps * 5.0);
        }
        if (zoom - 1.0).abs() > 0.001 {
            self.wheel_speed += zoom.ln() as f64;
            if self.wheel_speed.abs() >= 0.18 {
                let dir = self.wheel_speed.signum() as i32;
                self.wheel_speed = 0.0;
                self.step_speed(dir);
            }
        }
    }

    /// Screenshot flash, the "2×" badge while holding, and the saved-screenshot chip.
    pub(super) fn tools_overlays(&mut self, ctx: &egui::Context, screen: Rect, bar: Rect, now: f64) {
        // A hold can't outlive the file it started on.
        if !self.has_media() && self.hold_speed.is_some() {
            self.hold_start = None;
            if let Some(prev) = self.hold_speed.take() {
                self.set("speed", &format!("{prev}"));
            }
        }
        let fg = ctx.layer_painter(egui::LayerId::new(Order::Tooltip, Id::unique("vexel_tools_fx")));
        let flash = now - self.flash_at;
        if (0.0..0.3).contains(&flash) {
            fg.rect_filled(screen, CornerRadius::ZERO, Color32::from_white_alpha((90.0 * (1.0 - flash / 0.3)) as u8));
            ctx.request_repaint();
        }
        if self.hold_speed.is_some() {
            let r = Rect::from_center_size(pos2(screen.center().x, screen.top() + 84.0), vec2(108.0, 40.0));
            theme::gradient_bar(&fg, r, r, 0.95);
            fg.text(r.center(), Align2::CENTER_CENTER, "2×  ▸▸", theme::bold(17.0), Color32::WHITE);
        }
        let Some((path, shown)) = self.shot_chip.clone() else { return };
        let shown = if shown == 0.0 {
            self.shot_chip = Some((path.clone(), now));
            now
        } else {
            shown
        };
        let age = now - shown;
        if age > 5.0 || !self.has_media() {
            self.shot_chip = None;
            return;
        }
        let a = ((5.0 - age) / 0.4).clamp(0.0, 1.0).min((age / 0.2).clamp(0.0, 1.0)) as f32;
        let mut open = false;
        egui::Area::new(Id::unique("vexel_shot")).order(Order::Foreground).pivot(Align2::RIGHT_BOTTOM).fixed_pos(pos2(bar.right() - 4.0, bar.top() - 12.0)).show(ctx, |ui| {
            ui.set_opacity(a);
            Frame::new().fill(GLASS).stroke(Stroke::new(1.0, CYAN.gamma_multiply(0.6))).corner_radius(CornerRadius::same(18)).inner_margin(Margin::symmetric(14, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Screenshot saved").font(theme::bold(14.0)).color(TEXT));
                    ui.add_space(6.0);
                    let b = ui.add(egui::Label::new(egui::RichText::new("Show in folder").font(theme::bold(14.0)).color(CYAN)).sense(Sense::click()));
                    if b.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(path.display().to_string()).clicked() {
                        open = true;
                    }
                });
            });
        });
        ctx.request_repaint();
        if open {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
            self.shot_chip = None;
        }
    }

    pub(super) fn tools_panel(&mut self, ctx: &egui::Context, bar: Rect, vis: f32) {
        let pop = self.pop("tools", self.tools_open);
        if !self.tools_open {
            return;
        }
        if !self.has_media() {
            self.tools_open = false;
            return;
        }
        let max_h = (bar.top() - 12.0 - 72.0).max(120.0);
        let resp = egui::Area::new(Id::unique("vexel_tools"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            // Under the speed button, but never past the left edge of the controls.
            .fixed_pos(pos2((bar.right() - 150.0).max(bar.left() + 404.0), bar.top() - 12.0 + (1.0 - pop) * 14.0))
            .show(ctx, |ui| {
                ui.set_opacity(vis.max(0.6) * pop);
                Frame::new().fill(GLASS).stroke(Stroke::new(1.0, GLASS_EDGE)).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(380.0);
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Playback").font(theme::bold(16.0)).color(TEXT));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("P").font(theme::font(12.0)).color(MUTED));
                        });
                    });
                    egui::ScrollArea::vertical().max_height(max_h - 50.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        self.tools_contents(ui);
                    });
                });
            });
        let panel = resp.response.rect;
        if let Some(p) = ctx.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }) {
            if !panel.contains(p) && !self.tools_button.contains(p) {
                self.tools_open = false;
            }
        }
    }

    fn tools_contents(&mut self, ui: &mut egui::Ui) {
        section(ui, "SPEED");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for v in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
                if chip(ui, &fmt_speed(v), (self.s.speed - v).abs() < 0.001).clicked() {
                    self.set_speed(v);
                }
            }
        });
        ui.label(egui::RichText::new("[  ]  step   ·   =  normal   ·   Ctrl + wheel   ·   hold on the video for 2×").font(theme::font(11.5)).color(MUTED));
        let mut pitch = self.lib.pitch_correction;
        if toggle(ui, "Keep voice pitch", "No chipmunks when fast, no growl when slow", &mut pitch) {
            self.lib.pitch_correction = pitch;
            self.set("audio-pitch-correction", if pitch { "yes" } else { "no" });
        }

        section(ui, "LOOP");
        let status = match (self.s.ab_a, self.s.ab_b) {
            (Some(a), Some(b)) => format!("Looping {} → {}", fmt_time(a), fmt_time(b)),
            (Some(a), None) => format!("From {} — set the end", fmt_time(a)),
            _ => "Pick a start and an end to repeat a part".into(),
        };
        ui.label(egui::RichText::new(status).font(theme::font(13.0)).color(if self.s.ab_b.is_some() { CYAN } else { DIM }));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let label = match (self.s.ab_a, self.s.ab_b) {
                (None, _) => "Set start (A)",
                (Some(_), None) => "Set end (A)",
                _ => "Clear loop (A)",
            };
            if small_button(ui, Icon::Chapters, label).clicked() {
                self.ab_loop();
            }
        });
        let mut repeat = self.s.loop_file;
        if toggle(ui, "Repeat this file", "Start again from the beginning at the end (R)", &mut repeat) {
            self.s.loop_file = !repeat;
            self.toggle_repeat();
        }

        section(ui, "FRAME BY FRAME");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if small_button(ui, Icon::Back10, "Previous  ,").clicked() {
                self.frame_step(-1);
            }
            if small_button(ui, Icon::Forward10, "Next  .").clicked() {
                self.frame_step(1);
            }
        });

        section(ui, "SCREENSHOT");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if small_button(ui, Icon::Camera, "Save frame  S").clicked() {
                self.screenshot(true);
            }
            if small_button(ui, Icon::Camera, "No subtitles  ⇧S").clicked() {
                self.screenshot(false);
            }
        });
        if small_button(ui, Icon::Open, "Open screenshots folder").clicked() {
            let dir = self.shot_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
        }
    }

    /// Control-bar speed button ("1×", cyan when not normal speed).
    pub(super) fn speed_button(&mut self, ui: &mut egui::Ui) {
        let text = fmt_speed(self.s.speed);
        let galley = ui.painter().layout_no_wrap(text, theme::bold(14.0), TEXT);
        let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x.max(22.0) + 20.0, 30.0), Sense::click());
        let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || self.tools_open, 0.12);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(9), Color32::from_white_alpha((22.0 * hover) as u8));
        let normal = (self.s.speed - 1.0).abs() < 0.001;
        if !normal {
            p.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.0, CYAN.gamma_multiply(0.6)), StrokeKind::Inside);
        }
        let color = if !normal || self.tools_open { CYAN } else { TEXT };
        p.galley(rect.center() - galley.size() / 2.0, galley, color);
        self.tools_button = rect;
        if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Playback: speed, loop, frames, screenshots (P)").clicked() {
            let open = !self.tools_open;
            self.close_panels();
            self.tools_open = open;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(fmt_speed(1.0), "1×");
        assert_eq!(fmt_speed(1.25), "1.25×");
        assert_eq!(fmt_speed(0.5), "0.5×");
        assert_eq!(fmt_time_ms(83.4567), "1:23.457");
        assert_eq!(safe_name("Movie: The \"Cut\"?"), "Movie  The  Cut");
        assert!(default_screenshot_dir().ends_with("Vexel"));
    }
}
