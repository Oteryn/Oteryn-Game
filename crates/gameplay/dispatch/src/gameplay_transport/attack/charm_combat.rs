//! Charm consumers at the existing attack, leech and source damage seams.
use super::*;
use sha2::{Digest, Sha256};
pub(in crate::gameplay_transport) mod source_vitals;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
pub(super) use oteryn_gameplay_dispatch_attack::charm::bonuses;
pub use oteryn_gameplay_dispatch_attack::charm::{
    committed_hit_bonuses, damage_amount, effect, paralyse_creature,
};
use oteryn_gameplay_progression::charm_effects::{
    CharmCatalogueRead, CharmEffectOutcome, CharmElement, CharmHitSource, CharmHookEvent,
    CharmOutcome,
};

#[derive(Debug)]
pub(super) struct DeathCharmSnapshot {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    stamp: crate::foundation::RuntimeWorkStamp,
    loss: crate::durability::character_death::promotion::DeathCharmLoss,
}

impl ChannelAttackStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "the exact lethal source, actor/session and death occurrence are independently retained"
    )]
    pub(in crate::gameplay_transport) fn capture_death_charm(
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

    pub(in crate::gameplay_transport) fn death_charm(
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

    pub(in crate::gameplay_transport) fn clear_death_charm(
        &mut self,
        session: GameSessionId,
        death: [u8; 16],
    ) {
        self.death_charms
            .retain(|entry| entry.session != session || entry.loss.death_occurrence != death);
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn evaluate(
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

#[derive(Clone, Copy)]
pub(super) enum AutoAttackTarget {
    Primary,
    AreaSecondary,
    CleaveExtension,
}

impl AutoAttackTarget {
    pub(super) fn classify(extension: bool, has_area: bool) -> Self {
        match (extension, has_area) {
            (false, _) => Self::Primary,
            (true, true) => Self::AreaSecondary,
            (true, false) => Self::CleaveExtension,
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the exact actor, occurrence and race stay explicit"
    )]
    pub(super) fn outcomes(
        self,
        states: &ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        catalogue: &dyn CharmCatalogueRead,
        actor: ExactActorRef,
        session: GameSessionId,
        race: &str,
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        event: impl FnOnce(CharmHitSource) -> CharmHookEvent,
    ) -> Vec<CharmOutcome> {
        let source = match self {
            Self::Primary => CharmHitSource::CharacterAttack,
            Self::AreaSecondary => CharmHitSource::CharacterAutoAttackOffTarget,
            Self::CleaveExtension => return Vec::new(),
        };
        evaluate(
            states,
            runtime,
            catalogue,
            actor,
            session,
            race,
            root,
            occurrence,
            event(source),
        )
    }
}

// The pure evaluator still identifies historically unavailable systems. Only these consumers
// discharge that marker locally; all other FailedClosed outcomes stay unapplied.
/// W22b: the loot owner's Gut Charm bonus on `race`, in hundredths of a percent; 0 without one.
/// Gut has no trigger roll, so the death's occurrence only keys the evaluation.
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn gut_bonus_hundredths(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    actor: ExactActorRef,
    session: GameSessionId,
    race: &str,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
) -> u32 {
    evaluate(
        states,
        runtime,
        catalogue,
        actor,
        session,
        race,
        root,
        occurrence,
        CharmHookEvent::CreatureLoot,
    )
    .iter()
    .find_map(|outcome| match effect(outcome) {
        Some(CharmEffectOutcome::CreatureProductBonus { percent }) => Some(percent.hundredths()),
        _ => None,
    })
    .unwrap_or(0)
}

/// Feed passive Low Blow / Savage Blow into the real numerical spell owner.
/// No chance is rolled here: the qualified AoE owner retains its common roll.
#[allow(
    clippy::too_many_arguments,
    reason = "current actor, source catalogue and spell provenance stay explicit"
)]
pub(in crate::gameplay_transport) fn select_spell_critical(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    catalogue: &dyn CharmCatalogueRead,
    actor: ExactActorRef,
    command: CommandRef,
    magnitude: &mut crate::spell::magnitude_owner::PreparedMagnitudeOwner,
) -> Result<(), crate::spell::combat_batch::Error> {
    use crate::spell::combat_batch::Error;
    let offence = super::equipped_offence::attacker_offence(
        states,
        runtime,
        actor,
        command.game_session_id(),
    );
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let hash = Sha256::new()
        .chain_update(b"oteryn:spell-passive-charm:v1")
        .chain_update(actor.placement_identity())
        .chain_update(command.command_id().get().to_le_bytes())
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    let occurrence = DecisionOccurrenceId::from_bytes(bytes);
    let mut selected = Vec::new();
    for (target, race) in magnitude.charm_targets() {
        let outcomes = evaluate(
            states,
            runtime,
            catalogue,
            actor,
            command.game_session_id(),
            race,
            &root,
            occurrence,
            CharmHookEvent::AttackDamageCalculation {
                source: oteryn_gameplay_progression::charm_effects::CharmHitSource::CharacterAttack,
            },
        );
        let mut augmented = offence.clone();
        bonuses(&mut augmented, &outcomes);
        let chance = augmented
            .critical_chance
            .saturating_sub(offence.critical_chance);
        let extra = augmented
            .critical_damage
            .saturating_sub(offence.critical_damage);
        if chance != 0 || extra != 0 {
            selected
                .try_reserve(1)
                .map_err(|_| Error::AllocationFailed)?;
            selected.push((target, chance, extra));
        }
    }
    magnitude.select_charm_critical(selected)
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
pub(in crate::gameplay_transport) fn evaluate_event_category(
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

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(super) mod tests {
    use super::*;
    use crate::domain::charm::{BestiaryRaceKey, CharmKey, CharmStage};
    use crate::durability::charm_state::{CharacterCharmState, CombatCharmState};
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_gameplay_progression::charm_effects::CharmAttackerFacts;

    pub(in crate::gameplay_transport::attack) fn assigned_auto_attack_outcomes(
        target: AutoAttackTarget,
        name: &str,
    ) -> (Vec<CharmOutcome>, Vec<CharmOutcome>) {
        let (mut runtime, actor, session) = runtime_with_player(26);
        let character =
            crate::foundation::CharacterId::decode(session.as_bytes()).expect("character");
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(character, 1).expect("lease"),
            )
            .expect("bind");
        let mut states = ChannelSpellStates::default();
        let catalogue =
            crate::content::charm_source::CanonicalCharmCatalogue::embedded().expect("catalogue");
        let key = CharmKey::new(format!("oteryn:charm.{name}")).expect("charm key");
        let race = "oteryn:creature.rat";
        assert!(catalogue.charm(key.as_str()).is_some(), "{name}");
        let character =
            crate::domain::CharacterId::from_bytes(*character.as_bytes()).expect("character");
        assert!(states.install_charm_state(
            &runtime,
            actor,
            session,
            CombatCharmState::new(
                character,
                CharacterCharmState {
                    unlocks: [(key.clone(), CharmStage::FIRST)].into(),
                    assignments: [(key, BestiaryRaceKey::new(race).expect("race"))].into(),
                },
            ),
        ));
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let damage = target.outcomes(
            &states,
            &runtime,
            &catalogue,
            actor,
            session,
            race,
            &root,
            DecisionOccurrenceId::from_bytes(actor.placement_identity()),
            |source| CharmHookEvent::AttackDamageCalculation { source },
        );
        let hit = target.outcomes(
            &states,
            &runtime,
            &catalogue,
            actor,
            session,
            race,
            &root,
            DecisionOccurrenceId::from_bytes(actor.placement_identity()),
            |source| {
                CharmHookEvent::committed_hit(
                    &crate::foundation::OwnerDamageResult {
                        applied: true,
                        health_before: 2,
                        health_after: 1,
                    },
                    source,
                    CharmAttackerFacts {
                        level: FACTS.level,
                        max_health: u64::from(FACTS.max_health),
                        max_mana: u64::from(FACTS.max_mana),
                    },
                    2,
                )
            },
        );
        (damage, hit)
    }

    #[test]
    fn cleave_extension_hit_grants_no_leech() {
        let gains = ["vampiric_embrace", "voids_call"].map(|name| {
            let (_, outcomes) =
                assigned_auto_attack_outcomes(AutoAttackTarget::classify(true, false), name);
            let mut offence = EquippedOffence::from_sums(0, 0, 1600, 800);
            committed_hit_bonuses(&mut offence, &outcomes, true);
            (offence.life_leech, offence.mana_leech)
        });
        assert_eq!(gains, [(0, 0), (0, 0)], "Cleave grants neither leech skill");
    }

    #[test]
    fn charm_evaluation_error_suppresses_only_the_effects() {
        let (mut runtime, actor, session) = runtime_with_player(26);
        let character =
            crate::foundation::CharacterId::decode(session.as_bytes()).expect("character");
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(character, 1).expect("lease"),
            )
            .expect("bind");
        let mut states = ChannelSpellStates::default();
        let catalogue =
            crate::content::charm_source::CanonicalCharmCatalogue::embedded().expect("catalogue");
        let root = GameplayDecisionRoot::from_bytes([1; 32]);
        let occurrence = DecisionOccurrenceId::from_bytes([2; 16]);
        assert!(
            evaluate(
                &states,
                &runtime,
                &catalogue,
                actor,
                session,
                "oteryn:creature.rat",
                &root,
                occurrence,
                CharmHookEvent::IncomingCreatureAttack
            )
            .is_empty()
        );
        let wrong_character =
            crate::domain::CharacterId::from_bytes(*runtime_with_player(27).2.as_bytes())
                .expect("other character");
        assert!(states.install_charm_state(
            &runtime,
            actor,
            session,
            CombatCharmState::new(wrong_character, CharacterCharmState::default())
        ));
        assert!(
            evaluate(
                &states,
                &runtime,
                &catalogue,
                actor,
                session,
                "oteryn:creature.rat",
                &root,
                occurrence,
                CharmHookEvent::IncomingCreatureAttack
            )
            .is_empty()
        );
        assert!(runtime.player_control_facts(actor, session).is_ok());
    }

    #[test]
    fn charm_snapshot_is_session_scoped_and_prunes_a_logged_out_generation() {
        let (mut runtime, actor, session) = runtime_with_player(24);
        let character =
            crate::domain::CharacterId::from_bytes(*session.as_bytes()).expect("character");
        let mut states = ChannelSpellStates::default();
        assert!(states.install_charm_state(
            &runtime,
            actor,
            session,
            CombatCharmState::new(character, CharacterCharmState::default())
        ));
        let other = runtime_with_player(25).2;
        assert!(states.charm_state(&runtime, actor, other).is_none());
        runtime
            .remove_terminal_session(session, actor)
            .expect("terminal session");
        assert!(states.charm_state(&runtime, actor, session).is_none());
        let reservation = runtime
            .reserve_fresh_session(other)
            .expect("reserve replacement");
        let replacement = runtime
            .commit_fresh_session(reservation)
            .expect("replacement");
        assert!(states.install_charm_state(
            &runtime,
            replacement,
            other,
            CombatCharmState::new(character, CharacterCharmState::default())
        ));
        assert_eq!(states.charm_states.len(), 1);
        assert!(states.charm_state(&runtime, replacement, session).is_none());
    }
}
