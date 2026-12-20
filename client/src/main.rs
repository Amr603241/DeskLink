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
mod local_api;
mod net_auto;
mod port_forward;
mod privacy_screen;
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

enum CliAction {
    Uninstall,
    Status,
    Wake(String),
    Connect(common::DeviceId),
    Gui,
}

fn parse_cli_action(args: &[String]) -> Result<CliAction, String> {
    if args.iter().any(|a| a == "--uninstall") {
        return Ok(CliAction::Uninstall);
    }
    match args.get(1).map(|s| s.as_str()) {
        Some("status") => Ok(CliAction::Status),
        Some("wake") => {
            let target = args
                .get(2)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "Usage: DeskLink wake <mac_or_device_name>".to_string())?;
            Ok(CliAction::Wake(target.clone()))
        }
        Some("connect") => {
            let raw = args
                .get(2)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "Usage: DeskLink connect <9_digit_id>".to_string())?;
            let id = net_auto::parse_connect_target(raw)
                .map(|(id, _)| id)
                .or_else(|| common::DeviceId::new(raw).ok())
                .ok_or_else(|| format!("Invalid target DeviceId: {raw}"))?;
            Ok(CliAction::Connect(id))
        }
        _ => Ok(CliAction::Gui),
    }
}

fn run_cli_status() {
    let storage = storage::ClientStorage::load();
    let ep = net_auto::detect_network_endpoints(false);
    let local_srv = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 9000)),
        std::time::Duration::from_millis(200),
    )
    .is_ok();
    let host_ip = ep
        .tailscale_ip
        .as_deref()
        .or(ep.lan_ip.as_deref())
        .unwrap_or("127.0.0.1");
    println!("Version: {}", env!("CARGO_PKG_VERSION"));
    println!(
        "DeviceId: {}",
        storage
            .permanent_id
            .as_ref()
            .map(|id| id.as_str())
            .unwrap_or("unassigned")
    );
    println!("LanIp: {}", ep.lan_ip.as_deref().unwrap_or("none"));
    println!("TailscaleIp: {}", ep.tailscale_ip.as_deref().unwrap_or("none"));
    println!("WebPwaUrl: http://{host_ip}:9000");
    println!("LocalServer: {}", if local_srv { "running" } else { "stopped" });
    println!("SignalingUrl: {}", storage.server_url);
}

fn run_cli_wake(target: &str) -> Result<(), String> {
    let storage = storage::ClientStorage::load();
    let mac = storage
        .wol_devices
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(target) || d.mac.eq_ignore_ascii_case(target))
        .map(|d| d.mac.clone())
        .unwrap_or_else(|| target.to_string());
    storage::send_wol_magic_packet(&mac)?;
    println!("WakeOnLan: sent ({mac})");
    Ok(())
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut initial_connect: Option<common::DeviceId> = None;
    match parse_cli_action(&args) {
        Ok(CliAction::Uninstall) => {
            let _ = app::uninstall_from_local_appdata();
            return Ok(());
        }
        Ok(CliAction::Status) => {
            run_cli_status();
            return Ok(());
        }
        Ok(CliAction::Wake(target)) => {
            if let Err(err) = run_cli_wake(&target) {
                eprintln!("WakeOnLanError: {err}");
                std::process::exit(1);
            }
            return Ok(());
        }
        Ok(CliAction::Connect(id)) => {
            initial_connect = Some(id);
        }
        Ok(CliAction::Gui) => {}
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(1);
        }
    }

    install_panic_hook();
    crate::updater::cleanup_old_exe_on_startup();

    let startup_cfg = storage::ClientStorage::load();
    if startup_cfg.local_api_enabled {
        local_api::spawn_local_api(startup_cfg.local_api_port, startup_cfg.local_api_token);
    }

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

    let connect_glow = initial_connect.clone();
    match eframe::run_native(
        "DeskLink",
        make_options(eframe::Renderer::Glow),
        Box::new(move |cc| {
            let mut app = DeskLinkApp::new(cc);
            if let Some(target) = connect_glow.clone() {
                app.remote_id_input = target.formatted();
                app.auto_connect_target = Some(target);
            }
            Ok(Box::new(app))
        }),
    ) {
        Ok(()) => Ok(()),
        Err(glow_err) => {
            tracing::warn!(%glow_err, "Glow renderer failed, falling back to Wgpu");
            let connect_wgpu = initial_connect.clone();
            eframe::run_native(
                "DeskLink",
                make_options(eframe::Renderer::Wgpu),
                Box::new(move |cc| {
                    let mut app = DeskLinkApp::new(cc);
                    if let Some(target) = connect_wgpu.clone() {
                        app.remote_id_input = target.formatted();
                        app.auto_connect_target = Some(target);
                    }
                    Ok(Box::new(app))
                }),
            )
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn cli_parses_status_connect_and_wake() {
        let s = parse_cli_action(&["DeskLink".into(), "status".into()]).unwrap();
        assert!(matches!(s, CliAction::Status));

        let c = parse_cli_action(&["DeskLink".into(), "connect".into(), "401523314".into()]).unwrap();
        assert!(matches!(c, CliAction::Connect(id) if id.as_str() == "401523314"));

        let w = parse_cli_action(&["DeskLink".into(), "wake".into(), "AA:BB:CC:DD:EE:FF".into()]).unwrap();
        assert!(matches!(w, CliAction::Wake(m) if m == "AA:BB:CC:DD:EE:FF"));
    }
}
