#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod app;
mod manager;
mod downloader;
mod iconart;
mod links;
mod mega;
mod persist;
#[cfg(feature = "torrent")]
mod torrent;
mod util;

use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let core = manager::Core::new();
    manager::start_background(core.clone());

    let icon = egui::IconData { rgba: iconart::render(128), width: 128, height: 128 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Viking Download Manager")
            .with_inner_size([900.0, 640.0])
            .with_min_inner_size([700.0, 460.0])
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };

    eframe::run_native(
        "Viking Download Manager",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, core)))),
    )
}
