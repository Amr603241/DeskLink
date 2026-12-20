use crate::net_auto::detect_network_endpoints;
use crate::storage::{send_wol_magic_packet, ClientStorage};
use crate::sys_info::collect_system_stats;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tracing::{info, warn};

#[derive(Debug, Deserialize)]
struct WakePayload {
    target: String,
}

#[derive(Debug, Serialize)]
struct StatusResponse {
    version: &'static str,
    device_id: Option<String>,
    cpu_usage_percent: f32,
    ram_used_mb: u64,
    ram_total_mb: u64,
    disk_c_free_gb: Option<f32>,
    lan_ip: Option<String>,
    tailscale_ip: Option<String>,
}

/// Checks constant-time-style equality on Bearer token header against configured secret.
pub fn is_authorized(auth_header: Option<&str>, expected_token: &str) -> bool {
    if expected_token.trim().is_empty() {
        return false;
    }
    let Some(hdr) = auth_header else {
        return false;
    };
    let Some(token) = hdr.strip_prefix("Bearer ").or_else(|| hdr.strip_prefix("bearer ")) else {
        return false;
    };
    let a = token.trim().as_bytes();
    let b = expected_token.trim().as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn parse_http_request(raw: &str) -> Option<(&str, &str, Option<&str>, &str)> {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?;
    let path = parts.next()?;
    let mut auth = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("authorization") {
                auth = Some(v.trim());
            }
        }
    }
    Some((method, path, auth, body))
}

/// Spawns the optional localhost-only automation HTTP API (`127.0.0.1:<port>`)
/// for n8n / webhook integrations when explicitly enabled in settings or CLI.
pub fn spawn_local_api(port: u16, token: String) {
    if token.trim().is_empty() {
        warn!("Local Automation API skipped: Bearer token is empty");
        return;
    }
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            let Ok(listener) = TcpListener::bind(addr).await else {
                warn!(%addr, "Failed to bind Local Automation API");
                return;
            };
            info!(%addr, "Local Automation API listening");
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let tok = token.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    let raw = String::from_utf8_lossy(&buf[..n]);
                    let (status, body) = match parse_http_request(&raw) {
                        Some((method, path, auth, req_body)) => {
                            if !is_authorized(auth, &tok) {
                                ("401 Unauthorized", r#"{"error":"unauthorized"}"#.to_string())
                            } else if method == "GET" && path == "/api/status" {
                                let st = ClientStorage::load();
                                let stats = collect_system_stats();
                                let ep = detect_network_endpoints(false);
                                let resp = StatusResponse {
                                    version: env!("CARGO_PKG_VERSION"),
                                    device_id: st.permanent_id.map(|id| id.as_str().to_string()),
                                    cpu_usage_percent: stats.cpu_usage_percent,
                                    ram_used_mb: stats.ram_used_mb,
                                    ram_total_mb: stats.ram_total_mb,
                                    disk_c_free_gb: stats.disk_c_free_gb,
                                    lan_ip: ep.lan_ip,
                                    tailscale_ip: ep.tailscale_ip,
                                };
                                ("200 OK", serde_json::to_string(&resp).unwrap_or_default())
                            } else if method == "POST" && path == "/api/wake" {
                                match serde_json::from_str::<WakePayload>(req_body.trim()) {
                                    Ok(p) => {
                                        let st = ClientStorage::load();
                                        let mac = st
                                            .wol_devices
                                            .iter()
                                            .find(|d| {
                                                d.name.eq_ignore_ascii_case(&p.target)
                                                    || d.mac.eq_ignore_ascii_case(&p.target)
                                            })
                                            .map(|d| d.mac.clone())
                                            .unwrap_or(p.target);
                                        match send_wol_magic_packet(&mac) {
                                            Ok(()) => ("200 OK", format!(r#"{{"ok":true,"mac":"{mac}"}}"#)),
                                            Err(e) => ("400 Bad Request", format!(r#"{{"ok":false,"error":"{e}"}}"#)),
                                        }
                                    }
                                    Err(e) => ("400 Bad Request", format!(r#"{{"ok":false,"error":"{e}"}}"#)),
                                }
                            } else {
                                ("404 Not Found", r#"{"error":"not_found"}"#.to_string())
                            }
                        }
                        None => ("400 Bad Request", r#"{"error":"bad_request"}"#.to_string()),
                    };
                    let http = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(http.as_bytes()).await;
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_auth_and_http_parser_work() {
        assert!(!is_authorized(None, "secret"));
        assert!(!is_authorized(Some("Bearer secret"), ""));
        assert!(!is_authorized(Some("Bearer wrong"), "secret"));
        assert!(is_authorized(Some("Bearer secret"), "secret"));

        let req = "POST /api/wake HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer tok123\r\n\r\n{\"target\":\"AA:BB:CC:DD:EE:FF\"}";
        let (method, path, auth, body) = parse_http_request(req).unwrap();
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/wake");
        assert_eq!(auth, Some("Bearer tok123"));
        assert!(body.contains("AA:BB:CC:DD:EE:FF"));
    }
}
