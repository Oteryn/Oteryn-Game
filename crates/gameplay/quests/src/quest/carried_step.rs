//! Exact source carried-item STEP branches, with no invented Quest progress.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{Callback, NativeSelector, Position, Selector, Trigger};
use crate::r4_entries::present;
use serde::Deserialize;

fn quest_key<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Key, D::Error> {
    let key = leaked(deserializer)?;
    if !key.starts_with(super::const_profile::QUEST_PREFIX) || !super::valid_quest_key(key) {
        return Err(serde::de::Error::custom("invalid carried step quest"));
    }
    Ok(key)
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(deserialize_with = "leaked")]
    pub key: Key,
    #[serde(deserialize_with = "quest_key")]
    quest: Key,
    appearance: u16,
    ordinal: u8,
    pub unique: u16,
    #[serde(deserialize_with = "leaked")]
    pub item: Key,
    pub count: u16,
    pub success: Position,
    pub missing: Position,
    pub source_line: u16,
    // The Global spoiler calls for the forcefield in the boss room. Crystal startup
    // item.lua:4437-4463 identifies the corresponding bare B3 objects.
    forcefield: Position,
    #[serde(default, deserialize_with = "present")]
    native_exit: Option<NativeExit>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeExit {
    position: Position,
    raw_destination: Position,
}

// Crystal201189f movements_tomb_teleport.lua:3-44; repository source evidence
// docs/agents/evidence/OTV2-20261102-quests-5-20261102/the_ancient_tombs.json:2090-2365.
pub fn recipes() -> &'static [Recipe] {
    &mechanic_tables::get().carried_steps
}

pub fn recipe(key: &str) -> Option<&'static Recipe> {
    recipes().iter().find(|recipe| recipe.key == key)
}

pub(super) fn callbacks() -> impl Iterator<Item = Callback> {
    recipes().iter().map(|recipe| Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,
world_change: None,
        actor_kind: Default::default(), opening_only: false, requires_world_admission: false,
        state_ops: Vec::new(), world_requirements: Vec::new(),
        key: recipe.key.into(), quest: recipe.quest.into(),
        trigger: Trigger::StepIn,
        selector: Selector { target_definition: None, position_aliases: Vec::new(),
 ordinal: None,
 native: Some(NativeSelector { position: recipe.forcefield, ordinal: recipe.ordinal, appearance: recipe.appearance }), position: None, unique: Some(recipe.unique), action: None, appearance: None },
        lever: None, reversible: false, passages: Vec::new(),
        teleport: Some(recipe.missing), facing: None, effects: Default::default(),
        storage: Vec::new(), minimum_level: None, character_requirements: None, experience: None, monk_reward: None,
        offerings: Vec::new(), item_on_target: None, return_on_failure: true,
        failure_message: None, success_message: None, native_rule: None,
        sources: vec![format!("crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ancient_tombs/movements_tomb_teleport.lua:{}", recipe.source_line)],
achievements: Vec::new(),
activation: None,
item_reward: None,
remote_teleport: None,
requirements: None,
reward_bundle: false,
})
}

/// Retained compatibility counterparts at two original native teleport exits.
/// Matching includes the original native teleport; destination alone is never identity.
#[derive(Clone, Copy, Debug)]
pub struct NativeBinding {
    pub position: Position,
    pub ordinal: u8,
    pub appearance: u16,
    pub raw_destination: Position,
}

pub fn native_binding(key: &str) -> Option<NativeBinding> {
    let recipe = recipe(key)?;
    let exit = recipe.native_exit?;
    Some(NativeBinding {
        position: exit.position,
        ordinal: recipe.ordinal,
        appearance: recipe.appearance,
        raw_destination: exit.raw_destination,
    })
}
