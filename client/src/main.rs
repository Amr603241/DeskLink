#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod arabic;
mod audio;
mod bridge;
mod capture;
mod discovery;
mod icon;
mod input_inject;
mod license;
mod port_forward;
mod recorder;
mod settings_ui;
mod storage;
mod wallpaper;
mod webrtc_peer;

use app::DeskLinkApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "client=info,info".into()),
        )
        .init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 640.0])
            .with_min_inner_size([540.0, 400.0])
            .with_icon(icon::app_icon()),
        ..Default::default()
    };

    eframe::run_native(
        "DeskLink",
        options,
        Box::new(|cc| Ok(Box::new(DeskLinkApp::new(cc)))),
    )
}
