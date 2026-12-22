//! Vexel's look: near-black stage, frosted-glass floating bars, violet → cyan accents.

use eframe::egui::{self, Color32, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Stroke, TextStyle, Vec2, pos2, vec2};

pub const BG: Color32 = Color32::from_rgb(6, 7, 12);
pub const TEXT: Color32 = Color32::from_rgb(238, 241, 250);
pub const DIM: Color32 = Color32::from_rgb(154, 163, 184);
pub const MUTED: Color32 = Color32::from_rgb(104, 112, 137);
pub const VIOLET: Color32 = Color32::from_rgb(140, 92, 255);
pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const RED: Color32 = Color32::from_rgb(255, 84, 112);
pub const AMBER: Color32 = Color32::from_rgb(255, 184, 48);
/// Good news: an update is available.
pub const GREEN: Color32 = Color32::from_rgb(52, 211, 120);

/// Frosted glass panel fill and its hairline edge.
pub const GLASS: Color32 = Color32::from_rgba_premultiplied(11, 13, 22, 214);
pub const GLASS_EDGE: Color32 = Color32::from_rgba_premultiplied(40, 44, 62, 90);
pub const HOVER: Color32 = Color32::from_rgba_premultiplied(30, 30, 34, 30);

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, semibold())
}

/// Segoe UI (+ Semibold) from the system, falling back to egui's bundled font.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\Fonts\\";
    let mut load = |name: &str, file: &str| -> bool {
        match std::fs::read(format!("{dir}{file}")) {
            Ok(bytes) => {
                fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = load("segoe", "segoeui.ttf");
    let semi = load("segoe-semibold", "seguisb.ttf");
    let symbols = load("segoe-symbol", "seguisym.ttf");
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    if regular {
        prop.insert(0, "segoe".into());
    }
    if symbols {
        prop.push("segoe-symbol".into());
    }
    let mut semi_family: Vec<String> = Vec::new();
    if semi {
        semi_family.push("segoe-semibold".into());
    }
    semi_family.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(semibold(), semi_family);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = GLASS;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = VIOLET.gamma_multiply(0.6);
    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) };
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, font(14.5));
        s.text_styles.insert(TextStyle::Button, font(14.0));
        s.text_styles.insert(TextStyle::Small, font(12.0));
        s.text_styles.insert(TextStyle::Heading, bold(22.0));
        s.interaction.tooltip_delay = 0.35;
    });
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

/// Horizontal violet → cyan bar with round caps. `span` is the full bar the gradient
/// runs across, so a partly filled bar keeps the same colours at each position.
pub fn gradient_bar(p: &Painter, rect: Rect, span: Rect, alpha: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    // Colour is a linear function of position (left→right with a slight diagonal), so a
    // triangle fan reproduces it exactly over the whole capsule, round ends included.
    let tilt = 0.35;
    let total = (span.width() + tilt * span.height()).max(1.0);
    let at = |q: Pos2| {
        let t = ((q.x - span.left()) + tilt * (q.y - span.top())) / total;
        lerp_color(VIOLET, CYAN, t.clamp(0.0, 1.0)).gamma_multiply(alpha)
    };
    let r = (rect.height() / 2.0).min(rect.width() / 2.0);
    let (lc, rc) = (pos2(rect.left() + r, rect.center().y), pos2(rect.right() - r, rect.center().y));
    // Outline: right cap (top→bottom), then left cap (bottom→top); points + outward normals.
    let seg = ((r * 0.9) as usize).clamp(8, 32);
    let mut outline: Vec<(Pos2, Vec2)> = Vec::with_capacity(seg * 2 + 2);
    for (c, a0) in [(rc, -std::f32::consts::FRAC_PI_2), (lc, std::f32::consts::FRAC_PI_2)] {
        for i in 0..=seg {
            let a = a0 + std::f32::consts::PI * i as f32 / seg as f32;
            let n = vec2(a.cos(), a.sin());
            outline.push((c + n * r, n));
        }
    }
    let mut mesh = Mesh::default();
    let feather = 0.6;
    let center = rect.center();
    mesh.colored_vertex(center, at(center));
    for (q, n) in &outline {
        let inner = *q - *n * feather;
        mesh.colored_vertex(inner, at(inner));
        mesh.colored_vertex(*q + *n * feather, Color32::TRANSPARENT);
    }
    let n = outline.len() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        let (ii, io, ji, jo) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, ii, ji);
        // Anti-aliased rim.
        mesh.add_triangle(ii, io, jo);
        mesh.add_triangle(ii, jo, ji);
    }
    p.add(mesh);
}

/// Soft radial glow (stacked translucent circles; egui has no blur).
pub fn glow(p: &Painter, center: Pos2, radius: f32, color: Color32, strength: f32) {
    // Many faint layers: fewer, stronger ones show visible rings.
    let steps = 48;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let r = radius * (1.0 - t);
        p.circle_filled(center, r, color.gamma_multiply(strength * 0.022 * (0.3 + t)));
    }
}

pub fn hairline() -> Stroke {
    Stroke::new(1.0, GLASS_EDGE)
}
