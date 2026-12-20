#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address_book;
mod app;
mod arabic;
mod audio;
mod audit_log;
mod bridge;
mod capture;
mod discovery;
mod icon;
mod i18n;
mod input_inject;
mod license;
mod net_auto;
mod port_forward;
mod recorder;
mod settings_ui;
mod storage;
mod sys_info;
mod ui;
mod updater;
mod wallpaper;
mod webrtc_peer;

use app::DeskLinkApp;
use eframe::egui;

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".into());
        let msg = format!(
            "=== DeskLink Panic ===\nLocation: {loc}\nInfo: {info}\nBacktrace:\n{bt}\n\n"
        );
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let dir = std::path::PathBuf::from(local).join("DeskLink");
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("crash.log"))
            {
                use std::io::Write;
                let _ = f.write_all(msg.as_bytes());
            }
        }
        tracing::error!("{msg}");
    }));
}

fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--uninstall") {
        let _ = app::uninstall_from_local_appdata();
        return Ok(());
    }

    install_panic_hook();

    let log_file = std::env::var_os("LOCALAPPDATA").and_then(|local| {
        let dir = std::path::PathBuf::from(local).join("DeskLink");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::File::create(dir.join("desklink.log")).ok()
    });
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "client=info,wgpu_core=warn,wgpu_hal=warn,naga=warn,info".into());
    if let Some(file) = log_file {
        tracing_subscriber::fmt()
            .with_env_filter(env_filter)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(env_filter).init();
    }

    let make_options = |renderer: eframe::Renderer| eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 640.0])
            .with_min_inner_size([540.0, 400.0])
            .with_icon(icon::app_icon()),
        renderer,
        vsync: false,
        depth_buffer: 0,
        stencil_buffer: 0,
        multisampling: 0,
        ..Default::default()
    };

    match eframe::run_native(
        "DeskLink",
        make_options(eframe::Renderer::Glow),
        Box::new(|cc| Ok(Box::new(DeskLinkApp::new(cc)))),
    ) {
        Ok(()) => Ok(()),
        Err(glow_err) => {
            tracing::warn!(%glow_err, "Glow renderer failed, falling back to Wgpu");
            eframe::run_native(
                "DeskLink",
                make_options(eframe::Renderer::Wgpu),
                Box::new(|cc| Ok(Box::new(DeskLinkApp::new(cc)))),
            )
        }
    }
}
