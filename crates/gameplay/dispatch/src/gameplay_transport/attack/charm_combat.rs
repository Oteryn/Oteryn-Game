//! Charm consumers at the existing attack, leech and source damage seams.
use super::*;
#[cfg(test)]
use sha2::Digest;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::source_vitals;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::charm_combat::{select_spell_critical};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::charm_combat::bonuses;

#[cfg(test)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_progression::charm_effects::CharmResult;
#[cfg(test)]
use oteryn_gameplay_progression::charm_effects::{
    CharmCatalogueRead, CharmEffectOutcome, CharmHookEvent, CharmOutcome,
};

#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::evaluate;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::effect;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::evaluate_event_category;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::charm_combat::committed_hit_bonuses;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::charm_combat::gut_bonus_hundredths;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::charm_combat::{AutoAttackTarget};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::charm_combat::{
    damage_amount, paralyse_creature,
};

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
