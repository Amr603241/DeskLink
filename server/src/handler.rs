use crate::state::AppState;
use common::{DeviceId, ErrorCode, SignalMessage};
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

const MOBILE_PWA_HTML: &str = include_str!("../static/mobile.html");
const MAX_WS_FRAME_BYTES: usize = 64 * 1024;
const RATE_WINDOW_SECS: u64 = 10;
const MAX_MSGS_PER_WINDOW: u32 = 120;

/// Handles a single client connection: serves the Mobile WebRTC PWA for plain HTTP GETs,
/// or runs the WebSocket signaling lifecycle for WebSocket upgrades.
pub async fn handle_connection(mut stream: TcpStream, addr: SocketAddr, state: Arc<AppState>) {
    let mut peek_buf = [0u8; 1024];
    if let Ok(n) = stream.peek(&mut peek_buf).await {
        let head = String::from_utf8_lossy(&peek_buf[..n]);
        let is_ws = head.to_ascii_lowercase().contains("upgrade: websocket");
        if head.starts_with("GET ") && !is_ws {
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                MOBILE_PWA_HTML.len(),
                MOBILE_PWA_HTML
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            let _ = stream.shutdown().await;
            return;
        }
    }

    let ws_stream = match tokio_tungstenite::accept_async(stream).await {
        Ok(ws) => ws,
        Err(err) => {
            warn!(%addr, %err, "WebSocket handshake failed");
            return;
        }
    };

    info!(%addr, "WebSocket client connected");
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    let mut registered: Option<(DeviceId, u64, mpsc::Receiver<SignalMessage>)> = None;
    let mut rate_window_start = Instant::now();
    let mut rate_msg_count: u32 = 0;

    loop {
        tokio::select! {
            outbound = async {
                match registered.as_mut() {
                    Some((_, _, rx)) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match outbound {
                    Some(msg) => {
                        if send_json(&mut ws_tx, &msg).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }

            inbound = ws_rx.next() => {
                let Some(frame_res) = inbound else {
                    break;
                };

                let frame = match frame_res {
                    Ok(f) => f,
                    Err(err) => {
                        debug!(%addr, %err, "WebSocket read error");
                        break;
                    }
                };

                match frame {
                    Message::Text(text) => {
                        if text.len() > MAX_WS_FRAME_BYTES {
                            let _ = send_error(
                                &mut ws_tx,
                                ErrorCode::InvalidMessage,
                                "signaling frame exceeds 64 KiB limit",
                            )
                            .await;
                            continue;
                        }
                        if rate_window_start.elapsed().as_secs() >= RATE_WINDOW_SECS {
                            rate_window_start = Instant::now();
                            rate_msg_count = 0;
                        }
                        rate_msg_count = rate_msg_count.saturating_add(1);
                        if rate_msg_count > MAX_MSGS_PER_WINDOW {
                            let _ = send_error(
                                &mut ws_tx,
                                ErrorCode::InvalidMessage,
                                "rate limit exceeded; slow down signaling requests",
                            )
                            .await;
                            continue;
                        }
                        let msg: SignalMessage = match serde_json::from_str(&text) {
                            Ok(m) => m,
                            Err(err) => {
                                let _ = send_error(
                                    &mut ws_tx,
                                    ErrorCode::InvalidMessage,
                                    format!("invalid JSON payload: {err}"),
                                ).await;
                                continue;
                            }
                        };

                        if !process_message(msg, &state, &mut registered, &mut ws_tx, addr).await {
                            break;
                        }
                    }
                    Message::Ping(payload) => {
                        if ws_tx.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    Message::Binary(_) | Message::Pong(_) | Message::Frame(_) => {}
                }
            }
        }
    }

    if let Some((id, conn_id, _)) = registered {
        state.unregister(&id, conn_id).await;
        info!(%addr, %id, "Peer disconnected and unregistered");
    } else {
        info!(%addr, "Unregistered client disconnected");
    }
}

async fn process_message<S>(
    msg: SignalMessage,
    state: &AppState,
    registered: &mut Option<(DeviceId, u64, mpsc::Receiver<SignalMessage>)>,
    ws_tx: &mut S,
    addr: SocketAddr,
) -> bool
where
    S: SinkExt<Message> + Unpin,
{
    match msg {
        SignalMessage::Register {
            preferred_id,
            device_name,
            lan_ip,
            tailscale_ip,
            tailscale_dns,
        } => {
            if let Some((existing_id, _, _)) = registered.as_ref() {
                let ack = SignalMessage::Registered {
                    id: existing_id.clone(),
                };
                return send_json(ws_tx, &ack).await.is_ok();
            }

            match state
                .register(preferred_id, device_name, lan_ip, tailscale_ip, tailscale_dns)
                .await
            {
                Ok((id, conn_id, rx)) => {
                    info!(%addr, %id, "Peer registered");
                    *registered = Some((id.clone(), conn_id, rx));
                    send_json(ws_tx, &SignalMessage::Registered { id }).await.is_ok()
                }
                Err(code) => send_error(ws_tx, code, "requested device ID is already in use")
                    .await
                    .is_ok(),
            }
        }

        SignalMessage::UpdateEndpoints {
            lan_ip,
            tailscale_ip,
            tailscale_dns,
        } => {
            if let Some((id, conn_id, _)) = registered.as_ref() {
                state
                    .update_endpoints(id, *conn_id, lan_ip, tailscale_ip, tailscale_dns)
                    .await;
            }
            true
        }

        SignalMessage::Ping => send_json(ws_tx, &SignalMessage::Pong).await.is_ok(),
        SignalMessage::Pong
        | SignalMessage::PeersInfo { .. }
        | SignalMessage::PeerEndpoints { .. } => true,
        SignalMessage::DiscoverPeers => {
            if registered.is_none() {
                return send_error(
                    ws_tx,
                    ErrorCode::NotRegistered,
                    "send a register message before discovering peers",
                )
                .await
                .is_ok();
            }
            let peers = state.list_peers().await;
            send_json(ws_tx, &SignalMessage::PeersInfo { peers })
                .await
                .is_ok()
        }
        SignalMessage::QueryPeer { target } => {
            if registered.is_none() {
                return send_error(
                    ws_tx,
                    ErrorCode::NotRegistered,
                    "send a register message before querying peers",
                )
                .await
                .is_ok();
            }
            let found = state.get_peer_endpoints(&target).await;
            let (found_flag, lan_ip, tailscale_ip, tailscale_dns) = match found {
                Some((l, t, d)) => (true, l, t, d),
                None => (false, None, None, None),
            };
            send_json(
                ws_tx,
                &SignalMessage::PeerEndpoints {
                    id: target,
                    found: found_flag,
                    lan_ip,
                    tailscale_ip,
                    tailscale_dns,
                },
            )
            .await
            .is_ok()
        }

        other => {
            let Some((my_id, _, _)) = registered.as_ref() else {
                return send_error(
                    ws_tx,
                    ErrorCode::NotRegistered,
                    "send a register message before routing",
                )
                .await
                .is_ok();
            };

            let Some(target) = other.target_id().cloned() else {
                return send_error(
                    ws_tx,
                    ErrorCode::InvalidMessage,
                    "unsupported client message",
                )
                .await
                .is_ok();
            };

            if other.sender_id() != Some(my_id) {
                return send_error(
                    ws_tx,
                    ErrorCode::InvalidMessage,
                    "sender 'from' ID does not match registered device ID",
                )
                .await
                .is_ok();
            }

            if &target == my_id {
                return send_error(
                    ws_tx,
                    ErrorCode::SelfConnectNotAllowed,
                    "cannot connect to your own device ID",
                )
                .await
                .is_ok();
            }

            if let Err(code) = state.route(&target, other).await {
                return send_error(
                    ws_tx,
                    code,
                    format!("target device '{target}' is offline or not found"),
                )
                .await
                .is_ok();
            }

            true
        }
    }
}

async fn send_json<S>(ws_tx: &mut S, msg: &SignalMessage) -> Result<(), ()>
where
    S: SinkExt<Message> + Unpin,
{
    let payload = serde_json::to_string(msg).map_err(|_| ())?;
    ws_tx.send(Message::Text(payload)).await.map_err(|_| ())
}

async fn send_error<S>(ws_tx: &mut S, code: ErrorCode, message: impl Into<String>) -> Result<(), ()>
where
    S: SinkExt<Message> + Unpin,
{
    let msg = SignalMessage::Error {
        code,
        message: message.into(),
    };
    send_json(ws_tx, &msg).await
}
