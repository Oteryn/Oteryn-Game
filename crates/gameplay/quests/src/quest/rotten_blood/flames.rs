//! Crystal201189f rottenEssences.lua30-111: fixed targets and ordinary storage burn.
use super::{QUEST, essences};
use crate::quest::mechanic_tables::{self, Key, leaked};
use crate::quest::world_callbacks::{Callback, Selector, Storage, Trigger};
use serde::Deserialize;

use crate::quest::native_facts::facts;
facts! {
    "../../../../../../content/quests/native-facts/rotten-pillars.json",
    pub PREFIX: text,
    pub PILLAR_INACTIVE: u16,
    pub PILLAR_ACTIVE: u16,
    ACTIVATION: text,
    REQUIRED: i64,
    SPENT: i64,
}

#[test]
fn loads_rotten_pillars() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/rotten-pillars.json"
    ))?;
    assert_eq!(
        parsed,
        serde_json::json!({"PREFIX":PREFIX,"PILLAR_INACTIVE":PILLAR_INACTIVE,"PILLAR_ACTIVE":PILLAR_ACTIVE,"ACTIVATION":ACTIVATION,"REQUIRED":REQUIRED,"SPENT":SPENT})
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FlameSource {
    #[serde(deserialize_with = "leaked")]
    pub key: Key,
    #[serde(deserialize_with = "leaked")]
    pub flavor: Key,
    #[serde(deserialize_with = "leaked")]
    pub storage: Key,
    pub inactive: u16,
    pub active: u16,
    /// Literal donor positions; the qualified current World frame projects them.
    pub flame: [i32; 3],
    pub pillar: [i32; 3],
}
pub fn flames() -> &'static [FlameSource] {
    &mechanic_tables::get().rotten_flames
}
pub fn by_key(key: &str) -> Option<&'static FlameSource> {
    flames().iter().find(|source| source.key == key)
}
pub fn by_inactive(id: u16) -> Option<&'static FlameSource> {
    flames().iter().find(|source| source.inactive == id)
}

pub(crate) fn callbacks() -> Vec<Callback> {
    flames().iter().map(|source| Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None, track_initials: Default::default(), character_requirements: None, required_completed_quests: Vec::new(), requires_premium: false,
        admission: None,
        world_change: None,
        actor_kind: Default::default(), opening_only: false, requires_world_admission: false,
        state_ops: Vec::new(), world_requirements: Vec::new(), facing: None,
        key:source.key.into(), quest:QUEST.into(), trigger:Trigger::Use,
        selector:Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None, native: None, position:None, unique:None, action:None, appearance:Some(source.inactive) },
        // Fixed optional source targets are resolved by the sealed current World
        // caller. They are neither a portable Item nor the clicked object's lever.
        lever:None, reversible:false, passages:Vec::new(), teleport:None,
        storage:vec![Storage {add: None, read_only: false, set_if: None,  track:source.storage.into(), minimum:REQUIRED, maximum:REQUIRED, set:SPENT, preserve:false, increment: false, at_least: false }],
        minimum_level:None, experience:None, monk_reward:None, offerings:Vec::new(), item_on_target:None,
        return_on_failure:false, failure_message:None,
        success_message:Some(ACTIVATION.replacen("{}",source.flavor,1)), native_rule:None, effects:Default::default(),
        sources:vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/monster/quests/rotten_blood_quest/rottenEssences.lua:70-111".into()],
    }).collect()
}

/// Protect a renamed authored alias as well as the four literal callback keys.
pub fn source_only_transition(transition: &crate::quest::QuestTransition) -> bool {
    transition.key.starts_with(PREFIX)
        || transition.quest == QUEST
            && transition.effects.iter().any(|effect| {
                essences().iter().any(|source| source.track == effect.track)
                    && effect.effect == crate::quest::QuestEffectKind::Set(SPENT)
            })
}
