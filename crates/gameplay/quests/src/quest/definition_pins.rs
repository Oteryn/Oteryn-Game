//! Fixed definition hashes that a saved Character may still hold, in
//! `content/quests/definition-pins/r4_<name>.json`. Each row kind is applied by its own loader
//! step, in the order of the files and their rows; no row enters a definition hash.
use super::valid_quest_key;
use crate::r4_entries::{R4_DEFINITION_PINS, parse_rows};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Row {
    /// The published NPC rules differed only in completion metadata.
    NpcRules { quest: String, hash: String },
    /// A definition from before later reward content, accepted with no absent-track default.
    RewardExtension { quest: String, hash: String },
    /// A definition from before the full-outfit reward branches.
    FullOutfitReward { quest: String, hash: String },
    /// A definition from before the source reward changes.
    SourceReward { quest: String, hash: String },
    /// A published definition and the values of the tracks that it did not have.
    PublishedReward {
        quest: String,
        hash: String,
        #[serde(default)]
        defaults: BTreeMap<String, i64>,
    },
    /// A track that the Outfit source actions added after the earlier reward definitions.
    OutfitSourceActionTrack { track: String },
}

/// A Quest and one definition hash it was published with.
pub(super) type Pin = (String, [u8; 32]);

pub(super) struct PublishedPin {
    pub(super) quest: String,
    pub(super) hash: [u8; 32],
    pub(super) defaults: BTreeMap<String, i64>,
}

#[derive(Default)]
pub(super) struct Pins {
    pub(super) npc_rules: Vec<Pin>,
    pub(super) reward_extensions: Vec<Pin>,
    pub(super) full_outfit_rewards: Vec<Pin>,
    pub(super) source_rewards: Vec<Pin>,
    pub(super) published_rewards: Vec<PublishedPin>,
    pub(super) outfit_source_action_tracks: Vec<String>,
}

fn pin(quest: String, hash: &str) -> Result<Pin, String> {
    if !valid_quest_key(&quest) {
        return Err(format!("invalid pinned Quest {quest}"));
    }
    let invalid = || format!("invalid definition hash of {quest}");
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(invalid());
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[2 * index..2 * index + 2], 16).map_err(|_| invalid())?;
    }
    Ok((quest, bytes))
}

/// Append the pins of one kind, refusing a pin that the kind already has.
fn add(
    list: &mut Vec<Pin>,
    seen: &mut BTreeSet<(&'static str, String, [u8; 32])>,
    kind: &'static str,
    (quest, hash): (String, String),
) -> Result<(), String> {
    let (quest, hash) = pin(quest, &hash)?;
    if !seen.insert((kind, quest.clone(), hash)) {
        return Err(format!("repeated {kind} pin of {quest}"));
    }
    list.push((quest, hash));
    Ok(())
}

fn parse(documents: &[(&str, &str)]) -> Result<Pins, String> {
    let mut pins = Pins::default();
    let mut seen = BTreeSet::new();
    let mut published = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        let added = match row {
            Row::NpcRules { quest, hash } => {
                add(&mut pins.npc_rules, &mut seen, "npc_rules", (quest, hash))
            }
            Row::RewardExtension { quest, hash } => add(
                &mut pins.reward_extensions,
                &mut seen,
                "reward_extension",
                (quest, hash),
            ),
            Row::FullOutfitReward { quest, hash } => add(
                &mut pins.full_outfit_rewards,
                &mut seen,
                "full_outfit_reward",
                (quest, hash),
            ),
            Row::SourceReward { quest, hash } => add(
                &mut pins.source_rewards,
                &mut seen,
                "source_reward",
                (quest, hash),
            ),
            Row::PublishedReward {
                quest,
                hash,
                defaults,
            } => pin(quest, &hash).and_then(|(quest, hash)| {
                if !defaults.keys().all(|track| valid_quest_key(track)) {
                    return Err(format!("invalid default track of {quest}"));
                }
                if !published.insert((quest.clone(), hash)) {
                    return Err(format!("repeated published_reward pin of {quest}"));
                }
                pins.published_rewards.push(PublishedPin {
                    quest,
                    hash,
                    defaults,
                });
                Ok(())
            }),
            Row::OutfitSourceActionTrack { track } => {
                if !valid_quest_key(&track) || pins.outfit_source_action_tracks.contains(&track) {
                    Err(format!("invalid or repeated source action track {track}"))
                } else {
                    pins.outfit_source_action_tracks.push(track);
                    Ok(())
                }
            }
        };
        added.map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(pins)
}

/// The pins of one kind, with borrowed Quest keys.
pub(super) fn borrowed(pins: &[Pin]) -> impl Iterator<Item = (&str, [u8; 32])> {
    pins.iter().map(|(quest, hash)| (quest.as_str(), *hash))
}

pub(super) fn pins() -> Result<&'static Pins, String> {
    static PINS: OnceLock<Result<Pins, String>> = OnceLock::new();
    PINS.get_or_init(|| parse(R4_DEFINITION_PINS))
        .as_ref()
        .map_err(Clone::clone)
}

/// The loader refuses an invalid document before lowering starts.
pub(super) fn check() -> Result<(), String> {
    pins().map(|_| ())
}

#[cfg(test)]
#[path = "definition_pins_tests.rs"]
mod tests;
