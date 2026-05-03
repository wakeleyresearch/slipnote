use crate::b64;
use crate::error::{CoreError, Result};
use crate::noise::{NOISE_PARAMS_IK, NOISE_PARAMS_XX};
use blake2::{Blake2b512, Digest};
use serde::{Deserialize, Serialize};
use snow::Builder;
use uuid::Uuid;
use zeroize::ZeroizeOnDrop;

pub const IDENTITY_PUBLIC_KEY_LEN: usize = 32;
pub const IDENTITY_PRIVATE_KEY_LEN: usize = 32;
pub const FINGERPRINT_BYTES: usize = 32;

#[derive(Clone, ZeroizeOnDrop)]
pub struct DeviceIdentity {
    private_key: [u8; IDENTITY_PRIVATE_KEY_LEN],
    #[zeroize(skip)]
    public_key: [u8; IDENTITY_PUBLIC_KEY_LEN],
    #[zeroize(skip)]
    device_id: String,
}

impl DeviceIdentity {
    pub fn generate() -> Result<Self> {
        let builder = Builder::new(
            NOISE_PARAMS_XX
                .parse()
                .map_err(|error: snow::Error| CoreError::Noise(error.to_string()))?,
        );
        let keypair = builder.generate_keypair()?;
        let private_key = fixed::<IDENTITY_PRIVATE_KEY_LEN>(&keypair.private)
            .ok_or(CoreError::InvalidPrivateKeyLength(keypair.private.len()))?;
        let public_key = fixed::<IDENTITY_PUBLIC_KEY_LEN>(&keypair.public)
            .ok_or(CoreError::InvalidPublicKeyLength(keypair.public.len()))?;
        Ok(Self {
            private_key,
            public_key,
            device_id: Uuid::new_v4().to_string(),
        })
    }

    pub fn from_parts(
        private_key: [u8; IDENTITY_PRIVATE_KEY_LEN],
        public_key: [u8; IDENTITY_PUBLIC_KEY_LEN],
        device_id: String,
    ) -> Self {
        Self {
            private_key,
            public_key,
            device_id,
        }
    }

    pub fn private_key(&self) -> &[u8; IDENTITY_PRIVATE_KEY_LEN] {
        &self.private_key
    }

    pub fn public_key(&self) -> &[u8; IDENTITY_PUBLIC_KEY_LEN] {
        &self.public_key
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::from_public_key(&self.public_key)
    }

    pub fn to_record(&self) -> IdentityRecord {
        IdentityRecord {
            v: 1,
            device_id: self.device_id.clone(),
            private_key: b64::encode(&self.private_key),
            public_key: b64::encode(&self.public_key),
        }
    }

    pub fn from_record(record: &IdentityRecord) -> Result<Self> {
        if record.v != 1 {
            return Err(CoreError::InvalidValue {
                field: "v",
                reason: "unsupported identity record version",
            });
        }
        let private_key = b64::decode_fixed::<IDENTITY_PRIVATE_KEY_LEN>(&record.private_key)?;
        let public_key = b64::decode_fixed::<IDENTITY_PUBLIC_KEY_LEN>(&record.public_key)?;
        if record.device_id.trim().is_empty() {
            return Err(CoreError::MissingField("deviceId"));
        }
        Ok(Self {
            private_key,
            public_key,
            device_id: record.device_id.clone(),
        })
    }

    pub fn xx_initiator(&self) -> Result<snow::HandshakeState> {
        Ok(Builder::new(NOISE_PARAMS_XX.parse()?)
            .local_private_key(&self.private_key)?
            .build_initiator()?)
    }

    pub fn xx_responder(&self) -> Result<snow::HandshakeState> {
        Ok(Builder::new(NOISE_PARAMS_XX.parse()?)
            .local_private_key(&self.private_key)?
            .build_responder()?)
    }

    pub fn ik_initiator(
        &self,
        peer_public_key: &[u8; IDENTITY_PUBLIC_KEY_LEN],
    ) -> Result<snow::HandshakeState> {
        Ok(Builder::new(NOISE_PARAMS_IK.parse()?)
            .local_private_key(&self.private_key)?
            .remote_public_key(peer_public_key)?
            .build_initiator()?)
    }

    pub fn ik_responder(&self) -> Result<snow::HandshakeState> {
        Ok(Builder::new(NOISE_PARAMS_IK.parse()?)
            .local_private_key(&self.private_key)?
            .build_responder()?)
    }
}

impl std::fmt::Debug for DeviceIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceIdentity")
            .field("device_id", &self.device_id)
            .field("public_key", &b64::encode(&self.public_key))
            .field("private_key", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityRecord {
    pub v: u16,
    pub device_id: String,
    pub private_key: String,
    pub public_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint(pub [u8; FINGERPRINT_BYTES]);

impl Fingerprint {
    pub fn from_public_key(public_key: &[u8; IDENTITY_PUBLIC_KEY_LEN]) -> Self {
        let mut hasher = Blake2b512::new();
        hasher.update(b"hibeams.identity.fingerprint.v1");
        hasher.update(public_key);
        let digest = hasher.finalize();
        let mut bytes = [0_u8; FINGERPRINT_BYTES];
        bytes.copy_from_slice(&digest[..FINGERPRINT_BYTES]);
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; FINGERPRINT_BYTES] {
        &self.0
    }

    pub fn encoded(&self) -> String {
        b64::encode(&self.0)
    }

    pub fn safety_words(&self) -> String {
        let chunks = self
            .0
            .chunks(2)
            .take(8)
            .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
            .map(|value| format!("{value:05}"))
            .collect::<Vec<_>>();
        chunks.join("-")
    }

    pub fn from_encoded(value: &str) -> Result<Self> {
        let bytes = b64::decode_fixed::<FINGERPRINT_BYTES>(value)?;
        Ok(Self(bytes))
    }
}

fn fixed<const N: usize>(slice: &[u8]) -> Option<[u8; N]> {
    if slice.len() != N {
        return None;
    }
    let mut out = [0_u8; N];
    out.copy_from_slice(slice);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_produces_unique_keys() {
        let a = DeviceIdentity::generate().unwrap();
        let b = DeviceIdentity::generate().unwrap();
        assert_ne!(a.public_key(), b.public_key());
        assert_ne!(a.private_key(), b.private_key());
        assert_ne!(a.device_id(), b.device_id());
    }

    #[test]
    fn record_round_trip() {
        let identity = DeviceIdentity::generate().unwrap();
        let record = identity.to_record();
        let restored = DeviceIdentity::from_record(&record).unwrap();
        assert_eq!(identity.private_key(), restored.private_key());
        assert_eq!(identity.public_key(), restored.public_key());
        assert_eq!(identity.device_id(), restored.device_id());
    }

    #[test]
    fn fingerprint_is_deterministic() {
        let identity = DeviceIdentity::generate().unwrap();
        let one = identity.fingerprint();
        let two = identity.fingerprint();
        assert_eq!(one, two);
    }

    #[test]
    fn fingerprint_safety_words_format() {
        let identity = DeviceIdentity::generate().unwrap();
        let words = identity.fingerprint().safety_words();
        let parts: Vec<&str> = words.split('-').collect();
        assert_eq!(parts.len(), 8);
        for part in parts {
            assert_eq!(part.len(), 5);
            assert!(part.chars().all(|character| character.is_ascii_digit()));
        }
    }

    #[test]
    fn fingerprint_round_trip() {
        let identity = DeviceIdentity::generate().unwrap();
        let encoded = identity.fingerprint().encoded();
        let decoded = Fingerprint::from_encoded(&encoded).unwrap();
        assert_eq!(decoded, identity.fingerprint());
    }

    #[test]
    fn debug_does_not_leak_private_key() {
        let identity = DeviceIdentity::generate().unwrap();
        let formatted = format!("{identity:?}");
        let private_b64 = b64::encode(identity.private_key());
        assert!(!formatted.contains(&private_b64));
    }
}
