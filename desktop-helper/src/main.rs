mod p2p;

use anyhow::{anyhow, Context, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use highlight_notes_core::DeviceIdentity;
use keyring_core::Entry;
use rand_core::{OsRng, RngCore};
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MAX_FRAME_BYTES: u32 = 1024 * 1024;
const SERVICE_NAME: &str = "com.wakeley.highlight_notes_helper";
const KEY_ACCOUNT: &str = "db_master_key";
const SCHEMA_VERSION: u16 = 1;

fn main() {
    if let Err(error) = run() {
        eprintln!("highlight-notes-helper: {error:#}");
    }
}

fn run() -> Result<()> {
    let mut app = App::new().map_err(|error| error.to_string());

    while let Some(request) = read_frame()? {
        let response = match app.as_mut() {
            Ok(app) => app.handle_request(request),
            Err(error) => storage_unavailable_response(request, error),
        };
        write_frame(&response)?;
    }

    Ok(())
}

fn read_frame() -> Result<Option<Value>> {
    let mut length_buffer = [0_u8; 4];
    match io::stdin().read_exact(&mut length_buffer) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error).context("read Native Messaging frame length"),
    }

    let length = u32::from_le_bytes(length_buffer);
    if length > MAX_FRAME_BYTES {
        return Err(anyhow!(
            "Native Messaging frame is too large: {length} bytes"
        ));
    }

    let mut payload = vec![0_u8; length as usize];
    io::stdin()
        .read_exact(&mut payload)
        .context("read Native Messaging frame payload")?;

    serde_json::from_slice(&payload)
        .map(Some)
        .context("parse Native Messaging JSON payload")
}

fn write_frame(value: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(value).context("serialize Native Messaging response")?;
    if bytes.len() > u32::MAX as usize {
        return Err(anyhow!("Native Messaging response is too large"));
    }

    let mut stdout = io::stdout();
    stdout
        .write_all(&(bytes.len() as u32).to_le_bytes())
        .context("write Native Messaging response length")?;
    stdout
        .write_all(&bytes)
        .context("write Native Messaging response payload")?;
    stdout.flush().context("flush Native Messaging response")
}

fn storage_unavailable_response(request: Value, error: &str) -> Value {
    error_response(
        request_id(&request),
        format!("Encrypted helper storage is unavailable: {error}"),
    )
}

struct App {
    store: EncryptedStore,
    identity: DeviceIdentity,
    relay_url: String,
}

impl App {
    fn new() -> Result<Self> {
        let store = EncryptedStore::open()?;
        let identity = p2p::bootstrap_identity(&store)?;
        Ok(Self {
            store,
            identity,
            relay_url: p2p::relay_url_from_env(),
        })
    }

    fn handle_request(&mut self, request: Value) -> Value {
        let id = request_id(&request);
        let request_type = request
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let now = now_millis();

        let result = match request_type {
            "helper.ping" => self.handle_ping(),
            "state.get" => self.handle_state_get(),
            "notes.upsert" => self.handle_notes_upsert(&request),
            "highlight.captured" => self.handle_highlight_captured(&request),
            "identity.profile.get" => self.handle_identity_profile_get(),
            "identity.profile.update" => self.handle_identity_profile_update(&request),
            "pairing.invite.create" => self.handle_pairing_invite_create(&request),
            "pairing.invite.createCompact" => p2p::handle_pairing_invite_create_compact(
                &self.store,
                &self.identity,
                &request,
                now,
            ),
            "pairing.acceptInvite" => p2p::handle_pairing_accept_invite(&self.store, &request, now),
            "discovery.wifi.status" => self.handle_discovery_wifi_status(),
            "voice.training.status" => self.handle_voice_training_status(),
            "targets.get" => p2p::handle_targets_get(&self.store),
            "targets.setActive" => p2p::handle_targets_set_active(&self.store, &request, now),
            "targets.pause" => p2p::handle_targets_pause(&self.store, &request, now),
            "contacts.list" => p2p::handle_contacts_list(&self.store),
            "contacts.upsert" => p2p::handle_contacts_upsert(&self.store, &request, now),
            "contacts.verify" => p2p::handle_contacts_verify(&self.store, &request, now),
            "contacts.delete" => p2p::handle_contacts_delete(&self.store, &request),
            "groups.list" => p2p::handle_groups_list(&self.store),
            "groups.upsert" => p2p::handle_groups_upsert(&self.store, &request, now),
            "groups.delete" => p2p::handle_groups_delete(&self.store, &request),
            "receivePreferences.get" => p2p::handle_receive_preferences_get(&self.store),
            "receivePreferences.update" => {
                p2p::handle_receive_preferences_update(&self.store, &request, now)
            }
            "outbox.list" => p2p::handle_outbox_list(&self.store),
            "cards.createFromNote" => self.handle_card_create_from_note(&request),
            "cards.createFromMessage" => self.handle_card_create_from_message(&request),
            "cards.list" => self.handle_cards_list(&request),
            "cards.update" => self.handle_card_update(&request),
            "notebooks.list" => self.handle_notebooks_list(),
            "messages.list" => self.handle_messages_list(),
            "messages.reply" => self.handle_message_reply(&request),
            "ai.contextPreview" => self.handle_ai_context_preview(&request),
            "ai.chat" => self.handle_ai_chat(&request),
            "capture.currentSelection" => self.handle_capture_current_selection(),
            "capture.settings.get" => self.handle_capture_settings_get(),
            "capture.settings.update" => self.handle_capture_settings_update(&request),
            _ => Err(anyhow!("Unknown helper request type: {request_type}")),
        };

        match result {
            Ok(payload) => ok_response(id, payload),
            Err(error) => error_response(id, error.to_string()),
        }
    }

    fn handle_ping(&self) -> Result<Value> {
        Ok(json!({
            "version": highlight_notes_core::PROTOCOL_VERSION,
            "storageReady": true,
            "privacyMode": "local-encrypted",
            "deviceId": self.identity.device_id(),
            "fingerprint": self.identity.fingerprint().safety_words(),
            "relayUrl": self.relay_url,
        }))
    }

    fn handle_state_get(&self) -> Result<Value> {
        let active_targets = p2p::load_active_targets(&self.store)?;
        let receive_preferences = p2p::load_receive_preferences(&self.store)?;
        Ok(json!({
            "version": highlight_notes_core::PROTOCOL_VERSION,
            "deviceId": self.identity.device_id(),
            "fingerprint": self.identity.fingerprint().safety_words(),
            "publicKey": highlight_notes_core::b64::encode(self.identity.public_key()),
            "relayUrl": self.relay_url,
            "counts": {
                "notes": self.store.count("notes")?,
                "messages": self.store.count("messages")?,
                "cards": self.store.count("cards")?,
                "contacts": self.store.count(p2p::TABLE_CONTACTS)?,
                "groups": self.store.count(p2p::TABLE_GROUPS)?,
                "outbox": self.store.count(p2p::TABLE_OUTBOX)?
            },
            "captureSettings": self.capture_settings()?,
            "activeTargets": active_targets,
            "receivePreferences": receive_preferences,
        }))
    }

    fn handle_notes_upsert(&self, request: &Value) -> Result<Value> {
        let note = request
            .get("note")
            .cloned()
            .ok_or_else(|| anyhow!("Missing note payload"))?;
        let note = normalize_note(note, "browser")?;
        let note_id = value_string(&note, "id")?;
        self.store.put("notes", &note_id, &note)?;
        Ok(json!({ "note": note }))
    }

    fn handle_highlight_captured(&self, request: &Value) -> Result<Value> {
        let note = request
            .get("note")
            .cloned()
            .or_else(|| {
                Some(json!({
                    "text": request.get("text").and_then(Value::as_str).unwrap_or_default(),
                    "pageTitle": request.get("title").and_then(Value::as_str).unwrap_or("Untitled highlight"),
                    "url": request.get("url").and_then(Value::as_str).unwrap_or_default(),
                    "captureType": request.get("source").and_then(Value::as_str).unwrap_or("browser")
                }))
            })
            .ok_or_else(|| anyhow!("Missing highlight payload"))?;
        let note = normalize_note(note, "browser")?;
        let note_id = value_string(&note, "id")?;
        self.store.put("notes", &note_id, &note)?;

        let now = now_millis();
        let jobs =
            p2p::enqueue_outbox_for_targets(&self.store, self.identity.device_id(), &note, now)?;
        let active_targets = p2p::load_active_targets(&self.store)?;

        Ok(json!({
            "queued": !jobs.is_empty(),
            "note": note,
            "outboxJobs": jobs,
            "activeTargets": active_targets,
            "transport": "outbox-only",
            "message": if jobs.is_empty() {
                "Highlight stored locally. No active recipients."
            } else {
                "Highlight stored locally and queued in encrypted outbox. WebRTC transport will deliver when paired peers are reachable."
            }
        }))
    }

    fn handle_identity_profile_get(&self) -> Result<Value> {
        Ok(json!({ "profile": self.identity_profile()? }))
    }

    fn handle_identity_profile_update(&self, request: &Value) -> Result<Value> {
        let mut profile = self.identity_profile()?;
        if let Some(next) = request.get("profile").and_then(Value::as_object) {
            if let Some(username) = next.get("username").and_then(Value::as_str) {
                profile["username"] = json!(normalize_local_username(username));
            }
        }

        if profile
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            profile["username"] = json!(default_local_username());
        }

        profile["updatedAt"] = json!(now_millis());
        self.store.put("settings", "identity_profile", &profile)?;
        Ok(json!({ "profile": profile }))
    }

    fn handle_pairing_invite_create(&self, request: &Value) -> Result<Value> {
        let mode = request.get("mode").and_then(Value::as_str).unwrap_or("qr");
        let allowed_modes = ["qr", "nfc", "localUsername", "wifi"];
        if !allowed_modes.contains(&mode) {
            return Err(anyhow!("Unsupported invite mode: {mode}"));
        }

        let profile = self.identity_profile()?;
        let invite_id = Uuid::new_v4().to_string();
        let now = now_millis();
        let username = profile
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mut invite = json!({
            "v": 1,
            "inviteId": invite_id,
            "mode": mode,
            "deviceId": self.identity.device_id(),
            "username": username.clone(),
            "fingerprint": self.identity.fingerprint().safety_words(),
            "transport": match mode {
                "nfc" => "short-range-payload",
                "qr" => "visual-payload",
                "localUsername" => "local-name-lookup",
                "wifi" => "local-network-discovery",
                _ => "unknown"
            },
            "createdAt": now,
            "expiresAt": now + 900_000_i64,
            "privacy": "Invite contains no note plaintext. Message transport must preserve private encrypted handling.",
            "status": if mode == "wifi" { "network-discovery-not-implemented" } else { "ready-to-render" }
        });

        if matches!(mode, "qr" | "nfc") {
            let compact_request = json!({
                "displayName": username,
                "ttlSeconds": 900,
            });
            let compact_response = p2p::handle_pairing_invite_create_compact(
                &self.store,
                &self.identity,
                &compact_request,
                now,
            )?;
            if let Some(object) = invite.as_object_mut() {
                if let Some(compact) = compact_response.get("compact") {
                    object.insert("compact".to_string(), compact.clone());
                }
                if let Some(compact_invite) = compact_response.get("invite") {
                    object.insert("payload".to_string(), compact_invite.clone());
                }
            }
        }

        self.store.put("pairing_invites", &invite_id, &invite)?;
        Ok(json!({ "invite": invite }))
    }

    fn handle_discovery_wifi_status(&self) -> Result<Value> {
        Ok(json!({
            "available": false,
            "state": "not_implemented",
            "message": "Wi-Fi device discovery is planned as an opt-in encrypted local-network transport. No network listener is running."
        }))
    }

    fn handle_voice_training_status(&self) -> Result<Value> {
        Ok(json!({
            "available": false,
            "state": "not_configured",
            "optInRequired": true,
            "message": "Voice training/TTS is a future opt-in branch and is not active."
        }))
    }

    fn handle_card_create_from_note(&self, request: &Value) -> Result<Value> {
        let note = match request.get("note") {
            Some(note) => normalize_note(note.clone(), "browser")?,
            None => {
                let note_id = request
                    .get("noteId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("Missing noteId"))?;
                self.store
                    .get("notes", note_id)?
                    .ok_or_else(|| anyhow!("Note is not present in encrypted helper storage"))?
            }
        };

        let note_id = value_string(&note, "id")?;
        self.store.put("notes", &note_id, &note)?;

        let text = note.get("text").and_then(Value::as_str).unwrap_or_default();
        let title = note
            .get("pageTitle")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| title_from_text(text));
        let card_id = Uuid::new_v4().to_string();
        let now = now_millis();
        let card = json!({
            "id": card_id,
            "title": title,
            "body": text,
            "excerpt": excerpt(text, 260),
            "sourceNoteId": note_id,
            "sourceApp": note.get("sourceApp").and_then(Value::as_str).unwrap_or("Browser"),
            "sourceTitle": note.get("pageTitle").and_then(Value::as_str).unwrap_or_default(),
            "sourceUrl": note.get("url").and_then(Value::as_str).unwrap_or_default(),
            "captureType": note.get("captureType").and_then(Value::as_str).unwrap_or("browser"),
            "notebook": "Inbox",
            "section": "Unsorted",
            "tags": [],
            "linkedMessageIds": [],
            "createdAt": now,
            "updatedAt": now
        });

        self.store.put("cards", &card_id, &card)?;
        Ok(json!({ "card": card }))
    }

    fn handle_card_create_from_message(&self, request: &Value) -> Result<Value> {
        let message = match request.get("message") {
            Some(message) => message.clone(),
            None => {
                let message_id = request
                    .get("messageId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("Missing messageId"))?;
                self.store
                    .get("messages", message_id)?
                    .ok_or_else(|| anyhow!("Message is not present in encrypted helper storage"))?
            }
        };

        let message_id = message
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| request.get("messageId").and_then(Value::as_str))
            .ok_or_else(|| anyhow!("Missing message id"))?;
        let body = message
            .get("body")
            .or_else(|| message.get("text"))
            .and_then(Value::as_str)
            .map(normalize_body)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| anyhow!("Message body is empty"))?;
        let title = message
            .get("title")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(normalize_text)
            .unwrap_or_else(|| title_from_text(&body));
        let card_id = Uuid::new_v4().to_string();
        let now = now_millis();
        let card = json!({
            "id": card_id,
            "title": title,
            "body": body,
            "excerpt": excerpt(&body, 260),
            "sourceMessageId": message_id,
            "sourceApp": message.get("sourceApp").or_else(|| message.get("source")).and_then(Value::as_str).unwrap_or("Private message"),
            "sourceTitle": message.get("title").and_then(Value::as_str).unwrap_or_default(),
            "sourceUrl": message.get("sourceUrl").or_else(|| message.get("url")).and_then(Value::as_str).unwrap_or_default(),
            "captureType": "message",
            "notebook": "Messages",
            "section": "Inbox",
            "tags": [],
            "linkedMessageIds": [message_id],
            "createdAt": now,
            "updatedAt": now
        });

        self.store.put("cards", &card_id, &card)?;
        Ok(json!({ "card": card }))
    }

    fn handle_cards_list(&self, request: &Value) -> Result<Value> {
        let filter = request.get("filter").cloned().unwrap_or_else(|| json!({}));
        let cards = self
            .store
            .list("cards")?
            .into_iter()
            .filter(|card| matches_filter(card, &filter))
            .collect::<Vec<_>>();

        Ok(json!({ "cards": cards }))
    }

    fn handle_card_update(&self, request: &Value) -> Result<Value> {
        let card_id = request
            .get("cardId")
            .or_else(|| request.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing cardId"))?;
        let updates = request
            .get("updates")
            .or_else(|| request.get("card"))
            .and_then(Value::as_object)
            .ok_or_else(|| anyhow!("Missing card updates"))?;
        let mut card = self
            .store
            .get("cards", card_id)?
            .ok_or_else(|| anyhow!("Card is not present in encrypted helper storage"))?;
        let object = card
            .as_object_mut()
            .ok_or_else(|| anyhow!("Stored card must be a JSON object"))?;

        for key in ["title", "notebook", "section"] {
            if let Some(value) = updates.get(key).and_then(Value::as_str) {
                let normalized = normalize_text(value);
                if !normalized.is_empty() {
                    object.insert(key.to_string(), json!(normalized));
                }
            }
        }

        if let Some(value) = updates.get("body").and_then(Value::as_str) {
            let body = normalize_body(value);
            object.insert("body".to_string(), json!(body));
            object.insert("excerpt".to_string(), json!(excerpt(&body, 260)));
        }

        if let Some(tags) = updates.get("tags") {
            object.insert("tags".to_string(), json!(normalize_tags(tags)));
        }

        if let Some(linked_message_ids) = updates.get("linkedMessageIds") {
            object.insert(
                "linkedMessageIds".to_string(),
                json!(normalize_string_list(linked_message_ids, 64, 128)),
            );
        }

        if object
            .get("notebook")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            object.insert("notebook".to_string(), json!("Inbox"));
        }
        if object
            .get("section")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty()
        {
            object.insert("section".to_string(), json!("Unsorted"));
        }
        object.insert("updatedAt".to_string(), json!(now_millis()));

        self.store.put("cards", card_id, &card)?;
        Ok(json!({ "card": card }))
    }

    fn handle_notebooks_list(&self) -> Result<Value> {
        let mut notebooks: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
        for card in self.store.list("cards")? {
            let notebook = card
                .get("notebook")
                .and_then(Value::as_str)
                .map(normalize_text)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "Inbox".to_string());
            let section = card
                .get("section")
                .and_then(Value::as_str)
                .map(normalize_text)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "Unsorted".to_string());
            let sections = notebooks.entry(notebook).or_default();
            *sections.entry(section).or_default() += 1;
        }

        if notebooks.is_empty() {
            notebooks
                .entry("Inbox".to_string())
                .or_default()
                .entry("Unsorted".to_string())
                .or_default();
        }

        let notebooks = notebooks
            .into_iter()
            .map(|(name, sections)| {
                let section_values = sections
                    .into_iter()
                    .map(|(section_name, count)| json!({ "name": section_name, "count": count }))
                    .collect::<Vec<_>>();
                let count = section_values
                    .iter()
                    .filter_map(|section| section.get("count").and_then(Value::as_i64))
                    .sum::<i64>();
                json!({
                    "name": name,
                    "count": count,
                    "sections": section_values
                })
            })
            .collect::<Vec<_>>();

        Ok(json!({ "notebooks": notebooks }))
    }

    fn handle_messages_list(&self) -> Result<Value> {
        let mut messages = self.store.list("messages")?;
        messages.sort_by_key(|message| {
            message
                .get("createdAt")
                .and_then(Value::as_i64)
                .unwrap_or_default()
        });
        messages.reverse();
        Ok(json!({ "messages": messages }))
    }

    fn handle_message_reply(&self, request: &Value) -> Result<Value> {
        let reply_to = request
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing replyToMessageId"))?;
        let body = request
            .get("body")
            .and_then(Value::as_str)
            .map(normalize_text)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| anyhow!("Reply body is empty"))?;

        let id = Uuid::new_v4().to_string();
        let now = now_millis();
        let message = json!({
            "id": id,
            "direction": "outbound_local",
            "kind": "reply",
            "replyToMessageId": reply_to,
            "body": body,
            "status": "queued_local",
            "createdAt": now,
            "updatedAt": now
        });
        self.store.put("messages", &id, &message)?;
        Ok(json!({ "message": message }))
    }

    fn handle_ai_context_preview(&self, request: &Value) -> Result<Value> {
        let context = self.context_pack(request.get("scope").unwrap_or(&Value::Null))?;
        Ok(json!({ "context": context }))
    }

    fn handle_ai_chat(&self, request: &Value) -> Result<Value> {
        let prompt = request
            .get("message")
            .and_then(Value::as_str)
            .map(normalize_text)
            .unwrap_or_default();
        let context = self.context_pack(request.get("scope").unwrap_or(&Value::Null))?;

        Err(anyhow!(
            "No AI provider is configured. Prepared {} context items locally for prompt length {}.",
            context.as_array().map(Vec::len).unwrap_or_default(),
            prompt.len()
        ))
    }

    fn handle_capture_current_selection(&self) -> Result<Value> {
        let settings = self.capture_settings()?;
        let capture = capture_current_selection(&settings)?;
        let text = capture
            .get("text")
            .and_then(Value::as_str)
            .map(normalize_text)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                anyhow!("No selected text was available from the desktop capture path")
            })?;
        let id = Uuid::new_v4().to_string();
        let now = now_millis();
        let note = json!({
            "id": id,
            "text": text,
            "pageTitle": capture.get("title").and_then(Value::as_str).unwrap_or("Desktop selection"),
            "url": capture.get("url").and_then(Value::as_str).unwrap_or_default(),
            "origin": "",
            "sourceApp": capture.get("sourceApp").and_then(Value::as_str).unwrap_or("Desktop"),
            "captureType": "desktop",
            "captureMethod": capture.get("method").and_then(Value::as_str).unwrap_or("manual"),
            "createdAt": now
        });
        self.store.put("notes", &id, &note)?;
        Ok(json!({ "note": note }))
    }

    fn handle_capture_settings_get(&self) -> Result<Value> {
        Ok(json!({ "settings": self.capture_settings()? }))
    }

    fn handle_capture_settings_update(&self, request: &Value) -> Result<Value> {
        let mut settings = self.capture_settings()?;
        if let Some(next) = request.get("settings").and_then(Value::as_object) {
            if let Some(hotkey) = next.get("hotkey").and_then(Value::as_str) {
                settings["hotkey"] = json!(normalize_text(hotkey));
            }
            if let Some(clipboard_fallback) = next.get("clipboardFallback").and_then(Value::as_bool)
            {
                settings["clipboardFallback"] = json!(clipboard_fallback);
            }
        }

        self.store
            .put("settings", "capture", &settings)
            .context("persist capture settings")?;
        Ok(json!({ "settings": settings }))
    }

    fn capture_settings(&self) -> Result<Value> {
        Ok(self.store.get("settings", "capture")?.unwrap_or_else(|| {
            json!({
                "hotkey": "Ctrl+Shift+H",
                "clipboardFallback": false,
                "appAllowlist": [],
                "appDenylist": []
            })
        }))
    }

    fn identity_profile(&self) -> Result<Value> {
        Ok(self
            .store
            .get("settings", "identity_profile")?
            .unwrap_or_else(|| {
                json!({
                    "username": default_local_username(),
                    "deviceId": self.store.device_id(),
                    "createdAt": now_millis(),
                    "updatedAt": now_millis()
                })
            }))
    }

    fn context_pack(&self, scope: &Value) -> Result<Value> {
        let card_ids = scope
            .get("cardIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let message_ids = scope
            .get("messageIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut items = Vec::new();
        for card_id in card_ids.iter().filter_map(Value::as_str) {
            if let Some(card) = self.store.get("cards", card_id)? {
                items.push(json!({
                    "kind": "card",
                    "id": card_id,
                    "title": card.get("title").and_then(Value::as_str).unwrap_or_default(),
                    "body": excerpt(card.get("body").and_then(Value::as_str).unwrap_or_default(), 1200),
                    "source": card.get("sourceApp").and_then(Value::as_str).unwrap_or_default()
                }));
            }
        }

        for message_id in message_ids.iter().filter_map(Value::as_str) {
            if let Some(message) = self.store.get("messages", message_id)? {
                items.push(json!({
                    "kind": "message",
                    "id": message_id,
                    "body": excerpt(message.get("body").or_else(|| message.get("text")).and_then(Value::as_str).unwrap_or_default(), 1200),
                    "replyToMessageId": message.get("replyToMessageId").and_then(Value::as_str).unwrap_or_default()
                }));
            }
        }

        Ok(Value::Array(items))
    }
}

pub(crate) struct EncryptedStore {
    conn: Connection,
    cipher: XChaCha20Poly1305,
    device_id: String,
}

impl EncryptedStore {
    pub(crate) fn open() -> Result<Self> {
        let app_dir = app_data_dir()?;
        let key = load_master_key()?;
        Self::open_with_key(app_dir, key)
    }

    pub(crate) fn open_with_key(app_dir: PathBuf, key: [u8; 32]) -> Result<Self> {
        fs::create_dir_all(&app_dir).context("create helper data directory")?;
        let db_path = app_dir.join("highlight-notes-helper.sqlite3");
        let conn = Connection::open(db_path).context("open encrypted helper SQLite database")?;
        initialize_schema(&conn)?;
        let device_id = get_or_create_device_id(&conn)?;
        let cipher = XChaCha20Poly1305::new_from_slice(&key)
            .map_err(|_| anyhow!("invalid encrypted store key length"))?;
        Ok(Self {
            conn,
            cipher,
            device_id,
        })
    }

    pub(crate) fn device_id(&self) -> &str {
        &self.device_id
    }

    pub(crate) fn delete(&self, table_name: &str, record_id: &str) -> Result<bool> {
        let affected = self
            .conn
            .execute(
                "DELETE FROM encrypted_records WHERE table_name = ?1 AND record_id = ?2",
                params![table_name, record_id],
            )
            .context("delete encrypted record")?;
        Ok(affected > 0)
    }

    pub(crate) fn put(&self, table_name: &str, record_id: &str, value: &Value) -> Result<()> {
        let now = now_millis();
        let aad = self.aad(table_name, record_id);
        let mut nonce = [0_u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let plaintext = serde_json::to_vec(value).context("serialize encrypted record")?;
        let ciphertext = self
            .cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &plaintext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("encrypt record"))?;

        self.conn.execute(
            "INSERT INTO encrypted_records (table_name, record_id, nonce, aad, ciphertext, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
             ON CONFLICT(table_name, record_id) DO UPDATE SET
               nonce = excluded.nonce,
               aad = excluded.aad,
               ciphertext = excluded.ciphertext,
               updated_at = excluded.updated_at",
            params![table_name, record_id, nonce.as_slice(), aad, ciphertext, now],
        )?;

        Ok(())
    }

    pub(crate) fn get(&self, table_name: &str, record_id: &str) -> Result<Option<Value>> {
        let mut statement = self.conn.prepare(
            "SELECT nonce, ciphertext FROM encrypted_records WHERE table_name = ?1 AND record_id = ?2",
        )?;
        let mut rows = statement.query(params![table_name, record_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };

        let nonce: Vec<u8> = row.get(0)?;
        let ciphertext: Vec<u8> = row.get(1)?;
        self.decrypt_record(table_name, record_id, &nonce, &ciphertext)
            .map(Some)
    }

    pub(crate) fn list(&self, table_name: &str) -> Result<Vec<Value>> {
        let mut statement = self.conn.prepare(
            "SELECT record_id, nonce, ciphertext FROM encrypted_records WHERE table_name = ?1",
        )?;
        let mut rows = statement.query(params![table_name])?;
        let mut values = Vec::new();

        while let Some(row) = rows.next()? {
            let record_id: String = row.get(0)?;
            let nonce: Vec<u8> = row.get(1)?;
            let ciphertext: Vec<u8> = row.get(2)?;
            values.push(self.decrypt_record(table_name, &record_id, &nonce, &ciphertext)?);
        }

        Ok(values)
    }

    pub(crate) fn count(&self, table_name: &str) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM encrypted_records WHERE table_name = ?1",
                params![table_name],
                |row| row.get(0),
            )
            .context("count encrypted records")
    }

    fn decrypt_record(
        &self,
        table_name: &str,
        record_id: &str,
        nonce: &[u8],
        ciphertext: &[u8],
    ) -> Result<Value> {
        if nonce.len() != 24 {
            return Err(anyhow!("encrypted record nonce has invalid length"));
        }

        let aad = self.aad(table_name, record_id);
        let plaintext = self
            .cipher
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("decrypt record {table_name}/{record_id}"))?;

        serde_json::from_slice(&plaintext).context("parse decrypted record JSON")
    }

    fn aad(&self, table_name: &str, record_id: &str) -> String {
        format!(
            "{table_name}:{record_id}:{SCHEMA_VERSION}:{}",
            self.device_id
        )
    }
}

fn initialize_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS encrypted_records (
            table_name TEXT NOT NULL,
            record_id TEXT NOT NULL,
            nonce BLOB NOT NULL,
            aad TEXT NOT NULL,
            ciphertext BLOB NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (table_name, record_id)
        );",
    )
    .context("initialize encrypted helper schema")
}

fn get_or_create_device_id(conn: &Connection) -> Result<String> {
    let existing = conn.query_row(
        "SELECT value FROM meta WHERE key = 'device_id'",
        [],
        |row| row.get::<_, String>(0),
    );

    match existing {
        Ok(value) => Ok(value),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            let value = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO meta (key, value) VALUES ('device_id', ?1)",
                params![value],
            )?;
            Ok(value)
        }
        Err(error) => Err(error).context("read helper device id"),
    }
}

fn load_master_key() -> Result<[u8; 32]> {
    keyring::use_native_store(false).context("select platform OS key store")?;
    let entry = Entry::new(SERVICE_NAME, KEY_ACCOUNT).context("open OS key store entry")?;
    match entry.get_password() {
        Ok(encoded) => decode_hex_key(&encoded),
        Err(_) => {
            let mut key = [0_u8; 32];
            OsRng.fill_bytes(&mut key);
            entry
                .set_password(&encode_hex(&key))
                .context("store encrypted DB key in OS key store")?;
            Ok(key)
        }
    }
}

fn app_data_dir() -> Result<PathBuf> {
    if let Ok(path) = env::var("HIGHLIGHT_NOTES_HOME") {
        return Ok(PathBuf::from(path));
    }

    if cfg!(target_os = "windows") {
        if let Ok(appdata) = env::var("APPDATA") {
            return Ok(PathBuf::from(appdata).join("HiBeams"));
        }
    }

    if let Ok(xdg_data_home) = env::var("XDG_DATA_HOME") {
        return Ok(PathBuf::from(xdg_data_home).join("hibeams"));
    }

    if let Ok(home) = env::var("HOME") {
        return Ok(PathBuf::from(home).join(".local/share/hibeams"));
    }

    Err(anyhow!("Could not determine helper data directory"))
}

fn normalize_note(mut note: Value, default_capture_type: &str) -> Result<Value> {
    let object = note
        .as_object_mut()
        .ok_or_else(|| anyhow!("Note payload must be an object"))?;

    ensure_object_string(object, "id", Uuid::new_v4().to_string());
    ensure_object_string(object, "text", String::new());
    ensure_object_string(object, "sourceApp", "Browser".to_string());
    ensure_object_string(object, "captureType", default_capture_type.to_string());
    if !object.contains_key("createdAt") {
        object.insert("createdAt".to_string(), json!(now_millis()));
    }

    let text = object
        .get("text")
        .and_then(Value::as_str)
        .map(normalize_text)
        .unwrap_or_default();
    if text.is_empty() {
        return Err(anyhow!("Note text is empty"));
    }
    object.insert("text".to_string(), json!(text));
    Ok(note)
}

fn ensure_object_string(object: &mut Map<String, Value>, key: &str, fallback: String) {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .map(normalize_text)
        .filter(|text| !text.is_empty())
        .unwrap_or(fallback);
    object.insert(key.to_string(), json!(value));
}

fn matches_filter(value: &Value, filter: &Value) -> bool {
    let haystack = value.to_string().to_lowercase();

    if let Some(needle) = filter_needle(filter, "text") {
        if !haystack.contains(&needle) {
            return false;
        }
    }

    if let Some(needle) = filter_needle(filter, "tag") {
        let tags = value
            .get("tags")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|tag| tag.to_lowercase().contains(&needle))
            })
            .unwrap_or(false);
        if !tags {
            return false;
        }
    }

    if let Some(needle) = filter_needle(filter, "source") {
        if !["sourceApp", "sourceTitle", "sourceUrl", "origin", "url"]
            .iter()
            .any(|key| field_contains(value, key, &needle))
        {
            return false;
        }
    }

    if let Some(needle) = filter_needle(filter, "notebook") {
        if !field_contains(value, "notebook", &needle) {
            return false;
        }
    }

    if let Some(needle) = filter_needle(filter, "section") {
        if !field_contains(value, "section", &needle) {
            return false;
        }
    }

    if let Some(needle) = filter_needle(filter, "captureType") {
        if !field_contains(value, "captureType", &needle) {
            return false;
        }
    }

    true
}

fn filter_needle(filter: &Value, key: &str) -> Option<String> {
    filter
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|needle| !needle.is_empty())
        .map(str::to_lowercase)
}

fn field_contains(value: &Value, key: &str, needle: &str) -> bool {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|field| field.to_lowercase().contains(needle))
        .unwrap_or(false)
}

fn capture_current_selection(settings: &Value) -> Result<Value> {
    #[cfg(target_os = "windows")]
    {
        return capture_windows_selection(settings);
    }

    #[cfg(target_os = "linux")]
    {
        return capture_linux_selection(settings);
    }

    #[allow(unreachable_code)]
    Err(anyhow!(
        "Desktop selection capture is only implemented for Windows and Linux in this milestone"
    ))
}

#[cfg(target_os = "windows")]
fn capture_windows_selection(settings: &Value) -> Result<Value> {
    if !settings
        .get("clipboardFallback")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Err(anyhow!(
            "Windows UI Automation capture is not wired yet, and clipboard fallback is disabled"
        ));
    }

    let output = Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output()
        .context("read Windows clipboard fallback")?;
    if !output.status.success() {
        return Err(anyhow!("Windows clipboard fallback command failed"));
    }

    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        return Err(anyhow!("Windows clipboard fallback returned no text"));
    }

    Ok(json!({
        "text": text,
        "title": "Desktop selection",
        "sourceApp": "Windows clipboard fallback",
        "method": "clipboard-fallback"
    }))
}

#[cfg(target_os = "linux")]
fn capture_linux_selection(settings: &Value) -> Result<Value> {
    if env::var("DISPLAY").is_ok() {
        for (program, args) in [
            ("xclip", vec!["-o", "-selection", "primary"]),
            ("xsel", vec!["-o", "-p"]),
        ] {
            if let Some(text) = command_text(program, &args)? {
                return Ok(json!({
                    "text": text,
                    "title": "Desktop selection",
                    "sourceApp": "Linux X11 primary selection",
                    "method": program
                }));
            }
        }
    }

    if settings
        .get("clipboardFallback")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        for (program, args) in [
            ("wl-paste", vec!["--no-newline"]),
            ("xclip", vec!["-o", "-selection", "clipboard"]),
            ("xsel", vec!["-o", "-b"]),
        ] {
            if let Some(text) = command_text(program, &args)? {
                return Ok(json!({
                    "text": text,
                    "title": "Desktop selection",
                    "sourceApp": "Linux clipboard fallback",
                    "method": program
                }));
            }
        }
    }

    let session_type = env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".to_string());
    Err(anyhow!(
        "No Linux selection capture path returned text. Session type: {session_type}. X11 primary selection requires xclip or xsel; Wayland may require compositor permission or clipboard fallback."
    ))
}

#[cfg(target_os = "linux")]
fn command_text(program: &str, args: &[&str]) -> Result<Option<String>> {
    let output = match Command::new(program).args(args).output() {
        Ok(output) => output,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("run {program}")),
    };

    if !output.status.success() {
        return Ok(None);
    }

    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

fn request_id(request: &Value) -> Value {
    request.get("id").cloned().unwrap_or(Value::Null)
}

fn ok_response(id: Value, payload: Value) -> Value {
    let mut object = match payload {
        Value::Object(object) => object,
        value => {
            let mut object = Map::new();
            object.insert("value".to_string(), value);
            object
        }
    };
    object.insert("id".to_string(), id);
    object.insert("ok".to_string(), Value::Bool(true));
    Value::Object(object)
}

fn error_response(id: Value, error: String) -> Value {
    json!({
        "id": id,
        "ok": false,
        "error": error
    })
}

fn value_string(value: &Value, key: &str) -> Result<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Missing string field: {key}"))
}

fn title_from_text(text: &str) -> String {
    let title = excerpt(text, 64);
    if title.is_empty() {
        "Index card".to_string()
    } else {
        title
    }
}

fn excerpt(text: &str, max_chars: usize) -> String {
    let normalized = normalize_text(text);
    if normalized.chars().count() <= max_chars {
        return normalized;
    }

    normalized.chars().take(max_chars).collect::<String>()
}

fn normalize_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_body(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn normalize_tags(value: &Value) -> Vec<String> {
    normalize_string_list(value, 32, 48)
}

fn normalize_string_list(value: &Value, max_items: usize, max_chars: usize) -> Vec<String> {
    let raw_values = match value {
        Value::Array(values) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>(),
        Value::String(value) => value.split(',').map(str::to_string).collect::<Vec<_>>(),
        _ => Vec::new(),
    };

    let mut normalized = Vec::new();
    for value in raw_values {
        let item = normalize_text(&value)
            .chars()
            .take(max_chars)
            .collect::<String>();
        if item.is_empty() || normalized.iter().any(|existing| existing == &item) {
            continue;
        }
        normalized.push(item);
        if normalized.len() >= max_items {
            break;
        }
    }
    normalized
}

fn normalize_local_username(value: &str) -> String {
    value
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
        .take(48)
        .collect::<String>()
}

fn default_local_username() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME", "USERNAME", "USER"] {
        if let Ok(value) = env::var(key) {
            let normalized = normalize_local_username(&value);
            if !normalized.is_empty() {
                return normalized;
            }
        }
    }

    "local-device".to_string()
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn decode_hex_key(value: &str) -> Result<[u8; 32]> {
    let bytes = decode_hex(value)?;
    if bytes.len() != 32 {
        return Err(anyhow!("stored DB key has invalid length"));
    }

    let mut key = [0_u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn decode_hex(value: &str) -> Result<Vec<u8>> {
    if value.len() % 2 != 0 {
        return Err(anyhow!("hex string has odd length"));
    }

    let mut bytes = Vec::with_capacity(value.len() / 2);
    for index in (0..value.len()).step_by(2) {
        let byte = u8::from_str_radix(&value[index..index + 2], 16).context("decode hex byte")?;
        bytes.push(byte);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_store_round_trips_without_plaintext_in_db_file() {
        let dir = test_dir("roundtrip");
        let store = test_store(&dir);
        let secret = "sensitive selected highlight body";
        let note = json!({
            "id": "note-1",
            "text": secret,
            "createdAt": 1
        });

        store.put("notes", "note-1", &note).unwrap();
        let loaded = store.get("notes", "note-1").unwrap().unwrap();
        assert_eq!(loaded["text"], secret);
        drop(store);

        let db_bytes = fs::read(dir.join("highlight-notes-helper.sqlite3")).unwrap();
        assert!(
            !String::from_utf8_lossy(&db_bytes).contains(secret),
            "plaintext note body leaked into SQLite file"
        );
    }

    #[test]
    fn encrypted_store_rejects_tampered_ciphertext() {
        let dir = test_dir("tamper");
        let store = test_store(&dir);
        let note = json!({
            "id": "note-1",
            "text": "tamper target",
            "createdAt": 1
        });

        store.put("notes", "note-1", &note).unwrap();
        store
            .conn
            .execute(
                "UPDATE encrypted_records SET ciphertext = ?1 WHERE table_name = 'notes' AND record_id = 'note-1'",
                params![vec![0_u8; 48]],
            )
            .unwrap();

        assert!(store.get("notes", "note-1").is_err());
    }

    #[test]
    fn encrypted_store_uses_unique_nonces() {
        let dir = test_dir("nonces");
        let store = test_store(&dir);

        store
            .put("notes", "note-1", &json!({ "id": "note-1", "text": "one" }))
            .unwrap();
        store
            .put("notes", "note-2", &json!({ "id": "note-2", "text": "two" }))
            .unwrap();

        let unique_nonces: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(DISTINCT hex(nonce)) FROM encrypted_records WHERE table_name = 'notes'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(unique_nonces, 2);
    }

    #[test]
    fn card_update_sets_notebook_fields_without_plaintext_leak() {
        let dir = test_dir("card-update");
        let store = test_store(&dir);
        let secret = "organized private card body";
        store
            .put(
                "cards",
                "card-1",
                &json!({
                    "id": "card-1",
                    "title": "Old",
                    "body": "Old body",
                    "notebook": "Inbox",
                    "section": "Unsorted",
                    "tags": []
                }),
            )
            .unwrap();

        let identity = p2p::bootstrap_identity(&store).unwrap();
        let app = App {
            store,
            identity,
            relay_url: p2p::DEFAULT_RELAY_URL.to_string(),
        };
        let response = app
            .handle_card_update(&json!({
                "cardId": "card-1",
                "updates": {
                    "title": "Research quote",
                    "body": secret,
                    "notebook": "Research",
                    "section": "Quotes",
                    "tags": ["ai", "privacy", "ai"]
                }
            }))
            .unwrap();

        assert_eq!(response["card"]["title"], "Research quote");
        assert_eq!(response["card"]["notebook"], "Research");
        assert_eq!(response["card"]["section"], "Quotes");
        assert_eq!(response["card"]["tags"], json!(["ai", "privacy"]));
        drop(app);

        let db_bytes = fs::read(dir.join("highlight-notes-helper.sqlite3")).unwrap();
        assert!(
            !String::from_utf8_lossy(&db_bytes).contains(secret),
            "plaintext card body leaked into SQLite file"
        );
    }

    #[test]
    fn hex_key_round_trip() {
        let key = [7_u8; 32];
        assert_eq!(decode_hex_key(&encode_hex(&key)).unwrap(), key);
    }

    fn test_store(dir: &PathBuf) -> EncryptedStore {
        EncryptedStore::open_with_key(dir.clone(), [3_u8; 32]).unwrap()
    }

    fn test_dir(label: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "highlight-notes-helper-test-{label}-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}
