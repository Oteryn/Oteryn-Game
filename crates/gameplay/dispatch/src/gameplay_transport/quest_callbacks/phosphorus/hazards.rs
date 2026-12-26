//! Shared conditions belong to the retained Phosphorus visit.
use super::*;
use crate::foundation::condition::{ApplicationFacts, ConditionDefinition, ConditionSourceKind};
use oteryn_gameplay_domain::domain::condition::{
    ConditionValues, ConflictKey, DotElement, StatusKind,
};
use oteryn_gameplay_foundation::foundation::condition::{DamageSchedule, DamageSegment};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[derive(Debug, Default)]
pub(super) struct Hazards {
    next_curse: u64,
    level: u8,
    root_clouds: Vec<(MovementLocalPosition, u64)>,
}

impl Hazards {
    pub(super) fn new(now: u64, level: u8) -> Self {
        Self {
            next_curse: now.saturating_add(TRIAL_RULES.curse_period),
            level,
            root_clouds: Vec::new(),
        }
    }

    pub(super) fn next_due(&self) -> u64 {
        self.next_curse
    }

    pub(super) fn root_at(&self, destination: MovementLocalPosition, now: u64) -> bool {
        self.root_clouds
            .iter()
            .any(|&(at, until)| at == destination && now < until)
    }

    pub(super) fn publish_root_cloud(
        &mut self,
        map: &BundleMap,
        position: MovementLocalPosition,
        now: u64,
    ) {
        let Some(tile) = native(position) else { return };
        self.root_clouds
            .retain(|&(at, deadline)| deadline > now && at != position);
        self.root_clouds
            .push((position, now.saturating_add(TRIAL_RULES.root_window)));
        // The current Global spoiler identifies a visible rooting cloud. Use
        // the existing Plant Attack effect where its native effect is unavailable.
        map.facts
            .emit_movement_effect(tile, TRIAL_RULES.root_cloud_effect);
        for seconds in TRIAL_RULES.cloud_pulses_s {
            map.facts.schedule_movement_effect(
                now.saturating_add(seconds * 1_000_000),
                tile,
                TRIAL_RULES.root_cloud_effect,
            );
        }
    }

    pub(super) fn apply_curse_if_needed(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        cells: &NativeEntryMovementCells,
        party: &[(ExactActorRef, GameSessionId)],
        now: u64,
    ) {
        if self.next_curse > now {
            return;
        }
        self.next_curse = now.saturating_add(TRIAL_RULES.curse_period);
        let mut eligible = party.iter().copied().filter(|(actor, session)| {
            runtime
                .player_control_facts(*actor, *session)
                .is_ok_and(|facts| facts.control_loss.is_none())
                && runtime
                    .read_actor_position(*actor)
                    .is_ok_and(|at| admits_arena(at.position()))
                && !states.is_dead(*actor)
        });
        if eligible.clone().any(|(actor, session)| {
            states.get(runtime, actor, session).is_some_and(|state| {
                state
                    .owned_conditions()
                    .active_at(ConflictKey::Element(DotElement::Cursed), now)
                    .is_some_and(|active| active.definition().key() == TRIAL_RULES.curse)
            })
        }) {
            return;
        }
        let Some((actor, session)) = eligible.next() else {
            return;
        };
        let damage_percent = 100 + u32::from(self.level) * 10;
        let Some(curse) = ConditionDefinition::new_damage_schedule(
            TRIAL_RULES.curse,
            1,
            DotElement::Cursed,
            DamageSchedule::Fixed {
                delayed: true,
                segments: oteryn_gameplay_encounters::bosses::summer_2026::PHOSPHORUS_CURSE_TICKS
                    .into_iter()
                    .map(|amount| DamageSegment {
                        count: 1,
                        amount: amount.saturating_mul(damage_percent) / 100,
                        interval_ms: TRIAL_RULES.curse_interval_ms,
                    })
                    .collect(),
            },
        ) else {
            return;
        };
        if crate::gameplay_transport::monster_profile_cycle::physical_spell::project_phosphorus_field(
            runtime, cells, map, actor, now,
        ) {
            apply(runtime, states, actor, session, &curse, now);
        }
    }
}

pub(super) fn clear(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) {
    let Some(state) = states.get(runtime, actor, session) else {
        return;
    };
    let expected = state.owned_conditions();
    let mut conditions = expected.clone();
    let cleared_curse = conditions.remove_definition(TRIAL_RULES.curse);
    let cleared_root = conditions.remove_definition(TRIAL_RULES.root);
    if cleared_curse || cleared_root {
        let mut next = state.clone();
        if next.apply_batch_conditions(expected, &conditions).is_ok()
            && next.advance_batch_revision().is_ok()
            && states.commit(runtime, actor, session, next)
        {
            states.owner_wake.notify_one();
        }
    }
}

pub(super) fn apply_root(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> bool {
    ConditionDefinition::new(
        TRIAL_RULES.root,
        1,
        ConditionValues::TimedStatus {
            kind: StatusKind::Rooted,
            duration_ms: TRIAL_RULES.root_duration,
        },
    )
    .is_some_and(|definition| apply(runtime, states, actor, session, &definition, now))
}

fn apply(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    definition: &ConditionDefinition,
    now: u64,
) -> bool {
    if states.is_dead(actor) || !states.spell_idle(runtime, actor, session) {
        return false;
    }
    let protected = runtime.current_player_reentry_protection(actor, session, now);
    let Some(state) = states.get(runtime, actor, session) else {
        return false;
    };
    let (Ok(protected), Ok(base_speed)) = (protected, u16::try_from(state.owned_base_speed()))
    else {
        return false;
    };
    let expected = state.owned_conditions();
    let mut conditions = expected.clone();
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let mut occurrence = *session.as_bytes();
    for (byte, time) in occurrence.iter_mut().zip(now.to_be_bytes()) {
        *byte ^= time;
    }
    if conditions
        .apply(
            definition,
            None,
            ConditionSourceKind::Field,
            &[],
            &ApplicationFacts {
                now,
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: protected,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes(occurrence),
            },
        )
        .is_err()
    {
        return false;
    }
    let mut next = state.clone();
    if next.apply_batch_conditions(expected, &conditions).is_err()
        || next.advance_batch_revision().is_err()
        || !states.commit(runtime, actor, session, next)
    {
        return false;
    }
    states.owner_wake.notify_one();
    true
}
