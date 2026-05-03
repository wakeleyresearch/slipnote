use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTarget {
    pub kind: TargetKind,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Contact,
    Group,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiveMode {
    Toast,
    ChatLog,
    ToastAndChatLog,
    Mute,
}

impl Default for ReceiveMode {
    fn default() -> Self {
        Self::ChatLog
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ActiveTargetSet {
    pub targets: Vec<ActiveTarget>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub updated_at: i64,
}

impl ActiveTargetSet {
    pub fn dedup(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.targets
            .retain(|target| seen.insert((target.kind.clone(), target.id.clone())));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContactTrust {
    Unverified,
    Verified,
    Blocked,
}

impl Default for ContactTrust {
    fn default() -> Self {
        Self::Unverified
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: String,
    pub display_name: String,
    pub identity_public_key: String,
    pub fingerprint: String,
    #[serde(default)]
    pub trust: ContactTrust,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    pub contact_ids: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ReceivePreferenceScope {
    #[serde(rename = "global")]
    Global,
    #[serde(rename = "contact")]
    Contact { id: String },
    #[serde(rename = "group")]
    Group { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivePreference {
    pub scope: ReceivePreferenceScope,
    pub mode: ReceiveMode,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivePreferences {
    pub global: ReceiveMode,
    #[serde(default)]
    pub per_contact: std::collections::BTreeMap<String, ReceiveMode>,
    #[serde(default)]
    pub per_group: std::collections::BTreeMap<String, ReceiveMode>,
    #[serde(default)]
    pub updated_at: i64,
}

impl Default for ReceivePreferences {
    fn default() -> Self {
        Self {
            global: ReceiveMode::ChatLog,
            per_contact: Default::default(),
            per_group: Default::default(),
            updated_at: 0,
        }
    }
}

impl ReceivePreferences {
    pub fn resolve(&self, contact_id: Option<&str>, group_id: Option<&str>) -> ReceiveMode {
        if let Some(group_id) = group_id {
            if let Some(mode) = self.per_group.get(group_id) {
                return mode.clone();
            }
        }
        if let Some(contact_id) = contact_id {
            if let Some(mode) = self.per_contact.get(contact_id) {
                return mode.clone();
            }
        }
        self.global.clone()
    }

    pub fn apply(&mut self, scope: &ReceivePreferenceScope, mode: ReceiveMode, now_millis: i64) {
        match scope {
            ReceivePreferenceScope::Global => self.global = mode,
            ReceivePreferenceScope::Contact { id } => {
                self.per_contact.insert(id.clone(), mode);
            }
            ReceivePreferenceScope::Group { id } => {
                self.per_group.insert(id.clone(), mode);
            }
        }
        self.updated_at = now_millis;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_target_set_dedups() {
        let mut set = ActiveTargetSet {
            targets: vec![
                ActiveTarget {
                    kind: TargetKind::Contact,
                    id: "alex".into(),
                },
                ActiveTarget {
                    kind: TargetKind::Contact,
                    id: "alex".into(),
                },
                ActiveTarget {
                    kind: TargetKind::Group,
                    id: "research".into(),
                },
            ],
            paused: false,
            updated_at: 0,
        };
        set.dedup();
        assert_eq!(set.targets.len(), 2);
    }

    #[test]
    fn receive_preferences_resolution_order() {
        let mut preferences = ReceivePreferences::default();
        preferences.apply(
            &ReceivePreferenceScope::Global,
            ReceiveMode::ToastAndChatLog,
            1,
        );
        preferences.apply(
            &ReceivePreferenceScope::Contact {
                id: "alex".into(),
            },
            ReceiveMode::Mute,
            2,
        );
        preferences.apply(
            &ReceivePreferenceScope::Group {
                id: "research".into(),
            },
            ReceiveMode::Toast,
            3,
        );

        // Group beats contact beats global.
        assert_eq!(
            preferences.resolve(Some("alex"), Some("research")),
            ReceiveMode::Toast
        );
        assert_eq!(preferences.resolve(Some("alex"), None), ReceiveMode::Mute);
        assert_eq!(
            preferences.resolve(Some("bob"), None),
            ReceiveMode::ToastAndChatLog
        );
    }
}
