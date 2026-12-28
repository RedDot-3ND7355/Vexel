//! Setup: installs (or, with --uninstall, removes) the app, in neon liquid
//! glass. The glows, rims and the logo tile are drawn by a small GPU shader
//! (shader.rs); egui draws the text and controls on top. The words, colours
//! and logo are brand.rs's; what setup does is install.rs's.
//!
//! `--auto` runs unattended: it starts straight away with the switches as
//! they start out (an installed copy's own), shows its progress, skips what
//! opens other windows (launching the app, Default apps) and closes when done:
//! exit code 0, or 1 if it failed. With `--uninstall` it uninstalls (keeping
//! the user's data). `--with=<key>` / `--without=<key>` set a switch
//! (brand.rs's keys, e.g. `--without=desktop`), unattended or not.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brand;
mod common;
mod install;
mod pack;
mod shader;

use std::sync::{Arc, Mutex};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Id, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

const TEXT: Color32 = Color32::from_rgb(244, 244, 245);
const BRIGHT: Color32 = Color32::from_rgb(250, 250, 250);
const MUTED: Color32 = Color32::from_rgb(161, 161, 170);
const DIM: Color32 = Color32::from_rgb(139, 139, 149);
const FAINT: Color32 = Color32::from_rgb(113, 113, 122);
const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const ROSE: Color32 = Color32::from_rgb(251, 113, 133);

const WINDOW: [f32; 2] = [880.0, 720.0];
const PANEL: [f32; 2] = [760.0, 600.0];

fn main() -> eframe::Result {
    let uninstall = std::env::args().any(|a| a == "--uninstall") || preview::page().is_some_and(|p| p.starts_with("uninstall"));
    let title = if uninstall { format!("Uninstall {}", brand::NAME) } else { format!("{} Setup", brand::NAME) };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size(WINDOW)
            .with_icon(Arc::new(egui::IconData {
                rgba: include_bytes!(concat!(env!("OUT_DIR"), "/icon-64.rgba")).to_vec(),
                width: 64,
                height: 64,
            }))
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false),
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(&title, options, Box::new(move |cc| Ok(Box::new(App::new(cc, uninstall)))))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Setup,
    Working,
    Done,
    Failed,
}

struct App {
    neon: Option<Arc<shader::Neon>>,
    icon: egui::TextureHandle,
    uninstall: bool,
    stage: Stage,
    stage_at: f64,
    dir: String,
    flags: Vec<bool>,
    progress: common::Shared,
    finished: bool,
    /// Debug builds' SETUP_SHOT: when the picture was asked for.
    shot_asked: bool,
    /// `--auto`: unattended.
    auto: bool,
}

fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Segoe UI (+ Semibold) and Consolas from Windows, egui's own fonts behind.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut load = |name: &str, file: &str| -> bool {
        match std::fs::read(format!("{dir}{file}")) {
            Ok(bytes) => {
                fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = load("segoe", "segoeui.ttf");
    let semi = load("segoe-semibold", "seguisb.ttf");
    let mono = load("consolas", "consola.ttf");
    let symbols = load("segoe-symbol", "seguisym.ttf");
    let prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let first = |names: &[(&str, bool)], rest: &[String]| -> Vec<String> {
        names.iter().filter(|(_, ok)| *ok).map(|(n, _)| n.to_string()).chain(rest.iter().cloned()).collect()
    };
    let mut p = first(&[("segoe", regular)], &prop);
    let mut s = first(&[("segoe-semibold", semi), ("segoe", regular)], &prop);
    if symbols {
        p.push("segoe-symbol".into());
        s.push("segoe-symbol".into());
    }
    let m = first(&[("consolas", mono)], &fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Proportional, p);
    fonts.families.insert(semibold(), s);
    fonts.families.insert(FontFamily::Monospace, m);
    fonts
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, uninstall: bool) -> Self {
        cc.egui_ctx.set_fonts(fonts());
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let a = brand::A;
        cc.egui_ctx.global_style_mut(|s| {
            s.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 110);
            s.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
            // The window is see-through outside the glass panel.
            s.visuals.panel_fill = Color32::TRANSPARENT;
            s.visuals.text_cursor.stroke = Stroke::new(2.0_f32, a);
        });
        let neon = cc.gl.as_ref().and_then(|gl| shader::Neon::new(gl).ok()).map(Arc::new);
        let icon = cc.egui_ctx.load_texture(
            "icon",
            egui::ColorImage::from_rgba_unmultiplied(
                [64, 64],
                include_bytes!(concat!(env!("OUT_DIR"), "/icon-64.rgba")),
            ),
            egui::TextureOptions::LINEAR,
        );
        let dir = if uninstall { install::installed_dir() } else { install::default_dir() };
        Self {
            neon,
            icon,
            uninstall,
            stage: Stage::Setup,
            stage_at: 0.0,
            dir: dir.to_string_lossy().to_string(),
            flags: with_args(install::initial_flags(uninstall), uninstall),
            progress: Arc::new(Mutex::new(common::Progress::default())),
            finished: false,
            shot_asked: false,
            auto: std::env::args().any(|a| a == "--auto"),
        }
        .previewing()
        .started(&cc.egui_ctx)
    }

    /// `--auto`: go straight to work.
    fn started(mut self, ctx: &egui::Context) -> Self {
        if self.auto && preview::page().is_none() {
            // The Done page's extras (launching the app, Default apps)
            // open windows: not unattended.
            self.finished = true;
            self.start(ctx);
        }
        self
    }

    fn go(&mut self, ctx: &egui::Context, stage: Stage) {
        self.stage = stage;
        self.stage_at = ctx.input(|i| i.time);
    }

    fn options(&self) -> install::Options {
        install::Options { dir: self.dir.trim().into(), flags: self.flags.clone() }
    }

    fn start(&mut self, ctx: &egui::Context) {
        *self.progress.lock().unwrap() = common::Progress::default();
        let p = self.progress.clone();
        let ctx2 = ctx.clone();
        if self.uninstall {
            let dir = std::path::PathBuf::from(&self.dir);
            let flags = self.flags.clone();
            std::thread::spawn(move || {
                install::uninstall(dir, flags, p);
                ctx2.request_repaint();
            });
        } else {
            let opts = self.options();
            std::thread::spawn(move || {
                install::install(opts, p);
                ctx2.request_repaint();
            });
        }
        self.go(ctx, Stage::Working);
    }

    fn close(&self, ctx: &egui::Context) {
        if self.uninstall && self.stage == Stage::Done {
            common::remove_self(std::path::Path::new(&self.dir));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// The switches, as `--with=<key>` / `--without=<key>` set them (brand::Opt::key).
fn with_args(mut flags: Vec<bool>, uninstall: bool) -> Vec<bool> {
    let opts: &[brand::Opt] = if uninstall { &brand::UNINSTALL_OPTS } else { &brand::INSTALL_OPTS };
    for a in std::env::args() {
        let (key, on) = match (a.strip_prefix("--with="), a.strip_prefix("--without=")) {
            (Some(k), _) => (k, true),
            (_, Some(k)) => (k, false),
            _ => continue,
        };
        if let Some(i) = opts.iter().position(|o| o.key == key)
            && let Some(f) = flags.get_mut(i)
        {
            *f = on;
        }
    }
    flags
}

// ── Drawing helpers ────────────────────────────────────────────────────────

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

fn tint(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// A capsule filled left to right with `colors` (looping by `shift`).
fn gradient_capsule(painter: &egui::Painter, rect: Rect, colors: &[Color32], shift: f32, a: f32) {
    if rect.width() < 1.0 {
        return;
    }
    let at = |t: f32| -> Color32 {
        // Only wrap around when the gradient is moving (its ends then match).
        let u = if shift == 0.0 { t.clamp(0.0, 1.0) } else { (t + shift).rem_euclid(1.0) };
        let t = u * (colors.len() - 1) as f32;
        let i = (t.floor() as usize).min(colors.len() - 2);
        alpha(lerp(colors[i], colors[i + 1], t - i as f32), a)
    };
    // A smooth capsule underneath gives the anti-aliased edge; the gradient
    // (a mesh, which has none) sits half a pixel inside it.
    painter.rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), at(0.5));
    let rect = rect.shrink(0.6);
    let r = rect.height() / 2.0;
    let mut mesh = egui::Mesh::default();
    let n = ((rect.width() / 1.5) as usize).clamp(24, 400);
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let x = rect.left() + rect.width() * t;
        let dx = if x < rect.left() + r {
            rect.left() + r - x
        } else if x > rect.right() - r {
            x - (rect.right() - r)
        } else {
            0.0
        };
        let h = (r * r - dx * dx).max(0.0).sqrt();
        let c = at(t);
        mesh.colored_vertex(pos2(x, rect.center().y - h), c);
        mesh.colored_vertex(pos2(x, rect.center().y + h), c);
        if k > 0 {
            let b = (2 * k) as u32;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn glow(painter: &egui::Painter, rect: Rect, radius: f32, color: Color32, blur: u8) {
    let s = egui::epaint::Shadow { offset: [0, 0], blur, spread: 0, color };
    painter.add(s.as_shape(rect, CornerRadius::same(radius as u8)));
}

fn white_pill(ui: &mut egui::Ui, rect: Rect, id: &str, label: &str, a: f32) -> bool {
    let r = ui.interact(rect, Id::unique(id), Sense::click());
    let lit = ui.ctx().animate_bool_with_time(r.id.with("h"), r.hovered(), 0.2);
    let p = ui.painter();
    glow(p, rect, rect.height() / 2.0, alpha(lerp(brand::A, Color32::WHITE, 0.5), (0.35 + 0.3 * lit) * a), 24);
    p.rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), alpha(BRIGHT, a));
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::new(14.0, semibold()), alpha(Color32::from_rgb(10, 10, 13), a));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

fn ghost_pill(ui: &mut egui::Ui, rect: Rect, id: &str, label: &str, a: f32) -> bool {
    let r = ui.interact(rect, Id::unique(id), Sense::click());
    let lit = ui.ctx().animate_bool_with_time(r.id.with("h"), r.hovered(), 0.2);
    let p = ui.painter();
    let cr = CornerRadius::same((rect.height() / 2.0) as u8);
    p.rect_filled(rect, cr, alpha(Color32::from_white_alpha(255), (0.05 + 0.05 * lit) * a));
    p.rect_stroke(rect, cr, Stroke::new(1.0_f32, alpha(Color32::from_white_alpha(255), 0.15 * a)), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(14.0), alpha(Color32::from_rgb(212, 212, 216), a));
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

/// An A → B capsule with a glowing white knob.
fn toggle(ui: &mut egui::Ui, rect: Rect, id: &str, on: &mut bool, a: f32) {
    let r = ui.interact(rect, Id::unique(id), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), *on, 0.35);
    // Springy knob: overshoot a little.
    let ease = t + (t * std::f32::consts::PI).sin() * 0.12;
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), alpha(Color32::from_white_alpha(255), 0.1 * a));
    if t > 0.01 {
        glow(p, rect, 13.0, alpha(brand::B, 0.55 * t * a), 14);
        gradient_capsule(p, rect, &[brand::B, brand::A], 0.0, t * a);
    }
    let knob = pos2(rect.left() + 13.0 + 18.0 * ease, rect.center().y);
    glow(p, Rect::from_center_size(knob, vec2(20.0, 20.0)), 10.0, alpha(Color32::WHITE, 0.5 * a), 10);
    p.circle_filled(knob, 10.0, alpha(Color32::WHITE, a));
}

fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Text wrapped at `width`, its top-left at `at`; returns its height.
fn wrapped(painter: &egui::Painter, at: egui::Pos2, text: &str, font: FontId, color: Color32, width: f32, centred: bool) -> f32 {
    let g = painter.layout(text.into(), font, color, width);
    let h = g.size().y;
    let x = if centred { at.x - g.size().x / 2.0 } else { at.x };
    painter.galley(pos2(x, at.y), g, color);
    h
}

// ── The app ────────────────────────────────────────────────────────────────

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        ctx.request_repaint();
        preview::shot(self, ctx);
        // Pick up the installer thread's progress.
        let (pct, step, done, error, note, labels) = {
            let g = self.progress.lock().unwrap();
            (g.pct, g.step, g.done, g.error.clone(), g.note.clone(), g.label.clone())
        };
        if self.stage == Stage::Working && done {
            self.go(ctx, Stage::Done);
        }
        if self.stage == Stage::Working && error.is_some() {
            self.go(ctx, Stage::Failed);
        }
        // Unattended: close a moment after the end, saying how it went.
        if self.auto && matches!(self.stage, Stage::Done | Stage::Failed) && ctx.input(|i| i.time) - self.stage_at > 2.5 {
            if self.stage == Stage::Failed {
                if let Some(e) = &error {
                    eprintln!("{e}");
                }
                std::process::exit(1);
            }
            self.close(ctx);
        }

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(root, |ui| {
            let screen = ui.max_rect();
            let time = ui.input(|i| i.time);
            let panel = Rect::from_center_size(screen.center(), vec2(PANEL[0], PANEL[1]));
            // Rise into view after each stage change.
            let p = (((time - self.stage_at) / 0.6) as f32).clamp(0.0, 1.0);
            let a = 1.0 - (1.0 - p).powi(3);
            let dy = 14.0 * (1.0 - a);
            let x0 = panel.left() + 40.0;
            let body_top = panel.top() + 48.0;

            // The logo tile for this stage (drawn by the shader).
            let tile = match self.stage {
                Stage::Setup => Some((Rect::from_min_size(pos2(x0, body_top + 34.0 + dy), vec2(76.0, 76.0)), 22.0)),
                Stage::Done | Stage::Failed => Some((
                    Rect::from_center_size(pos2(panel.center().x, body_top + 150.0 + dy), vec2(120.0, 120.0)),
                    34.0,
                )),
                Stage::Working => None,
            };
            if let Some(neon) = &self.neon {
                ui.painter().add(shader::callback(
                    neon.clone(),
                    screen,
                    shader::Frame { panel, radius: 26.0, tile: tile.map(|(r, rad)| (r, rad, a)), time: time as f32 },
                ));
            } else {
                // No shader (very old graphics): plain glass, the icon in the tile.
                ui.painter().rect_filled(panel, CornerRadius::same(26), brand::FACE);
                ui.painter().rect_stroke(panel, CornerRadius::same(26), Stroke::new(1.5_f32, brand::A), StrokeKind::Inside);
                if let Some((r, rad)) = tile {
                    ui.painter().rect_filled(r, CornerRadius::same(rad as u8), brand::FACE);
                    ui.painter().rect_stroke(r, CornerRadius::same(rad as u8), Stroke::new(2.0_f32, brand::B), StrokeKind::Inside);
                    ui.painter().image(
                        self.icon.id(),
                        r.shrink(r.width() * 0.17),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        alpha(Color32::WHITE, a),
                    );
                }
            }
            let painter = ui.painter().clone();

            // Title bar: drag to move, minimize, close.
            let bar = Rect::from_min_size(panel.min, vec2(panel.width(), 48.0));
            let drag = ui.interact(bar.shrink2(vec2(90.0, 0.0)).translate(vec2(-45.0, 0.0)), Id::unique("bar"), Sense::click_and_drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            painter.line_segment(
                [pos2(bar.left() + 1.0, bar.bottom()), pos2(bar.right() - 1.0, bar.bottom())],
                Stroke::new(1.0_f32, Color32::from_white_alpha(15)),
            );
            let lx = bar.left() + 20.0;
            let lc = bar.center().y;
            let icon = Rect::from_center_size(pos2(lx + 9.0, lc), vec2(20.0, 20.0));
            glow(&painter, icon.shrink(3.0), 6.0, alpha(brand::B, 0.35), 10);
            painter.image(self.icon.id(), icon, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            let heading = if self.uninstall { format!("Uninstall {}", brand::NAME) } else { format!("{} Setup", brand::NAME) };
            let hg = painter.layout_no_wrap(heading, FontId::new(13.0, semibold()), Color32::from_rgb(212, 212, 216));
            let hw = hg.size().x;
            painter.galley(pos2(lx + 28.0, lc - hg.size().y / 2.0), hg, Color32::WHITE);
            painter.text(pos2(lx + 40.0 + hw, lc), Align2::LEFT_CENTER, format!("v{}", common::VERSION), mono(10.0), DIM);
            for (k, glyph) in ["–", "×"].iter().enumerate() {
                let b = Rect::from_min_size(pos2(bar.right() - 92.0 + k as f32 * 44.0, bar.top() + 8.0), vec2(40.0, 32.0));
                let r = ui.interact(b, Id::unique(("win", k)), Sense::click());
                if r.hovered() {
                    let fill = if k == 1 { Color32::from_rgba_unmultiplied(190, 24, 93, 200) } else { Color32::from_white_alpha(18) };
                    painter.rect_filled(b, CornerRadius::same(10), fill);
                }
                painter.text(b.center(), Align2::CENTER_CENTER, *glyph, FontId::proportional(16.0), MUTED);
                if r.clicked() {
                    if k == 0 {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    } else if self.stage != Stage::Working {
                        self.close(ctx);
                    }
                }
            }

            ui.scope(|ui| {
                ui.set_opacity(a);
                match self.stage {
                    Stage::Setup => self.setup(ui, panel, x0, body_top + dy, a),
                    Stage::Working => self.working(ui, panel, body_top + dy, pct, step, &labels),
                    Stage::Done => self.done(ui, ctx, panel, body_top + dy, a, note.as_deref()),
                    Stage::Failed => self.failed(ui, ctx, panel, body_top + dy, a, error.as_deref().unwrap_or("")),
                }
            });
        });
    }
}

impl App {
    fn setup(&mut self, ui: &mut egui::Ui, panel: Rect, x0: f32, top: f32, a: f32) {
        let painter = ui.painter().clone();
        let y0 = top + 34.0;
        let (title, sub) =
            if self.uninstall { (brand::UNINSTALL_TITLE, brand::UNINSTALL_SUB) } else { (brand::INSTALL_TITLE, brand::INSTALL_SUB) };
        let right = panel.right() - 40.0;
        painter.text(pos2(x0 + 98.0, y0 + 22.0), Align2::LEFT_CENTER, title, FontId::new(30.0, semibold()), BRIGHT);
        wrapped(&painter, pos2(x0 + 98.0, y0 + 46.0), sub, FontId::proportional(14.0), MUTED, right - x0 - 98.0, false);

        let mut y = y0 + 100.0;
        if !self.uninstall {
            painter.text(pos2(x0, y + 6.0), Align2::LEFT_CENTER, "INSTALL TO", mono(11.0), DIM);
            let field_right = if brand::DIR_FIXED { right } else { right - 120.0 };
            let field = Rect::from_min_max(pos2(x0, y + 20.0), pos2(field_right, y + 62.0));
            painter.rect_filled(field, CornerRadius::same(14), Color32::from_black_alpha(85));
            painter.rect_stroke(field, CornerRadius::same(14), Stroke::new(1.0_f32, Color32::from_white_alpha(31)), StrokeKind::Inside);
            if brand::DIR_FIXED {
                painter.text(
                    pos2(field.left() + 14.0, field.center().y),
                    Align2::LEFT_CENTER,
                    &self.dir,
                    mono(13.0),
                    Color32::from_rgb(228, 228, 231),
                );
            } else {
                ui.put(
                    field.shrink2(vec2(14.0, 11.0)),
                    egui::TextEdit::singleline(&mut self.dir)
                        .frame(egui::Frame::NONE)
                        .font(mono(13.0))
                        .text_color(Color32::from_rgb(228, 228, 231)),
                );
                let change = Rect::from_min_max(pos2(right - 108.0, y + 20.0), pos2(right, y + 62.0));
                if ghost_pill(ui, change, "change", "Change…", a)
                    && let Some(d) = rfd::FileDialog::new().set_title(format!("Install {} to", brand::NAME)).pick_folder()
                {
                    // A folder of its own inside the one picked.
                    let named = d.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(brand::NAME));
                    self.dir = if named { d } else { d.join(brand::NAME) }.to_string_lossy().to_string();
                }
            }
            y += 70.0;
            if let Some(n) = brand::DIR_NOTE {
                painter.text(pos2(x0 + 2.0, y), Align2::LEFT_CENTER, n, FontId::proportional(12.0), FAINT);
                y += 20.0;
            } else {
                y += 6.0;
            }
            y += 10.0;
        }

        // Options card.
        let rows: &[brand::Opt] = if self.uninstall { &brand::UNINSTALL_OPTS } else { &brand::INSTALL_OPTS };
        let card = Rect::from_min_size(pos2(x0, y), vec2(right - x0, rows.len() as f32 * 62.0));
        painter.rect_filled(card, CornerRadius::same(18), Color32::from_white_alpha(5));
        painter.rect_stroke(card, CornerRadius::same(18), Stroke::new(1.0_f32, Color32::from_white_alpha(18)), StrokeKind::Inside);
        let n = rows.len();
        for (k, opt) in rows.iter().enumerate() {
            let row = Rect::from_min_size(pos2(card.left(), card.top() + k as f32 * 62.0), vec2(card.width(), 62.0));
            if k + 1 < n {
                painter.line_segment(
                    [pos2(row.left() + 1.0, row.bottom()), pos2(row.right() - 1.0, row.bottom())],
                    Stroke::new(1.0_f32, Color32::from_white_alpha(13)),
                );
            }
            painter.text(pos2(row.left() + 18.0, row.top() + 22.0), Align2::LEFT_CENTER, opt.name, FontId::new(14.0, semibold()), TEXT);
            painter.text(pos2(row.left() + 18.0, row.top() + 42.0), Align2::LEFT_CENTER, opt.desc, FontId::proportional(12.0), DIM);
            let t = Rect::from_min_size(pos2(row.right() - 62.0, row.center().y - 13.0), vec2(44.0, 26.0));
            if let Some(flag) = self.flags.get_mut(k) {
                toggle(ui, t, &format!("opt{k}"), flag, a);
            }
        }
        if self.uninstall
            && let Some(n) = brand::UNINSTALL_NOTE
        {
            wrapped(&painter, pos2(x0 + 2.0, card.bottom() + 16.0), n, FontId::proportional(12.0), AMBER, right - x0, false);
        }

        // Footer.
        let fy = panel.bottom() - 30.0 - 44.0;
        if !self.uninstall {
            let mb = (common::payload_size() as f64 / 1_048_576.0).ceil().max(1.0);
            painter.text(
                pos2(x0, fy + 22.0),
                Align2::LEFT_CENTER,
                format!("Windows 10 or 11 (64-bit) · about {mb} MB"),
                FontId::proportional(12.0),
                FAINT,
            );
        }
        let go = Rect::from_min_size(pos2(right - 120.0, fy), vec2(120.0, 44.0));
        let cancel = Rect::from_min_size(pos2(go.left() - 112.0, fy), vec2(100.0, 44.0));
        if ghost_pill(ui, cancel, "cancel", "Cancel", a) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let can_go = self.uninstall || !self.dir.trim().is_empty();
        if white_pill(ui, go, "go", if self.uninstall { "Uninstall" } else { "Install" }, if can_go { a } else { a * 0.4 }) && can_go {
            let ctx = ui.ctx().clone();
            self.start(&ctx);
        }
    }

    fn working(&mut self, ui: &mut egui::Ui, panel: Rect, top: f32, pct: f32, step: usize, labels: &[Option<String>; 4]) {
        let painter = ui.painter().clone();
        let x0 = panel.left() + 56.0;
        let right = panel.right() - 56.0;
        let base = if self.uninstall { brand::UNINSTALL_STEPS } else { brand::INSTALL_STEPS };
        let names: Vec<String> = (0..4).map(|k| labels[k].clone().unwrap_or_else(|| base[k].to_string())).collect();
        // The bar eases toward the real value.
        let shown = ui.ctx().animate_value_with_time(Id::unique("pct"), pct, 0.35);
        let y = top + 120.0;
        painter.text(pos2(x0, y), Align2::LEFT_CENTER, if self.uninstall { "UNINSTALLING" } else { "INSTALLING" }, mono(11.0), DIM);
        let label = if pct >= 100.0 { "Finishing up".to_string() } else { format!("{}…", base[step.min(3)]) };
        painter.text(pos2(x0, y + 34.0), Align2::LEFT_CENTER, label, FontId::new(26.0, semibold()), BRIGHT);
        let num = painter.layout_no_wrap(format!("{}", shown.round() as i32), mono(40.0), BRIGHT);
        let pct_w = painter.layout_no_wrap("%".into(), mono(20.0), DIM).size().x;
        painter.galley(pos2(right - pct_w - num.size().x - 2.0, y + 8.0), num, BRIGHT);
        painter.text(pos2(right, y + 40.0), Align2::RIGHT_BOTTOM, "%", mono(20.0), DIM);

        let track = Rect::from_min_size(pos2(x0, y + 74.0), vec2(right - x0, 14.0));
        painter.rect_filled(track, CornerRadius::same(7), Color32::from_white_alpha(13));
        painter.rect_stroke(track, CornerRadius::same(7), Stroke::new(1.0_f32, Color32::from_white_alpha(18)), StrokeKind::Inside);
        let fill = Rect::from_min_size(track.min, vec2((track.width() * shown / 100.0).max(14.0), 14.0));
        let t = ui.input(|i| i.time) as f32;
        glow(&painter, fill, 7.0, alpha(brand::B, 0.6), 22);
        glow(&painter, fill, 7.0, alpha(brand::A, 0.3), 40);
        gradient_capsule(&painter, fill, &[brand::A, brand::B, brand::C, brand::A], -t / 2.4, 1.0);

        // Steps, 2 × 2.
        let gw = (right - x0 - 12.0) / 2.0;
        for (k, name) in names.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(x0 + (k % 2) as f32 * (gw + 12.0), track.bottom() + 30.0 + (k / 2) as f32 * 56.0),
                vec2(gw, 44.0),
            );
            let finished = k < step || pct >= 100.0;
            let now = k == step && pct < 100.0;
            let (border, bg) =
                if now { (tint(brand::B, 102), tint(brand::B, 20)) } else { (Color32::from_white_alpha(18), Color32::from_white_alpha(5)) };
            painter.rect_filled(r, CornerRadius::same(14), bg);
            painter.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0_f32, border), StrokeKind::Inside);
            let dot = pos2(r.left() + 21.0, r.center().y);
            let (dc, gc) = if finished {
                (GREEN, Some(GREEN))
            } else if now {
                (lerp(brand::B, Color32::WHITE, 0.3), Some(brand::B))
            } else {
                (Color32::from_white_alpha(38), None)
            };
            if let Some(g) = gc {
                glow(&painter, Rect::from_center_size(dot, vec2(10.0, 10.0)), 5.0, alpha(g, 0.9), 12);
            }
            painter.circle_filled(dot, 5.0, dc);
            painter.text(
                pos2(r.left() + 38.0, r.center().y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(13.0),
                if finished || now { Color32::from_rgb(228, 228, 231) } else { FAINT },
            );
        }
    }

    fn done(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, panel: Rect, top: f32, a: f32, note: Option<&str>) {
        let painter = ui.painter().clone();
        let c = panel.center().x;
        let y = top + 240.0;
        let (title, sub) = if self.uninstall { (brand::REMOVED_TITLE, brand::REMOVED_SUB) } else { (brand::DONE_TITLE, brand::DONE_SUB) };
        painter.text(pos2(c, y), Align2::CENTER_CENTER, title, FontId::new(34.0, semibold()), BRIGHT);
        let h = wrapped(&painter, pos2(c, y + 30.0), sub, FontId::proportional(14.0), MUTED, 460.0, true);
        if let Some(note) = note {
            wrapped(&painter, pos2(c, y + 42.0 + h), note, FontId::proportional(12.0), AMBER, 540.0, true);
        }
        let by = panel.bottom() - 30.0 - 44.0;
        if self.uninstall {
            let close = Rect::from_center_size(pos2(c, by + 22.0), vec2(120.0, 44.0));
            if white_pill(ui, close, "close", "Close", a) {
                self.close(ctx);
            }
            return;
        }
        let launch_label = format!("Launch {}", brand::NAME);
        let lw = 60.0 + 8.0 * launch_label.len() as f32;
        let launch = Rect::from_min_size(pos2(c + 6.0, by), vec2(lw, 44.0));
        let close = Rect::from_min_size(pos2(c - 6.0 - 110.0, by), vec2(110.0, 44.0));
        if ghost_pill(ui, close, "close", "Close", a) {
            self.close(ctx);
        }
        let launch_on = self.flags.get(install::LAUNCH_FLAG).copied().unwrap_or(false);
        if white_pill(ui, launch, "launch", &launch_label, a) {
            // Not twice if it was started when setup finished.
            if !launch_on {
                install::launch(&self.options());
            }
            self.close(ctx);
        }
        // On arrival: what the options asked for (start the app, …), once.
        if !self.finished && preview::page().is_none() {
            self.finished = true;
            install::finish(&self.options());
        }
    }

    fn failed(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, panel: Rect, top: f32, a: f32, error: &str) {
        let painter = ui.painter().clone();
        let c = panel.center().x;
        let y = top + 240.0;
        painter.text(pos2(c, y), Align2::CENTER_CENTER, "Setup couldn't finish", FontId::new(30.0, semibold()), BRIGHT);
        wrapped(&painter, pos2(c, y + 30.0), error, FontId::proportional(14.0), ROSE, 540.0, true);
        let by = panel.bottom() - 30.0 - 44.0;
        let retry = Rect::from_min_size(pos2(c + 6.0, by), vec2(120.0, 44.0));
        let close = Rect::from_min_size(pos2(c - 6.0 - 110.0, by), vec2(110.0, 44.0));
        if ghost_pill(ui, close, "close", "Close", a) {
            self.close(ctx);
        }
        if white_pill(ui, retry, "retry", "Try again", a) {
            self.go(ctx, Stage::Setup);
        }
    }
}

/// Debug builds: SETUP_PREVIEW=setup|working|done|failed|uninstall|uninstall-done
/// opens that page with made-up progress (nothing is installed), and
/// SETUP_SHOT=<file.bmp> saves the window to it after a moment and closes.
mod preview {
    use super::*;

    pub fn page() -> Option<String> {
        if cfg!(debug_assertions) { std::env::var("SETUP_PREVIEW").ok().filter(|p| !p.is_empty()) } else { None }
    }

    impl App {
        pub fn previewing(mut self) -> Self {
            let Some(page) = page() else { return self };
            let mut g = common::Progress::default();
            match page.as_str() {
                "working" => {
                    g.pct = 71.0;
                    g.step = 2;
                    g.label[1] = Some("Visual C++ runtime · already installed".into());
                    self.stage = Stage::Working;
                }
                "done" | "uninstall-done" => {
                    g.pct = 100.0;
                    g.done = true;
                    self.stage = Stage::Done;
                    // Pretend the app was started already (no Launch on arrival).
                    self.finished = true;
                }
                "failed" => {
                    g.error = Some(format!("Couldn't write {}\\app.exe (Access is denied.). Close {} and try again.", self.dir, brand::NAME));
                    self.stage = Stage::Failed;
                }
                _ => {}
            }
            *self.progress.lock().unwrap() = g;
            self
        }
    }

    pub fn shot(app: &mut App, ctx: &egui::Context) {
        if !cfg!(debug_assertions) {
            return;
        }
        let Some(path) = std::env::var_os("SETUP_SHOT") else { return };
        if !app.shot_asked && ctx.input(|i| i.time) > 1.6 {
            app.shot_asked = true;
            let ctx2 = ctx.clone();
            ctx.request_screenshot(move |img| {
                let _ = std::fs::write(&path, bmp(&img));
                ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
    }

    /// 32-bit top-down BMP (with alpha).
    fn bmp(img: &egui::ColorImage) -> Vec<u8> {
        let (w, h) = (img.resolution()[0] as u32, img.resolution()[1] as u32);
        let mut v = Vec::with_capacity(54 + (w * h * 4) as usize);
        v.extend_from_slice(b"BM");
        v.extend_from_slice(&(54 + w * h * 4).to_le_bytes());
        v.extend_from_slice(&[0; 4]);
        v.extend_from_slice(&54u32.to_le_bytes());
        v.extend_from_slice(&40u32.to_le_bytes());
        v.extend_from_slice(&(w as i32).to_le_bytes());
        v.extend_from_slice(&(-(h as i32)).to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&32u16.to_le_bytes());
        v.extend_from_slice(&[0; 24]);
        for p in img.pixels() {
            let [r, g, b, a] = p.to_array();
            v.extend_from_slice(&[b, g, r, a]);
        }
        v
    }
}
