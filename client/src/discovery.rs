use common::{DeviceId, SignalMessage};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::RwLock;
use tokio_tungstenite::{connect_async, tungstenite::Message};

const DISCOVERY_PORT: u16 = 9001;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LanBeacon {
    id: DeviceId,
    name: String,
}

/// Spawns UDP LAN broadcast discovery (port 9001) to announce this device and
/// discover other DeskLink instances on the same local network.
pub fn spawn_lan_discovery(
    my_id: Arc<RwLock<Option<DeviceId>>>,
    my_name: Arc<RwLock<String>>,
    enabled: Arc<AtomicBool>,
    on_discovered: impl Fn(DeviceId, String, SocketAddr) + Send + Sync + 'static,
) {
    tokio::spawn(async move {
        let Ok(sock) = UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).await else {
            if let Ok(send_sock) = UdpSocket::bind("0.0.0.0:0").await {
                let _ = send_sock.set_broadcast(true);
                announce_loop(send_sock, my_id, my_name, enabled).await;
            }
            return;
        };
        let _ = sock.set_broadcast(true);
        let sock = Arc::new(sock);

        let send_sock = Arc::clone(&sock);
        let id_send = Arc::clone(&my_id);
        let name_send = Arc::clone(&my_name);
        let en_send = Arc::clone(&enabled);
        tokio::spawn(async move {
            announce_loop_arc(send_sock, id_send, name_send, en_send).await;
        });

        let mut buf = [0u8; 1024];
        loop {
            let Ok((len, addr)) = sock.recv_from(&mut buf).await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            if !enabled.load(Ordering::Relaxed) {
                continue;
            }
            let Ok(beacon) = serde_json::from_slice::<LanBeacon>(&buf[..len]) else {
                continue;
            };
            if my_id.read().await.as_ref() == Some(&beacon.id) {
                continue;
            }
            on_discovered(beacon.id, beacon.name, addr);
        }
    });
}

async fn announce_loop(
    sock: UdpSocket,
    my_id: Arc<RwLock<Option<DeviceId>>>,
    my_name: Arc<RwLock<String>>,
    enabled: Arc<AtomicBool>,
) {
    announce_loop_arc(Arc::new(sock), my_id, my_name, enabled).await;
}

async fn announce_loop_arc(
    sock: Arc<UdpSocket>,
    my_id: Arc<RwLock<Option<DeviceId>>>,
    my_name: Arc<RwLock<String>>,
    enabled: Arc<AtomicBool>,
) {
    let global_target = format!("255.255.255.255:{DISCOVERY_PORT}");
    let subnet_target = detect_subnet_broadcast();
    loop {
        if enabled.load(Ordering::Relaxed) {
            if let Some(id) = my_id.read().await.clone() {
                let name = my_name.read().await.clone();
                if let Ok(bytes) = serde_json::to_vec(&LanBeacon { id, name }) {
                    let _ = sock.send_to(&bytes, &global_target).await;
                    if let Some(ref sub) = subnet_target {
                        let _ = sock.send_to(&bytes, sub).await;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

fn detect_subnet_broadcast() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            Some(format!("{a}.{b}.{c}.255:{DISCOVERY_PORT}"))
        }
        _ => None,
    }
}

/// Scans the local `/24` subnet on TCP `port` (default 9000) in parallel (~250ms)
/// and queries `SignalMessage::DiscoverPeers` on any open DeskLink instance.
/// Works even when UDP broadcast is blocked by Windows Firewall or router AP isolation.
pub async fn scan_lan_tcp_peers(
    port: u16,
    exclude_id: Option<DeviceId>,
) -> Vec<(DeviceId, String, SocketAddr)> {
    let local_ip = match detect_local_ipv4_sync() {
        Some(ip) => ip,
        None => return Vec::new(),
    };
    let [a, b, c, local_last] = local_ip.octets();

    let mut handles = Vec::with_capacity(254);
    for last in 1u8..=254u8 {
        if last == local_last {
            continue;
        }
        let target_ip = Ipv4Addr::new(a, b, c, last);
        let addr = SocketAddr::new(target_ip.into(), port);
        handles.push(tokio::spawn(async move {
            let Ok(Ok(_)) =
                tokio::time::timeout(Duration::from_millis(250), TcpStream::connect(addr)).await
            else {
                return Vec::new();
            };
            let url = format!("ws://{target_ip}:{port}");
            let Ok(Ok((mut ws, _))) =
                tokio::time::timeout(Duration::from_millis(500), connect_async(&url)).await
            else {
                return Vec::new();
            };
            let Ok(req) = serde_json::to_string(&SignalMessage::DiscoverPeers) else {
                return Vec::new();
            };
            if ws.send(Message::Text(req.into())).await.is_err() {
                return Vec::new();
            }
            let Ok(Some(Ok(Message::Text(txt)))) =
                tokio::time::timeout(Duration::from_millis(500), ws.next()).await
            else {
                return Vec::new();
            };
            let Ok(SignalMessage::PeersInfo { peers }) = serde_json::from_str(&txt) else {
                return Vec::new();
            };
            peers
                .into_iter()
                .map(|(id, name)| (id, name, addr))
                .collect::<Vec<_>>()
        }));
    }

    let mut found = Vec::new();
    for h in handles {
        if let Ok(list) = h.await {
            for (id, name, addr) in list {
                if exclude_id.as_ref() != Some(&id) {
                    found.push((id, name, addr));
                }
            }
        }
    }
    found
}

fn detect_local_ipv4_sync() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        _ => None,
    }
}
