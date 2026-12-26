//! Source-keyed shared World switch leases; no invented personal Quest progress.
pub mod native;
use super::mechanic_tables::{self, Key, leaked, leaked_option, leaked_rows};
use super::world_callbacks::{
    Callback, CallbackEffectSet, MagicEffect, Position, Selector, Storage, Trigger,
};
use crate::r4_entries::present;
use native::NativeSwitchBinding;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(deserialize_with = "leaked")]
    pub key: Key,
    #[serde(deserialize_with = "leaked")]
    pub group: Key,
    #[serde(deserialize_with = "leaked")]
    pub quest: Key,
    pub lever: [u16; 2],
    pub action: u16,
    pub lifetime_millis: i64,
    pub source_line: u16,
    #[serde(deserialize_with = "leaked_rows")]
    bindings: &'static [NativeSwitchBinding],
}
pub fn recipes() -> &'static [Recipe] {
    &mechanic_tables::get().shared_switches
}
pub fn recipe(key: &str) -> Option<&'static Recipe> {
    recipes().iter().find(|recipe| recipe.key == key)
}
fn activation_callbacks() -> impl Iterator<Item = Callback> {
    recipes().iter().map(|r| Callback {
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
        key:r.key.into(),quest:r.quest.into(),trigger:Trigger::Use,actor_kind:Default::default(),
        selector:Selector { target_definition: None, position_aliases: Vec::new(),
 ordinal: None,
 native: None,position:None,unique:None,action:Some(r.action),appearance:Some(r.lever[0])},
        lever:Some(r.lever),reversible:false,opening_only:false,requires_world_admission:false,passages:Vec::new(),teleport:None,facing:None,
        effects:Default::default(),storage:Vec::new(),state_ops: Vec::new(), world_requirements:Vec::new(),minimum_level:None, character_requirements: None,experience:None,monk_reward:None,
        offerings:Vec::new(),item_on_target:None,return_on_failure:false,failure_message:None,
        success_message:None,native_rule:None,
        sources:vec![format!("crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ancient_tombs/actions_active_teleport_switches.lua:{}",r.source_line)],
achievements: Vec::new(),
activation: None,
item_reward: None,
remote_teleport: None,
requirements: None,
reward_bundle: false,
})
}

/// One source shared-count STEP predicate, with no personal progress substitute.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    #[serde(deserialize_with = "leaked")]
    pub quest: Key,
    #[serde(deserialize_with = "leaked")]
    pub key: Key,
    pub unique: u16,
    #[serde(deserialize_with = "leaked")]
    pub counter_recipe: Key,
    pub required: u16,
    pub destination: Position,
    pub effect: u16,
    #[serde(deserialize_with = "leaked")]
    pub source_file: Key,
    pub source_line: u16,
    /// A durable, one-way personal completion flag; missing rows never satisfy it.
    #[serde(default, deserialize_with = "leaked_option")]
    pub personal_completion: Option<Key>,
    #[serde(default, deserialize_with = "present")]
    pub progress: Option<Progress>,
    #[serde(deserialize_with = "leaked_rows")]
    bindings: &'static [NativeSwitchBinding],
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    #[serde(deserialize_with = "leaked")]
    pub track: Key,
    pub minimum: i64,
    pub maximum: i64,
    pub target: i64,
}
pub fn gates() -> &'static [Gate] {
    &mechanic_tables::get().shared_gates
}
pub fn gate(key: &str) -> Option<&'static Gate> {
    gates().iter().find(|gate| gate.key == key)
}
pub(super) fn callbacks() -> impl Iterator<Item = Callback> {
    activation_callbacks().chain(gates().iter().map(|gate| {
        let mut effects=CallbackEffectSet::default();effects.magic=Some(MagicEffect {position:Some(gate.destination),effect:gate.effect});
        Callback {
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
            key:gate.key.into(),quest:gate.quest.into(),trigger:Trigger::StepIn,actor_kind:Default::default(),
            selector:Selector { target_definition: None, position_aliases: Vec::new(),
 ordinal: None,
 native: None,position:None,unique:Some(gate.unique),action:None,appearance:None},
            lever:None,reversible:false,opening_only:false,requires_world_admission:gate.progress.is_some(),passages:Vec::new(),teleport:Some(gate.destination),facing:None,effects,
            storage:gate.progress.into_iter().map(|p| Storage {
        set_if: None,
        add: None,
        read_only: false,track:p.track.into(),minimum:p.minimum,maximum:p.maximum,set:p.target,preserve:false,increment:false,at_least:true}).collect(),state_ops: Vec::new(), world_requirements:Vec::new(),minimum_level:None, character_requirements: None,experience:None,monk_reward:None,
            offerings:Vec::new(),item_on_target:None,return_on_failure:true,failure_message:None,success_message:None,native_rule:None,
            sources:vec![format!("crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ancient_tombs/{}:{}",gate.source_file,gate.source_line)],
achievements: Vec::new(),
activation: None,
item_reward: None,
remote_teleport: None,
requirements: None,
reward_bundle: false,
}
    }))
}
