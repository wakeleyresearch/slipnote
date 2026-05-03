use crate::error::{CoreError, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroize;

pub const RECORD_NONCE_BYTES: usize = 24;
pub const RECORD_KEY_BYTES: usize = 32;
pub const RECORD_AAD_VERSION: u16 = 1;

pub struct RecordCipher {
    cipher: XChaCha20Poly1305,
    device_id: String,
}

impl RecordCipher {
    pub fn new(key: &[u8; RECORD_KEY_BYTES], device_id: impl Into<String>) -> Result<Self> {
        let cipher = XChaCha20Poly1305::new_from_slice(key)
            .map_err(|_| CoreError::InvalidKeyLength)?;
        Ok(Self {
            cipher,
            device_id: device_id.into(),
        })
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn aad(&self, table_name: &str, record_id: &str) -> String {
        format!(
            "{table_name}:{record_id}:{RECORD_AAD_VERSION}:{}",
            self.device_id
        )
    }

    pub fn encrypt(
        &self,
        table_name: &str,
        record_id: &str,
        plaintext: &[u8],
    ) -> Result<EncryptedRecord> {
        let mut nonce = [0_u8; RECORD_NONCE_BYTES];
        OsRng.fill_bytes(&mut nonce);
        let aad = self.aad(table_name, record_id);
        let ciphertext = self
            .cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| CoreError::AeadFailed)?;
        Ok(EncryptedRecord {
            nonce,
            aad,
            ciphertext,
        })
    }

    pub fn decrypt(
        &self,
        table_name: &str,
        record_id: &str,
        nonce: &[u8],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>> {
        if nonce.len() != RECORD_NONCE_BYTES {
            return Err(CoreError::InvalidNonceLength {
                expected: RECORD_NONCE_BYTES,
                actual: nonce.len(),
            });
        }
        let aad = self.aad(table_name, record_id);
        self.cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| CoreError::AeadFailed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedRecord {
    pub nonce: [u8; RECORD_NONCE_BYTES],
    pub aad: String,
    pub ciphertext: Vec<u8>,
}

pub fn random_record_key() -> [u8; RECORD_KEY_BYTES] {
    let mut key = [0_u8; RECORD_KEY_BYTES];
    OsRng.fill_bytes(&mut key);
    key
}

pub fn zeroize_key(key: &mut [u8; RECORD_KEY_BYTES]) {
    key.zeroize();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_aad() {
        let key = random_record_key();
        let cipher = RecordCipher::new(&key, "device-A").unwrap();
        let record = cipher.encrypt("notes", "id-1", b"hello").unwrap();
        let plaintext = cipher
            .decrypt("notes", "id-1", &record.nonce, &record.ciphertext)
            .unwrap();
        assert_eq!(plaintext, b"hello");
    }

    #[test]
    fn aad_mismatch_rejected() {
        let key = random_record_key();
        let cipher = RecordCipher::new(&key, "device-A").unwrap();
        let record = cipher.encrypt("notes", "id-1", b"hello").unwrap();
        assert!(matches!(
            cipher.decrypt("notes", "id-2", &record.nonce, &record.ciphertext),
            Err(CoreError::AeadFailed)
        ));
        assert!(matches!(
            cipher.decrypt("messages", "id-1", &record.nonce, &record.ciphertext),
            Err(CoreError::AeadFailed)
        ));
    }

    #[test]
    fn distinct_device_id_rejected() {
        let key = random_record_key();
        let cipher_a = RecordCipher::new(&key, "device-A").unwrap();
        let record = cipher_a.encrypt("notes", "id-1", b"hello").unwrap();
        let cipher_b = RecordCipher::new(&key, "device-B").unwrap();
        assert!(matches!(
            cipher_b.decrypt("notes", "id-1", &record.nonce, &record.ciphertext),
            Err(CoreError::AeadFailed)
        ));
    }

    #[test]
    fn nonces_unique_across_records() {
        let key = random_record_key();
        let cipher = RecordCipher::new(&key, "device-A").unwrap();
        let mut seen = std::collections::HashSet::new();
        for index in 0..32 {
            let record = cipher
                .encrypt("notes", &format!("id-{index}"), b"payload")
                .unwrap();
            assert!(seen.insert(record.nonce));
        }
    }

    #[test]
    fn invalid_nonce_length_rejected() {
        let key = random_record_key();
        let cipher = RecordCipher::new(&key, "device-A").unwrap();
        let record = cipher.encrypt("notes", "id-1", b"hello").unwrap();
        let short_nonce = &record.nonce[..16];
        assert!(matches!(
            cipher.decrypt("notes", "id-1", short_nonce, &record.ciphertext),
            Err(CoreError::InvalidNonceLength { .. })
        ));
    }
}
