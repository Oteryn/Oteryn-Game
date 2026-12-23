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
}

/// A Quest and one definition hash it was published with.
pub(super) type Pin = (String, [u8; 32]);

#[derive(Default)]
pub(super) struct Pins {
    pub(super) npc_rules: Vec<Pin>,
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

fn parse(documents: &[(&str, &str)]) -> Result<Pins, String> {
    let mut pins = Pins::default();
    let mut seen = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        let named = |error: String| format!("{name}: {error}");
        let (list, (quest, hash)) = match row {
            Row::NpcRules { quest, hash } => {
                (&mut pins.npc_rules, pin(quest, &hash).map_err(named)?)
            }
        };
        if !seen.insert((quest.clone(), hash)) {
            return Err(named(format!("repeated pin of {quest}")));
        }
        list.push((quest, hash));
    }
    Ok(pins)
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
