//! The neon layer, drawn on the GPU under egui: the drifting haze, the glass
//! panel with its spinning colour rim and soft glow, and the logo tile (a
//! partial beam rim round the app's logo). Colours and the logo come from
//! brand.rs; egui draws the text and controls on top.

use std::sync::Arc;

use eframe::egui;

use eframe::glow::{self, HasContext};

use crate::brand;

const VERTEX: &str = r#"
const vec2 POS[3] = vec2[3](vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
void main() { gl_Position = vec4(POS[gl_VertexID], 0.0, 1.0); }
"#;

/// Everything up to the logo (brand::LOGO_GLSL goes after it).
const HEAD: &str = r#"
precision highp float;
uniform vec2 u_px;        // framebuffer size, pixels
uniform float u_ppp;      // pixels per point
uniform float u_time;
uniform vec4 u_panel;     // x, y, w, h in points
uniform float u_radius;
uniform vec4 u_tile;      // logo tile
uniform float u_tile_r;
uniform float u_tile_a;
uniform vec3 u_rim[4];    // the rim's colours, looped
uniform vec3 u_haze[2];
uniform vec3 u_beam[3];   // the tile's beam: a → b → c
uniform vec3 u_face;      // panel and tile fill
out vec4 o;

float sdRound(vec2 p, vec4 r, float rad) {
    vec2 c = r.xy + r.zw * 0.5;
    vec2 q = abs(p - c) - (r.zw * 0.5 - rad);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - rad;
}
float sdSeg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a, ba = b - a;
    float h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}
vec3 spectrum(float t) {
    t = fract(t) * 4.0;
    int i = int(floor(t));
    return mix(u_rim[i], u_rim[(i + 1) % 4], fract(t));
}
// CSS conic-gradient: 0 at the top, clockwise, as a 0..1 turn.
float conic(vec2 p, vec2 c, float spin) {
    return fract(atan(p.x - c.x, -(p.y - c.y)) / 6.2831853 - spin);
}
vec4 over(vec4 top, vec4 under) { return top + under * (1.0 - top.a); }
// Coverage of a shape `d` points inside its edge, anti-aliased over `aa`.
float cover(float d, float aa) { return clamp(d / aa + 0.5, 0.0, 1.0); }
"#;

const MAIN: &str = r#"
void main() {
    vec2 p = vec2(gl_FragCoord.x, u_px.y - gl_FragCoord.y) / u_ppp;
    vec4 col = vec4(0.0);
    vec2 pc = u_panel.xy + u_panel.zw * 0.5;

    // Haze: two soft glows drifting behind the window, faded out well before
    // the window's edges so its square never shows.
    vec2 d1 = (p - (pc + vec2(-150.0 + 40.0 * sin(u_time * 0.39), -60.0 + 24.0 * cos(u_time * 0.31)))) / vec2(420.0, 240.0);
    vec2 d2 = (p - (pc + vec2(170.0 + 36.0 * cos(u_time * 0.33), 70.0 + 22.0 * sin(u_time * 0.47)))) / vec2(380.0, 220.0);
    vec2 win = u_px / u_ppp;
    vec2 edge = min(p, win - p);
    float fade = smoothstep(0.0, 56.0, min(edge.x, edge.y));
    float h1 = exp(-dot(d1, d1) * 2.2) * 0.34 * fade;
    float h2 = exp(-dot(d2, d2) * 2.2) * 0.22 * fade;
    col = over(vec4(u_haze[0] * h1, h1), col);
    col = over(vec4(u_haze[1] * h2, h2), col);

    // Panel: soft rim-coloured glow, glass fill, 1.5 pt rim.
    float d = sdRound(p, u_panel, u_radius);
    vec3 rc = spectrum(conic(p, pc, u_time / 6.0));
    float breathe = 0.45 + 0.5 * (0.5 + 0.5 * sin(u_time * 1.96));
    float glow = exp(-pow(max(d, 0.0) / 16.0, 2.0)) * 0.7 * breathe * step(0.0, d) * fade;
    col = over(vec4(rc * glow, glow), col);
    float inside = clamp(0.5 - d * u_ppp, 0.0, 1.0);
    if (inside > 0.0) {
        float k = clamp((p.y - u_panel.y) / (u_panel.w * 0.45), 0.0, 1.0);
        vec3 fill = u_face + vec3(mix(0.055, 0.012, k));
        col = over(vec4(fill * inside, inside), col);
    }
    float band = abs(d + 0.75) - 0.75;
    float rim = clamp(0.5 - band * u_ppp, 0.0, 1.0);
    col = over(vec4(rc * rim, rim), col);

    // Logo tile: face, beam rim (dark for half a turn), its glow, the logo.
    if (u_tile_a > 0.0) {
        vec2 tc = u_tile.xy + u_tile.zw * 0.5;
        float dt = sdRound(p, u_tile, u_tile_r);
        float t = conic(p, tc, u_time / 4.0);
        vec3 beam = t < 0.5 ? vec3(0.0)
                  : t < 0.667 ? u_beam[0] * smoothstep(0.5, 0.667, t)
                  : t < 0.806 ? mix(u_beam[0], u_beam[1], (t - 0.667) / 0.139)
                  : t < 0.903 ? mix(u_beam[1], u_beam[2], (t - 0.806) / 0.097)
                  : u_beam[2] * (1.0 - smoothstep(0.903, 1.0, t));
        float beamA = max(beam.r, max(beam.g, beam.b));
        float g = exp(-pow(max(dt, 0.0) / 11.0, 2.0)) * 0.42 * beamA * step(0.0, dt) * u_tile_a;
        col = over(vec4(beam * g, g), col);
        float tin = clamp(0.5 - dt * u_ppp, 0.0, 1.0) * u_tile_a;
        if (tin > 0.0) {
            vec4 ring = over(vec4(beam, beamA), vec4(vec3(0.11), 0.11));
            col = over(ring * tin, col);
            float df = sdRound(p, vec4(u_tile.xy + 3.0, u_tile.zw - 6.0), u_tile_r - 3.0);
            float fin = clamp(0.5 - df * u_ppp, 0.0, 1.0) * u_tile_a;
            col = over(vec4(u_face * fin, fin), col);
            // The logo, in a 24-unit box centred on the tile.
            float s = u_tile.z * LOGO_SCALE / 24.0;
            vec2 q = (p - (tc - vec2(12.0) * s)) / s;
            vec4 lc = logo(q, 1.0 / (s * u_ppp), u_time);
            col = over(lc * fin, col);
        }
    }
    o = col;
}
"#;

pub struct Neon {
    program: glow::Program,
    vao: glow::VertexArray,
}

/// What the neon layer draws this frame (points).
#[derive(Clone, Copy)]
pub struct Frame {
    pub panel: egui::Rect,
    pub radius: f32,
    pub tile: Option<(egui::Rect, f32, f32)>,
    pub time: f32,
}

fn rgb(c: egui::Color32) -> [f32; 3] {
    // sRGB, as the page's CSS would blend it (the window isn't linear).
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}

impl Neon {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        let version = "#version 330\n";
        let fragment = format!(
            "{HEAD}\nconst float LOGO_SCALE = {:.3};\n{}\n{MAIN}",
            brand::LOGO_SCALE,
            brand::LOGO_GLSL
        );
        // SAFETY: plain OpenGL object creation on the context eframe gave us.
        unsafe {
            let program = gl.create_program()?;
            for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, fragment.as_str())] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{version}{src}"));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let vao = gl.create_vertex_array()?;
            Ok(Self { program, vao })
        }
    }

    pub fn paint(&self, gl: &glow::Context, info: &egui::PaintCallbackInfo, f: Frame) {
        let px = info.screen_size_px;
        // SAFETY: uniforms and a 3-vertex draw with our own program and VAO.
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            let u = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_2_f32(u("u_px").as_ref(), px[0] as f32, px[1] as f32);
            gl.uniform_1_f32(u("u_ppp").as_ref(), info.pixels_per_point);
            gl.uniform_1_f32(u("u_time").as_ref(), f.time);
            let r = f.panel;
            gl.uniform_4_f32(u("u_panel").as_ref(), r.left(), r.top(), r.width(), r.height());
            gl.uniform_1_f32(u("u_radius").as_ref(), f.radius);
            let (t, tr, ta) =
                f.tile.unwrap_or((egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1.0, 1.0)), 0.0, 0.0));
            gl.uniform_4_f32(u("u_tile").as_ref(), t.left(), t.top(), t.width(), t.height());
            gl.uniform_1_f32(u("u_tile_r").as_ref(), tr);
            gl.uniform_1_f32(u("u_tile_a").as_ref(), ta);
            let flat = |cs: &[egui::Color32]| cs.iter().flat_map(|&c| rgb(c)).collect::<Vec<f32>>();
            gl.uniform_3_f32_slice(u("u_rim").as_ref(), &flat(&brand::RIM));
            gl.uniform_3_f32_slice(u("u_haze").as_ref(), &flat(&brand::HAZE));
            gl.uniform_3_f32_slice(u("u_beam").as_ref(), &flat(&[brand::A, brand::B, brand::C]));
            let face = rgb(brand::FACE);
            gl.uniform_3_f32(u("u_face").as_ref(), face[0], face[1], face[2]);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }
}

/// A paint callback covering `rect` that draws `frame` with the neon layer.
pub fn callback(neon: Arc<Neon>, rect: egui::Rect, frame: Frame) -> egui::PaintCallback {
    egui::PaintCallback {
        rect,
        callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |info, painter| {
            neon.paint(painter.gl(), &info, frame);
        })),
    }
}
