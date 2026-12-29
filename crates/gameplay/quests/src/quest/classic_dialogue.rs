//! Literal Crystal quest replies selected by dedicated, stateful NPC adapters.
//! No source expression, keyword tree or stored Lua is evaluated here.
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    npcs: Vec<Npc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Npc {
    npc: String,
    branches: Vec<Branch>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Branch {
    key: String,
    reply: Vec<String>,
}

fn parse(text: &str) -> Result<Document, String> {
    let document: Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if document.schema != 1 || document.npcs.len() > 12 {
        return Err("classic dialogue bounds".into());
    }
    let mut npcs = BTreeSet::new();
    for npc in &document.npcs {
        if !npc.npc.starts_with("oteryn:npc.") || !npcs.insert(&npc.npc) || npc.branches.len() > 256
        {
            return Err("classic dialogue NPC".into());
        }
        let mut branches = BTreeSet::new();
        for branch in &npc.branches {
            if !branch.key.starts_with("line-")
                || !branches.insert(&branch.key)
                || branch.reply.is_empty()
                || branch.reply.len() > 16
                || branch
                    .reply
                    .iter()
                    .any(|line| line.is_empty() || line.len() > 4096 || line.contains('\0'))
            {
                return Err("classic dialogue branch".into());
            }
        }
    }
    Ok(document)
}

fn document() -> &'static Result<Document, String> {
    static CONTENT: OnceLock<Result<Document, String>> = OnceLock::new();
    CONTENT.get_or_init(|| {
        parse(include_str!(
            "../../../../../content/dialogues/classic-quest-branches.json"
        ))
    })
}

pub(super) fn check() -> Result<(), String> {
    document().as_ref().map(|_| ()).map_err(Clone::clone)
}

/// The only selectable replies are literal source branches in the generated table.
#[must_use]
pub fn reply(npc: &str, key: &str) -> Option<&'static [String]> {
    document()
        .as_ref()
        .ok()?
        .npcs
        .iter()
        .find(|entry| entry.npc == npc)?
        .branches
        .iter()
        .find(|entry| entry.key == key)
        .map(|branch| branch.reply.as_slice())
}

const ROTTIN_OVERLAY: &str = include_str!("../../../../../content/quests/rottin-wood-starts.json");

pub(super) fn rottin_wall_reset_transition() -> Result<super::QuestTransition, String> {
    let overlay = super::loader::parse_quest_state(ROTTIN_OVERLAY, "rottin-wall-reset")
        .map_err(|error| format!("{error:?}"))?;
    let mut transitions = overlay.catalogue().transitions.values();
    match (transitions.next(), transitions.next()) {
        (Some(reset), None) => Ok(reset.clone()),
        _ => Err("expected one Rottin wall reset transition".into()),
    }
}

/// Declare the reset transition and its counter before World actions widen its bounds.
pub(super) fn extend_rottin(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    extend_overlays(catalogue, &[ROTTIN_OVERLAY])
}

pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    extend_overlays(
        catalogue,
        &[
            include_str!("../../../../../content/quests/dawnport-starts.json"),
            TROLL_SABOTAGE_STARTS,
        ],
    )
    .and_then(super::hero_of_bounac::extend)
    .and_then(super::planegazer_finale::extend)
}

const TROLL_SABOTAGE_STARTS: &str =
    include_str!("../../../../../content/quests/troll-sabotage-starts.json");

/// The transitions Jerom's dialogue commits without a reward callback.
pub(super) fn troll_sabotage_starts() -> Result<Vec<super::QuestTransition>, String> {
    let lowered = super::loader::parse_quest_state(TROLL_SABOTAGE_STARTS, "troll-sabotage")
        .map_err(|e| format!("{e:?}"))?;
    Ok(lowered.catalogue().transitions.values().cloned().collect())
}

/// An existing track must match exactly when importing a source-owned overlay.
fn extend_overlays(
    catalogue: super::QuestStateCatalogue,
    sources: &[&str],
) -> Result<super::QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.clone();
    let mut transitions = catalogue.transitions.clone();
    for source in sources {
        let overlay = super::loader::parse_quest_state(source, catalogue.content_revision())
            .map_err(|e| format!("{e:?}"))?;
        for (key, track) in &overlay.catalogue().tracks {
            if tracks.get(key).is_some_and(|existing| existing != track) {
                return Err(format!("classic quest track conflict: {key}"));
            }
            tracks.insert(key.clone(), track.clone());
        }
        for (key, transition) in &overlay.catalogue().transitions {
            if transitions
                .insert(key.clone(), transition.clone())
                .is_some()
            {
                return Err(format!("classic quest transition conflict: {key}"));
            }
        }
    }
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks.into_values().collect(),
        transitions.into_values().collect(),
    )
    .map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
#[path = "classic_dialogue_tests.rs"]
mod tests;
