use common::DeviceId;
use serde::Deserialize;
use std::net::{Ipv4Addr, UdpSocket};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Best available transport route between local and remote DeskLink peers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    Lan,
    Tailscale,
    P2p,
    Relay,
}

impl RouteKind {
    pub fn badge(self) -> &'static str {
        match self {
            RouteKind::Lan => "[LAN]",
            RouteKind::Tailscale => "[Tailscale]",
            RouteKind::P2p => "[P2P]",
            RouteKind::Relay => "[Relay]",
        }
    }
}

/// Local network & Tailscale endpoint snapshot gathered in the background.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkEndpoints {
    pub lan_ip: Option<String>,
    pub tailscale_installed: bool,
    pub tailscale_running: bool,
    pub tailscale_ip: Option<String>,
    pub tailscale_dns: Option<String>,
    pub public_signaling_ok: bool,
}

/// Remote peer endpoint hints obtained from signaling or an invite link.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteEndpoints {
    pub lan_ip: Option<String>,
    pub tailscale_ip: Option<String>,
    pub tailscale_dns: Option<String>,
}

/// Outcome of a one-click `connect_tailscale_one_click()` attempt.
#[derive(Debug, Clone)]
pub struct TailscaleConnectOutcome {
    pub ok: bool,
    pub message: String,
    pub endpoints: NetworkEndpoints,
}

#[derive(Debug, Deserialize)]
struct TsStatusJson {
    #[serde(rename = "BackendState", default)]
    backend_state: String,
    #[serde(rename = "AuthURL", default)]
    auth_url: String,
    #[serde(rename = "Self")]
    self_node: Option<TsSelfNode>,
}

#[derive(Debug, Deserialize)]
struct TsSelfNode {
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "TailscaleIPs", default)]
    tailscale_ips: Vec<String>,
}

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Detects the primary local LAN IPv4 address without sending any network packets.
pub fn detect_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let addr = sock.local_addr().ok()?;
    let ip = addr.ip().to_string();
    if ip == "0.0.0.0" || ip.starts_with("127.") {
        None
    } else {
        Some(ip)
    }
}

/// Parses `tailscale status --json` output into `(running, tailscale_ip, tailscale_dns)`.
pub fn parse_tailscale_status_json(raw: &str) -> (bool, Option<String>, Option<String>) {
    let Ok(parsed) = serde_json::from_str::<TsStatusJson>(raw) else {
        return (false, None, None);
    };
    let running = parsed.backend_state.eq_ignore_ascii_case("Running");
    let (ip, dns) = match parsed.self_node {
        Some(node) => {
            let v4 = node
                .tailscale_ips
                .into_iter()
                .find(|s| s.starts_with("100.") && s.parse::<Ipv4Addr>().is_ok());
            let clean_dns = node.dns_name.trim().trim_end_matches('.').to_string();
            let dns_opt = if clean_dns.is_empty() {
                None
            } else {
                Some(clean_dns)
            };
            (v4, dns_opt)
        }
        None => (None, None),
    };
    (running, ip, dns)
}

/// Probes local LAN IP and Tailscale status in a blocking background context.
pub fn detect_network_endpoints(public_signaling_ok: bool) -> NetworkEndpoints {
    let lan_ip = detect_lan_ip();
    let mut ep = NetworkEndpoints {
        lan_ip,
        public_signaling_ok,
        ..Default::default()
    };

    let Ok(status_out) = hidden_command("tailscale")
        .args(["status", "--json"])
        .output()
    else {
        return ep;
    };

    ep.tailscale_installed = true;
    let stdout = String::from_utf8_lossy(&status_out.stdout);
    let (running, mut ts_ip, ts_dns) = parse_tailscale_status_json(&stdout);
    ep.tailscale_running = running;
    ep.tailscale_dns = ts_dns;

    if ts_ip.is_none() && running {
        if let Ok(ip_out) = hidden_command("tailscale").args(["ip", "-4"]).output() {
            if ip_out.status.success() {
                let first = String::from_utf8_lossy(&ip_out.stdout)
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("100."))
                    .map(str::to_string);
                ts_ip = first;
            }
        }
    }
    ep.tailscale_ip = ts_ip;
    ep
}

/// Opens a URL in the system default browser without spawning a visible console window.
pub fn open_url_in_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = hidden_command("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

/// Runs one-click Tailscale connection/check in a background thread:
/// 1) If not installed -> opens download page and returns guidance.
/// 2) If installed and stopped -> runs `tailscale up` (opening AuthURL if needed).
/// 3) Re-fetches `NetworkEndpoints`.
pub fn connect_tailscale_one_click(public_signaling_ok: bool) -> TailscaleConnectOutcome {
    let before = detect_network_endpoints(public_signaling_ok);
    if !before.tailscale_installed {
        open_url_in_browser("https://tailscale.com/download/windows");
        return TailscaleConnectOutcome {
            ok: false,
            message: "برنامج Tailscale غير مثبت — تم فتح صفحة التحميل، ثبّته ثم أعد المحاولة."
                .to_string(),
            endpoints: before,
        };
    }

    if before.tailscale_running && before.tailscale_ip.is_some() {
        return TailscaleConnectOutcome {
            ok: true,
            message: format!(
                "Tailscale متصل بالفعل ({})",
                before.tailscale_ip.as_deref().unwrap_or("")
            ),
            endpoints: before,
        };
    }

    // Attempt `tailscale up --timeout=8s` so it doesn't hang waiting for browser login.
    let up_res = hidden_command("tailscale")
        .args(["up", "--timeout=8s"])
        .output();

    if let Ok(out) = &up_res {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        if let Some(url) = extract_https_url(&combined) {
            open_url_in_browser(&url);
            let after = detect_network_endpoints(public_signaling_ok);
            return TailscaleConnectOutcome {
                ok: after.tailscale_running,
                message: "تم فتح صفحة تسجيل الدخول لـ Tailscale في المتصفح — أكمل الدخول ثم انتظر لحظة."
                    .to_string(),
                endpoints: after,
            };
        }
    }

    // Check AuthURL from status --json if `tailscale up` didn't print it directly.
    if let Ok(st) = hidden_command("tailscale")
        .args(["status", "--json"])
        .output()
    {
        if let Ok(parsed) = serde_json::from_slice::<TsStatusJson>(&st.stdout) {
            if !parsed.auth_url.trim().is_empty() {
                open_url_in_browser(parsed.auth_url.trim());
                let after = detect_network_endpoints(public_signaling_ok);
                return TailscaleConnectOutcome {
                    ok: after.tailscale_running,
                    message: "تم فتح رابط المصادقة لـ Tailscale في المتصفح.".to_string(),
                    endpoints: after,
                };
            }
        }
    }

    let after = detect_network_endpoints(public_signaling_ok);
    if after.tailscale_running {
        TailscaleConnectOutcome {
            ok: true,
            message: format!(
                "تم ربط Tailscale بنجاح ({})",
                after.tailscale_ip.as_deref().unwrap_or("")
            ),
            endpoints: after,
        }
    } else {
        TailscaleConnectOutcome {
            ok: false,
            message: "تعذر تشغيل Tailscale تلقائياً — تأكد من تسجيل الدخول في أيقونة Tailscale."
                .to_string(),
            endpoints: after,
        }
    }
}

fn extract_https_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("https://"))
        .map(|w| w.trim_matches(|c: char| c == '"' || c == '\'' || c == ')').to_string())
}

fn same_slash24(a: &str, b: &str) -> bool {
    let Ok(ip_a) = a.parse::<Ipv4Addr>() else {
        return false;
    };
    let Ok(ip_b) = b.parse::<Ipv4Addr>() else {
        return false;
    };
    let oa = ip_a.octets();
    let ob = ip_b.octets();
    oa[0] == ob[0] && oa[1] == ob[1] && oa[2] == ob[2]
}

/// Chooses the fastest/most reliable route: LAN -> Tailscale -> WebRTC P2P -> Relay.
pub fn select_best_route(
    local: &NetworkEndpoints,
    remote: &RemoteEndpoints,
    prefer_tailscale: bool,
    direct_p2p_enabled: bool,
    has_turn: bool,
) -> RouteKind {
    if let (Some(l), Some(r)) = (&local.lan_ip, &remote.lan_ip) {
        if same_slash24(l, r) {
            return RouteKind::Lan;
        }
    }

    if prefer_tailscale
        && local.tailscale_running
        && local.tailscale_ip.is_some()
        && remote
            .tailscale_ip
            .as_deref()
            .is_some_and(|ip| ip.starts_with("100."))
    {
        return RouteKind::Tailscale;
    }

    if direct_p2p_enabled {
        RouteKind::P2p
    } else if has_turn {
        RouteKind::Relay
    } else {
        RouteKind::P2p
    }
}

/// Builds a one-click shareable DeskLink invite URI containing ID and optional Tailscale/LAN hints.
pub fn build_invite_link(id: &DeviceId, ep: &NetworkEndpoints) -> String {
    let mut link = format!("desklink://connect?id={}", id.as_str());
    if let Some(ts) = &ep.tailscale_ip {
        link.push_str(&format!("&ts={ts}"));
    }
    if let Some(lan) = &ep.lan_ip {
        link.push_str(&format!("&lan={lan}"));
    }
    link
}

/// Parses either a plain 9-digit ID (with/without spaces) or a `desklink://connect?...` invite link.
pub fn parse_connect_target(raw: &str) -> Option<(DeviceId, RemoteEndpoints)> {
    let trimmed = raw.trim();
    if let Some(query) = trimmed.strip_prefix("desklink://connect?") {
        let mut id_opt = None;
        let mut remote = RemoteEndpoints::default();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "id" => {
                        if let Ok(id) = v.parse::<DeviceId>() {
                            id_opt = Some(id);
                        }
                    }
                    "ts" if !v.is_empty() => remote.tailscale_ip = Some(v.to_string()),
                    "lan" if !v.is_empty() => remote.lan_ip = Some(v.to_string()),
                    _ => {}
                }
            }
        }
        return id_opt.map(|id| (id, remote));
    }

    trimmed
        .parse::<DeviceId>()
        .ok()
        .map(|id| (id, RemoteEndpoints::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tailscale_status_json_extracts_running_ip_and_dns() {
        let sample = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "amr-pc.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.12.34", "fd7a:115c:a1e0::1"]
            }
        }"#;
        let (running, ip, dns) = parse_tailscale_status_json(sample);
        assert!(running);
        assert_eq!(ip.as_deref(), Some("100.88.12.34"));
        assert_eq!(dns.as_deref(), Some("amr-pc.tail1234.ts.net"));
    }

    #[test]
    fn select_best_route_follows_lan_then_tailscale_then_p2p_then_relay() {
        let local = NetworkEndpoints {
            lan_ip: Some("192.168.1.10".into()),
            tailscale_installed: true,
            tailscale_running: true,
            tailscale_ip: Some("100.64.0.1".into()),
            ..Default::default()
        };

        // 1. Same LAN subnet -> LAN
        let remote_lan = RemoteEndpoints {
            lan_ip: Some("192.168.1.55".into()),
            tailscale_ip: Some("100.64.0.2".into()),
            ..Default::default()
        };
        assert_eq!(
            select_best_route(&local, &remote_lan, true, true, true),
            RouteKind::Lan
        );

        // 2. Different LAN, both on Tailscale -> Tailscale
        let remote_ts = RemoteEndpoints {
            lan_ip: Some("10.0.0.5".into()),
            tailscale_ip: Some("100.64.0.2".into()),
            ..Default::default()
        };
        assert_eq!(
            select_best_route(&local, &remote_ts, true, true, true),
            RouteKind::Tailscale
        );

        // 3. No Tailscale on remote, direct P2P enabled -> P2P
        let remote_p2p = RemoteEndpoints {
            lan_ip: Some("10.0.0.5".into()),
            tailscale_ip: None,
            ..Default::default()
        };
        assert_eq!(
            select_best_route(&local, &remote_p2p, true, true, true),
            RouteKind::P2p
        );

        // 4. Direct P2P disabled, TURN configured -> Relay
        assert_eq!(
            select_best_route(&local, &remote_p2p, true, false, true),
            RouteKind::Relay
        );
    }

    #[test]
    fn invite_link_roundtrip() {
        let id = DeviceId::new("123456789").unwrap();
        let ep = NetworkEndpoints {
            lan_ip: Some("192.168.1.20".into()),
            tailscale_ip: Some("100.101.102.103".into()),
            ..Default::default()
        };
        let link = build_invite_link(&id, &ep);
        let (parsed_id, remote) = parse_connect_target(&link).expect("valid invite link");
        assert_eq!(parsed_id, id);
        assert_eq!(remote.tailscale_ip.as_deref(), Some("100.101.102.103"));
        assert_eq!(remote.lan_ip.as_deref(), Some("192.168.1.20"));
    }
}
