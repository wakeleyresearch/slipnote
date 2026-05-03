pub const PROTOCOL_VERSION: u16 = 1;

pub mod b64;
pub mod envelope;
pub mod error;
pub mod identity;
pub mod noise;
pub mod pairing;
pub mod record;
pub mod replay;
pub mod targets;
pub mod transport;

pub use envelope::{
    EnvelopePayload, MessageEnvelope, NoteBody, ReceiptBody, TargetContext, TargetContextKind,
    ENVELOPE_VERSION, MAX_INLINE_BODY_BYTES,
};
pub use error::{CoreError, Result};
pub use identity::{
    DeviceIdentity, Fingerprint, IdentityRecord, FINGERPRINT_BYTES, IDENTITY_PRIVATE_KEY_LEN,
    IDENTITY_PUBLIC_KEY_LEN,
};
pub use noise::{
    NoiseSession, PairingHandshake, NOISE_PARAMS_IK, NOISE_PARAMS_XX, REKEY_AFTER_MESSAGES,
    REKEY_AFTER_SECONDS,
};
pub use pairing::{PairingInvite, PairingState, INVITE_VERSION, PAIRING_ID_BYTES};
pub use record::{
    random_record_key, EncryptedRecord, RecordCipher, RECORD_AAD_VERSION, RECORD_KEY_BYTES,
    RECORD_NONCE_BYTES,
};
pub use replay::{ReplayWindow, DEFAULT_RETENTION_MILLIS, DEFAULT_WINDOW_PER_PEER};
pub use targets::{
    ActiveTarget, ActiveTargetSet, Contact, ContactTrust, Group, ReceiveMode, ReceivePreference,
    ReceivePreferenceScope, ReceivePreferences, TargetKind,
};
pub use transport::{InMemoryTransport, MessageTransport};
