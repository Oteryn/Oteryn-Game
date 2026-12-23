//! Focus messages and literal replies from Crystal 201189f8 and Global transcripts.
//! Keys name the script in data-global/npc. Native owners still evaluate
//! conditional greetings, quest topics, shop actions and travel confirmations.

use crate::content::ProjectV2DialogueKeyword;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

pub(super) const SOURCE: &str = include_str!("source_dialogue.json");
pub(super) const TRAVEL_DECLINES: &str = include_str!("travel_declines.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Dialogue {
    pub(super) greet: Option<Vec<String>>,
    pub(super) farewell: Option<String>,
    pub(super) walkaway: Option<String>,
    pub(super) greetings: Option<Vec<String>>,
    pub(super) farewells: Option<Vec<String>>,
    pub(super) focus_greet: Option<FocusReply>,
    pub(super) focus_farewell: Option<FocusReply>,
    #[serde(default)]
    pub(super) keywords: Vec<ProjectV2DialogueKeyword>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct FocusReply {
    pub(super) triggers: Vec<String>,
    pub(super) reply: String,
    #[serde(default)]
    pub(super) female_only: bool,
}

type Rows<T> = BTreeMap<String, T>;

fn parse<T: serde::de::DeserializeOwned>(name: &str, text: &str) -> Result<Rows<T>, String> {
    serde_json::from_str(text).map_err(|error| format!("{name}: {error}"))
}

/// The embedded rows; the boot refuses an invalid document.
pub(super) fn catalogue() -> Result<&'static Rows<Dialogue>, &'static str> {
    static CATALOGUE: OnceLock<Result<Rows<Dialogue>, String>> = OnceLock::new();
    CATALOGUE
        .get_or_init(|| parse("source_dialogue.json", SOURCE))
        .as_ref()
        .map_err(String::as_str)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SourceTravelDecline {
    routes: Vec<String>,
    reply: Vec<String>,
    #[serde(default)]
    ungreet: bool,
    #[serde(default)]
    fallback: bool,
    #[serde(default)]
    reset_topic: bool,
    #[serde(rename = "source")]
    _source: String,
}

/// The embedded decline rows; the boot refuses an invalid document.
pub(super) fn declines() -> Result<&'static Rows<SourceTravelDecline>, &'static str> {
    static DECLINES: OnceLock<Result<Rows<SourceTravelDecline>, String>> = OnceLock::new();
    DECLINES
        .get_or_init(|| parse("travel_declines.json", TRAVEL_DECLINES))
        .as_ref()
        .map_err(String::as_str)
}

/// Source replies for routes without a published decline keyword.
pub(super) fn travel_decline(npc: &str, route: &str) -> Option<super::TravelDecline> {
    let source = declines().ok()?.get(npc)?;
    source
        .routes
        .iter()
        .any(|key| key == route)
        .then(|| super::TravelDecline {
            reply: source.reply.clone(),
            ungreet: source.ungreet,
            fallback: source.fallback,
            reset_topic: source.reset_topic,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_documents_are_refused_by_name() {
        for text in ["{", r#"{"npc": {"unknown": 1}}"#] {
            for (name, error) in [
                (
                    "source_dialogue.json",
                    parse::<Dialogue>("source_dialogue.json", text).err(),
                ),
                (
                    "travel_declines.json",
                    parse::<SourceTravelDecline>("travel_declines.json", text).err(),
                ),
            ] {
                assert!(error.is_some_and(|error| error.starts_with(name)), "{name}");
            }
        }
    }
}
