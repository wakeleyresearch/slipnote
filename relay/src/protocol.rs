//! Wire protocol for the signaling relay.
//!
//! All payloads are treated as opaque ciphertext. The relay never inspects or
//! logs payload contents, only message types and routing metadata.

use serde::{Deserialize, Serialize};

/// Role of a peer within a pairing room. Each room has at most one of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Initiator,
    Responder,
}

impl Role {
    pub fn other(self) -> Self {
        match self {
            Role::Initiator => Role::Responder,
            Role::Responder => Role::Initiator,
        }
    }
}

/// Messages clients send to the relay.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMessage {
    /// First frame on every connection. Picks the room and the peer's role.
    #[serde(rename = "join")]
    Join {
        #[serde(rename = "pairingId")]
        pairing_id: String,
        role: Role,
    },
    /// Forward an opaque payload to the other peer in the room.
    #[serde(rename = "signal")]
    Signal { payload: serde_json::Value },
    /// Voluntarily leave the room. The other peer receives `peerGone`.
    #[serde(rename = "leave")]
    Leave,
}

/// Messages the relay sends to clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerMessage {
    /// Acknowledges a successful join. Returned to the joining peer only.
    #[serde(rename = "joined")]
    Joined { role: Role },
    /// Forwarded opaque payload from the peer that sent it.
    #[serde(rename = "signal")]
    Signal {
        from: Role,
        payload: serde_json::Value,
    },
    /// The other peer has disconnected, left, or timed out.
    #[serde(rename = "peerGone")]
    PeerGone,
    /// Terminal error. Connection is closed after this is sent.
    #[serde(rename = "error")]
    Error { reason: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_round_trip() {
        let raw = r#"{"type":"join","pairingId":"abc","role":"initiator"}"#;
        let parsed: ClientMessage = serde_json::from_str(raw).unwrap();
        match parsed {
            ClientMessage::Join { pairing_id, role } => {
                assert_eq!(pairing_id, "abc");
                assert_eq!(role, Role::Initiator);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn signal_payload_is_opaque() {
        let raw = r#"{"type":"signal","payload":{"sdp":"v=0..."}}"#;
        let parsed: ClientMessage = serde_json::from_str(raw).unwrap();
        match parsed {
            ClientMessage::Signal { payload } => {
                assert!(payload.get("sdp").is_some());
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn signal_payload_can_be_string() {
        let raw = r#"{"type":"signal","payload":"opaque-base64-blob"}"#;
        let parsed: ClientMessage = serde_json::from_str(raw).unwrap();
        match parsed {
            ClientMessage::Signal { payload } => {
                assert_eq!(payload.as_str(), Some("opaque-base64-blob"));
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn server_signal_serializes_with_from() {
        let msg = ServerMessage::Signal {
            from: Role::Responder,
            payload: serde_json::json!("hello"),
        };
        let s = serde_json::to_string(&msg).unwrap();
        assert!(s.contains(r#""type":"signal""#));
        assert!(s.contains(r#""from":"responder""#));
        assert!(s.contains(r#""payload":"hello""#));
    }

    #[test]
    fn role_other() {
        assert_eq!(Role::Initiator.other(), Role::Responder);
        assert_eq!(Role::Responder.other(), Role::Initiator);
    }
}
