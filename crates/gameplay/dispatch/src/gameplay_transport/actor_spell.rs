//! Spell cast wire composition (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1`
//! §9 step 2). The typed payload codecs live in `oteryn-protocol-oteryn::actor_spell` (#1254) and
//! are re-exported here, as `world_spatial` does; this module adds the Channel owner's per-actor
//! vitals and cooldowns and the owner work item of one cast.

use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::activity_transfer;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::novelty_item_owner;
#[path = "actor_spell/shield_slam.rs"]
mod shield_slam;
#[path = "actor_spell/soul_war_torment.rs"]
mod soul_war_torment;
pub(in crate::gameplay_transport) use activity_transfer::PreparedActivitySpellStates;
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
pub(in crate::gameplay_transport) use familiar_cast::{FamiliarActorEnd, FamiliarLogoutSave};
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
pub(super) use parameter_cast::is_find_fiend;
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
pub(in crate::gameplay_transport) use world_item_cast::grants_items;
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

use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

use super::spell_cooldowns::CooldownCommit;
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::ability::{AbilityOccurrence, RevisionSet};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_death::PlayerDeathOccurrence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::spell::SpellBook;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::cast::CharacterCastFacts;
use crate::spell::cast::{CastContext, PlayerSpellState, cast};

/// `SPELL-RL-01`: cast inputs applied per actor per Channel owner work cycle. [`cast_in_channel`]
/// is that work item and takes exactly one intent; the serve loop reads no further command of the
/// actor until it returns, so later inputs stay outstanding FND-02 commands.
#[cfg(test)]
pub const SPELL_RL_01_CAST_INPUTS_PER_WORK_CYCLE: usize = 1;

/// The admitted actor's current `ACTOR_VITALS` revision and value, or `None` while it has no
/// Character cast facts.
pub fn observe_vitals(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
) -> Option<(u64, ActorVitals)> {
    let state = states.get(runtime, actor, game_session_id)?;
    Some((state.revision(), state.vitals()))
}

/// CONDITIONS-0 §3.5 at the transport: once the cast's spell is identified, a gate answers
/// `REJECTED` before every dispatcher pre-check and every SPELL-D1 `resolve_cast` check; only
/// the CHAT-0 §6 chat-mute pre-gate runs earlier. A gate in the player's spell state or in its
/// runtime condition slot refuses alike, as at attack admission. The refusal is the typed gate
/// in §3.5 precedence across both, kept server-side (§7); the caller answers `REJECTED`.
/// `None` lets the cast go on.
pub fn condition_gated_cast(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    book: &SpellBook,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    intent: &SpellCastIntent,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    let (spell, _) = book.source_indexed(intent.spell)?;
    let state = states.get(runtime, actor, game_session_id)?;
    cast_condition_gate(runtime, actor, game_session_id, state, spell, now)
}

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

pub(super) fn cast_condition_gate(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    state: &PlayerSpellState,
    spell: &crate::spell::SpellDefinition,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    let slot = runtime
        .actor_conditions(actor, Some(game_session_id))
        .ok()
        .and_then(|store| crate::spell::cast::store_condition_gate(store, spell, now).err());
    let own = crate::spell::cast::condition_gate(state, spell, now).err();
    let cargo_crate = cargo_disguise_cast_gate(state, now);
    own.into_iter().chain(slot).chain(cargo_crate).min()
}

fn cargo_disguise_cast_gate(
    state: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    use oteryn_gameplay_domain::domain::condition::{ConditionGate, ConflictKey};

    let gate = ConditionGate::Powerless;
    state
        .owned_conditions()
        .active_at(ConflictKey::Gate(gate), now.get())
        .filter(|effect| effect.definition().key() == super::quest_callbacks::CARGO_CRATE_DISGUISE)
        .map(|_| gate)
}

/// One cast of `intent` by the admitted actor, as one Channel-owner work item under the runtime
/// lock the caller holds (and `states` beside it): read the actor's state, resolve, plan, and compare-commit the next state
/// with its anchor payment (SPELL-D3). `command_id` binds the occurrence and its draws, so the
/// outcome never depends on anything the client chooses beyond its intent. An actor without
/// Character cast facts, a stale binding or an unknown spell is `REJECTED` with no effect.
#[allow(clippy::too_many_arguments)]
pub fn cast_in_channel(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    book: &SpellBook,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    command_id: u64,
    intent: &SpellCastIntent,
    now: SemanticTimeMicros,
) -> SpellCastOutcome {
    if states.is_dead(actor) {
        return SpellCastOutcome::rejected();
    }
    let Some(state) = states.get(runtime, actor, game_session_id) else {
        return SpellCastOutcome::rejected();
    };
    if cargo_disguise_cast_gate(state, now).is_some() {
        return SpellCastOutcome::rejected();
    }
    let placement = actor.placement_identity();
    let occurrence_bytes: [u8; 16] = {
        let digest = Sha256::new()
            .chain_update(b"oteryn:spell-cast-occurrence:v1")
            .chain_update(placement)
            .chain_update(game_session_id.as_bytes())
            .chain_update(command_id.to_be_bytes())
            .finalize();
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        bytes
    };
    let caster = format!("actor:{}", hex(&placement));
    let occurrence_id = format!("spell-cast:{}", hex(&occurrence_bytes));
    let pin = runtime.content_pin();
    let content = format!("content:{}", pin.activation_sequence());
    let Ok(occurrence) = RevisionSet::new(
        "ruleset:spell-v1",
        &content,
        "world:spell-v1",
        "formula:spell-p3a",
        "simulation:v1",
    )
    .and_then(|revisions| AbilityOccurrence::new(&occurrence_id, revisions)) else {
        return SpellCastOutcome::rejected();
    };
    // SIM determinism: every magnitude is drawn from the owner stream bound to this occurrence.
    let root = GameplayDecisionRoot::from_bytes(pin.server_artifact_digest());
    let decision = DecisionOccurrenceId::from_bytes(occurrence_bytes);
    let mut draw_index = 0_u64;
    let mut draw = |minimum: i64, maximum: i64| {
        let value =
            deterministic_decision_u64(&root, decision, "spell.cast.draw", draw_index).unwrap_or(0);
        draw_index = draw_index.saturating_add(1);
        crate::spell::uniform_draw(value, minimum, maximum)
    };
    let next = cast(
        book,
        state,
        intent,
        CastContext {
            caster: &caster,
            owner_scope: "channel-owner",
            occurrence,
            now,
            draw: &mut draw,
        },
    );
    match next {
        Ok(next) => {
            let vitals = (next.revision(), next.vitals());
            if states.commit_with_cooldown_origin(
                runtime,
                actor,
                game_session_id,
                next,
                Some(CooldownCommit {
                    command_id,
                    clock_us: now.get(),
                }),
            ) {
                SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: Some(vitals),
                }
            } else {
                SpellCastOutcome::rejected()
            }
        }
        Err(disposition) => SpellCastOutcome {
            refusal_detail: None,
            disposition,
            vitals: None,
        },
    }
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
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{NonPlayerFieldContact, NonPlayerFieldOrigin, native_public_death_cause};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{PENDING_TRAINING, qualified_protection_zone};
