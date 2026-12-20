use crate::DeviceId;
use serde::{Deserialize, Serialize};

/// Predefined AnyDesk-style permission profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionProfile {
    Default,
    ScreenSharing,
    ViewOnly,
    SupportNoFiles,
    FullAccess,
}

/// Permissions granted by the host user when accepting an incoming session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPermissions {
    /// Allow the remote viewer to move the mouse and send keystrokes.
    pub allow_input: bool,
    /// Allow clipboard synchronization.
    pub allow_clipboard: bool,
    /// Allow browsing and transferring files.
    #[serde(default = "default_true")]
    pub allow_file_transfer: bool,
    /// Allow remote audio streaming.
    #[serde(default = "default_true")]
    pub allow_audio: bool,
    /// Allow lock screen / Ctrl+Alt+Del / privacy mode actions.
    #[serde(default = "default_true")]
    pub allow_system_control: bool,
    /// Allow headless remote terminal execution.
    #[serde(default)]
    pub allow_terminal: bool,
}

fn default_true() -> bool {
    true
}

impl SessionPermissions {
    pub fn from_profile(profile: PermissionProfile) -> Self {
        match profile {
            PermissionProfile::Default => Self {
                allow_input: true,
                allow_clipboard: true,
                allow_file_transfer: true,
                allow_audio: true,
                allow_system_control: false,
                allow_terminal: false,
            },
            PermissionProfile::ScreenSharing | PermissionProfile::ViewOnly => Self {
                allow_input: false,
                allow_clipboard: false,
                allow_file_transfer: false,
                allow_audio: true,
                allow_system_control: false,
                allow_terminal: false,
            },
            PermissionProfile::SupportNoFiles => Self {
                allow_input: true,
                allow_clipboard: true,
                allow_file_transfer: false,
                allow_audio: true,
                allow_system_control: false,
                allow_terminal: true,
            },
            PermissionProfile::FullAccess => Self {
                allow_input: true,
                allow_clipboard: true,
                allow_file_transfer: true,
                allow_audio: true,
                allow_system_control: true,
                allow_terminal: true,
            },
        }
    }
}

impl Default for SessionPermissions {
    fn default() -> Self {
        Self::from_profile(PermissionProfile::Default)
    }
}

/// Machine-readable error codes returned by the signaling server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotRegistered,
    TargetNotFound,
    SelfConnectNotAllowed,
    InvalidMessage,
    IdInUse,
}

/// Signaling messages exchanged as JSON over WebSocket between clients and the signaling server.
///
/// The signaling server only relays connection requests and WebRTC handshake payloads;
/// video frames and `InputEvent`s travel directly peer-to-peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SignalMessage {
    /// Sent by a client immediately after connecting to register its 9-digit ID.
    Register {
        preferred_id: Option<DeviceId>,
        device_name: String,
        #[serde(default)]
        lan_ip: Option<String>,
        #[serde(default)]
        tailscale_ip: Option<String>,
        #[serde(default)]
        tailscale_dns: Option<String>,
    },
    /// Updates the client's discovered LAN / Tailscale endpoints without re-registering.
    UpdateEndpoints {
        #[serde(default)]
        lan_ip: Option<String>,
        #[serde(default)]
        tailscale_ip: Option<String>,
        #[serde(default)]
        tailscale_dns: Option<String>,
    },
    /// Sent by the server confirming registration with the assigned 9-digit ID.
    Registered { id: DeviceId },

    /// Sent by a viewer to request a remote control session with `to`.
    /// If `password_hash` matches the host's unattended-access password hash,
    /// the host can auto-accept without prompting the local user.
    ConnectRequest {
        from: DeviceId,
        to: DeviceId,
        caller_name: String,
        #[serde(default)]
        password_hash: Option<String>,
    },
    /// Sent by the host when the local user clicks "Accept".
    ConnectAccept {
        from: DeviceId,
        to: DeviceId,
        session_id: String,
        permissions: SessionPermissions,
    },
    /// Sent by the host when the local user clicks "Reject" or is unavailable.
    ConnectReject {
        from: DeviceId,
        to: DeviceId,
        reason: Option<String>,
    },
    /// Sent by either peer to terminate an active or pending session.
    Disconnect {
        from: DeviceId,
        to: DeviceId,
        reason: Option<String>,
    },

    /// WebRTC SDP offer relayed from viewer/offerer to answerer.
    WebRtcOffer {
        from: DeviceId,
        to: DeviceId,
        sdp: String,
    },
    /// WebRTC SDP answer relayed back to the offerer.
    WebRtcAnswer {
        from: DeviceId,
        to: DeviceId,
        sdp: String,
    },
    /// Trickle ICE candidate relayed between peers.
    IceCandidate {
        from: DeviceId,
        to: DeviceId,
        candidate: String,
        sdp_mid: Option<String>,
        sdp_m_line_index: Option<u16>,
    },

    /// In-session text chat message relayed between peers.
    ChatMessage {
        from: DeviceId,
        to: DeviceId,
        sender_name: String,
        text: String,
    },

    /// Clipboard text synchronization message between peers.
    ClipboardText {
        from: DeviceId,
        to: DeviceId,
        text: String,
    },

    /// Keepalive heartbeat.
    Ping,
    Pong,

    /// Query peers currently registered on a local/embedded signaling server.
    DiscoverPeers,
    PeersInfo {
        peers: Vec<(DeviceId, String)>,
    },

    /// Query a specific peer's advertised LAN/Tailscale endpoints for smart route selection.
    QueryPeer { target: DeviceId },
    PeerEndpoints {
        id: DeviceId,
        found: bool,
        #[serde(default)]
        lan_ip: Option<String>,
        #[serde(default)]
        tailscale_ip: Option<String>,
        #[serde(default)]
        tailscale_dns: Option<String>,
    },

    /// Server-side error notification.
    Error { code: ErrorCode, message: String },
}

impl SignalMessage {
    /// Returns the target `DeviceId` if this message should be routed to another peer.
    pub fn target_id(&self) -> Option<&DeviceId> {
        match self {
            SignalMessage::ConnectRequest { to, .. }
            | SignalMessage::ConnectAccept { to, .. }
            | SignalMessage::ConnectReject { to, .. }
            | SignalMessage::Disconnect { to, .. }
            | SignalMessage::WebRtcOffer { to, .. }
            | SignalMessage::WebRtcAnswer { to, .. }
            | SignalMessage::IceCandidate { to, .. }
            | SignalMessage::ChatMessage { to, .. }
            | SignalMessage::ClipboardText { to, .. } => Some(to),
            SignalMessage::Register { .. }
            | SignalMessage::UpdateEndpoints { .. }
            | SignalMessage::Registered { .. }
            | SignalMessage::DiscoverPeers
            | SignalMessage::PeersInfo { .. }
            | SignalMessage::QueryPeer { .. }
            | SignalMessage::PeerEndpoints { .. }
            | SignalMessage::Ping
            | SignalMessage::Pong
            | SignalMessage::Error { .. } => None,
        }
    }

    /// Returns the sender `DeviceId` carried by peer-routed messages.
    pub fn sender_id(&self) -> Option<&DeviceId> {
        match self {
            SignalMessage::ConnectRequest { from, .. }
            | SignalMessage::ConnectAccept { from, .. }
            | SignalMessage::ConnectReject { from, .. }
            | SignalMessage::Disconnect { from, .. }
            | SignalMessage::WebRtcOffer { from, .. }
            | SignalMessage::WebRtcAnswer { from, .. }
            | SignalMessage::IceCandidate { from, .. }
            | SignalMessage::ChatMessage { from, .. }
            | SignalMessage::ClipboardText { from, .. } => Some(from),
            SignalMessage::Register { .. }
            | SignalMessage::UpdateEndpoints { .. }
            | SignalMessage::Registered { .. }
            | SignalMessage::DiscoverPeers
            | SignalMessage::PeersInfo { .. }
            | SignalMessage::QueryPeer { .. }
            | SignalMessage::PeerEndpoints { .. }
            | SignalMessage::Ping
            | SignalMessage::Pong
            | SignalMessage::Error { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_message_roundtrip_json() {
        let from = DeviceId::new("111222333").unwrap();
        let to = DeviceId::new("444555666").unwrap();

        let msg = SignalMessage::ConnectRequest {
            from: from.clone(),
            to: to.clone(),
            caller_name: "Amr-PC".to_string(),
            password_hash: None,
        };

        let json = serde_json::to_string(&msg).expect("serialize");
        let parsed: SignalMessage = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(msg, parsed);
        assert_eq!(parsed.target_id(), Some(&to));
        assert_eq!(parsed.sender_id(), Some(&from));
    }

    #[test]
    fn webrtc_offer_roundtrip() {
        let msg = SignalMessage::WebRtcOffer {
            from: DeviceId::new("100000001").unwrap(),
            to: DeviceId::new("200000002").unwrap(),
            sdp: "v=0\r\no=- 123 2 IN IP4 127.0.0.1\r\n".to_string(),
        };
        let json = serde_json::to_string(&msg).unwrap();
        let parsed: SignalMessage = serde_json::from_str(&json).unwrap();
        assert_eq!(msg, parsed);
    }
}
