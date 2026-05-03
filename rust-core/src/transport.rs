use crate::error::Result;

pub trait MessageTransport: Send + Sync {
    fn name(&self) -> &str;
    fn send(&mut self, peer_device_id: &str, payload: &[u8]) -> Result<()>;
}

#[derive(Debug, Default)]
pub struct InMemoryTransport {
    pub outbox: Vec<(String, Vec<u8>)>,
}

impl InMemoryTransport {
    pub fn new() -> Self {
        Self::default()
    }
}

impl MessageTransport for InMemoryTransport {
    fn name(&self) -> &str {
        "in-memory"
    }

    fn send(&mut self, peer_device_id: &str, payload: &[u8]) -> Result<()> {
        self.outbox
            .push((peer_device_id.to_string(), payload.to_vec()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_transport_records_payloads() {
        let mut transport = InMemoryTransport::new();
        transport.send("peer-a", b"hello").unwrap();
        transport.send("peer-b", b"world").unwrap();
        assert_eq!(transport.outbox.len(), 2);
        assert_eq!(transport.outbox[0].0, "peer-a");
        assert_eq!(transport.outbox[1].1, b"world".to_vec());
    }
}
