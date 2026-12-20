use common::{DeviceId, SessionPermissions, SignalMessage};
use futures_util::{SinkExt, StreamExt};
use server::run_server;
use server::state::AppState;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_tungstenite::{connect_async, tungstenite::Message};

async fn send_signal<S>(tx: &mut S, msg: &SignalMessage)
where
    S: SinkExt<Message> + Unpin,
    <S as futures_util::Sink<Message>>::Error: std::fmt::Debug,
{
    let json = serde_json::to_string(msg).unwrap();
    tx.send(Message::Text(json)).await.unwrap();
}

async fn recv_signal<S>(rx: &mut S) -> SignalMessage
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    while let Some(Ok(msg)) = rx.next().await {
        if let Message::Text(text) = msg {
            return serde_json::from_str(&text).unwrap();
        }
    }
    panic!("WebSocket stream closed before receiving expected SignalMessage");
}

#[tokio::test]
async fn full_signaling_handshake_e2e() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(AppState::new());
    tokio::spawn(run_server(listener, state));

    let url = format!("ws://{addr}");
    let (host_ws, _) = connect_async(&url).await.unwrap();
    let (viewer_ws, _) = connect_async(&url).await.unwrap();

    let (mut host_tx, mut host_rx) = host_ws.split();
    let (mut viewer_tx, mut viewer_rx) = viewer_ws.split();

    // 1. Register Host and Viewer
    send_signal(
        &mut host_tx,
        &SignalMessage::Register {
            preferred_id: None,
            device_name: "Host-PC".into(),
            lan_ip: None,
            tailscale_ip: None,
            tailscale_dns: None,
        },
    )
    .await;
    let host_id: DeviceId = match recv_signal(&mut host_rx).await {
        SignalMessage::Registered { id } => id,
        other => panic!("expected Registered for host, got {other:?}"),
    };

    send_signal(
        &mut viewer_tx,
        &SignalMessage::Register {
            preferred_id: None,
            device_name: "Viewer-PC".into(),
            lan_ip: None,
            tailscale_ip: None,
            tailscale_dns: None,
        },
    )
    .await;
    let viewer_id: DeviceId = match recv_signal(&mut viewer_rx).await {
        SignalMessage::Registered { id } => id,
        other => panic!("expected Registered for viewer, got {other:?}"),
    };

    // 2. Viewer requests connection to Host
    let req = SignalMessage::ConnectRequest {
        from: viewer_id.clone(),
        to: host_id.clone(),
        caller_name: "Viewer-PC".into(),
        password_hash: None,
    };
    send_signal(&mut viewer_tx, &req).await;
    assert_eq!(recv_signal(&mut host_rx).await, req);

    // 3. Host accepts
    let accept = SignalMessage::ConnectAccept {
        from: host_id.clone(),
        to: viewer_id.clone(),
        session_id: "sess-001".into(),
        permissions: SessionPermissions::default(),
    };
    send_signal(&mut host_tx, &accept).await;
    assert_eq!(recv_signal(&mut viewer_rx).await, accept);

    // 4. WebRTC Offer & Answer
    let offer = SignalMessage::WebRtcOffer {
        from: viewer_id.clone(),
        to: host_id.clone(),
        sdp: "v=0 offer".into(),
    };
    send_signal(&mut viewer_tx, &offer).await;
    assert_eq!(recv_signal(&mut host_rx).await, offer);

    let answer = SignalMessage::WebRtcAnswer {
        from: host_id.clone(),
        to: viewer_id.clone(),
        sdp: "v=0 answer".into(),
    };
    send_signal(&mut host_tx, &answer).await;
    assert_eq!(recv_signal(&mut viewer_rx).await, answer);
}

#[tokio::test]
async fn rejects_discover_and_query_before_register() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(AppState::new());
    tokio::spawn(server::run_server(listener, state));

    let url = format!("ws://{addr}");
    let (ws, _) = connect_async(&url).await.unwrap();
    let (mut tx, mut rx) = ws.split();

    send_signal(&mut tx, &SignalMessage::DiscoverPeers).await;
    match recv_signal(&mut rx).await {
        SignalMessage::Error { code, .. } => assert_eq!(code, common::ErrorCode::NotRegistered),
        other => panic!("expected NotRegistered for DiscoverPeers, got {other:?}"),
    }

    let target = DeviceId::new("123456789").unwrap();
    send_signal(&mut tx, &SignalMessage::QueryPeer { target }).await;
    match recv_signal(&mut rx).await {
        SignalMessage::Error { code, .. } => assert_eq!(code, common::ErrorCode::NotRegistered),
        other => panic!("expected NotRegistered for QueryPeer, got {other:?}"),
    }
}
