use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid key length")]
    InvalidKeyLength,

    #[error("invalid public key length: expected 32, got {0}")]
    InvalidPublicKeyLength(usize),

    #[error("invalid private key length: expected 32, got {0}")]
    InvalidPrivateKeyLength(usize),

    #[error("invalid nonce length: expected {expected}, got {actual}")]
    InvalidNonceLength { expected: usize, actual: usize },

    #[error("invalid base64: {0}")]
    InvalidBase64(String),

    #[error("invalid utf8: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),

    #[error("invalid JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),

    #[error("AEAD failed (auth tag mismatch or corrupted ciphertext)")]
    AeadFailed,

    #[error("noise error: {0}")]
    Noise(String),

    #[error("invite is expired")]
    InviteExpired,

    #[error("invite version {0} is not supported")]
    UnsupportedInviteVersion(u16),

    #[error("envelope version {0} is not supported")]
    UnsupportedEnvelopeVersion(u16),

    #[error("invalid envelope: {0}")]
    InvalidEnvelope(String),

    #[error("replay detected: ({sender}, {message_id})")]
    Replay { sender: String, message_id: String },

    #[error("noise session counter exhausted; full re-handshake required")]
    SessionExhausted,

    #[error("missing field: {0}")]
    MissingField(&'static str),

    #[error("invalid value for {field}: {reason}")]
    InvalidValue {
        field: &'static str,
        reason: &'static str,
    },
}

impl From<snow::Error> for CoreError {
    fn from(error: snow::Error) -> Self {
        CoreError::Noise(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;
