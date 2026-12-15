//! Vector icons painted with egui shapes (crisp at any DPI, no icon font needed).

use eframe::egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Back10,
    Forward10,
    /// Volume with 0–2 waves.
    Volume(u8),
    Muted,
    Fullscreen,
    ExitFullscreen,
    Close,
    Minimize,
    Maximize,
    Restore,
    Pin,
    Open,
}

fn arc(p: &Painter, c: Pos2, r: f32, a0: f32, a1: f32, stroke: Stroke) {
    let n = 24;
    let pts: Vec<Pos2> = (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        pos2(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect();
    p.add(Shape::line(pts, stroke));
}

pub fn draw(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let at = |x: f32, y: f32| pos2(c.x + (x - 0.5) * s, c.y + (y - 0.5) * s);
    let w = (s * 0.085).max(1.4);
    let stroke = Stroke::new(w, color);
    match icon {
        Icon::Play => {
            p.add(Shape::convex_polygon(vec![at(0.32, 0.2), at(0.82, 0.5), at(0.32, 0.8)], color, Stroke::NONE));
        }
        Icon::Pause => {
            for x in [0.28, 0.58] {
                p.rect_filled(Rect::from_min_max(at(x, 0.2), at(x + 0.15, 0.8)), CornerRadius::same((s * 0.04) as u8), color);
            }
        }
        Icon::Back10 | Icon::Forward10 => {
            let back = icon == Icon::Back10;
            let r = s * 0.36;
            let (a0, a1) = if back { (-1.2f32, 3.9f32) } else { (-1.94f32, 3.16f32) };
            // Arc that leaves a gap at the top, arrowhead on the gap's leading end.
            let (start, end) = if back { (a0, a1) } else { (a0, a1) };
            arc(p, c, r, start, end, stroke);
            let tip_a = if back { a0 } else { a1 };
            let tip = pos2(c.x + r * tip_a.cos(), c.y + r * tip_a.sin());
            let dir = if back { 1.0 } else { -1.0 };
            let head = s * 0.16;
            p.add(Shape::convex_polygon(
                vec![tip + vec2(-head * 0.2 * dir, -head * 0.75), tip + vec2(head * 0.9 * dir, -head * 0.05), tip + vec2(-head * 0.1 * dir, head * 0.7)],
                color,
                Stroke::NONE,
            ));
            p.text(c + vec2(0.0, s * 0.02), Align2::CENTER_CENTER, "10", theme::bold(s * 0.3), color);
        }
        Icon::Volume(_) | Icon::Muted => {
            let body = vec![at(0.14, 0.38), at(0.3, 0.38), at(0.5, 0.2), at(0.5, 0.8), at(0.3, 0.62), at(0.14, 0.62)];
            p.add(Shape::convex_polygon(body, color, Stroke::NONE));
            match icon {
                Icon::Volume(level) => {
                    if level >= 1 {
                        arc(p, at(0.5, 0.5), s * 0.14, -0.9, 0.9, stroke);
                    }
                    if level >= 2 {
                        arc(p, at(0.5, 0.5), s * 0.28, -0.9, 0.9, stroke);
                    }
                }
                _ => {
                    p.line_segment([at(0.62, 0.38), at(0.86, 0.62)], stroke);
                    p.line_segment([at(0.86, 0.38), at(0.62, 0.62)], stroke);
                }
            }
        }
        Icon::Fullscreen | Icon::ExitFullscreen => {
            let l = 0.22;
            let corners = [(0.18, 0.18, 1.0, 1.0), (0.82, 0.18, -1.0, 1.0), (0.18, 0.82, 1.0, -1.0), (0.82, 0.82, -1.0, -1.0)];
            for (x, y, dx, dy) in corners {
                let (x, y, dx, dy) = if icon == Icon::ExitFullscreen { (x + dx * l, y + dy * l, -dx, -dy) } else { (x, y, dx, dy) };
                p.add(Shape::line(vec![at(x + dx * l, y), at(x, y), at(x, y + dy * l)], stroke));
            }
        }
        Icon::Close => {
            p.line_segment([at(0.28, 0.28), at(0.72, 0.72)], stroke);
            p.line_segment([at(0.72, 0.28), at(0.28, 0.72)], stroke);
        }
        Icon::Minimize => {
            p.line_segment([at(0.26, 0.5), at(0.74, 0.5)], stroke);
        }
        Icon::Maximize => {
            p.rect_stroke(Rect::from_min_max(at(0.28, 0.28), at(0.72, 0.72)), CornerRadius::same(2), stroke, StrokeKind::Middle);
        }
        Icon::Restore => {
            p.rect_stroke(Rect::from_min_max(at(0.26, 0.36), at(0.64, 0.74)), CornerRadius::same(2), stroke, StrokeKind::Middle);
            p.add(Shape::line(vec![at(0.38, 0.36), at(0.38, 0.26), at(0.74, 0.26), at(0.74, 0.62), at(0.64, 0.62)], stroke));
        }
        Icon::Pin => {
            // Push-pin: head, body, needle.
            p.add(Shape::convex_polygon(vec![at(0.36, 0.18), at(0.64, 0.18), at(0.6, 0.26), at(0.4, 0.26)], color, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(0.42, 0.26), at(0.58, 0.26), at(0.66, 0.56), at(0.34, 0.56)], color, Stroke::NONE));
            p.line_segment([at(0.5, 0.56), at(0.5, 0.84)], stroke);
        }
        Icon::Open => {
            p.add(Shape::line(
                vec![at(0.14, 0.76), at(0.14, 0.26), at(0.4, 0.26), at(0.47, 0.34), at(0.84, 0.34), at(0.84, 0.76), at(0.14, 0.76)],
                stroke,
            ));
            p.line_segment([at(0.14, 0.46), at(0.84, 0.46)], stroke);
        }
    }
}
