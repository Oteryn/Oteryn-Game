//! Core part of `gameplay_transport::attack::charm_combat`, moved unchanged from `oteryn-gameplay-dispatch`.

pub fn paralysis_duration_ms() -> u32 {
    PARALYSIS.duration_ms
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParalysisContent {
    pub condition: &'static str,
    pub speed: i32,
    pub duration_ms: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PARALYSIS: std::sync::LazyLock<ParalysisContent> = std::sync::LazyLock::new(|| {
    let content: ParalysisContent = serde_json::from_str(include_str!(
        "../../../../../../content/charms/paralysis.json"
    ))
    .expect("invalid charms/paralysis content");
    assert!(content.duration_ms > 0 && content.speed < 0);
    content
});

#[test]
fn load_paralysis_content() {
    assert!(!PARALYSIS.condition.is_empty());
}

pub mod source_vitals;

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_progression::charm_effects::CharmCatalogueRead;
use oteryn_gameplay_progression::charm_effects::CharmDamageKind;
use oteryn_gameplay_progression::charm_effects::CharmEffectOutcome;
use oteryn_gameplay_progression::charm_effects::CharmElement;
use oteryn_gameplay_progression::charm_effects::CharmHookEvent;
use oteryn_gameplay_progression::charm_effects::CharmOutcome;
use oteryn_gameplay_progression::charm_effects::CharmResult;
use sha2::Digest;
use sha2::Sha256;

pub(in crate::gameplay_transport) const PARRY_KEY: &str = "oteryn:charm.parry";

#[derive(Debug)]
pub struct DeathCharmSnapshot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    stamp: crate::foundation::RuntimeWorkStamp,
    loss: crate::durability::character_death::promotion::DeathCharmLoss,
}

impl ChannelAttackStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "the exact lethal source, actor/session and death occurrence are independently retained"
    )]
    pub fn capture_death_charm(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        catalogue: &dyn CharmCatalogueRead,
        actor: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        death: [u8; 16],
        root: &GameplayDecisionRoot,
    ) {
        if self
            .death_charms
            .iter()
            .any(|entry| entry.actor == actor && entry.session == session)
            || self.death_charms.len() >= runtime.actor_slot_capacity()
        {
            return;
        }
        // The already admitted hit still lands if Parry killed its source in this
        // owner turn. The exact incarnation's retained policy remains its race proof.
        let Ok(snapshot) = runtime.companion_snapshot_including_dead(source) else {
            return;
        };
        if snapshot.state.master.is_some() || snapshot.state.policy.is_familiar {
            return;
        }
        let race = &snapshot.state.policy.definition_key;
        let outcome = evaluate(
            states,
            runtime,
            catalogue,
            actor,
            session,
            race,
            root,
            DecisionOccurrenceId::from_bytes(death),
            CharmHookEvent::CharacterDeath,
        )
        .into_iter()
        .find_map(|outcome| match effect(&outcome) {
            Some(CharmEffectOutcome::DeathLossReduction { percent }) => {
                u8::try_from(percent.hundredths() / 100)
                    .ok()
                    .map(|percent| (outcome.stage, percent))
            }
            _ => None,
        });
        let Some((stage, percent)) = outcome else {
            return;
        };
        let Ok(stamp) = runtime.issue_owner_work() else {
            return;
        };
        if self.death_charms.try_reserve(1).is_err() {
            return;
        }
        self.death_charms.push(DeathCharmSnapshot {
            actor,
            session,
            stamp,
            loss: crate::durability::character_death::promotion::DeathCharmLoss {
                death_occurrence: death,
                source_actor: source.placement_identity(),
                race_key: race.clone(),
                stage,
                percent,
            },
        });
    }

    pub fn death_charm(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        death: [u8; 16],
    ) -> Option<crate::durability::character_death::promotion::DeathCharmLoss> {
        let entry = self
            .death_charms
            .iter()
            .find(|entry| entry.session == session && entry.loss.death_occurrence == death)?;
        runtime
            .player_control_facts(entry.actor, session)
            .ok()
            .filter(|facts| facts.control_loss.is_none())?;
        runtime
            .owner_fence()
            .ok()
            .filter(|fence| fence.accepts_stamp(entry.stamp))?;
        Some(entry.loss.clone())
    }

    pub fn clear_death_charm(&mut self, session: GameSessionId, death: [u8; 16]) {
        self.death_charms
            .retain(|entry| entry.session != session || entry.loss.death_occurrence != death);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    actor: ExactActorRef,
    session: GameSessionId,
    race: &str,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    event: CharmHookEvent,
) -> Vec<CharmOutcome> {
    let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
        return Vec::new();
    };
    let Some(state) = states.charm_state(runtime, actor, session) else {
        return Vec::new();
    };
    run_charm_hook(
        catalogue,
        state,
        *lease.character_id().as_bytes(),
        race,
        root,
        occurrence,
        event,
    )
    .unwrap_or_default()
}

// The pure evaluator still identifies historically unavailable systems. Only these consumers
// discharge that marker locally; all other FailedClosed outcomes stay unapplied.
pub fn effect(outcome: &CharmOutcome) -> Option<CharmEffectOutcome> {
    match outcome.result {
        CharmResult::Applied(effect)
        | CharmResult::FailedClosed {
            evaluated: effect, ..
        } => Some(effect),
        _ => None,
    }
}

pub fn damage_amount(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    damage: CharmDamageKind,
    amount: u64,
    armor_draw: u64,
) -> Option<u32> {
    let snapshot = runtime.companion_snapshot(target).ok()?;
    let mut amount = u32::try_from(amount).unwrap_or(u32::MAX);
    if damage.reduced_by_armor {
        amount = oteryn_gameplay_combat_rules::resolution::player_armor_mitigated(
            AttackConstants::checked_in()?,
            amount,
            snapshot.state.policy.armor?,
            armor_draw,
        );
    }
    if !damage.ignores_resistances {
        let element = match damage.element {
            CharmElement::Physical => "physical",
            CharmElement::Fire => "fire",
            CharmElement::Earth => "earth",
            CharmElement::Energy => "energy",
            CharmElement::Ice => "ice",
            CharmElement::Holy => "holy",
            CharmElement::Death => "death",
        };
        amount = u32::try_from(
            oteryn_gameplay_combat_rules::resolution::creature_damage_response(
                &snapshot.state.policy,
                i64::from(amount),
                element,
            )?,
        )
        .ok()?;
    }
    Some(amount)
}

/// Cripple/Numb use the existing native actor condition owner and its immunity/CAS rules.
/// Canary 47dfd51f iobestiary.cpp:105-109,149-153; condition.cpp:2542-2553.
#[allow(
    clippy::too_many_arguments,
    reason = "native source, target, session and deterministic occurrence remain explicit"
)]
pub fn paralyse_creature(
    runtime: &mut ChannelRuntimeV1,
    source: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    duration_ms: u32,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    now: u64,
) -> bool {
    use crate::foundation::{
        ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
        ConditionSourceKind, ConditionValues, SpeedRange,
    };
    let Ok(snapshot) = runtime.companion_snapshot(target) else {
        return false;
    };
    if snapshot.health <= 0 || snapshot.state.master.is_some() || snapshot.state.policy.is_familiar
    {
        return false;
    }
    let Ok(base_speed) = u16::try_from(snapshot.state.policy.base_speed) else {
        return false;
    };
    let Some(definition) = ConditionDefinition::new(
        PARALYSIS.condition,
        1,
        ConditionValues::Speed {
            paralysis: true,
            range: SpeedRange {
                a_min: PARALYSIS.speed,
                a_max: PARALYSIS.speed,
                b_min: 0,
                b_max: 0,
            },
            duration_ms,
        },
    ) else {
        return false;
    };
    let facts = ApplicationFacts {
        now,
        base_speed,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: false,
        decision_root: root,
        occurrence,
    };
    let time = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
    let Ok(plan) = runtime.prepare_actor_condition(
        target,
        None,
        ActorConditionTransition::Apply {
            definition: &definition,
            source: ConditionSource {
                actor: source,
                session: Some(session),
                kind: ConditionSourceKind::Player,
            },
            immunities: &snapshot.state.policy.condition_immunities,
            facts,
        },
        time,
    ) else {
        return false;
    };
    matches!(runtime.commit_actor_condition(&plan, time), Ok(true))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn evaluate_incoming_category(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    root: &GameplayDecisionRoot,
    target: ExactActorRef,
    session: GameSessionId,
    race: &str,
    occurrence: DecisionOccurrenceId,
    base_damage: u32,
    category: oteryn_gameplay_progression::charm_effects::CharmCategory,
    source_alive: bool,
) -> Vec<CharmOutcome> {
    evaluate_event_category(
        states,
        runtime,
        catalogue,
        root,
        target,
        session,
        race,
        occurrence,
        CharmHookEvent::IncomingCreatureHit {
            base_damage: u64::from(base_damage),
        },
        category,
        source_alive,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_event_category(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    root: &GameplayDecisionRoot,
    target: ExactActorRef,
    session: GameSessionId,
    race: &str,
    occurrence: DecisionOccurrenceId,
    event: CharmHookEvent,
    category: oteryn_gameplay_progression::charm_effects::CharmCategory,
    source_alive: bool,
) -> Vec<CharmOutcome> {
    use oteryn_gameplay_progression::charm_effects::{
        CharmEvaluationInput, evaluate_charm_hook_category,
    };
    let Ok(lease) = runtime.bound_attacker_lease(target, session) else {
        return Vec::new();
    };
    let Some(state) = states.charm_state(runtime, target, session) else {
        return Vec::new();
    };
    // Void Inversion owns the minor slot. Another minor has no mana-drain hook;
    // do not let the evaluator's legacy mana event draw its health-hit effect.
    if matches!(event, CharmHookEvent::IncomingManaDrain { .. }) {
        let Ok(assignments) =
            oteryn_gameplay_progression::charm_effects::CharmStateRead::assignments_for_race(
                state, race,
            )
        else {
            return Vec::new();
        };
        if !assignments.iter().any(|assignment| {
            catalogue
                .charm(&assignment.charm_key)
                .is_some_and(|definition| {
                    definition.effect().hook()
                        == oteryn_gameplay_progression::charm_effects::CharmHook::IncomingManaDrain
                })
        }) {
            return Vec::new();
        }
    }
    evaluate_charm_hook_category(
        &CharmEvaluationInput {
            character: *lease.character_id().as_bytes(),
            race_key: race,
            decision_root: root,
            occurrence,
            event,
        },
        state,
        catalogue,
        Some(category),
        source_alive,
    )
    .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn prepare_incoming(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    root: &GameplayDecisionRoot,
    source: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    base_damage: u32,
    text: &str,
    identity: Option<DecisionOccurrenceId>,
) -> Option<(DecisionOccurrenceId, String, u32)> {
    let creature = runtime.companion_snapshot(source).ok()?;
    if base_damage == 0 || creature.state.master.is_some() || creature.state.policy.is_familiar {
        return None;
    }
    let race = creature.state.policy.definition_key.clone();
    let digest = Sha256::new()
        .chain_update(b"oteryn.charm.source.v1")
        .chain_update(text.as_bytes())
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    let occurrence = identity.unwrap_or_else(|| DecisionOccurrenceId::from_bytes(bytes));
    let major = evaluate_incoming_category(
        states,
        runtime,
        catalogue,
        root,
        target,
        session,
        &race,
        occurrence,
        base_damage,
        oteryn_gameplay_progression::charm_effects::CharmCategory::Major,
        true,
    );
    let amount = major
        .iter()
        .find_map(|outcome| match effect(outcome) {
            Some(CharmEffectOutcome::ReflectDamage { damage, amount }) => {
                let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                    root,
                    occurrence,
                    "charm.parry-armor",
                    0,
                )
                .ok()?;
                damage_amount(runtime, source, damage, amount, draw)
            }
            _ => None,
        })
        .unwrap_or(0);
    Some((occurrence, race, amount))
}

#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn apply_incoming_minor(
    states: &mut ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    root: &GameplayDecisionRoot,
    source: ExactActorRef,
    target: ExactActorRef,
    session: GameSessionId,
    occurrence: DecisionOccurrenceId,
    now: u64,
    outcomes: &[CharmOutcome],
) {
    for outcome in outcomes {
        match effect(outcome) {
            Some(CharmEffectOutcome::ParalyseCreature { duration_ms }) => {
                paralyse_creature(
                    runtime,
                    target,
                    session,
                    source,
                    duration_ms,
                    root,
                    occurrence,
                    now,
                );
            }
            Some(
                effect @ (CharmEffectOutcome::Haste { .. }
                | CharmEffectOutcome::CleanseOneNegativeCondition),
            ) => {
                states.apply_player_charm_condition(
                    runtime, target, session, effect, root, occurrence, now,
                );
            }
            _ => {}
        }
    }
}
