//! The state the session service (`com.nodalix.Settings`) reports for the Updates page.
//!
//! The service sends one JSON document. Every field has a default so that an older or newer
//! service never breaks the page: a missing field is empty, an unknown one is ignored.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Schedule reported by the session service. A missing owner or unavailable
/// timer must not make an existing schedule editable.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Schedule {
    pub available: bool,
    pub owned: bool,
    pub enabled: bool,
    pub active: bool,
    pub partial: bool,
    pub retrying: bool,
    pub last_result: String,
}

impl Schedule {
    pub fn selected(&self) -> bool {
        self.enabled || self.partial
    }

    pub fn editable(&self) -> bool {
        self.available && (self.owned || !self.selected())
    }

    pub fn repairable(&self) -> bool {
        self.available && self.owned && self.partial
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Source {
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub available: bool,
    pub count: Option<u32>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateState {
    pub busy: bool,
    pub checking: bool,
    pub automatic_busy: bool,
    pub automatic_error: String,
    pub automatic: BTreeMap<String, Schedule>,
    pub message: String,
    pub log: String,
    pub checked_at: String,
    pub identity: String,
    pub reboot_required: bool,
    pub reboot_mandatory: bool,
    pub reboot_reason: String,
    pub phase: String,
    pub sources: Vec<Source>,
}

impl UpdateState {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// The page can start a check or an update only when nothing else is running.
    pub fn idle(&self) -> bool {
        !self.busy && !self.checking && !self.automatic_busy
    }

    /// Sources that exist on this system.
    pub fn available_sources(&self) -> impl Iterator<Item = &Source> {
        self.sources.iter().filter(|s| s.available)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_the_service_sends() {
        let state = UpdateState::parse(
            r#"{"busy":false,"checking":false,"message":"Nodalix está actualizado","log":"","checked_at":"12:30",
                "reboot_required":false,"identity":"Nodalix 0.5.2 · stable","phase":"idle",
                "sources":[{"kind":"nodalix","title":"Nodalix","detail":"Al día","available":true},
                           {"kind":"flatpak","title":"Aplicaciones Flatpak","detail":"No instalado","available":false}],
                "automatic":{"nodalix":{"enabled":true}}}"#,
        )
        .unwrap();
        assert_eq!(state.message, "Nodalix está actualizado");
        assert_eq!(state.sources.len(), 2);
        assert_eq!(state.available_sources().count(), 1);
        assert!(state.idle());
    }

    #[test]
    fn an_empty_document_is_an_idle_empty_state() {
        let state = UpdateState::parse("{}").unwrap();
        assert!(state.idle());
        assert!(state.sources.is_empty());
    }

    #[test]
    fn busy_or_checking_is_not_idle() {
        assert!(!UpdateState::parse(r#"{"busy":true}"#).unwrap().idle());
        assert!(!UpdateState::parse(r#"{"checking":true}"#).unwrap().idle());
    }

    #[test]
    fn schedules_remain_read_only_when_owned_by_someone_else() {
        let state = UpdateState::parse(
            r#"{"automatic_busy":true,"automatic":{"system":{"enabled":true,"available":true},
                "flatpak":{"owned":true,"available":true,"partial":true},
                "firmware":{"available":true,"enabled":false}}}"#,
        )
        .unwrap();
        assert!(!state.idle());
        let system = &state.automatic["system"];
        assert!(system.selected());
        assert!(!system.editable());
        assert!(!system.repairable());
        let flatpak = &state.automatic["flatpak"];
        assert!(flatpak.selected() && flatpak.editable() && flatpak.repairable());
        assert!(state.automatic["firmware"].editable());
        assert!(!Schedule::default().editable());
        let other = Schedule {
            partial: true,
            available: true,
            ..Schedule::default()
        };
        assert!(!other.repairable());
    }

    #[test]
    fn rejects_text_that_is_not_json() {
        assert!(UpdateState::parse("not json").is_err());
        assert!(UpdateState::parse(r#"{"busy":"yes"}"#).is_err());
    }
}
