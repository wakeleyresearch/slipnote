use crate::error::{CoreError, Result};
use std::collections::{HashMap, VecDeque};

pub const DEFAULT_WINDOW_PER_PEER: usize = 10_000;
pub const DEFAULT_RETENTION_MILLIS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct ReplayWindow {
    per_peer: HashMap<String, PeerWindow>,
    max_entries_per_peer: usize,
    retention_millis: i64,
}

impl Default for ReplayWindow {
    fn default() -> Self {
        Self::new(DEFAULT_WINDOW_PER_PEER, DEFAULT_RETENTION_MILLIS)
    }
}

impl ReplayWindow {
    pub fn new(max_entries_per_peer: usize, retention_millis: i64) -> Self {
        Self {
            per_peer: HashMap::new(),
            max_entries_per_peer: max_entries_per_peer.max(1),
            retention_millis: retention_millis.max(0),
        }
    }

    pub fn observe(
        &mut self,
        sender_device_id: &str,
        message_id: &str,
        now_millis: i64,
    ) -> Result<()> {
        let window = self
            .per_peer
            .entry(sender_device_id.to_string())
            .or_default();
        window.evict(self.max_entries_per_peer, self.retention_millis, now_millis);
        if window.contains(message_id) {
            return Err(CoreError::Replay {
                sender: sender_device_id.to_string(),
                message_id: message_id.to_string(),
            });
        }
        window.insert(message_id.to_string(), now_millis);
        Ok(())
    }

    pub fn known(&self, sender_device_id: &str, message_id: &str) -> bool {
        self.per_peer
            .get(sender_device_id)
            .map(|window| window.contains(message_id))
            .unwrap_or(false)
    }

    pub fn peer_count(&self) -> usize {
        self.per_peer.len()
    }

    pub fn entries_for(&self, sender_device_id: &str) -> usize {
        self.per_peer
            .get(sender_device_id)
            .map(|window| window.entries.len())
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default)]
struct PeerWindow {
    entries: VecDeque<(String, i64)>,
    seen: std::collections::HashSet<String>,
}

impl PeerWindow {
    fn contains(&self, message_id: &str) -> bool {
        self.seen.contains(message_id)
    }

    fn insert(&mut self, message_id: String, now_millis: i64) {
        self.entries.push_back((message_id.clone(), now_millis));
        self.seen.insert(message_id);
    }

    fn evict(&mut self, max_entries: usize, retention_millis: i64, now_millis: i64) {
        let cutoff = now_millis.saturating_sub(retention_millis);
        while let Some((_, observed_at)) = self.entries.front() {
            if retention_millis > 0 && *observed_at < cutoff {
                if let Some((id, _)) = self.entries.pop_front() {
                    self.seen.remove(&id);
                }
            } else {
                break;
            }
        }
        while self.entries.len() >= max_entries {
            if let Some((id, _)) = self.entries.pop_front() {
                self.seen.remove(&id);
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_observation_succeeds() {
        let mut window = ReplayWindow::default();
        assert!(window.observe("peer-a", "msg-1", 1).is_ok());
    }

    #[test]
    fn duplicate_in_window_rejected() {
        let mut window = ReplayWindow::default();
        window.observe("peer-a", "msg-1", 1).unwrap();
        let result = window.observe("peer-a", "msg-1", 2);
        assert!(matches!(result, Err(CoreError::Replay { .. })));
    }

    #[test]
    fn same_message_id_distinct_peers_allowed() {
        let mut window = ReplayWindow::default();
        window.observe("peer-a", "msg-1", 1).unwrap();
        window.observe("peer-b", "msg-1", 2).unwrap();
    }

    #[test]
    fn entries_evict_after_retention() {
        let mut window = ReplayWindow::new(1024, 1_000);
        window.observe("peer-a", "msg-1", 0).unwrap();
        // Past retention horizon, the same msg id should be allowed again.
        window.observe("peer-a", "msg-1", 1_500).unwrap();
    }

    #[test]
    fn capacity_evicts_oldest() {
        let mut window = ReplayWindow::new(2, i64::MAX);
        window.observe("peer-a", "msg-1", 1).unwrap();
        window.observe("peer-a", "msg-2", 2).unwrap();
        window.observe("peer-a", "msg-3", 3).unwrap();
        // msg-1 should be evicted.
        assert!(!window.known("peer-a", "msg-1"));
        assert!(window.known("peer-a", "msg-2"));
        assert!(window.known("peer-a", "msg-3"));
        // msg-1 is now allowed again because it was evicted.
        window.observe("peer-a", "msg-1", 4).unwrap();
    }
}
