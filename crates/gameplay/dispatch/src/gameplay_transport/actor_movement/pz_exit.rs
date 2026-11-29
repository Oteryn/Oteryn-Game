use crate::foundation::{
    ActorConditionTransition, ApplicationFacts, ChannelRuntimeV1, ConditionDefinition,
    ConditionSource, ConditionSourceKind, ConditionValues, ExactActorRef, GameSessionId,
    MovementPositionSnapshot,
};
use oteryn_gameplay_domain::domain::condition::ConditionGate;
use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
use std::time::Duration;

/// Crystal player.cpp:2885-2889 applies pacification after a zone change at the stair-hop duration.
pub(super) fn pacify(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    position: MovementPositionSnapshot,
    now_us: u64,
) {
    let Ok(duration_ms) = u32::try_from(Duration::from_micros(STAIRHOP_MICROS).as_millis()) else {
        return;
    };
    let Some(definition) = ConditionDefinition::new(
        "movement.pz_exit",
        1,
        ConditionValues::Gate {
            gate: ConditionGate::Pacified,
            duration_ms,
        },
    ) else {
        return;
    };
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(b"pz-exit:");
    occurrence[8..].copy_from_slice(&position.revision().to_be_bytes());
    let now = SemanticTimeMicros::from_micros(now_us);
    let transition = ActorConditionTransition::Apply {
        definition: &definition,
        source: ConditionSource {
            actor,
            session: Some(session),
            kind: ConditionSourceKind::SelfUse,
        },
        immunities: &[],
        facts: ApplicationFacts {
            now: now_us,
            base_speed: 0,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(occurrence),
        },
    };
    if let Ok(plan) = runtime.prepare_actor_condition(actor, Some(session), transition, now) {
        // The zone change has committed, even if the condition owner refuses the application.
        let _ = runtime.commit_actor_condition(&plan, now);
    }
}
