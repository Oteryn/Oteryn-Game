//! Crystal focus text and unconditional keyword replies for the seven regional placement sets.
use crate::content::ProjectV2DialogueKeyword;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

pub(super) const DATA: &str = include_str!("../../../../../content/npcs/regional-dialogue.json");

// Crystal's pinned default messages in data/npclib/npc_system/npc_handler.lua:81–90.
pub(super) const GREET: &str = "Greetings, |PLAYERNAME|.";
pub(super) const FAREWELL: &str = "Good bye, |PLAYERNAME|.";
pub(super) const WALKAWAY: &str = "Good bye.";

#[derive(Deserialize)]
struct Catalogue {
    contacts: BTreeMap<String, Contact>,
}

#[derive(Deserialize)]
pub(super) struct Contact {
    pub greet: Option<String>,
    pub farewell: Option<String>,
    pub walkaway: Option<String>,
    #[serde(default)]
    pub greet_aliases: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<ProjectV2DialogueKeyword>,
}

fn parse(text: &str) -> Option<Catalogue> {
    serde_json::from_str(text).ok()
}

fn catalogue() -> Option<&'static Catalogue> {
    static REGIONAL: OnceLock<Option<Catalogue>> = OnceLock::new();
    REGIONAL.get_or_init(|| parse(DATA)).as_ref()
}

pub(super) fn check() -> Result<(), &'static str> {
    catalogue()
        .map(|_| ())
        .ok_or("regional-dialogue.json is invalid")
}

pub(super) fn get(npc: &str) -> Option<&'static Contact> {
    catalogue()?.contacts.get(npc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(parse("{").is_none());
        assert!(parse("{}").is_none());
    }
}
