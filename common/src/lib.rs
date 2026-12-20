pub mod input;
pub mod p2p;
pub mod signal;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use thiserror::Error;

pub use input::{InputEvent, Modifiers, MouseButton};
pub use p2p::{
    FileEntry, P2pControlMessage, StreamQuality, SystemProcessInfo, SystemStats, FILE_CHUNK_SIZE,
};
pub use signal::{ErrorCode, PermissionProfile, SessionPermissions, SignalMessage};

/// Errors produced when validating or parsing protocol types.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("device ID must be exactly 9 ASCII digits, got '{0}'")]
    InvalidDeviceId(String),
}

/// A unique 9-digit numeric identifier for a DeskLink device (e.g. `123456789`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    /// Creates a validated 9-digit `DeviceId` from a string slice.
    pub fn new(raw: impl Into<String>) -> Result<Self, ProtocolError> {
        let s = raw.into();
        if s.len() == 9 && s.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Self(s))
        } else {
            Err(ProtocolError::InvalidDeviceId(s))
        }
    }

    /// Returns the raw 9-digit string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Formats the 9-digit ID as `XXX XXX XXX` for display in the UI.
    pub fn formatted(&self) -> String {
        format!("{} {} {}", &self.0[0..3], &self.0[3..6], &self.0[6..9])
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for DeviceId {
    type Err = ProtocolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let cleaned: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        Self::new(cleaned)
    }
}

impl Serialize for DeviceId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DeviceId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        DeviceId::new(s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_id_validation() {
        assert!(DeviceId::new("123456789").is_ok());
        assert!(DeviceId::new("000000001").is_ok());
        assert!(DeviceId::new("12345678").is_err());
        assert!(DeviceId::new("1234567890").is_err());
        assert!(DeviceId::new("12345678a").is_err());
    }

    #[test]
    fn device_id_from_str_strips_spaces() {
        let id: DeviceId = "123 456 789".parse().expect("valid formatted id");
        assert_eq!(id.as_str(), "123456789");
        assert_eq!(id.formatted(), "123 456 789");
    }
}
