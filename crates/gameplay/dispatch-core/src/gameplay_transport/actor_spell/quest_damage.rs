//! Only a newly committed, session-bound action may start a self damage schedule.
use super::{ChannelRuntimeV1, ChannelSpellStates, ExactActorRef, GameSessionId};
use crate::foundation::{ApplicationFacts, ConditionDefinition, DamageSchedule, DamageSegment};
use oteryn_gameplay_quests::quest::npc_magic::Cue;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

impl ChannelSpellStates {
    pub fn apply_quest_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        command: u64,
        cues: &[Cue],
        now: u64,
    ) {
        let Some(damage) = cues.iter().find_map(|cue| cue.damage.as_ref()) else {
            return;
        };
        let Some(current) = self.get(runtime, actor, session) else {
            return;
        };
        if self.is_dead(actor) {
            return;
        }
        let schedule = DamageSchedule::Fixed {
            delayed: damage.delayed,
            segments: damage
                .segments
                .iter()
                .map(|s| DamageSegment {
                    count: s.count,
                    amount: s.amount,
                    interval_ms: s.interval_ms,
                })
                .collect(),
        };
        let Some(definition) =
            ConditionDefinition::new_damage_schedule(&damage.key, 1, damage.element, schedule)
        else {
            return;
        };
        let mut occurrence = *session.as_bytes();
        for (byte, id) in occurrence.iter_mut().zip(command.to_be_bytes()) {
            *byte ^= id;
        }
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let facts = ApplicationFacts {
            now,
            base_speed: u16::try_from(current.owned_base_speed()).unwrap_or(u16::MAX),
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(occurrence),
        };
        let mut next = current.clone();
        let mut conditions = current.owned_conditions().clone();
        if conditions
            .apply_forced_self_damage_schedule(&definition, &facts)
            .is_ok()
            && next
                .apply_batch_conditions(current.owned_conditions(), &conditions)
                .is_ok()
            && next.advance_batch_revision().is_ok()
            && self.commit(runtime, actor, session, next)
        {
            self.owner_wake.notify_one();
        }
    }
}
