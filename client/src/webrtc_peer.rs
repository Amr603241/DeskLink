use bytes::{BufMut, Bytes, BytesMut};
use common::{DeviceId, SignalMessage};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::mpsc as tokio_mpsc;
use tracing::{debug, warn};
use webrtc::api::APIBuilder;
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::{RTCIceCandidate, RTCIceCandidateInit};
use webrtc::ice_transport::ice_server::RTCIceServer;
use webrtc::peer_connection::configuration::RTCConfiguration;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::policy::ice_transport_policy::RTCIceTransportPolicy;
use webrtc::peer_connection::RTCPeerConnection;

const VIDEO_CHUNK_PAYLOAD: usize = 32 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Connecting,
    P2pDirect,
    Relay,
    Failed,
}

#[derive(Debug, Clone)]
pub struct IceConfig {
    pub stun_server: String,
    pub turn_server: String,
    pub turn_username: String,
    pub turn_password: String,
    pub direct_p2p_enabled: bool,
}

/// Builds a configured `RTCPeerConnection` with STUN and optional TURN ICE servers.
pub async fn create_peer_connection(
    ice: &IceConfig,
) -> Result<Arc<RTCPeerConnection>, webrtc::Error> {
    let api = APIBuilder::new().build();
    let mut ice_servers = Vec::new();

    if !ice.stun_server.trim().is_empty() {
        ice_servers.push(RTCIceServer {
            urls: vec![ice.stun_server.trim().to_string()],
            ..Default::default()
        });
    }

    if !ice.turn_server.trim().is_empty() {
        ice_servers.push(RTCIceServer {
            urls: vec![ice.turn_server.trim().to_string()],
            username: ice.turn_username.trim().to_string(),
            credential: ice.turn_password.clone(),
            ..Default::default()
        });
    }

    let ice_transport_policy = if ice.direct_p2p_enabled {
        RTCIceTransportPolicy::All
    } else {
        RTCIceTransportPolicy::Relay
    };

    let config = RTCConfiguration {
        ice_servers,
        ice_transport_policy,
        ..Default::default()
    };

    Ok(Arc::new(api.new_peer_connection(config).await?))
}

/// Creates the `video` (unreliable/unordered), `control` (reliable/ordered),
/// `audio` (unreliable/unordered), and `input` (dedicated reliable/ordered) DataChannels
/// on the offerer (Viewer) side.
pub async fn create_viewer_channels(
    pc: &RTCPeerConnection,
) -> Result<
    (
        Arc<RTCDataChannel>,
        Arc<RTCDataChannel>,
        Arc<RTCDataChannel>,
        Arc<RTCDataChannel>,
    ),
    webrtc::Error,
> {
    let video_init = RTCDataChannelInit {
        ordered: Some(false),
        max_retransmits: Some(0),
        ..Default::default()
    };
    let control_init = RTCDataChannelInit {
        ordered: Some(true),
        ..Default::default()
    };
    let audio_init = RTCDataChannelInit {
        ordered: Some(false),
        max_retransmits: Some(0),
        ..Default::default()
    };
    let input_init = RTCDataChannelInit {
        ordered: Some(true),
        ..Default::default()
    };

    let video_dc = pc.create_data_channel("video", Some(video_init)).await?;
    let control_dc = pc.create_data_channel("control", Some(control_init)).await?;
    let audio_dc = pc.create_data_channel("audio", Some(audio_init)).await?;
    let input_dc = pc.create_data_channel("input", Some(input_init)).await?;
    Ok((video_dc, control_dc, audio_dc, input_dc))
}

/// Wires Trickle ICE candidate forwarding and connection state notifications.
pub fn attach_ice_and_state_callbacks(
    pc: &Arc<RTCPeerConnection>,
    my_id: DeviceId,
    peer_id: DeviceId,
    ws_out_tx: tokio_mpsc::UnboundedSender<SignalMessage>,
    on_state: impl Fn(RTCPeerConnectionState) + Send + Sync + 'static,
) {
    let my_id_ice = my_id.clone();
    let peer_id_ice = peer_id.clone();
    pc.on_ice_candidate(Box::new(move |cand: Option<RTCIceCandidate>| {
        let my_id = my_id_ice.clone();
        let peer_id = peer_id_ice.clone();
        let ws_tx = ws_out_tx.clone();
        Box::pin(async move {
            if let Some(c) = cand {
                match c.to_json() {
                    Ok(init) => {
                        let msg = SignalMessage::IceCandidate {
                            from: my_id,
                            to: peer_id,
                            candidate: init.candidate,
                            sdp_mid: init.sdp_mid,
                            sdp_m_line_index: init.sdp_mline_index,
                        };
                        let _ = ws_tx.send(msg);
                    }
                    Err(err) => warn!(%err, "Failed to serialize ICE candidate"),
                }
            }
        })
    }));

    let on_state = Arc::new(on_state);
    pc.on_peer_connection_state_change(Box::new(move |state: RTCPeerConnectionState| {
        let cb = Arc::clone(&on_state);
        Box::pin(async move {
            debug!(?state, "WebRTC peer connection state changed");
            cb(state);
        })
    }));
}

/// Inspects the selected ICE candidate pair on `pc` to classify Direct P2P vs TURN Relay.
pub async fn detect_transport_kind(pc: &RTCPeerConnection) -> TransportKind {
    let stats = pc.get_stats().await;
    for stat in stats.reports.values() {
        if let webrtc::stats::StatsReportType::CandidatePair(pair) = stat {
            if pair.nominated {
                if let Some(webrtc::stats::StatsReportType::RemoteCandidate(remote)) =
                    stats.reports.get(&pair.remote_candidate_id)
                {
                    if format!("{:?}", remote.candidate_type)
                        .to_lowercase()
                        .contains("relay")
                    {
                        return TransportKind::Relay;
                    }
                }
                return TransportKind::P2pDirect;
            }
        }
    }
    TransportKind::P2pDirect
}

/// Fragments a JPEG frame into <= 32 KiB packets with an 8-byte header:
/// `[u32 frame_id BE][u16 chunk_idx BE][u16 total_chunks BE][payload]`.
pub fn fragment_video_frame(frame_id: u32, jpeg_bytes: &[u8]) -> Vec<Bytes> {
    if jpeg_bytes.is_empty() {
        return Vec::new();
    }
    let total_chunks = jpeg_bytes.len().div_ceil(VIDEO_CHUNK_PAYLOAD);
    if total_chunks > u16::MAX as usize {
        return Vec::new();
    }
    let total_u16 = total_chunks as u16;

    jpeg_bytes
        .chunks(VIDEO_CHUNK_PAYLOAD)
        .enumerate()
        .map(|(idx, slice)| {
            let mut buf = BytesMut::with_capacity(8 + slice.len());
            buf.put_u32(frame_id);
            buf.put_u16(idx as u16);
            buf.put_u16(total_u16);
            buf.extend_from_slice(slice);
            buf.freeze()
        })
        .collect()
}

/// Reassembles fragmented video frames arriving over an unordered/unreliable DataChannel.
#[derive(Default)]
pub struct FrameReassembler {
    latest_completed_id: u32,
    pending: HashMap<u32, (u16, Vec<Option<Vec<u8>>>)>,
}

impl FrameReassembler {
    pub fn push(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        if packet.len() < 8 {
            return None;
        }
        let frame_id = u32::from_be_bytes([packet[0], packet[1], packet[2], packet[3]]);
        let chunk_idx = u16::from_be_bytes([packet[4], packet[5]]) as usize;
        let total_chunks = u16::from_be_bytes([packet[6], packet[7]]) as usize;

        if total_chunks == 0 || chunk_idx >= total_chunks || frame_id <= self.latest_completed_id {
            return None;
        }

        // Prune stale incomplete frames to bound memory.
        self.pending
            .retain(|&id, _| frame_id.saturating_sub(id) <= 3);

        let entry = self
            .pending
            .entry(frame_id)
            .or_insert_with(|| (total_chunks as u16, vec![None; total_chunks]));

        if entry.0 as usize != total_chunks {
            return None;
        }
        if entry.1[chunk_idx].is_none() {
            entry.1[chunk_idx] = Some(packet[8..].to_vec());
        }

        if entry.1.iter().all(Option::is_some) {
            let (_, chunks) = self.pending.remove(&frame_id)?;
            self.latest_completed_id = frame_id;
            let total_len: usize = chunks.iter().flatten().map(Vec::len).sum();
            let mut full = Vec::with_capacity(total_len);
            for part in chunks.into_iter().flatten() {
                full.extend_from_slice(&part);
            }
            Some(full)
        } else {
            None
        }
    }
}

/// Helper to build `RTCIceCandidateInit` from `SignalMessage::IceCandidate` fields.
pub fn make_ice_init(
    candidate: String,
    sdp_mid: Option<String>,
    sdp_m_line_index: Option<u16>,
) -> RTCIceCandidateInit {
    RTCIceCandidateInit {
        candidate,
        sdp_mid,
        sdp_mline_index: sdp_m_line_index,
        ..Default::default()
    }
}
