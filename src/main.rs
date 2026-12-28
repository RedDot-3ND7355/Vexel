#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Vexel — a futuristic media player: libmpv's engine under a frameless egui
//! interface with floating, auto-hiding glass controls.

mod app;
mod icon_art;
mod icons;
mod instance;
mod library;
mod mpv;
mod preview;
mod protocol;
mod theme;
mod update;

use eframe::egui;

fn main() -> eframe::Result {
    // First non-flag argument is a file to play (Explorer "Open with", drag onto the exe).
    // Absolute, so history / Continue Watching still find it from anywhere later.
    let file = std::env::args().skip(1).find(|a| !a.starts_with("--")).map(|a| {
        let p = std::path::Path::new(&a);
        if p.exists() { std::path::absolute(p).map(|p| p.to_string_lossy().into_owned()).unwrap_or(a) } else { a }
    });
    // `--mpv-<option>=<value>`: pass an option straight to the engine (e.g. --mpv-start=90).
    let mpv_opts: Vec<(String, String)> = std::env::args()
        .filter_map(|a| a.strip_prefix("--mpv-").and_then(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())))
        .collect();
    // Restarted by an update: let the old Vexel finish closing first, then tidy up.
    update::after_restart();
    let resume = update::Resume::from_args();
    let lib = library::Library::load();
    // One window: a running Vexel plays the file instead (test runs with --mpv- options always get their own).
    if lib.settings.one_window && mpv_opts.is_empty() && instance::send_to_running(file.as_deref()) {
        return Ok(());
    }
    // Release builds own the vexel:// link type (debug builds would steal it from them).
    #[cfg(not(debug_assertions))]
    {
        protocol::register();
        protocol::sync_installed_version();
    }
    let icon = egui::IconData { rgba: icon_art::icon_rgba(64), width: 64, height: 64 };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Vexel")
        .with_app_id("vexel")
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([520.0, 300.0]);
    // Back where it was last time (if that spot is still on a connected screen).
    if let Some(w) = lib.window {
        viewport = viewport.with_inner_size([w.w.max(520.0), w.h.max(300.0)]).with_maximized(w.maximized);
        if on_screen(w.x, w.y, w.w) {
            viewport = viewport.with_position([w.x, w.y]);
        }
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_decorations(false)
            .with_drag_and_drop(true)
            .with_icon(icon)
            .with_fullscreen(resume.fullscreen),
        renderer: eframe::Renderer::Glow,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: true, ..Default::default() },
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    drop(lib);
    eframe::run_native("Vexel", options, Box::new(move |cc| Ok(Box::new(app::VexelApp::new(cc, file, mpv_opts, resume)))))
}

/// True when a window at (x, y) with width w would still have its title bar on the desktop.
fn on_screen(x: f32, y: f32, w: f32) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    // SAFETY: plain metric queries (virtual screen = all monitors).
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79)) };
    let (vx, vy, vw, vh) = (vx as f32, vy as f32, vw as f32, vh as f32);
    // Points vs pixels differ with display scaling; requiring a generous chunk of the
    // title bar inside the virtual screen is enough to catch an unplugged monitor.
    x + w.min(300.0) > vx + 40.0 && x < vx + vw - 120.0 && y >= vy - 10.0 && y < vy + vh - 60.0
}
