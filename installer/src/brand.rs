//! What makes this Vexel Setup: names, words, colours and the logo. The rest
//! of setup (main.rs, shader.rs, pack.rs, common.rs) is the same for every app.

use eframe::egui::Color32;

pub const NAME: &str = "Vexel";

pub const VIOLET: Color32 = Color32::from_rgb(140, 92, 255);
pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);
pub const INDIGO: Color32 = Color32::from_rgb(88, 110, 255);

/// Accent colours: toggles run B → A, the progress bar and the logo tile's
/// beam A → B → C.
pub const A: Color32 = CYAN;
pub const B: Color32 = VIOLET;
pub const C: Color32 = INDIGO;
/// The panel's spinning rim (looped).
pub const RIM: [Color32; 4] = [VIOLET, INDIGO, CYAN, Color32::from_rgb(190, 120, 255)];
/// The two glows drifting behind the window.
pub const HAZE: [Color32; 2] = [Color32::from_rgb(110, 50, 220), Color32::from_rgb(10, 140, 170)];
/// The glass.
pub const FACE: Color32 = Color32::from_rgb(6, 7, 12);

/// Vexel's "V" (violet → cyan across, as in ../src/icon_art.rs) with its
/// glow, and a soft light running down it. `q` is in a 24-unit box; `aa` is
/// one pixel in those units.
pub const LOGO_GLSL: &str = r#"
vec4 logo(vec2 q, float aa, float time) {
    vec2 a = vec2(6.0, 7.0), b = vec2(12.0, 18.0), c = vec2(18.0, 7.0);
    float d = min(sdSeg(q, a, b), sdSeg(q, b, c));
    float half_w = 2.05;
    vec3 violet = vec3(0.549, 0.361, 1.0), cyan = vec3(0.133, 0.827, 0.933);
    vec3 grad = mix(violet, cyan, clamp((q.x - a.x) / (c.x - a.x), 0.0, 1.0));
    // A gentle sheen sweeping down the strokes.
    float sweep = 0.5 + 0.5 * sin((q.y - 7.0) / 11.0 * 3.14159 - time * 1.6);
    vec3 lit = mix(grad, vec3(1.0), 0.18 * sweep);
    float stroke = cover(half_w - d, aa);
    float g = exp(-pow(max(d - half_w, 0.0) / 2.6, 2.0)) * 0.5 * (1.0 - stroke);
    vec4 col = vec4(grad * g, g);
    return over(vec4(lit * stroke, stroke), col);
}
"#;
/// How much of the tile the logo's box fills.
pub const LOGO_SCALE: f32 = 0.78;

pub const INSTALL_TITLE: &str = "Install Vexel";
pub const INSTALL_SUB: &str = "A media player from the future: mpv's engine under a glassy, frameless interface.";
pub const UNINSTALL_TITLE: &str = "Uninstall Vexel";
pub const UNINSTALL_SUB: &str = "Removes Vexel, its shortcuts, its file types and links, and its entry in Settings → Apps.";
/// Under the folder.
pub const DIR_NOTE: Option<&str> = Some("Vexel updates itself here, so pick a folder you can write to (not Program Files).");
/// Can the folder be changed?
pub const DIR_FIXED: bool = false;

/// A switch on the first page.
pub struct Opt {
    /// For `--with=<key>` / `--without=<key>`.
    pub key: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub on: bool,
}

/// Options, in the order install.rs reads them (`Options::flags`).
pub const INSTALL_OPTS: [Opt; 3] = [
    Opt { key: "desktop", name: "Desktop shortcut", desc: "Put Vexel on your desktop", on: true },
    Opt {
        key: "files",
        name: "Open videos and music with Vexel",
        desc: "Adds Vexel to \"Open with\"; Windows asks you to confirm it as the default",
        on: true,
    },
    Opt { key: "launch", name: "Launch Vexel when setup finishes", desc: "Opens on your library", on: true },
];
pub const OPT_DESKTOP: usize = 0;
pub const OPT_FILES: usize = 1;
pub const OPT_LAUNCH: usize = 2;

pub const UNINSTALL_OPTS: [Opt; 1] = [Opt {
    key: "remove-data",
    name: "Also remove my data",
    desc: "Library, watch history, settings and thumbnails",
    on: false,
}];

/// What the four steps are called.
pub const INSTALL_STEPS: [&str; 4] = ["Copying Vexel", "Visual C++ runtime", "Shortcuts", "Registering with Windows"];
pub const UNINSTALL_STEPS: [&str; 4] = ["Closing Vexel", "Shortcuts", "File types and links", "Files"];

pub const DONE_TITLE: &str = "Vexel is ready";
pub const DONE_SUB: &str =
    "Find it in the Start menu. It keeps itself up to date: new versions show up as a green button in its top bar.";
pub const REMOVED_TITLE: &str = "Vexel was removed";
pub const REMOVED_SUB: &str = "Thanks for watching with it. You can install it again any time.";
/// The note under the uninstall page's options.
pub const UNINSTALL_NOTE: Option<&str> = Some("The browser extension, if you added it, stays in your browser: remove it there.");
