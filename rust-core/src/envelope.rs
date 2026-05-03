use crate::error::{CoreError, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const ENVELOPE_VERSION: u16 = 1;

pub const MAX_INLINE_BODY_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TargetContextKind {
    Direct,
    Group,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TargetContext {
    pub kind: TargetContextKind,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoteBody {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptBody {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "body", rename_all = "snake_case")]
pub enum EnvelopePayload {
    #[serde(rename = "highlight.note")]
    HighlightNote(NoteBody),
    #[serde(rename = "delivery.receipt")]
    DeliveryReceipt(ReceiptBody),
    #[serde(rename = "presence.ping")]
    PresencePing,
    #[serde(rename = "key.change.notice")]
    KeyChangeNotice {
        new_fingerprint: String,
        announced_at: i64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessageEnvelope {
    pub v: u16,
    pub message_id: String,
    pub conversation_id: String,
    pub sender_device_id: String,
    pub target_context: TargetContext,
    pub created_at: i64,
    #[serde(flatten)]
    pub payload: EnvelopePayload,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
}

impl MessageEnvelope {
    pub fn new_highlight_note(
        sender_device_id: impl Into<String>,
        conversation_id: impl Into<String>,
        target_context: TargetContext,
        body: NoteBody,
        created_at: i64,
    ) -> Self {
        Self {
            v: ENVELOPE_VERSION,
            message_id: Uuid::new_v4().to_string(),
            conversation_id: conversation_id.into(),
            sender_device_id: sender_device_id.into(),
            target_context,
            created_at,
            payload: EnvelopePayload::HighlightNote(body),
            in_reply_to: None,
        }
    }

    pub fn new_receipt(
        sender_device_id: impl Into<String>,
        conversation_id: impl Into<String>,
        target_context: TargetContext,
        in_reply_to: impl Into<String>,
        state: impl Into<String>,
        created_at: i64,
    ) -> Self {
        Self {
            v: ENVELOPE_VERSION,
            message_id: Uuid::new_v4().to_string(),
            conversation_id: conversation_id.into(),
            sender_device_id: sender_device_id.into(),
            target_context,
            created_at,
            payload: EnvelopePayload::DeliveryReceipt(ReceiptBody {
                state: state.into(),
                reason: None,
            }),
            in_reply_to: Some(in_reply_to.into()),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.v != ENVELOPE_VERSION {
            return Err(CoreError::UnsupportedEnvelopeVersion(self.v));
        }
        if self.message_id.trim().is_empty() {
            return Err(CoreError::MissingField("messageId"));
        }
        if self.conversation_id.trim().is_empty() {
            return Err(CoreError::MissingField("conversationId"));
        }
        if self.sender_device_id.trim().is_empty() {
            return Err(CoreError::MissingField("senderDeviceId"));
        }
        if self.target_context.id.trim().is_empty() {
            return Err(CoreError::MissingField("targetContext.id"));
        }
        if let EnvelopePayload::HighlightNote(body) = &self.payload {
            if body.text.is_empty() {
                return Err(CoreError::InvalidEnvelope(
                    "highlight.note text is empty".to_string(),
                ));
            }
            let inline_size = body.text.len()
                + body.title.as_deref().unwrap_or_default().len()
                + body.image_url.as_deref().unwrap_or_default().len();
            if inline_size > MAX_INLINE_BODY_BYTES {
                return Err(CoreError::InvalidEnvelope(format!(
                    "highlight.note inline payload exceeds {MAX_INLINE_BODY_BYTES} bytes"
                )));
            }
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        Ok(serde_json::to_vec(self)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let envelope: MessageEnvelope = serde_json::from_slice(bytes)?;
        envelope.validate()?;
        Ok(envelope)
    }

    pub fn dedup_key(&self) -> (String, String) {
        (self.sender_device_id.clone(), self.message_id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_envelope() -> MessageEnvelope {
        MessageEnvelope::new_highlight_note(
            "alice-device",
            "conv-123",
            TargetContext {
                kind: TargetContextKind::Direct,
                id: "bob".into(),
                display_name: Some("Bob".into()),
            },
            NoteBody {
                text: "selected text".into(),
                title: Some("Wikipedia".into()),
                url: Some("https://en.wikipedia.org".into()),
                image_url: None,
                source_app: Some("Browser".into()),
            },
            1_700_000_000_000,
        )
    }

    #[test]
    fn round_trip_through_bytes() {
        let envelope = sample_envelope();
        let encoded = envelope.to_bytes().unwrap();
        let decoded = MessageEnvelope::from_bytes(&encoded).unwrap();
        assert_eq!(envelope, decoded);
    }

    #[test]
    fn rejects_unsupported_version() {
        let mut envelope = sample_envelope();
        envelope.v = 99;
        assert!(matches!(
            envelope.validate(),
            Err(CoreError::UnsupportedEnvelopeVersion(99))
        ));
    }

    #[test]
    fn rejects_empty_text() {
        let mut envelope = sample_envelope();
        if let EnvelopePayload::HighlightNote(body) = &mut envelope.payload {
            body.text.clear();
        }
        assert!(matches!(
            envelope.validate(),
            Err(CoreError::InvalidEnvelope(_))
        ));
    }

    #[test]
    fn rejects_oversize_inline_text() {
        let mut envelope = sample_envelope();
        if let EnvelopePayload::HighlightNote(body) = &mut envelope.payload {
            body.text = "x".repeat(MAX_INLINE_BODY_BYTES + 1);
        }
        assert!(matches!(
            envelope.validate(),
            Err(CoreError::InvalidEnvelope(_))
        ));
    }

    #[test]
    fn dedup_key_uses_sender_and_message() {
        let envelope = sample_envelope();
        let key = envelope.dedup_key();
        assert_eq!(key.0, "alice-device");
        assert_eq!(key.1, envelope.message_id);
    }

    #[test]
    fn receipt_round_trip() {
        let receipt = MessageEnvelope::new_receipt(
            "bob-device",
            "conv-123",
            TargetContext {
                kind: TargetContextKind::Direct,
                id: "alice".into(),
                display_name: None,
            },
            "msg-1",
            "delivered",
            1_700_000_001_000,
        );
        let bytes = receipt.to_bytes().unwrap();
        let restored = MessageEnvelope::from_bytes(&bytes).unwrap();
        assert_eq!(receipt, restored);
    }
}
