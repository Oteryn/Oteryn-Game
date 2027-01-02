//! Documented Spirit Shovel outcomes for an exact Ominous Mound.
use super::{Callback, Trigger};
use std::ops::RangeInclusive;

crate::quest::const_profile::profile! { "spike-mound.json";
    QUEST: &'static str = quest: text,
    TRACK: &'static str = track: text,
    TOOL: &'static str = tool: text,
    MOUND_PREFIX: &'static str = mound_prefix: text,
    LOWEST: i8 = lowest: floor,
    HIGHEST: i8 = highest: floor,
    MOUND: u16 = mound: word,
    DUG: u16 = dug: word,
    ACTIVE: i64 = active: number,
    RELEASED: i64 = released: number,
    TOOL_COUNT: u16 = tool_count: word,
    RESET_MS: u32 = reset_ms: unsigned,
    SPAWN_MS: u32 = spawn_ms: unsigned,
    LEVEL: u32 = level: unsigned,
    SITES: u16 = sites: word,
    TRANSFORMS: u16 = transforms: word,
    OUTCOMES: [&'static str; 5] = outcomes: text[5],
    UPPER: [u8; 5] = upper: byte[5],
}

const _: () = {
    let mut i = 1;
    while i < UPPER.len() {
        assert!(UPPER[i] > UPPER[i - 1]);
        i += 1;
    }
    assert!(UPPER[UPPER.len() - 1] == 100);
};

pub fn chances(callback: &Callback) -> Option<RangeInclusive<u8>> {
    let position = callback.selector.position?;
    if !(LOWEST..=HIGHEST).contains(&position.floor) {
        return None;
    }
    let suffix = callback.key.strip_prefix(MOUND_PREFIX)?;
    let (site, result) = suffix.split_once('/')?;
    if site != format!("{}-{}-{}", position.x, position.y, -position.floor)
        || callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || !callback.requires_world_admission
        || callback.selector.appearance != Some(MOUND)
        || callback.selector.ordinal.is_none()
        || callback.lever != Some([MOUND, DUG])
        || callback.reversible
    {
        return None;
    }
    let phase = callback.storage.iter().find(|s| s.track == TRACK)?;
    let tool = callback.item_on_target.as_ref()?;
    let index = OUTCOMES.iter().position(|name| *name == result)?;
    let lower = if index == 0 { 1 } else { UPPER[index - 1] + 1 };
    let chance = lower..=UPPER[index];
    let soul = result == "enraged_soul";
    if (phase.minimum, phase.maximum, phase.set, phase.preserve)
        != (ACTIVE, ACTIVE, if soul { RELEASED } else { ACTIVE }, !soul)
        || tool.item != TOOL
        || !tool.selected_instance
        || tool.count != TOOL_COUNT
        || tool.reusable == soul
        || tool.replacement.is_some()
        || tool.target_replacement.is_some()
        || tool.target_remove
        || !tool.ingredients.is_empty()
        || !tool.alternatives.is_empty()
    {
        return None;
    }
    if result == "empty" {
        return (callback.effects.encounter.is_none()
            && callback.effects.reset_after_ms == Some(RESET_MS))
        .then_some(chance);
    }
    let encounter = callback.effects.encounter.as_ref()?;
    let [monster] = encounter.monsters.as_slice() else {
        return None;
    };
    if monster.position != position
        || monster.creature != format!("oteryn:creature.{result}")
        || !encounter.players.is_empty()
        || encounter.room_min != position
        || encounter.room_max != position
        || encounter.minimum_level != LEVEL
        || encounter.phase.is_some()
        || !encounter.timing.is_some_and(|clock| {
            clock.spawn_after_ms == SPAWN_MS && clock.reset_after_ms == RESET_MS
        })
    {
        return None;
    }
    Some(chance)
}

pub(super) const DOCUMENT: &str =
    include_str!("../../../../../../content/quests/world-callbacks/spike-objectives.json");
pub(super) const MAX_PUBLISHED: usize = SITES as usize * (OUTCOMES.len() + 1) + TRANSFORMS as usize;

pub(super) fn published_count(callbacks: &[Callback]) -> Result<usize, String> {
    static ROWS: super::OnceLock<Result<super::BTreeMap<String, Callback>, String>> =
        super::OnceLock::new();
    let eligible = ROWS
        .get_or_init(|| {
            super::parse(DOCUMENT)
                .map(|rows| rows.into_iter().map(|c| (c.key.clone(), c)).collect())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(callbacks
        .iter()
        .filter(|c| eligible.get(&c.key) == Some(*c))
        .count())
}

#[cfg(test)]
#[path = "spike_mound_tests.rs"]
mod tests;
