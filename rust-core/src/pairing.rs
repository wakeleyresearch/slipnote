use crate::b64;
use crate::error::{CoreError, Result};
use crate::identity::IDENTITY_PUBLIC_KEY_LEN;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const INVITE_VERSION: u16 = 1;
pub const PAIRING_ID_BYTES: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairingInvite {
    pub v: u16,
    pub relay: String,
    pub pairing_id: String,
    pub identity_public_key: String,
    pub created_at: i64,
    pub expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}

impl PairingInvite {
    pub fn new(
        relay: impl Into<String>,
        identity_public_key: &[u8; IDENTITY_PUBLIC_KEY_LEN],
        ttl_seconds: i64,
        now_millis: i64,
    ) -> Self {
        let mut pairing_id = [0_u8; PAIRING_ID_BYTES];
        OsRng.fill_bytes(&mut pairing_id);
        Self {
            v: INVITE_VERSION,
            relay: relay.into(),
            pairing_id: b64::encode(&pairing_id),
            identity_public_key: b64::encode(identity_public_key),
            created_at: now_millis,
            expires_at: now_millis + ttl_seconds.saturating_mul(1000),
            display_name: None,
            fingerprint: None,
        }
    }

    pub fn with_display_name(mut self, name: impl Into<String>) -> Self {
        let value = name.into();
        if !value.trim().is_empty() {
            self.display_name = Some(value);
        }
        self
    }

    pub fn with_fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.fingerprint = Some(fingerprint.into());
        self
    }

    pub fn is_expired(&self, now_millis: i64) -> bool {
        now_millis >= self.expires_at
    }

    pub fn check_version(&self) -> Result<()> {
        if self.v != INVITE_VERSION {
            return Err(CoreError::UnsupportedInviteVersion(self.v));
        }
        Ok(())
    }

    pub fn identity_public_key_bytes(&self) -> Result<[u8; IDENTITY_PUBLIC_KEY_LEN]> {
        b64::decode_fixed::<IDENTITY_PUBLIC_KEY_LEN>(&self.identity_public_key)
    }

    pub fn pairing_id_bytes(&self) -> Result<[u8; PAIRING_ID_BYTES]> {
        b64::decode_fixed::<PAIRING_ID_BYTES>(&self.pairing_id)
    }

    pub fn validate(&self, now_millis: i64) -> Result<()> {
        self.check_version()?;
        if self.relay.trim().is_empty() {
            return Err(CoreError::MissingField("relay"));
        }
        let _ = self.pairing_id_bytes()?;
        let _ = self.identity_public_key_bytes()?;
        if self.is_expired(now_millis) {
            return Err(CoreError::InviteExpired);
        }
        Ok(())
    }

    pub fn encode_compact(&self) -> Result<String> {
        let json = serde_json::to_vec(self)?;
        Ok(b64::encode(&json))
    }

    pub fn decode_compact(value: &str) -> Result<Self> {
        let bytes = b64::decode(value)?;
        let invite: PairingInvite = serde_json::from_slice(&bytes)?;
        Ok(invite)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PairingState {
    pub pairing_id: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub used: bool,
}

impl PairingState {
    pub fn new(invite: &PairingInvite) -> Self {
        Self {
            pairing_id: invite.pairing_id.clone(),
            created_at: invite.created_at,
            expires_at: invite.expires_at,
            used: false,
        }
    }

    pub fn record_id(&self) -> String {
        format!("invite-{}", short_id())
    }
}

fn short_id() -> String {
    Uuid::new_v4().simple().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random_public_key() -> [u8; IDENTITY_PUBLIC_KEY_LEN] {
        let mut key = [0_u8; IDENTITY_PUBLIC_KEY_LEN];
        OsRng.fill_bytes(&mut key);
        key
    }

    #[test]
    fn invite_round_trip_through_compact_encoding() {
        let public_key = random_public_key();
        let invite = PairingInvite::new("wss://relay.example.net/pair", &public_key, 900, 1000)
            .with_display_name("Alex")
            .with_fingerprint("12345-67890-12345-67890-12345-67890-12345-67890");
        let encoded = invite.encode_compact().unwrap();
        let decoded = PairingInvite::decode_compact(&encoded).unwrap();
        assert_eq!(invite, decoded);
        assert_eq!(decoded.identity_public_key_bytes().unwrap(), public_key);
        assert_eq!(decoded.display_name.as_deref(), Some("Alex"));
    }

    #[test]
    fn validate_rejects_expired_invite() {
        let public_key = random_public_key();
        let invite = PairingInvite::new("wss://relay/", &public_key, 60, 1000);
        let later = invite.expires_at + 1;
        assert!(matches!(
            invite.validate(later),
            Err(CoreError::InviteExpired)
        ));
    }

    #[test]
    fn validate_rejects_unsupported_version() {
        let public_key = random_public_key();
        let mut invite = PairingInvite::new("wss://relay/", &public_key, 60, 1000);
        invite.v = 999;
        assert!(matches!(
            invite.validate(invite.created_at),
            Err(CoreError::UnsupportedInviteVersion(999))
        ));
    }

    #[test]
    fn pairing_id_is_random_per_invite() {
        let public_key = random_public_key();
        let one = PairingInvite::new("wss://relay/", &public_key, 60, 1000);
        let two = PairingInvite::new("wss://relay/", &public_key, 60, 1000);
        assert_ne!(one.pairing_id, two.pairing_id);
    }
}
