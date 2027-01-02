//! Authored Top of the City pursuit and Jimmy's sealed doorway.

use super::world_callbacks::Position;

crate::quest::native_facts::objects::facts!("top-of-the-city.json",
    stage: &'static str => text,
    pursuit: &'static str => text,
    assassins: &'static str => text,
    quest: &'static str => text,
    pursuit_complete: i64 => i64,
    jimmy_door_action: u16 => u16,
    door: Position => position,
);

pub const STAGE: &str = FACTS.stage;
pub const PURSUIT: &str = FACTS.pursuit;
pub const ASSASSINS: &str = FACTS.assassins;
pub const PURSUIT_COMPLETE: i64 = FACTS.pursuit_complete;
pub const JIMMY_DOOR_ACTION: u16 = FACTS.jimmy_door_action;
pub const JIMMY_DOOR: Position = FACTS.door;

const QUEST: &str = FACTS.quest;
// Generated with the deployed authored binding from main before the pursuit.
const PUBLISHED_DEFINITION: [u8; 32] = [
    0x02, 0xb2, 0x92, 0x00, 0x8d, 0xae, 0xa0, 0x05, 0xcd, 0xe5, 0xb3, 0xc6, 0xe9, 0xe7, 0x6d, 0x7e,
    0xf1, 0x96, 0x3b, 0x1b, 0x0b, 0x5d, 0xee, 0x69, 0x33, 0x98, 0x51, 0x64, 0xa5, 0xf0, 0x52, 0x46,
];

pub(super) fn retain_predecessor(catalogue: &mut super::QuestStateCatalogue) {
    if catalogue.track(PURSUIT).is_some() {
        catalogue
            .predecessors
            .entry(QUEST.into())
            .or_default()
            .push(super::NpcDefinitionPredecessor {
                hash: PUBLISHED_DEFINITION,
                defaults: Default::default(),
            });
    }
}

#[cfg(test)]
#[test]
fn top_of_the_city_published_save_has_a_registered_predecessor() -> Result<(), String> {
    let loaded = super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    assert_ne!(catalogue.definition_hash(QUEST), Some(PUBLISHED_DEFINITION));
    assert!(super::npc_rules::legacy_defaults(catalogue, QUEST, &PUBLISHED_DEFINITION).is_some());
    assert_eq!(catalogue.track(PURSUIT).ok_or("pursuit track")?.initial, 0);
    let mut unrelated = PUBLISHED_DEFINITION;
    unrelated[0] ^= 1;
    assert!(super::npc_rules::legacy_defaults(catalogue, QUEST, &unrelated).is_none());
    Ok(())
}
