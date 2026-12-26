//! Mirror of `gameplay_transport::quest_callbacks` in `oteryn-gameplay-dispatch`.

use crate::durability::quest_world_callback::may_debit;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
pub mod admission;
pub mod amphoras;
pub mod callback_gates;
pub mod clear_area;
pub mod condition;
pub mod conditional_cells;
pub mod corpse_rewards;
pub mod creature_effects;
pub mod creature_removal;
pub mod definition_target;
pub mod encounter;
pub mod endurance;
pub mod entry_cooldowns;
pub mod fireworks;
pub mod fuses;
pub mod gathering;
pub mod goblin_elevator;
pub mod ground_stack;
pub mod harm_wards;
pub mod live_targets;
pub mod monsters;
pub mod mummy;
pub mod nearby_credit;
pub mod paid_projection;
pub mod party_transfer;
pub mod personal_trial;
pub mod phase;
pub mod phosphorus_selection;
pub mod plain_uses;
pub mod puzzle;
pub mod pythius_portal;
pub mod refusal;
pub mod reward_door;
pub mod rotten_flame;
pub mod scene;
pub mod scene_actors;
pub mod scene_items;
pub mod scheduler;
pub mod script_actors;
pub mod script_players;
pub mod scripts;
pub mod shared_gate;
pub mod shared_latch;
pub mod source_transforms;
pub mod startup_transforms;
pub mod survey;
pub mod target_range;
pub mod timed_encounter;
pub mod vitals;
pub mod wave;
pub mod worn_exchange;

#[derive(Default)]
pub struct QuestToolUse<'a> {
    pub direct: bool,
    pub explicit_target: bool,
    pub tool_definition: Option<&'a str>,
    pub selected_tool: Option<([u8; 16], Vec<u8>)>,
    /// The selected weapon's attack for a rolled weapon-destruction source.
    pub weapon_attack: Option<i32>,
    /// The row for a tool that no other row takes, put on the used object.
    pub unmatched: Option<&'a Callback>,
}

pub fn changes_carried_items(callback: &Callback) -> bool {
    may_debit(callback)
        || callback.item_reward().is_some()
        || callback
            .monk_reward
            .as_ref()
            .is_some_and(|reward| reward.item_source_id.is_some())
}

pub fn step_command(
    actor: ExactActorRef,
    session: GameSessionId,
    revision: u64,
    epoch: u64,
) -> Option<CommandRef> {
    use sha2::Digest;
    use sha2::Sha256;
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-world-step:v1")
        .chain_update(actor.placement_identity())
        .chain_update(epoch.to_be_bytes())
        .chain_update(revision.to_be_bytes())
        .finalize();
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    // The full actor, movement revision and epoch also enter the durable binding:
    // a compact-id collision refuses, rather than replaying another step's reward.
    CommandId::new(u64::from_be_bytes(id).max(1))
        .ok()
        .map(|id| CommandRef::new(session, id))
}

pub fn stage_quest_step_stairhop(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) {
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;
    // Crystal player.cpp:11698 applies pacification on teleport or a floor change.
    if let Some(state) = states.get_mut(runtime, actor, session) {
        let until = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
            now.saturating_add(STAIRHOP_MICROS),
        );
        state
            .cooldowns
            .groups
            .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
