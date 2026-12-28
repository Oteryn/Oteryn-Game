//! Mirror of `gameplay_transport::actor_spell` in `oteryn-gameplay-dispatch`.

use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::SpellBook;
use crate::spell::cast::PlayerSpellState;
use crate::spell::cast::{CastContext, cast};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, SpellCastOutcome, hex,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::CooldownCommit;
use oteryn_protocol_oteryn::actor_spell::{ActorVitals, SpellCastDisposition, SpellCastIntent};
use oteryn_simulation_determinism::SemanticTimeMicros;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
pub mod familiar_cast;
pub mod house_transfer;
pub mod movement_equipment;
pub mod native_combat_cast;
pub mod owner_commit;
pub mod parameter_cast;
pub mod player_field;
pub mod spell_periodic;
pub mod spell_timer_callbacks;
pub mod stance_cast;
pub mod training_save;
pub mod world_item_cast;

pub fn cast_condition_gate(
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

pub fn cargo_disguise_cast_gate(
    state: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    use oteryn_gameplay_domain::domain::condition::ConditionGate;
    use oteryn_gameplay_domain::domain::condition::ConflictKey;

    let gate = ConditionGate::Powerless;
    state
        .owned_conditions()
        .active_at(ConflictKey::Gate(gate), now.get())
        .filter(|effect| effect.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::make_believe::CARGO_CRATE_DISGUISE)
        .map(|_| gate)
}

/// `SPELL-RL-01`: cast inputs applied per actor per Channel owner work cycle. [`cast_in_channel`]
/// is that work item and takes exactly one intent; the serve loop reads no further command of the
/// actor until it returns, so later inputs stay outstanding FND-02 commands.
#[cfg(any(test, feature = "test-support"))]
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

/// Whether a fresh cast must stop at the Channel owner's gates: a staff mute, a chat mute or a
/// condition gate. A cast asks before it starts, and again once it holds the guards after its
/// reads, because each of the three may begin while the guards are free.
pub fn fresh_cast_stopped(
    owner: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    intent: &SpellCastIntent,
    staff_mute_end: u64,
    now: SemanticTimeMicros,
) -> bool {
    oteryn_gameplay_dispatch_core::gameplay_transport::staff::staff_mute_end_is_active(
        staff_mute_end,
    ) || owner.states.chat.muted_cast(session, now).is_some()
        || condition_gated_cast(runtime, states, owner.spells, actor, session, intent, now)
            .is_some()
}
