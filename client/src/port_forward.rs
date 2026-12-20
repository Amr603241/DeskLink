use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tracing::{debug, info};

#[derive(Debug, Clone, Default)]
pub struct NetworkStatus {
    pub local_ip: Option<String>,
    pub public_ip: Option<String>,
    #[allow(dead_code)]
    pub port: u16,
    pub server_listening: bool,
    pub firewall_ok: bool,
    pub upnp_mapped: bool,
}

/// Opens Windows Firewall + Router UPnP IGD port forwarding for `port` and returns
/// the detected local/public IP and port status.
pub async fn run_auto_port_opening(port: u16, server_listening: bool) -> NetworkStatus {
    let local_ip = detect_local_ipv4().await;
    let firewall_ok = ensure_windows_firewall_rules(port);

    let mut upnp_mapped = false;
    let mut public_ip = None;

    if let Some(lip) = local_ip {
        match try_upnp_forward_and_external_ip(port, lip).await {
            Ok((mapped, ext_ip)) => {
                upnp_mapped = mapped;
                public_ip = ext_ip;
            }
            Err(e) => {
                debug!(error = %e, "UPnP port mapping skipped or unavailable");
            }
        }
    }

    if public_ip.is_none() {
        public_ip = fetch_public_ip_http().await;
    }

    NetworkStatus {
        local_ip: local_ip.map(|ip| ip.to_string()),
        public_ip,
        port,
        server_listening,
        firewall_ok,
        upnp_mapped,
    }
}

#[cfg(target_os = "windows")]
fn ensure_windows_firewall_rules(port: u16) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let rules = [
        ("DeskLink Signaling TCP", "TCP", port.to_string()),
        ("DeskLink LAN Discovery UDP", "UDP", "9001".to_string()),
    ];

    let mut all_ok = true;
    for (name, proto, p) in rules {
        let check = std::process::Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "show",
                "rule",
                &format!("name={name}"),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let exists = check.map(|o| o.status.success()).unwrap_or(false);
        if !exists {
            let add_ok = std::process::Command::new("netsh")
                .args([
                    "advfirewall",
                    "firewall",
                    "add",
                    "rule",
                    &format!("name={name}"),
                    "dir=in",
                    "action=allow",
                    &format!("protocol={proto}"),
                    &format!("localport={p}"),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            all_ok &= add_ok;
        }
    }
    all_ok
}

#[cfg(not(target_os = "windows"))]
fn ensure_windows_firewall_rules(_port: u16) -> bool {
    true
}

/// Discovers a UPnP Internet Gateway Device (router) on the LAN, requests
/// `AddPortMapping` for TCP `port`, and queries `GetExternalIPAddress`.
async fn try_upnp_forward_and_external_ip(
    port: u16,
    local_ip: Ipv4Addr,
) -> Result<(bool, Option<String>), String> {
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;

    let search = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1900\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 2\r\n",
        "ST: urn:schemas-upnp-org:service:WANIPConnection:1\r\n\r\n"
    );
    let ssdp_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900));
    sock.send_to(search.as_bytes(), ssdp_addr)
        .await
        .map_err(|e| e.to_string())?;

    let mut buf = [0u8; 2048];
    let (n, _) = tokio::time::timeout(Duration::from_secs(2), sock.recv_from(&mut buf))
        .await
        .map_err(|_| "UPnP SSDP timeout".to_string())?
        .map_err(|e| e.to_string())?;

    let resp = String::from_utf8_lossy(&buf[..n]);
    let location = resp
        .lines()
        .find_map(|line| {
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("location:") {
                Some(line[9..].trim().to_string())
            } else {
                None
            }
        })
        .ok_or("No LOCATION in SSDP response")?;

    let (host_port, desc_path) = parse_http_url(&location)?;
    let desc_xml = http_get(&host_port, &desc_path).await?;
    let (service_type, control_path) = if let Some(p) = extract_control_url(&desc_xml, "WANIPConnection") {
        ("urn:schemas-upnp-org:service:WANIPConnection:1", p)
    } else if let Some(p) = extract_control_url(&desc_xml, "WANPPPConnection") {
        ("urn:schemas-upnp-org:service:WANPPPConnection:1", p)
    } else {
        return Err("No WANIPConnection controlURL".into());
    };

    let control_path = if control_path.starts_with('/') {
        control_path
    } else {
        format!("/{control_path}")
    };

    let soap_map = format!(
        r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:AddPortMapping xmlns:u="{service_type}">
      <NewRemoteHost></NewRemoteHost>
      <NewExternalPort>{port}</NewExternalPort>
      <NewProtocol>TCP</NewProtocol>
      <NewInternalPort>{port}</NewInternalPort>
      <NewInternalClient>{local_ip}</NewInternalClient>
      <NewEnabled>1</NewEnabled>
      <NewPortMappingDescription>DeskLink Signaling</NewPortMappingDescription>
      <NewLeaseDuration>0</NewLeaseDuration>
    </u:AddPortMapping>
  </s:Body>
</s:Envelope>"#
    );

    let map_reply = soap_post(
        &host_port,
        &control_path,
        service_type,
        "AddPortMapping",
        &soap_map,
    )
    .await
    .unwrap_or_default();
    let mapped = map_reply.contains("200 OK");
    if mapped {
        info!(%port, %local_ip, "UPnP AddPortMapping succeeded");
    }

    let soap_ext = format!(
        r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:GetExternalIPAddress xmlns:u="{service_type}"></u:GetExternalIPAddress>
  </s:Body>
</s:Envelope>"#
    );
    let ext_ip = soap_post(
        &host_port,
        &control_path,
        service_type,
        "GetExternalIPAddress",
        &soap_ext,
    )
    .await
    .ok()
    .and_then(|body| extract_xml_tag(&body, "NewExternalIPAddress"));

    Ok((mapped, ext_ip))
}

async fn soap_post(
    host_port: &str,
    control_path: &str,
    service_type: &str,
    action: &str,
    soap: &str,
) -> Result<String, String> {
    let req = format!(
        "POST {control_path} HTTP/1.1\r\n\
         Host: {host_port}\r\n\
         Content-Type: text/xml; charset=\"utf-8\"\r\n\
         SOAPAction: \"{service_type}#{action}\"\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{soap}",
        soap.len()
    );
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(host_port))
        .await
        .map_err(|_| "UPnP connect timeout".to_string())?
        .map_err(|e| e.to_string())?;
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut reply = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), stream.read_to_end(&mut reply)).await;
    Ok(String::from_utf8_lossy(&reply).into_owned())
}

async fn fetch_public_ip_http() -> Option<String> {
    let body = http_get("api.ipify.org:80", "/").await.ok()?;
    let ip_line = body.split("\r\n\r\n").nth(1)?.trim();
    if ip_line.parse::<Ipv4Addr>().is_ok() {
        Some(ip_line.to_string())
    } else {
        None
    }
}

async fn detect_local_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect("8.8.8.8:80").await.ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        _ => None,
    }
}

fn parse_http_url(url: &str) -> Result<(String, String), String> {
    let stripped = url
        .strip_prefix("http://")
        .ok_or("Unsupported UPnP URL scheme")?;
    let mut parts = stripped.splitn(2, '/');
    let host_port = parts.next().ok_or("Missing host")?.to_string();
    let path = format!("/{}", parts.next().unwrap_or(""));
    Ok((host_port, path))
}

async fn http_get(host_port: &str, path: &str) -> Result<String, String> {
    let mut stream = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(host_port))
        .await
        .map_err(|_| "HTTP timeout".to_string())?
        .map_err(|e| e.to_string())?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut buf)).await;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn extract_control_url(xml: &str, service_hint: &str) -> Option<String> {
    let idx = xml.find(service_hint)?;
    extract_xml_tag(&xml[idx..], "controlURL")
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let start_tag = format!("<{tag}>");
    let end_tag = format!("</{tag}>");
    let s = xml.find(&start_tag)? + start_tag.len();
    let e = xml[s..].find(&end_tag)? + s;
    let val = xml[s..e].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}
