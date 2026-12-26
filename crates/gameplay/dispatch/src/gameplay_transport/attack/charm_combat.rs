//! Charm consumers at the existing attack, leech and source damage seams.
use super::*;
use sha2::{Digest, Sha256};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::source_vitals;

pub(in crate::gameplay_transport) const CARNAGE_KEY: &str = "oteryn:charm.carnage";
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_progression::charm_effects::CharmResult;
use oteryn_gameplay_progression::charm_effects::{
    CharmCatalogueRead, CharmEffectOutcome, CharmHitSource, CharmHookEvent, CharmOutcome,
};

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::{effect, evaluate};
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::evaluate_event_category;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::{damage_amount, paralyse_creature};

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

pub(super) fn bonuses(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    outcomes: &[CharmOutcome],
) {
    for outcome in outcomes {
        let (slot, percent, requires_existing_skill) = match effect(outcome) {
            Some(CharmEffectOutcome::CriticalHitChanceBonus { percent }) => {
                (&mut offence.critical_chance, percent, false)
            }
            Some(CharmEffectOutcome::CriticalExtraDamageBonus { percent }) => {
                (&mut offence.critical_damage, percent, false)
            }
            Some(CharmEffectOutcome::LifeLeechBonus { percent }) => {
                (&mut offence.life_leech, percent, true)
            }
            Some(CharmEffectOutcome::ManaLeechBonus { percent }) => {
                (&mut offence.mana_leech, percent, true)
            }
            _ => continue,
        };
        // CipSoft news 8421: critical chance and extra damage exist intrinsically
        // (5% / 10%) even when their additional equipment fields are zero.
        // Leech has no intrinsic amount, so its existing-skill rule is unchanged.
        if requires_existing_skill && *slot == 0 {
            continue;
        }
        *slot = slot.saturating_add(u16::try_from(percent.hundredths()).unwrap_or(u16::MAX));
    }
}

/// The committed hit's passive contributions. Melee cleaves suppress ordinary leech.
/// Callers supply any eligible D186 charm outcomes.
pub(in crate::gameplay_transport) fn committed_hit_bonuses(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    outcomes: &[CharmOutcome],
    cleave: bool,
) {
    let ordinary = (offence.life_leech, offence.mana_leech);
    // Eligibility uses the original installed skill. Zeroing it first would
    // also suppress the two D186 secondary-target charm exceptions.
    bonuses(offence, outcomes);
    if cleave {
        offence.life_leech = offence.life_leech.saturating_sub(ordinary.0);
        offence.mana_leech = offence.mana_leech.saturating_sub(ordinary.1);
    }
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
    fn charm_bonuses_augment_intrinsic_critical_but_require_existing_leech() {
        use oteryn_gameplay_progression::charm_effects::{
            CharmHook, CharmMissingSystem, CharmPercent,
        };
        let percent = CharmPercent::from_hundredths(400).expect("percent");
        let outcomes: Vec<_> = [
            CharmEffectOutcome::CriticalHitChanceBonus { percent },
            CharmEffectOutcome::CriticalExtraDamageBonus { percent },
            CharmEffectOutcome::LifeLeechBonus { percent },
            CharmEffectOutcome::ManaLeechBonus { percent },
        ]
        .into_iter()
        .map(|evaluated| CharmOutcome {
            charm_key: "fixture:charm".into(),
            stage: 1,
            hook: CharmHook::AttackHit,
            result: CharmResult::FailedClosed {
                reason: CharmMissingSystem::CriticalHit,
                evaluated,
            },
        })
        .collect();
        let mut empty = EquippedOffence::default();
        bonuses(&mut empty, &outcomes);
        assert_eq!(
            (
                empty.critical_chance,
                empty.critical_damage,
                empty.life_leech,
                empty.mana_leech
            ),
            (400, 400, 0, 0),
            "CipSoft 8421: both critical bonuses augment innate skills without Strike; no free leech"
        );
        assert_eq!(empty.player_critical(), (900, 1400));
        let mut equipped = EquippedOffence::from_sums(100, 5000, 100, 200);
        bonuses(&mut equipped, &outcomes);
        assert_eq!(
            (
                equipped.critical_chance,
                equipped.critical_damage,
                equipped.life_leech,
                equipped.mana_leech
            ),
            (500, 5400, 500, 600)
        );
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
