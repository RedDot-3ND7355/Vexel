#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Vexel — a futuristic media player: libmpv's engine under a frameless egui
//! interface with floating, auto-hiding glass controls.

mod app;
mod icon_art;
mod icons;
mod library;
mod mpv;
mod preview;
mod theme;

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
    let icon = egui::IconData { rgba: icon_art::icon_rgba(64), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Vexel")
            .with_app_id("vexel")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([520.0, 300.0])
            .with_decorations(false)
            .with_drag_and_drop(true)
            .with_icon(icon),
        renderer: eframe::Renderer::Glow,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: true, ..Default::default() },
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        ..Default::default()
    };
    eframe::run_native("Vexel", options, Box::new(move |cc| Ok(Box::new(app::VexelApp::new(cc, file, mpv_opts)))))
}
