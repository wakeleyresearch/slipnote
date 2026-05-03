use anyhow::{anyhow, Context, Result};
use highlight_notes_core::{
    ActiveTarget, ActiveTargetSet, Contact, ContactTrust, DeviceIdentity, Group, IdentityRecord,
    PairingInvite, ReceiveMode, ReceivePreferenceScope, ReceivePreferences, TargetKind,
};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::EncryptedStore;

pub const TABLE_SETTINGS: &str = "settings";
pub const TABLE_CONTACTS: &str = "contacts";
pub const TABLE_GROUPS: &str = "groups";
pub const TABLE_OUTBOX: &str = "outbox";
pub const TABLE_RECEIVE_PREFERENCES: &str = "receive_preferences";

pub const RECORD_DEVICE_IDENTITY: &str = "device_identity";
pub const RECORD_ACTIVE_TARGETS: &str = "active_targets";
pub const RECORD_RECEIVE_PREFERENCES: &str = "global";

pub const DEFAULT_RELAY_URL: &str = "wss://relay.example.net/pair";
pub const DEFAULT_INVITE_TTL_SECONDS: i64 = 900;

pub fn relay_url_from_env() -> String {
    std::env::var("HIGHLIGHT_NOTES_RELAY").unwrap_or_else(|_| DEFAULT_RELAY_URL.to_string())
}

pub fn bootstrap_identity(store: &EncryptedStore) -> Result<DeviceIdentity> {
    if let Some(stored) = store.get(TABLE_SETTINGS, RECORD_DEVICE_IDENTITY)? {
        let record: IdentityRecord = serde_json::from_value(stored)
            .context("decode stored device identity record")?;
        return DeviceIdentity::from_record(&record).map_err(|error| anyhow!(error.to_string()));
    }

    let identity = DeviceIdentity::generate().map_err(|error| anyhow!(error.to_string()))?;
    let value = serde_json::to_value(identity.to_record())
        .context("serialize device identity record")?;
    store.put(TABLE_SETTINGS, RECORD_DEVICE_IDENTITY, &value)?;
    Ok(identity)
}

pub fn handle_targets_get(store: &EncryptedStore) -> Result<Value> {
    Ok(json!({ "activeTargets": load_active_targets(store)? }))
}

pub fn handle_targets_set_active(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let raw_targets = request
        .get("targets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut targets = Vec::new();
    for entry in raw_targets {
        let parsed: ActiveTarget = serde_json::from_value(entry)
            .context("each target must be {kind: contact|group, id: string}")?;
        targets.push(parsed);
    }

    let mut current = load_active_targets(store)?;
    current.targets = targets;
    current.updated_at = now_millis;
    current.dedup();
    save_active_targets(store, &current)?;

    Ok(json!({ "activeTargets": current }))
}

pub fn handle_targets_pause(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let paused = request
        .get("paused")
        .and_then(Value::as_bool)
        .ok_or_else(|| anyhow!("Missing paused boolean"))?;
    let mut current = load_active_targets(store)?;
    current.paused = paused;
    current.updated_at = now_millis;
    save_active_targets(store, &current)?;
    Ok(json!({ "activeTargets": current }))
}

pub fn load_active_targets(store: &EncryptedStore) -> Result<ActiveTargetSet> {
    match store.get(TABLE_SETTINGS, RECORD_ACTIVE_TARGETS)? {
        Some(value) => Ok(serde_json::from_value(value).unwrap_or_default()),
        None => Ok(ActiveTargetSet::default()),
    }
}

fn save_active_targets(store: &EncryptedStore, set: &ActiveTargetSet) -> Result<()> {
    let value = serde_json::to_value(set).context("serialize active targets")?;
    store.put(TABLE_SETTINGS, RECORD_ACTIVE_TARGETS, &value)
}

pub fn handle_contacts_list(store: &EncryptedStore) -> Result<Value> {
    let contacts = store.list(TABLE_CONTACTS)?;
    Ok(json!({ "contacts": contacts }))
}

pub fn handle_contacts_upsert(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let contact_value = request
        .get("contact")
        .cloned()
        .ok_or_else(|| anyhow!("Missing contact payload"))?;
    let mut contact: Contact = serde_json::from_value(coerce_contact_input(contact_value)?)
        .context("contact payload missing required fields")?;
    if contact.id.trim().is_empty() {
        contact.id = Uuid::new_v4().to_string();
        contact.created_at = now_millis;
    }
    contact.updated_at = now_millis;
    let value = serde_json::to_value(&contact).context("serialize contact record")?;
    store.put(TABLE_CONTACTS, &contact.id, &value)?;
    Ok(json!({ "contact": contact }))
}

pub fn handle_contacts_verify(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let id = request
        .get("contactId")
        .or_else(|| request.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing contactId"))?;
    let mut value = store
        .get(TABLE_CONTACTS, id)?
        .ok_or_else(|| anyhow!("Contact not found: {id}"))?;
    let mut contact: Contact =
        serde_json::from_value(value.take()).context("contact record was malformed")?;
    contact.trust = ContactTrust::Verified;
    contact.updated_at = now_millis;
    let serialized = serde_json::to_value(&contact)?;
    store.put(TABLE_CONTACTS, id, &serialized)?;
    Ok(json!({ "contact": contact }))
}

pub fn handle_contacts_delete(store: &EncryptedStore, request: &Value) -> Result<Value> {
    let id = request
        .get("contactId")
        .or_else(|| request.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing contactId"))?;
    let removed = store.delete(TABLE_CONTACTS, id)?;
    Ok(json!({ "deleted": removed }))
}

pub fn handle_groups_list(store: &EncryptedStore) -> Result<Value> {
    let groups = store.list(TABLE_GROUPS)?;
    Ok(json!({ "groups": groups }))
}

pub fn handle_groups_upsert(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let group_value = request
        .get("group")
        .cloned()
        .ok_or_else(|| anyhow!("Missing group payload"))?;
    let mut group: Group =
        serde_json::from_value(coerce_group_input(group_value)?).context("group payload invalid")?;
    if group.id.trim().is_empty() {
        group.id = Uuid::new_v4().to_string();
        group.created_at = now_millis;
    }
    if group.name.trim().is_empty() {
        return Err(anyhow!("Group name is empty"));
    }
    group.updated_at = now_millis;
    let value = serde_json::to_value(&group).context("serialize group record")?;
    store.put(TABLE_GROUPS, &group.id, &value)?;
    Ok(json!({ "group": group }))
}

pub fn handle_groups_delete(store: &EncryptedStore, request: &Value) -> Result<Value> {
    let id = request
        .get("groupId")
        .or_else(|| request.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing groupId"))?;
    let removed = store.delete(TABLE_GROUPS, id)?;
    Ok(json!({ "deleted": removed }))
}

pub fn handle_pairing_invite_create_compact(
    store: &EncryptedStore,
    identity: &DeviceIdentity,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let relay = request
        .get("relay")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(relay_url_from_env);
    let ttl_seconds = request
        .get("ttlSeconds")
        .and_then(Value::as_i64)
        .unwrap_or(DEFAULT_INVITE_TTL_SECONDS)
        .clamp(60, 86_400);
    let display_name = request
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or("");
    let invite = {
        let mut invite = PairingInvite::new(relay, identity.public_key(), ttl_seconds, now_millis)
            .with_fingerprint(identity.fingerprint().safety_words());
        if !display_name.trim().is_empty() {
            invite = invite.with_display_name(display_name);
        }
        invite
    };

    let invite_json = serde_json::to_value(&invite).context("serialize pairing invite")?;
    let compact = invite
        .encode_compact()
        .map_err(|error| anyhow!(error.to_string()))?;
    let safety_words = identity.fingerprint().safety_words();

    store.put("pairing_invites", &invite.pairing_id, &invite_json)?;

    Ok(json!({
        "invite": invite_json,
        "compact": compact,
        "fingerprint": safety_words,
    }))
}

pub fn handle_pairing_accept_invite(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let compact = request
        .get("compact")
        .and_then(Value::as_str)
        .or_else(|| request.get("invite").and_then(Value::as_str))
        .ok_or_else(|| anyhow!("Missing invite payload"))?;
    let invite =
        PairingInvite::decode_compact(compact).map_err(|error| anyhow!(error.to_string()))?;
    invite
        .validate(now_millis)
        .map_err(|error| anyhow!(error.to_string()))?;

    let public_key = invite
        .identity_public_key_bytes()
        .map_err(|error| anyhow!(error.to_string()))?;
    let fingerprint =
        highlight_notes_core::Fingerprint::from_public_key(&public_key).safety_words();
    let display_name = invite
        .display_name
        .clone()
        .unwrap_or_else(|| format!("Peer {}", &fingerprint[..5]));

    let contact = Contact {
        id: Uuid::new_v4().to_string(),
        display_name,
        identity_public_key: invite.identity_public_key.clone(),
        fingerprint: fingerprint.clone(),
        trust: ContactTrust::Unverified,
        relay: Some(invite.relay.clone()),
        created_at: now_millis,
        updated_at: now_millis,
    };

    let value = serde_json::to_value(&contact)?;
    store.put(TABLE_CONTACTS, &contact.id, &value)?;
    Ok(json!({
        "contact": contact,
        "invite": invite,
        "safetyWords": fingerprint,
        "trust": "unverified",
    }))
}

pub fn handle_receive_preferences_get(store: &EncryptedStore) -> Result<Value> {
    let preferences = load_receive_preferences(store)?;
    Ok(json!({ "preferences": preferences }))
}

pub fn handle_receive_preferences_update(
    store: &EncryptedStore,
    request: &Value,
    now_millis: i64,
) -> Result<Value> {
    let scope_value = request
        .get("scope")
        .cloned()
        .ok_or_else(|| anyhow!("Missing scope"))?;
    let scope: ReceivePreferenceScope =
        serde_json::from_value(scope_value).context("scope must be {kind:'global'|'contact'|'group', id?:...}")?;
    let mode_value = request
        .get("mode")
        .cloned()
        .ok_or_else(|| anyhow!("Missing mode"))?;
    let mode: ReceiveMode =
        serde_json::from_value(mode_value).context("mode must be one of toast,chat_log,toast_and_chat_log,mute")?;

    let mut preferences = load_receive_preferences(store)?;
    preferences.apply(&scope, mode, now_millis);
    save_receive_preferences(store, &preferences)?;
    Ok(json!({ "preferences": preferences }))
}

pub fn load_receive_preferences(store: &EncryptedStore) -> Result<ReceivePreferences> {
    match store.get(TABLE_RECEIVE_PREFERENCES, RECORD_RECEIVE_PREFERENCES)? {
        Some(value) => Ok(serde_json::from_value(value).unwrap_or_default()),
        None => Ok(ReceivePreferences::default()),
    }
}

fn save_receive_preferences(
    store: &EncryptedStore,
    preferences: &ReceivePreferences,
) -> Result<()> {
    let value = serde_json::to_value(preferences).context("serialize receive preferences")?;
    store.put(TABLE_RECEIVE_PREFERENCES, RECORD_RECEIVE_PREFERENCES, &value)
}

pub fn enqueue_outbox_for_targets(
    store: &EncryptedStore,
    sender_device_id: &str,
    note: &Value,
    now_millis: i64,
) -> Result<Vec<Value>> {
    let active = load_active_targets(store)?;
    if active.paused || active.targets.is_empty() {
        return Ok(Vec::new());
    }

    let recipients = expand_targets(store, &active.targets)?;
    if recipients.is_empty() {
        return Ok(Vec::new());
    }

    let conversation_seed = note
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let mut jobs = Vec::with_capacity(recipients.len());

    for recipient in recipients {
        let job_id = Uuid::new_v4().to_string();
        let job = json!({
            "id": job_id,
            "conversationId": format!("{}:{}", sender_device_id, recipient.contact_id),
            "senderDeviceId": sender_device_id,
            "recipientContactId": recipient.contact_id,
            "recipientPublicKey": recipient.public_key,
            "groupId": recipient.group_id,
            "noteId": note.get("id").and_then(Value::as_str).unwrap_or(&conversation_seed),
            "note": note,
            "state": "queued",
            "attempts": 0,
            "createdAt": now_millis,
            "updatedAt": now_millis,
        });
        store.put(TABLE_OUTBOX, &job_id, &job)?;
        jobs.push(job);
    }

    Ok(jobs)
}

pub fn handle_outbox_list(store: &EncryptedStore) -> Result<Value> {
    let mut jobs = store.list(TABLE_OUTBOX)?;
    jobs.sort_by_key(|value| {
        value
            .get("createdAt")
            .and_then(Value::as_i64)
            .unwrap_or_default()
    });
    Ok(json!({ "outbox": jobs }))
}

#[derive(Debug, Clone)]
struct ResolvedRecipient {
    contact_id: String,
    public_key: String,
    group_id: Option<String>,
}

fn expand_targets(
    store: &EncryptedStore,
    targets: &[ActiveTarget],
) -> Result<Vec<ResolvedRecipient>> {
    let mut recipients: Vec<ResolvedRecipient> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for target in targets {
        match target.kind {
            TargetKind::Contact => {
                if let Some(value) = store.get(TABLE_CONTACTS, &target.id)? {
                    let contact: Contact = match serde_json::from_value(value) {
                        Ok(value) => value,
                        Err(_) => continue,
                    };
                    if seen.insert(contact.id.clone()) {
                        recipients.push(ResolvedRecipient {
                            contact_id: contact.id,
                            public_key: contact.identity_public_key,
                            group_id: None,
                        });
                    }
                }
            }
            TargetKind::Group => {
                let value = match store.get(TABLE_GROUPS, &target.id)? {
                    Some(value) => value,
                    None => continue,
                };
                let group: Group = match serde_json::from_value(value) {
                    Ok(group) => group,
                    Err(_) => continue,
                };
                for contact_id in &group.contact_ids {
                    if let Some(value) = store.get(TABLE_CONTACTS, contact_id)? {
                        let contact: Contact = match serde_json::from_value(value) {
                            Ok(contact) => contact,
                            Err(_) => continue,
                        };
                        if seen.insert(contact.id.clone()) {
                            recipients.push(ResolvedRecipient {
                                contact_id: contact.id,
                                public_key: contact.identity_public_key,
                                group_id: Some(group.id.clone()),
                            });
                        }
                    }
                }
            }
        }
    }

    Ok(recipients)
}

fn coerce_contact_input(value: Value) -> Result<Value> {
    let mut object = match value {
        Value::Object(map) => map,
        _ => return Err(anyhow!("contact must be an object")),
    };
    insert_default_string(&mut object, "id", String::new());
    insert_default_string(&mut object, "displayName", String::new());
    insert_default_string(&mut object, "identityPublicKey", String::new());
    insert_default_string(&mut object, "fingerprint", String::new());
    object.entry("trust").or_insert(Value::String("unverified".into()));
    object.entry("createdAt").or_insert(json!(0));
    object.entry("updatedAt").or_insert(json!(0));

    if object
        .get("identityPublicKey")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .is_empty()
    {
        return Err(anyhow!("contact identityPublicKey is required"));
    }
    if object
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .is_empty()
    {
        object.insert("displayName".into(), Value::String("Unnamed peer".into()));
    }

    Ok(Value::Object(object))
}

fn coerce_group_input(value: Value) -> Result<Value> {
    let mut object = match value {
        Value::Object(map) => map,
        _ => return Err(anyhow!("group must be an object")),
    };
    insert_default_string(&mut object, "id", String::new());
    insert_default_string(&mut object, "name", String::new());
    object
        .entry("contactIds")
        .or_insert(Value::Array(Vec::new()));
    object.entry("createdAt").or_insert(json!(0));
    object.entry("updatedAt").or_insert(json!(0));
    Ok(Value::Object(object))
}

fn insert_default_string(object: &mut Map<String, Value>, key: &str, default_value: String) {
    if !object.contains_key(key) {
        object.insert(key.to_string(), Value::String(default_value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EncryptedStore;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("p2p-test-{label}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fresh_store() -> EncryptedStore {
        let dir = temp_dir("store");
        EncryptedStore::open_with_key(dir, [9_u8; 32]).unwrap()
    }

    #[test]
    fn bootstrap_identity_persists_across_load() {
        let store = fresh_store();
        let identity_one = bootstrap_identity(&store).unwrap();
        let identity_two = bootstrap_identity(&store).unwrap();
        assert_eq!(identity_one.public_key(), identity_two.public_key());
        assert_eq!(identity_one.device_id(), identity_two.device_id());
    }

    #[test]
    fn targets_set_active_round_trips() {
        let store = fresh_store();
        let request = json!({
            "targets": [
                { "kind": "contact", "id": "alex" },
                { "kind": "group", "id": "research" }
            ]
        });
        let response = handle_targets_set_active(&store, &request, 1).unwrap();
        let active = response.get("activeTargets").unwrap();
        assert_eq!(active.get("targets").unwrap().as_array().unwrap().len(), 2);

        let loaded = handle_targets_get(&store).unwrap();
        let targets = loaded
            .get("activeTargets")
            .and_then(|value| value.get("targets"))
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(targets.len(), 2);
    }

    #[test]
    fn pairing_invite_round_trip_creates_unverified_contact() {
        let store = fresh_store();
        let identity = bootstrap_identity(&store).unwrap();
        let invite_response =
            handle_pairing_invite_create_compact(&store, &identity, &json!({}), 1_000).unwrap();
        let compact = invite_response
            .get("compact")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();

        let other = fresh_store();
        let response =
            handle_pairing_accept_invite(&other, &json!({ "compact": compact }), 1_500).unwrap();
        let contact = response.get("contact").unwrap();
        assert_eq!(contact.get("trust").and_then(Value::as_str), Some("unverified"));
        assert_eq!(
            contact.get("identityPublicKey").and_then(Value::as_str),
            invite_response
                .get("invite")
                .and_then(|value| value.get("identityPublicKey"))
                .and_then(Value::as_str)
        );
    }

    #[test]
    fn expand_targets_dedups_across_groups_and_contacts() {
        let store = fresh_store();
        handle_contacts_upsert(
            &store,
            &json!({
                "contact": {
                    "id": "alex",
                    "displayName": "Alex",
                    "identityPublicKey": "AAAAAA",
                    "fingerprint": "00000-00000-00000-00000-00000-00000-00000-00000",
                }
            }),
            1,
        )
        .unwrap();
        handle_contacts_upsert(
            &store,
            &json!({
                "contact": {
                    "id": "bob",
                    "displayName": "Bob",
                    "identityPublicKey": "BBBBBB",
                    "fingerprint": "11111-11111-11111-11111-11111-11111-11111-11111",
                }
            }),
            2,
        )
        .unwrap();
        handle_groups_upsert(
            &store,
            &json!({
                "group": { "id": "research", "name": "Research", "contactIds": ["alex", "bob"] }
            }),
            3,
        )
        .unwrap();

        handle_targets_set_active(
            &store,
            &json!({
                "targets": [
                    { "kind": "contact", "id": "alex" },
                    { "kind": "group", "id": "research" }
                ]
            }),
            4,
        )
        .unwrap();

        let note = json!({
            "id": "note-1",
            "text": "hello world",
            "captureType": "browser"
        });
        let jobs = enqueue_outbox_for_targets(&store, "device-A", &note, 5).unwrap();
        // Alex should appear once even though she's in both the direct target and the group.
        assert_eq!(jobs.len(), 2);
        let recipient_ids: Vec<&str> = jobs
            .iter()
            .filter_map(|job| job.get("recipientContactId").and_then(Value::as_str))
            .collect();
        assert!(recipient_ids.contains(&"alex"));
        assert!(recipient_ids.contains(&"bob"));
    }

    #[test]
    fn paused_targets_skip_outbox() {
        let store = fresh_store();
        handle_contacts_upsert(
            &store,
            &json!({
                "contact": {
                    "id": "alex",
                    "displayName": "Alex",
                    "identityPublicKey": "AAAAAA",
                    "fingerprint": "00000-00000-00000-00000-00000-00000-00000-00000",
                }
            }),
            1,
        )
        .unwrap();
        handle_targets_set_active(
            &store,
            &json!({ "targets": [{ "kind": "contact", "id": "alex" }] }),
            2,
        )
        .unwrap();
        handle_targets_pause(&store, &json!({ "paused": true }), 3).unwrap();

        let jobs =
            enqueue_outbox_for_targets(&store, "device-A", &json!({ "id": "n1" }), 4).unwrap();
        assert!(jobs.is_empty());
    }

    #[test]
    fn receive_preferences_persist_and_resolve() {
        let store = fresh_store();
        handle_receive_preferences_update(
            &store,
            &json!({ "scope": { "kind": "global" }, "mode": "toast_and_chat_log" }),
            1,
        )
        .unwrap();
        handle_receive_preferences_update(
            &store,
            &json!({ "scope": { "kind": "contact", "id": "alex" }, "mode": "mute" }),
            2,
        )
        .unwrap();
        let preferences = load_receive_preferences(&store).unwrap();
        assert_eq!(preferences.global, ReceiveMode::ToastAndChatLog);
        assert_eq!(
            preferences.resolve(Some("alex"), None),
            ReceiveMode::Mute
        );
    }
}
