use crate::error::{CoreError, Result};
use snow::{HandshakeState, TransportState};

pub const NOISE_PARAMS_XX: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
pub const NOISE_PARAMS_IK: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

const HANDSHAKE_BUFFER_BYTES: usize = 65535;
const TRANSPORT_BUFFER_BYTES: usize = 65535;

pub const REKEY_AFTER_MESSAGES: u64 = 1 << 31;
pub const REKEY_AFTER_SECONDS: u64 = 24 * 60 * 60;

pub struct PairingHandshake {
    state: Option<HandshakeState>,
}

impl PairingHandshake {
    pub fn from_state(state: HandshakeState) -> Self {
        Self { state: Some(state) }
    }

    pub fn write_message(&mut self, payload: &[u8]) -> Result<Vec<u8>> {
        let state = self
            .state
            .as_mut()
            .ok_or_else(|| CoreError::Noise("handshake completed".to_string()))?;
        let mut buffer = vec![0_u8; HANDSHAKE_BUFFER_BYTES];
        let written = state.write_message(payload, &mut buffer)?;
        buffer.truncate(written);
        Ok(buffer)
    }

    pub fn read_message(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        let state = self
            .state
            .as_mut()
            .ok_or_else(|| CoreError::Noise("handshake completed".to_string()))?;
        let mut buffer = vec![0_u8; HANDSHAKE_BUFFER_BYTES];
        let read = state.read_message(message, &mut buffer)?;
        buffer.truncate(read);
        Ok(buffer)
    }

    pub fn is_complete(&self) -> bool {
        self.state
            .as_ref()
            .map(|state| state.is_handshake_finished())
            .unwrap_or(true)
    }

    pub fn remote_static_public_key(&self) -> Option<[u8; 32]> {
        self.state
            .as_ref()
            .and_then(|state| state.get_remote_static())
            .and_then(|bytes| {
                if bytes.len() == 32 {
                    let mut out = [0_u8; 32];
                    out.copy_from_slice(bytes);
                    Some(out)
                } else {
                    None
                }
            })
    }

    pub fn into_session(mut self) -> Result<NoiseSession> {
        let state = self
            .state
            .take()
            .ok_or_else(|| CoreError::Noise("handshake already consumed".to_string()))?;
        if !state.is_handshake_finished() {
            return Err(CoreError::Noise("handshake is not complete".to_string()));
        }
        let transport = state.into_transport_mode()?;
        Ok(NoiseSession::new(transport))
    }
}

pub struct NoiseSession {
    transport: TransportState,
    sent_messages: u64,
    received_messages: u64,
    started_unix: u64,
}

impl NoiseSession {
    pub fn new(transport: TransportState) -> Self {
        Self {
            transport,
            sent_messages: 0,
            received_messages: 0,
            started_unix: now_unix(),
        }
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        if self.sent_messages >= REKEY_AFTER_MESSAGES {
            return Err(CoreError::SessionExhausted);
        }
        let mut buffer = vec![0_u8; plaintext.len() + 16 + TRANSPORT_BUFFER_BYTES.min(1024)];
        let written = self.transport.write_message(plaintext, &mut buffer)?;
        buffer.truncate(written);
        self.sent_messages = self.sent_messages.saturating_add(1);
        Ok(buffer)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>> {
        if self.received_messages >= REKEY_AFTER_MESSAGES {
            return Err(CoreError::SessionExhausted);
        }
        let mut buffer = vec![0_u8; ciphertext.len() + TRANSPORT_BUFFER_BYTES.min(1024)];
        let read = self.transport.read_message(ciphertext, &mut buffer)?;
        buffer.truncate(read);
        self.received_messages = self.received_messages.saturating_add(1);
        Ok(buffer)
    }

    pub fn rekey_outgoing(&mut self) {
        self.transport.rekey_outgoing();
        self.sent_messages = 0;
        self.started_unix = now_unix();
    }

    pub fn rekey_incoming(&mut self) {
        self.transport.rekey_incoming();
        self.received_messages = 0;
    }

    pub fn rekey_due(&self, now_unix_seconds: u64) -> bool {
        self.sent_messages >= REKEY_AFTER_MESSAGES.saturating_sub(1024)
            || now_unix_seconds.saturating_sub(self.started_unix) >= REKEY_AFTER_SECONDS
    }

    pub fn sent_messages(&self) -> u64 {
        self.sent_messages
    }

    pub fn received_messages(&self) -> u64 {
        self.received_messages
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::DeviceIdentity;

    #[test]
    fn xx_handshake_round_trips_application_payload() {
        let alice = DeviceIdentity::generate().unwrap();
        let bob = DeviceIdentity::generate().unwrap();

        let mut initiator = PairingHandshake::from_state(alice.xx_initiator().unwrap());
        let mut responder = PairingHandshake::from_state(bob.xx_responder().unwrap());

        let message_one = initiator.write_message(b"").unwrap();
        responder.read_message(&message_one).unwrap();

        let message_two = responder.write_message(b"server-hello").unwrap();
        let payload_two = initiator.read_message(&message_two).unwrap();
        assert_eq!(payload_two, b"server-hello");

        let message_three = initiator.write_message(b"client-final").unwrap();
        let payload_three = responder.read_message(&message_three).unwrap();
        assert_eq!(payload_three, b"client-final");

        assert!(initiator.is_complete());
        assert!(responder.is_complete());

        assert_eq!(
            initiator.remote_static_public_key().unwrap(),
            *bob.public_key()
        );
        assert_eq!(
            responder.remote_static_public_key().unwrap(),
            *alice.public_key()
        );

        let mut alice_session = initiator.into_session().unwrap();
        let mut bob_session = responder.into_session().unwrap();

        let ciphertext = alice_session.encrypt(b"hello bob").unwrap();
        let plaintext = bob_session.decrypt(&ciphertext).unwrap();
        assert_eq!(plaintext, b"hello bob");

        let ciphertext_back = bob_session.encrypt(b"hi alice").unwrap();
        let plaintext_back = alice_session.decrypt(&ciphertext_back).unwrap();
        assert_eq!(plaintext_back, b"hi alice");
    }

    #[test]
    fn ik_handshake_uses_known_responder_static() {
        let alice = DeviceIdentity::generate().unwrap();
        let bob = DeviceIdentity::generate().unwrap();

        let mut initiator =
            PairingHandshake::from_state(alice.ik_initiator(bob.public_key()).unwrap());
        let mut responder = PairingHandshake::from_state(bob.ik_responder().unwrap());

        let message_one = initiator.write_message(b"resume").unwrap();
        let plaintext_one = responder.read_message(&message_one).unwrap();
        assert_eq!(plaintext_one, b"resume");

        let message_two = responder.write_message(b"resumed").unwrap();
        let plaintext_two = initiator.read_message(&message_two).unwrap();
        assert_eq!(plaintext_two, b"resumed");

        let mut alice_session = initiator.into_session().unwrap();
        let mut bob_session = responder.into_session().unwrap();

        let ciphertext = alice_session.encrypt(b"data after handshake").unwrap();
        let plaintext = bob_session.decrypt(&ciphertext).unwrap();
        assert_eq!(plaintext, b"data after handshake");
    }

    #[test]
    fn modified_ciphertext_rejected() {
        let alice = DeviceIdentity::generate().unwrap();
        let bob = DeviceIdentity::generate().unwrap();
        let mut initiator = PairingHandshake::from_state(alice.xx_initiator().unwrap());
        let mut responder = PairingHandshake::from_state(bob.xx_responder().unwrap());
        responder
            .read_message(&initiator.write_message(b"").unwrap())
            .unwrap();
        initiator
            .read_message(&responder.write_message(b"").unwrap())
            .unwrap();
        responder
            .read_message(&initiator.write_message(b"").unwrap())
            .unwrap();

        let mut alice_session = initiator.into_session().unwrap();
        let mut bob_session = responder.into_session().unwrap();

        let mut ciphertext = alice_session.encrypt(b"intact").unwrap();
        let last_index = ciphertext.len() - 1;
        ciphertext[last_index] ^= 0xFF;
        assert!(bob_session.decrypt(&ciphertext).is_err());
    }
}
