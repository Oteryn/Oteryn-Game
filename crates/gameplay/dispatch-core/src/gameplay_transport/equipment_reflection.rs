//! Core part of `gameplay_transport::equipment_reflection`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod amount;

use super::actor_spell::ChannelSpellStates;
use super::prey::PreyActivity;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::owner_timer::SemanticTimeMicros;
use oteryn_gameplay_progression::prey::difficulty::PreyActivityKind;

impl ChannelSpellStates {
    #[allow(clippy::too_many_arguments)]
    pub fn reflect_equipment(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        now: SemanticTimeMicros,
    ) -> bool {
        self.reflect_equipment_with_sequence(
            runtime, source, target, session, element, magnitude, stream, None, now,
        )
    }

    /// A retained source occurrence keeps its replay sequence while attribution
    /// and native death enqueue use the actual execution clock on every attempt.
    #[allow(
        clippy::too_many_arguments,
        reason = "source replay identity and the current attribution clock are independent"
    )]
    pub(super) fn reflect_equipment_for_source_occurrence(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        sequence: u64,
        now: SemanticTimeMicros,
    ) -> bool {
        self.reflect_equipment_with_sequence(
            runtime,
            source,
            target,
            session,
            element,
            magnitude,
            stream,
            Some(sequence),
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one reflection calculation preserves ordinary clocks and retained source sequences"
    )]
    fn reflect_equipment_with_sequence(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        source_sequence: Option<u64>,
        now: SemanticTimeMicros,
    ) -> bool {
        if element.is_none() {
            return true;
        }
        let Some(state) = self.get(runtime, target, session) else {
            return false;
        };
        let offence = state.equipped_offence();
        if offence.reflect_flat == 0 && offence.reflect_percent == 0 {
            return true;
        }
        if self.is_dead(target) || state.vitals().health == 0 {
            return false;
        }
        let Ok(snapshot) = runtime.companion_snapshot(source) else {
            return false;
        };
        let Ok(from) = runtime.read_actor_position(source) else {
            return false;
        };
        let Ok(to) = runtime.read_actor_position(target) else {
            return false;
        };
        let (from, to) = (from.position(), to.position());
        let distance = from.x.abs_diff(to.x).max(from.y.abs_diff(to.y));
        let reflected = offence.reflected(
            magnitude,
            element == Some("physical"),
            distance,
            u64::try_from(snapshot.maximum_health).unwrap_or(0),
        );
        let reflected = self.scale_equipment_reflection(
            runtime,
            target,
            session,
            &snapshot.state.policy.definition_key,
            reflected,
            now,
        );
        if reflected == 0 {
            return true;
        }
        let Ok(lease) = runtime.bound_attacker_lease(target, session) else {
            return false;
        };
        if self.equipment_reflection_kills.len() >= runtime.actor_slot_capacity()
            || self.equipment_reflection_kills.try_reserve(1).is_err()
        {
            return false;
        }
        let result = match source_sequence {
            Some(sequence) => runtime.commit_source_damage_at_us(
                source,
                target,
                session,
                stream,
                sequence,
                reflected,
                now.get(),
            ),
            None => runtime.commit_equipment_reflection(
                source,
                target,
                session,
                stream,
                now.get(),
                reflected,
            ),
        };
        let Ok(result) = result else {
            return false;
        };
        if let Some(removed) = result.committed_health_loss() {
            runtime.record_tibiadrome_source_hit(target, source);
            self.analyser.impact_amount(
                target,
                session,
                removed.get(),
                Some(oteryn_protocol_oteryn::damage_element::DamageElement::Untyped),
            );
            self.prey_activity(
                runtime,
                target,
                session,
                PreyActivity {
                    creature: &snapshot.state.policy.definition_key,
                    kind: PreyActivityKind::DealtDamage,
                    now: now.get(),
                },
            );
        }
        if result.applied && result.health_after == 0 {
            self.equipment_reflection_kills.push((
                source,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    actor: target,
                    session,
                },
                now.get(),
            ));
        }
        true
    }
}
