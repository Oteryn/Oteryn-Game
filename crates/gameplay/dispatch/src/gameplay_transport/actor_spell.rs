//! Spell cast wire composition (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1`
//! §9 step 2). The typed payload codecs live in `oteryn-protocol-oteryn::actor_spell` (#1254) and
//! are re-exported here, as `world_spatial` does; this module adds the Channel owner's per-actor
//! vitals and cooldowns and the owner work item of one cast.

use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::novelty_item_owner;
#[path = "actor_spell/shield_slam.rs"]
mod shield_slam;
#[path = "actor_spell/soul_war_torment.rs"]
mod soul_war_torment;
pub(in crate::gameplay_transport) use novelty_item_owner::NoveltyEffectRequest;
pub use oteryn_protocol_oteryn::actor_spell::*;
#[path = "actor_conditions.rs"]
#[allow(
    dead_code,
    reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
)]
mod actor_conditions;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
pub use crate::monster_combat_lane::native_conditions::{
    NativeConditionAdmission, NativeConditionApplication, NativeConditionError,
};
#[cfg(test)]
pub use crate::monster_combat_lane::native_invisibility::{
    CreatureVision, InvisibleTileCombatPolicy,
};
pub use crate::monster_combat_lane::native_invisibility::{SelfInvisibleSource, SelfSpeedSource};

#[path = "actor_movement.rs"]
pub(super) mod actor_movement;
#[path = "familiar_cast.rs"]
mod familiar_cast;
#[path = "actor_spell/house_transfer.rs"]
mod house_transfer;
#[path = "movement_equipment.rs"]
mod movement_equipment;
pub(in crate::gameplay_transport) use familiar_cast::FamiliarActorEnd;
pub(in crate::gameplay_transport) use familiar_cast::FamiliarLogoutSave;
#[cfg(test)]
pub(in crate::gameplay_transport) use familiar_cast::{
    FamiliarFenceRead, PreparedFamiliarLogout, familiar_end_proven, familiar_end_read,
};
#[path = "familiar_defense.rs"]
mod familiar_defense;
#[path = "field_step_ingress.rs"]
pub(in crate::gameplay_transport) mod field_step_ingress;
#[path = "native_combat_cast.rs"]
pub(in crate::gameplay_transport) mod native_combat_cast;
#[path = "parameter_cast.rs"]
mod parameter_cast;
#[cfg(test)]
pub(super) use parameter_cast::FIND_FIEND_RETRY_BARRIER;
#[path = "player_field.rs"]
pub(in crate::gameplay_transport) mod player_field;
#[path = "spell_timer_callbacks.rs"]
mod spell_timer_callbacks;
#[path = "world_item_cast.rs"]
mod world_item_cast;
pub(in crate::gameplay_transport) use native_combat_cast::ordinary_combat::due_chain_presentations as prepare_ordinary_due_presentations;
pub(in crate::gameplay_transport) use native_combat_cast::ordinary_combat::prepare_due as prepare_ordinary_due_from_owners;
pub(in crate::gameplay_transport) use native_combat_cast::{
    NativeCastDispatch, replay_with_rune,
    rune_item_cast::{
        current_revision as current_rune_revision, source_context as rune_source_context,
    },
};
#[path = "spell_periodic.rs"]
mod spell_periodic;
#[path = "training_save.rs"]
mod training_save;
#[cfg(test)]
pub(in crate::gameplay_transport) use training_save::TRAINING_READBACK_BARRIER;
pub(in crate::gameplay_transport) use training_save::TrainingSave;
#[path = "actor_spell_commit.rs"]
mod owner_commit;
#[path = "stance_cast.rs"]
mod stance_cast;
pub use owner_commit::{
    CheckedOwnerBatch, PlayerBatchPreflight, check_committed_owner_batch, check_owner_batch,
    commit_owner_batch, install_owner_batch, stage_player_batch, stage_player_batch_with_attack,
    stage_player_batch_with_magnitude,
};

use oteryn_simulation_determinism::SemanticTimeMicros;
#[cfg(test)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
#[cfg(test)]
use sha2::Digest;

#[cfg(test)]
use crate::ability::RevisionSet;
#[cfg(test)]
use crate::ability::creature_bite::CreatureBiteVitals;
#[cfg(test)]
use crate::durability::character_death::PlayerDeathOccurrence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::cast::CharacterCastFacts;
#[cfg(test)]
use crate::spell::cast::PlayerSpellState;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::cast_condition_gate;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::SPELL_RL_01_CAST_INPUTS_PER_WORK_CYCLE;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::parameter_cast::is_find_fiend;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::grants_items;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::{
    cast_in_channel, condition_gated_cast, observe_vitals,
};

/// Whether a fresh cast must stop at the Channel owner's gates: a staff mute, a chat mute or a
/// condition gate. A cast asks before it starts, and again once it holds the guards after its
/// reads, because each of the three may begin while the guards are free.
pub(super) fn fresh_cast_stopped(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    intent: &SpellCastIntent,
    staff_mute_end: u64,
    now: SemanticTimeMicros,
) -> bool {
    super::staff::staff_mute_end_is_active(staff_mute_end)
        || owner.states.chat.muted_cast(session, now).is_some()
        || condition_gated_cast(runtime, states, owner.spells, actor, session, intent, now)
            .is_some()
}

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
#[path = "actor_spell_tests.rs"]
pub mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_source_native_vitals_tests.rs"]
mod source_native_vitals_tests;
pub use crate::monster_combat_lane::native_ticks::{NativeOwnedPlayerTickReceipt, PlayerDeath};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_owned_source_tick_tests.rs"]
mod owned_source_tick_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_source_creature_dot_owner_tests.rs"]
mod source_creature_dot_owner_tests;

pub(in crate::gameplay_transport) use drome_modifiers::DromeHealthLoss;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::drome_modifiers;

use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::hex;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{ChannelSpellStates, PendingSpellMarker, SpellCastOutcome};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{NonPlayerFieldContact, NonPlayerFieldOrigin};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_public_death_cause;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{PENDING_TRAINING, qualified_protection_zone};
