use common::{DeviceId, ErrorCode, SignalMessage};
use rand::Rng;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{mpsc, RwLock};

const CHANNEL_CAPACITY: usize = 128;

#[derive(Debug)]
struct PeerEntry {
    conn_id: u64,
    #[allow(dead_code)]
    device_name: String,
    lan_ip: Option<String>,
    tailscale_ip: Option<String>,
    tailscale_dns: Option<String>,
    tx: mpsc::Sender<SignalMessage>,
}

/// Shared in-memory registry mapping 9-digit `DeviceId`s to active WebSocket connections.
#[derive(Debug, Default)]
pub struct AppState {
    peers: RwLock<HashMap<DeviceId, PeerEntry>>,
    next_conn_id: AtomicU64,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns all currently registered `(DeviceId, device_name)` pairs.
    pub async fn list_peers(&self) -> Vec<(DeviceId, String)> {
        let peers = self.peers.read().await;
        peers
            .iter()
            .map(|(id, entry)| (id.clone(), entry.device_name.clone()))
            .collect()
    }

    /// Registers a peer and returns its assigned `DeviceId`, unique `conn_id`,
    /// and outbound message receiver.
    pub async fn register(
        &self,
        preferred_id: Option<DeviceId>,
        device_name: String,
        lan_ip: Option<String>,
        tailscale_ip: Option<String>,
        tailscale_dns: Option<String>,
    ) -> Result<(DeviceId, u64, mpsc::Receiver<SignalMessage>), ErrorCode> {
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let conn_id = self.next_conn_id.fetch_add(1, Ordering::Relaxed) + 1;

        let mut peers = self.peers.write().await;

        let id = match preferred_id {
            Some(id) => {
                if peers.contains_key(&id) {
                    return Err(ErrorCode::IdInUse);
                }
                id
            }
            None => loop {
                let candidate_num: u32 = rand::thread_rng().gen_range(100_000_000..=999_999_999);
                let candidate = DeviceId::new(candidate_num.to_string())
                    .expect("9-digit range always produces valid DeviceId");
                if !peers.contains_key(&candidate) {
                    break candidate;
                }
            },
        };

        peers.insert(
            id.clone(),
            PeerEntry {
                conn_id,
                device_name,
                lan_ip,
                tailscale_ip,
                tailscale_dns,
                tx,
            },
        );

        Ok((id, conn_id, rx))
    }

    /// Updates advertised LAN / Tailscale endpoints for an already-registered connection.
    pub async fn update_endpoints(
        &self,
        id: &DeviceId,
        conn_id: u64,
        lan_ip: Option<String>,
        tailscale_ip: Option<String>,
        tailscale_dns: Option<String>,
    ) {
        let mut peers = self.peers.write().await;
        if let Some(entry) = peers.get_mut(id) {
            if entry.conn_id == conn_id {
                entry.lan_ip = lan_ip;
                entry.tailscale_ip = tailscale_ip;
                entry.tailscale_dns = tailscale_dns;
            }
        }
    }

    /// Returns `(lan_ip, tailscale_ip, tailscale_dns)` if the peer is currently registered.
    pub async fn get_peer_endpoints(
        &self,
        id: &DeviceId,
    ) -> Option<(Option<String>, Option<String>, Option<String>)> {
        let peers = self.peers.read().await;
        peers.get(id).map(|e| {
            (
                e.lan_ip.clone(),
                e.tailscale_ip.clone(),
                e.tailscale_dns.clone(),
            )
        })
    }

    /// Removes a peer only if its `conn_id` still matches, preventing a stale
    /// disconnect from evicting a newer reconnection with the same `DeviceId`.
    pub async fn unregister(&self, id: &DeviceId, conn_id: u64) {
        let mut peers = self.peers.write().await;
        if let Some(entry) = peers.get(id) {
            if entry.conn_id == conn_id {
                peers.remove(id);
            }
        }
    }

    /// Relays a signaling message to `target` without holding the registry lock across sends.
    pub async fn route(&self, target: &DeviceId, msg: SignalMessage) -> Result<(), ErrorCode> {
        let tx = {
            let peers = self.peers.read().await;
            peers.get(target).map(|entry| entry.tx.clone())
        };

        match tx {
            Some(sender) => sender.try_send(msg).map_err(|_| ErrorCode::TargetNotFound),
            None => Err(ErrorCode::TargetNotFound),
        }
    }

    /// Returns the number of currently connected devices.
    pub async fn connected_count(&self) -> usize {
        self.peers.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_and_route_between_peers() {
        let state = AppState::new();
        let (id_a, conn_a, _rx_a) = state
            .register(None, "Host".into(), None, None, None)
            .await
            .unwrap();
        let (id_b, _conn_b, mut rx_b) = state
            .register(None, "Viewer".into(), None, None, None)
            .await
            .unwrap();

        assert_ne!(id_a, id_b);
        assert_eq!(state.connected_count().await, 2);

        let req = SignalMessage::ConnectRequest {
            from: id_a.clone(),
            to: id_b.clone(),
            caller_name: "Host".into(),
            password_hash: None,
        };
        state.route(&id_b, req.clone()).await.unwrap();
        assert_eq!(rx_b.recv().await.unwrap(), req);

        state.unregister(&id_a, conn_a).await;
        assert_eq!(state.connected_count().await, 1);
    }

    #[tokio::test]
    async fn stale_unregister_does_not_remove_new_connection() {
        let state = AppState::new();
        let fixed_id = DeviceId::new("123456789").unwrap();

        let (_id1, conn1, _rx1) = state
            .register(Some(fixed_id.clone()), "PC-1".into(), None, None, None)
            .await
            .unwrap();
        // Preferred ID is already in use while conn1 is active.
        assert_eq!(
            state
                .register(Some(fixed_id.clone()), "PC-2".into(), None, None, None)
                .await
                .unwrap_err(),
            ErrorCode::IdInUse
        );

        state.unregister(&fixed_id, conn1).await;
        let (_id2, conn2, _rx2) = state
            .register(
                Some(fixed_id.clone()),
                "PC-1-reconnected".into(),
                None,
                None,
                None,
            )
            .await
            .unwrap();

        // Calling unregister with stale conn1 must not evict conn2.
        state.unregister(&fixed_id, conn1).await;
        assert_eq!(state.connected_count().await, 1);

        state.unregister(&fixed_id, conn2).await;
        assert_eq!(state.connected_count().await, 0);
    }
}
