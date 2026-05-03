//! Pairing room registry.
//!
//! The `Hub` is shared between every active connection. It owns a map of
//! `pairingId -> Room`, where each `Room` holds at most two peers
//! (`initiator` + `responder`). The hub itself never sees plaintext payloads;
//! it routes opaque `serde_json::Value` blobs.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message;

use crate::protocol::{Role, ServerMessage};

/// Outcome of a `join` attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum JoinOutcome {
    /// Joined as a brand-new room.
    Created,
    /// Joined an existing room that previously had one peer.
    Paired,
    /// The room already has two peers. The connection should be rejected.
    RoomFull,
    /// A peer with this role is already present (e.g. two initiators).
    RoleTaken,
    /// Hub is at capacity (max_rooms reached, no existing room to join).
    HubFull,
}

/// Outcome of a `forward` attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum ForwardOutcome {
    /// Forwarded to the peer.
    Forwarded,
    /// No peer present in the room.
    NoPeer,
    /// Room not found.
    NoRoom,
}

struct Peer {
    role: Role,
    tx: UnboundedSender<Message>,
}

struct Room {
    peers: Vec<Peer>,
    last_activity: Instant,
}

impl Room {
    fn new() -> Self {
        Self {
            peers: Vec::with_capacity(2),
            last_activity: Instant::now(),
        }
    }

    fn touch(&mut self) {
        self.last_activity = Instant::now();
    }

    fn has_role(&self, role: Role) -> bool {
        self.peers.iter().any(|p| p.role == role)
    }

    fn other_peer(&self, role: Role) -> Option<&Peer> {
        self.peers.iter().find(|p| p.role != role)
    }

    fn remove_role(&mut self, role: Role) -> bool {
        let before = self.peers.len();
        self.peers.retain(|p| p.role != role);
        before != self.peers.len()
    }
}

/// Shared state for the relay. Mutex-based; lock duration is a few HashMap
/// ops per call, so contention is fine for the volume of signaling traffic.
pub struct Hub {
    inner: Mutex<HubInner>,
    max_rooms: usize,
}

struct HubInner {
    rooms: HashMap<String, Room>,
}

impl Hub {
    pub fn new(max_rooms: usize) -> Self {
        Self {
            inner: Mutex::new(HubInner {
                rooms: HashMap::new(),
            }),
            max_rooms,
        }
    }

    /// Number of rooms currently tracked. Useful for tests/metrics.
    pub fn room_count(&self) -> usize {
        self.inner.lock().expect("hub mutex").rooms.len()
    }

    /// Attempt to join a room. On success the peer's sender is registered and
    /// the room's activity timestamp is touched.
    pub fn join(
        &self,
        pairing_id: &str,
        role: Role,
        tx: UnboundedSender<Message>,
    ) -> JoinOutcome {
        let mut inner = self.inner.lock().expect("hub mutex");

        if let Some(room) = inner.rooms.get_mut(pairing_id) {
            if room.peers.len() >= 2 {
                return JoinOutcome::RoomFull;
            }
            if room.has_role(role) {
                return JoinOutcome::RoleTaken;
            }
            room.peers.push(Peer { role, tx });
            room.touch();
            return JoinOutcome::Paired;
        }

        if inner.rooms.len() >= self.max_rooms {
            return JoinOutcome::HubFull;
        }

        let mut room = Room::new();
        room.peers.push(Peer { role, tx });
        inner.rooms.insert(pairing_id.to_string(), room);
        JoinOutcome::Created
    }

    /// Forward an opaque payload from `from_role` to the other peer in the room.
    /// Touches the room's activity timestamp.
    pub fn forward(
        &self,
        pairing_id: &str,
        from_role: Role,
        payload: serde_json::Value,
    ) -> ForwardOutcome {
        let mut inner = self.inner.lock().expect("hub mutex");
        let room = match inner.rooms.get_mut(pairing_id) {
            Some(r) => r,
            None => return ForwardOutcome::NoRoom,
        };
        room.touch();
        let other = match room.other_peer(from_role) {
            Some(p) => p,
            None => return ForwardOutcome::NoPeer,
        };
        let frame = ServerMessage::Signal {
            from: from_role,
            payload,
        };
        let text = serde_json::to_string(&frame).expect("ServerMessage serialize");
        // Best-effort. If the other peer's queue is closed they're already gone;
        // the cleanup path will catch it.
        let _ = other.tx.send(Message::Text(text.into()));
        ForwardOutcome::Forwarded
    }

    /// Remove the peer with this role from the room, notify the remaining peer
    /// via `peerGone`, and drop the room if empty. Returns true if the room is
    /// now gone.
    pub fn leave(&self, pairing_id: &str, role: Role) -> bool {
        let mut inner = self.inner.lock().expect("hub mutex");
        let room = match inner.rooms.get_mut(pairing_id) {
            Some(r) => r,
            None => return true,
        };
        if !room.remove_role(role) {
            // Nothing to remove. If room is empty for some reason, drop it.
            if room.peers.is_empty() {
                inner.rooms.remove(pairing_id);
                return true;
            }
            return false;
        }
        // Notify any remaining peer.
        if let Some(other) = room.peers.first() {
            let frame = ServerMessage::PeerGone;
            let text = serde_json::to_string(&frame).expect("ServerMessage serialize");
            let _ = other.tx.send(Message::Text(text.into()));
        }
        if room.peers.is_empty() {
            inner.rooms.remove(pairing_id);
            return true;
        }
        false
    }

    /// Drop rooms that have been idle longer than `idle_for`. For each removed
    /// room, all peers receive `peerGone` and their senders are dropped.
    pub fn evict_idle(&self, idle_for: std::time::Duration) -> usize {
        let mut inner = self.inner.lock().expect("hub mutex");
        let now = Instant::now();
        let stale: Vec<String> = inner
            .rooms
            .iter()
            .filter(|(_, room)| {
                now.duration_since(room.last_activity) >= idle_for
            })
            .map(|(id, _)| id.clone())
            .collect();
        let count = stale.len();
        for id in stale {
            if let Some(room) = inner.rooms.remove(&id) {
                for peer in room.peers {
                    let frame = ServerMessage::PeerGone;
                    let text = serde_json::to_string(&frame).expect("ServerMessage serialize");
                    let _ = peer.tx.send(Message::Text(text.into()));
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn channel() -> (UnboundedSender<Message>, mpsc::UnboundedReceiver<Message>) {
        mpsc::unbounded_channel()
    }

    #[test]
    fn first_joiner_creates_room() {
        let hub = Hub::new(16);
        let (tx, _rx) = channel();
        let outcome = hub.join("p1", Role::Initiator, tx);
        assert_eq!(outcome, JoinOutcome::Created);
        assert_eq!(hub.room_count(), 1);
    }

    #[test]
    fn second_joiner_pairs() {
        let hub = Hub::new(16);
        let (tx1, _rx1) = channel();
        let (tx2, _rx2) = channel();
        assert_eq!(hub.join("p1", Role::Initiator, tx1), JoinOutcome::Created);
        assert_eq!(hub.join("p1", Role::Responder, tx2), JoinOutcome::Paired);
        assert_eq!(hub.room_count(), 1);
    }

    #[test]
    fn third_joiner_rejected_room_full() {
        let hub = Hub::new(16);
        let (tx1, _rx1) = channel();
        let (tx2, _rx2) = channel();
        let (tx3, _rx3) = channel();
        hub.join("p1", Role::Initiator, tx1);
        hub.join("p1", Role::Responder, tx2);
        let outcome = hub.join("p1", Role::Initiator, tx3);
        assert_eq!(outcome, JoinOutcome::RoomFull);
    }

    #[test]
    fn duplicate_role_rejected() {
        let hub = Hub::new(16);
        let (tx1, _rx1) = channel();
        let (tx2, _rx2) = channel();
        hub.join("p1", Role::Initiator, tx1);
        let outcome = hub.join("p1", Role::Initiator, tx2);
        assert_eq!(outcome, JoinOutcome::RoleTaken);
    }

    #[test]
    fn hub_capacity_enforced() {
        let hub = Hub::new(2);
        let (tx1, _r1) = channel();
        let (tx2, _r2) = channel();
        let (tx3, _r3) = channel();
        hub.join("a", Role::Initiator, tx1);
        hub.join("b", Role::Initiator, tx2);
        let outcome = hub.join("c", Role::Initiator, tx3);
        assert_eq!(outcome, JoinOutcome::HubFull);
    }

    #[tokio::test]
    async fn forward_reaches_peer() {
        let hub = Hub::new(16);
        let (tx_i, _rx_i) = channel();
        let (tx_r, mut rx_r) = channel();
        hub.join("p1", Role::Initiator, tx_i);
        hub.join("p1", Role::Responder, tx_r);
        let payload = serde_json::json!({"sdp": "fake"});
        let outcome = hub.forward("p1", Role::Initiator, payload.clone());
        assert_eq!(outcome, ForwardOutcome::Forwarded);
        let received = rx_r.recv().await.expect("a message");
        let text = match received {
            Message::Text(t) => t.to_string(),
            other => panic!("expected text, got {:?}", other),
        };
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["type"], "signal");
        assert_eq!(parsed["from"], "initiator");
        assert_eq!(parsed["payload"], payload);
    }

    #[test]
    fn forward_no_room() {
        let hub = Hub::new(16);
        let outcome = hub.forward("nope", Role::Initiator, serde_json::json!(null));
        assert_eq!(outcome, ForwardOutcome::NoRoom);
    }

    #[test]
    fn forward_no_peer_when_alone() {
        let hub = Hub::new(16);
        let (tx, _rx) = channel();
        hub.join("p1", Role::Initiator, tx);
        let outcome = hub.forward("p1", Role::Initiator, serde_json::json!(null));
        assert_eq!(outcome, ForwardOutcome::NoPeer);
    }

    #[tokio::test]
    async fn leave_notifies_other_peer() {
        let hub = Hub::new(16);
        let (tx_i, _rx_i) = channel();
        let (tx_r, mut rx_r) = channel();
        hub.join("p1", Role::Initiator, tx_i);
        hub.join("p1", Role::Responder, tx_r);
        let gone = hub.leave("p1", Role::Initiator);
        assert!(!gone, "responder still present, room should remain");
        let received = rx_r.recv().await.expect("a message");
        let text = match received {
            Message::Text(t) => t.to_string(),
            other => panic!("expected text, got {:?}", other),
        };
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["type"], "peerGone");
    }

    #[test]
    fn leave_empty_room_drops_room() {
        let hub = Hub::new(16);
        let (tx, _rx) = channel();
        hub.join("p1", Role::Initiator, tx);
        let gone = hub.leave("p1", Role::Initiator);
        assert!(gone);
        assert_eq!(hub.room_count(), 0);
    }

    #[tokio::test]
    async fn evict_idle_removes_old_rooms() {
        let hub = Hub::new(16);
        let (tx, mut rx) = channel();
        hub.join("p1", Role::Initiator, tx);
        // Sleep a tick so duration_since > 0.
        std::thread::sleep(std::time::Duration::from_millis(10));
        let evicted = hub.evict_idle(std::time::Duration::from_millis(1));
        assert_eq!(evicted, 1);
        assert_eq!(hub.room_count(), 0);
        // The peer should have received peerGone.
        let received = rx.recv().await.expect("a message");
        let text = match received {
            Message::Text(t) => t.to_string(),
            other => panic!("expected text, got {:?}", other),
        };
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["type"], "peerGone");
    }
}
