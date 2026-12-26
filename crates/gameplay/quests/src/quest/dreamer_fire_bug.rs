//! Crystal 201189f: reusable Fire Bug ignition and the shared entrance lifecycle.
use super::world_callbacks::{Callback, ItemOnTarget, NativeSelector, Position, Selector};

crate::quest::native_facts::objects::facts!("dreamer-fire-bug.json",
    quest: &'static str => text,
    ignite: &'static str => text,
    ignition_effect: u16 => u16,
    ignition_positions: [(u16, u16); 8] => points,
    source: Position => position,
    destination: Position => position,
    item: &'static str => text,
    citation: &'static str => text,
    ordinal: u8 => u8,
    count: u16 => u16,
    appearance: u16 => u16,
    unique: u16 => u16,
    transform: u16 => u16,
    reset_ms: u32 => u32,
);

// Crystal src/utils/utils_definitions.hpp:63,66 and actions_fire_bug.lua:18-27.
pub const IGNITION_EFFECT: u16 = FACTS.ignition_effect;
pub const IGNITION_POSITIONS: [(u16, u16); 8] = FACTS.ignition_positions;
pub const QUEST: &str = FACTS.quest;
pub const IGNITE: &str = FACTS.ignite;
pub const SOURCE: Position = FACTS.source;
pub const DESTINATION: Position = FACTS.destination;

pub(crate) fn callbacks() -> [Callback; 1] {
    let mut ignite = super::source_world_objects::uneasy_crystal();
    ignite.key = IGNITE.into();
    ignite.quest = QUEST.into();
    ignite.selector = Selector {
        target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
        native: Some(NativeSelector {
            position: SOURCE,
            ordinal: FACTS.ordinal,
            appearance: FACTS.appearance,
        }),
        position: Some(SOURCE),
        unique: Some(FACTS.unique),
        action: None,
        appearance: Some(FACTS.appearance),
    };
    ignite.storage.clear();
    ignite.effects = Default::default();
    ignite.effects.transform = Some(FACTS.transform);
    ignite.effects.reset_after_ms = Some(FACTS.reset_ms);
    ignite.item_on_target = Some(ItemOnTarget {
        source_fluid_subtype: None,
        on_step: false,
        item: FACTS.item.into(),
        alternatives: vec![],
        count: FACTS.count,
        replacement: None,
        target_replacement: None,
        reusable: true,
        selected_instance: false,
        target_remove: false,
        ingredients: Vec::new(),
    });
    ignite.sources = vec![FACTS.citation.into()];
    [ignite]
}

pub fn shared_input(callback: &Callback) -> bool {
    callback.key == IGNITE && callbacks().first() == Some(callback)
}

/// The retained-item owner admits only this exact empty-progress receipt.
pub fn shared_transition(transition: &super::QuestTransition) -> bool {
    transition.key == IGNITE
        && super::world_callbacks::primary_transition(&callbacks()[0])
            .is_ok_and(|expected| expected == *transition)
}

#[cfg(test)]
#[path = "dreamer_fire_bug_tests.rs"]
mod tests;
