//! Conditions consume the sole native actor-slot store.
use super::*;
#[cfg(test)]
use crate::foundation::ConditionOwnerError;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{
    ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
    RuntimeWorkStamp, ScopeRuntimeFence, StatusKind,
};
use crate::monster_combat_lane::native_conditions::*;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_charm_cleanse_tests.rs"]
mod actor_charm_cleanse_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionSourceKind, ConditionValues};
    #[test]
    fn native_self_use_creature_requires_exact_self_target() {
        let (mut runtime, player, session) = super::super::tests::runtime_with_player(0x7b);
        let creature = runtime
            .admit_test_creature(crate::foundation::MovementLocalPosition {
                x: 0,
                y: 0,
                floor: 0,
            })
            .unwrap();
        let root = GameplayDecisionRoot::from_bytes([10; 32]);
        let defs = [ConditionDefinition::new(
            "source.self.invisible",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Invisible,
                duration_ms: 1000,
            },
        )
        .unwrap()];
        let source = ConditionSource {
            actor: creature,
            session: None,
            kind: ConditionSourceKind::SelfUse,
        };
        let mut facts = ApplicationFacts {
            now: 0,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([98; 16]),
        };
        let plan = runtime
            .prepare_actor_condition(
                creature,
                None,
                ActorConditionTransition::ApplyBatch {
                    definitions: &defs,
                    source,
                    immunities: &[],
                    facts,
                },
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        runtime
            .commit_actor_condition(&plan, SemanticTimeMicros::from_micros(0))
            .unwrap();
        assert!(
            runtime
                .actor_conditions(creature, None)
                .unwrap()
                .has_status(StatusKind::Invisible, 0)
        );
        facts.target_is_player = true;
        facts.occurrence = DecisionOccurrenceId::from_bytes([99; 16]);
        assert_eq!(
            runtime.prepare_actor_condition(
                player,
                Some(session),
                ActorConditionTransition::ApplyBatch {
                    definitions: &defs,
                    source,
                    immunities: &[],
                    facts
                },
                SemanticTimeMicros::from_micros(0)
            ),
            Err(ConditionOwnerError::FactsMismatch)
        );
        assert!(
            runtime
                .actor_conditions(player, Some(session))
                .unwrap()
                .instances()
                .is_empty()
        );
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod native_composite_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionValues, ScopeOwnershipGeneration};
    use crate::player_lethal::PlayerLethalVitals;
    fn ready(
        tag: u8,
    ) -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        ExactActorRef,
        GameSessionId,
        ExactActorRef,
        ScopeRuntimeFence,
        RuntimeWorkStamp,
    ) {
        let (mut r, a, g) = super::super::tests::runtime_with_player(tag);
        r.initialize_first_entry_position(a).unwrap();
        let origin = r.read_actor_position(a).unwrap().position();
        let caster = r
            .admit_source_pinned_lab_creature(
                crate::foundation::MovementLocalPosition {
                    x: origin.x + 1,
                    y: origin.y,
                    floor: origin.floor,
                },
                "test:creature",
                20,
            )
            .unwrap();
        assert_eq!(
            r.read_actor_position(a).unwrap().context(),
            r.pinned_movement_context()
        );
        assert_eq!(
            r.read_actor_position(caster).unwrap().context(),
            r.pinned_movement_context()
        );
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &r,
                a,
                g,
                super::super::tests::FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        let b = r.binding();
        let (fence, stamp) =
            crate::foundation::crystal_timer_fixture(b.runtime_scope(), b.scope_generation())
                .unwrap();
        (r, states, a, g, caster, fence, stamp)
    }
    fn facts(root: &GameplayDecisionRoot) -> ApplicationFacts<'_> {
        ApplicationFacts {
            now: 0,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: root,
            occurrence: DecisionOccurrenceId::from_bytes([102; 16]),
        }
    }
    fn definitions() -> [ConditionDefinition; 1] {
        [ConditionDefinition::new(
            "native.source.invisible",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Invisible,
                duration_ms: 1000,
            },
        )
        .unwrap()]
    }
    #[test]
    fn current_source_conditions_share_atomic_damage_and_replay_then_refuse_retirement() {
        let (mut runtime, mut states, player, session, source, _, _) = ready(0x7e);
        let stamp = runtime.issue_owner_work().unwrap();
        let root = GameplayDecisionRoot::from_bytes([13; 32]);
        let definitions = definitions();
        let health = states
            .get(&runtime, player, session)
            .unwrap()
            .vitals()
            .health;
        assert!(states.apply_attack_conditions_current(
            &mut runtime,
            player,
            session,
            "current:secondary",
            source,
            &definitions,
            &facts(&root),
            &[],
            stamp,
        ));
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .vitals()
                .health,
            health
        );
        assert!(states.source_damage.is_empty());
        assert!(states.remove_attack_invisibility_current(
            &mut runtime,
            player,
            session,
            source,
            0,
            stamp,
        ));
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(false)
        );
        let receipt = states
            .apply_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                "current:composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, health - 3);
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(true)
        );
        let before = states.get(&runtime, player, session).cloned();
        assert_eq!(
            states.apply_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                "current:composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            ),
            Some(receipt)
        );
        assert!(
            states
                .apply_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    4,
                    "current:composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, player, session).cloned(), before);
        let memos = states.source_secondary_memos.len();
        runtime.retire_owner_cycle();
        assert!(
            states
                .apply_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    "current:retired",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert!(!states.apply_attack_conditions_current(
            &mut runtime,
            player,
            session,
            "current:retired",
            source,
            &definitions,
            &facts(&root),
            &[],
            stamp,
        ));
        assert!(!states.remove_attack_invisibility_current(
            &mut runtime,
            player,
            session,
            source,
            0,
            stamp,
        ));
        assert_eq!(states.source_secondary_memos.len(), memos);
        assert!(states.deaths.is_empty());
    }

    #[test]
    fn composite_failed_native_mint_keeps_hp_and_slot_then_native_lethal_clears_it() {
        let (mut r, _initial_states, a, g, c, fence, stamp) = ready(0x7c);
        // Keep the actual native source/composite owner and stamp; make its
        // independently initialized player a monk to qualify lethal reset here.
        let mut s = ChannelSpellStates::default();
        s.initialize(
            &r,
            a,
            g,
            crate::spell::cast::CharacterCastFacts {
                vocation: crate::spell::Vocation::Monk,
                ..super::super::tests::FACTS
            },
            (3, 4_000_000),
            SemanticTimeMicros::from_micros(0),
        )
        .unwrap();
        assert_eq!(
            s.monk_save_values(&r, a, g, SemanticTimeMicros::from_micros(0)),
            Some((3, 4_000_000))
        );
        let root = GameplayDecisionRoot::from_bytes([11; 32]);
        let defs = definitions();
        let before = r.actor_conditions(a, Some(g)).unwrap().clone();
        let hp = s.get(&r, a, g).cloned();
        let mint = s.mint_death;
        s.mint_death = || None;
        assert_eq!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp
            ),
            None
        );
        assert_eq!(r.actor_conditions(a, Some(g)).unwrap(), &before);
        assert_eq!(s.get(&r, a, g).cloned(), hp);
        assert!(s.source_secondary_memos.is_empty());
        s.mint_death = mint;
        let receipt = s
            .apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, 0);
        assert!(receipt.death.is_some());
        assert_eq!(s.deaths.len(), 1);
        let dead = s.get(&r, a, g).unwrap().vitals();
        assert_eq!((dead.health, dead.harmony, dead.serene), (0, 0, false));
        assert_eq!(
            s.monk_save_values(&r, a, g, SemanticTimeMicros::from_micros(0)),
            Some((0, 0))
        );
        assert!(
            r.actor_conditions(a, Some(g))
                .unwrap()
                .instances()
                .is_empty()
        );
        assert_eq!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp
            ),
            Some(receipt)
        );
        assert_eq!(s.deaths.len(), 1);
    }
    #[test]
    fn zero_resolved_mana_drain_keeps_native_receipt_after_resources_change()
    -> Result<(), &'static str> {
        for (tag, empty_mana) in [(0x7e, true), (0x7f, false)] {
            let (mut runtime, _, actor, session, _, _, _) = ready(tag);
            let now = SemanticTimeMicros::from_micros(0);
            let owner_now =
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
            let mut states = ChannelSpellStates::default();
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: 500,
                        ..super::super::tests::FACTS
                    },
                    (0, 0),
                    now,
                )
                .unwrap();
            let state = states.get_mut(&runtime, actor, session).unwrap();
            state
                .apply_owner_promotion_transition(true, true, Some(100_000))
                .unwrap();
            let mut effects =
                oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
            effects
                .sockets
                .gem_values_milli
                .insert(("Mana Drain Resistance".into(), "".into()), 1_010);
            state.install_wheel_effects(effects);
            if empty_mana {
                *state = state.after_creature_mana_drain(u32::MAX).unwrap().0;
                assert_eq!(state.vitals().mana, 0);
            } else {
                assert!(state.vitals().mana > 0);
            }
            let magnitude = if empty_mana { 10 } else { 1 };
            let before = states.get(&runtime, actor, session).unwrap().clone();
            assert_eq!(before.after_wheel_mana_drain(magnitude, now.get()), Some(0));

            let first = states
                .apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:zero",
                    owner_now,
                )
                .ok_or("an admitted zero result still owns a receipt")?;
            assert_eq!(first.applied, 0);
            assert_eq!(first.mana_before, before.vitals().mana);
            assert_eq!(first.mana_after, before.vitals().mana);
            assert_eq!(first.vitals_revision, before.revision());
            assert_eq!(states.get(&runtime, actor, session), Some(&before));
            assert_eq!(states.source_mana.len(), 1);

            // The exact occurrence remains zero even when a new drain would apply.
            let current = states.get_mut(&runtime, actor, session).unwrap();
            current.install_wheel_effects(Default::default());
            if empty_mana {
                *current = current.after_mana_gain(10).unwrap().0;
            }
            let changed = states.get(&runtime, actor, session).unwrap().clone();
            assert_eq!(
                states.apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:zero",
                    owner_now,
                ),
                Some(first)
            );
            assert!(
                states
                    .apply_attack_mana_drain(
                        &mut runtime,
                        actor,
                        session,
                        magnitude + 1,
                        "mana-drain:zero",
                        owner_now,
                    )
                    .is_none(),
                "an occurrence cannot change its requested magnitude"
            );
            assert_eq!(states.get(&runtime, actor, session), Some(&changed));
            assert_eq!(states.source_mana.len(), 1);

            let fresh = states
                .apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:fresh",
                    owner_now,
                )
                .ok_or("a new occurrence uses current mana and resistance")?;
            assert!(fresh.applied > 0);
            assert!(fresh.mana_after < fresh.mana_before);
        }
        Ok(())
    }

    #[test]
    fn typed_life_drain_receipt_replays_once_and_refuses_a_changed_hit_kind()
    -> Result<(), &'static str> {
        use crate::player_lethal::PlayerHitKind;
        let (mut runtime, mut states, actor, session, _, _, _) = ready(0x7d);
        let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0);
        let first = states
            .apply_typed_attack_damage(
                &mut runtime,
                actor,
                session,
                10,
                PlayerHitKind::LifeDrain,
                "life-drain:one",
                now,
            )
            .ok_or("actual owner damage")?;
        let after = states.get(&runtime, actor, session).cloned();
        assert_eq!(
            states.apply_typed_attack_damage(
                &mut runtime,
                actor,
                session,
                10,
                PlayerHitKind::LifeDrain,
                "life-drain:one",
                now
            ),
            Some(first)
        );
        assert!(
            states
                .apply_typed_attack_damage(
                    &mut runtime,
                    actor,
                    session,
                    10,
                    PlayerHitKind::Mitigated,
                    "life-drain:one",
                    now
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, actor, session).cloned(), after);
        Ok(())
    }

    #[test]
    fn typed_current_composite_replays_once_and_refuses_changed_hit_kind() {
        use crate::player_lethal::PlayerHitKind;
        let (mut runtime, mut states, player, session, source, _, _) = ready(0x7f);
        let stamp = runtime.issue_owner_work().unwrap();
        let root = GameplayDecisionRoot::from_bytes([13; 32]);
        let definitions = definitions();
        let before = states.get(&runtime, player, session).unwrap().clone();
        let receipt = states
            .apply_typed_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                PlayerHitKind::LifeDrain,
                "current:typed-composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, before.vitals().health - 3);
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(true)
        );
        let after = states.get(&runtime, player, session).cloned();
        assert_eq!(
            states.apply_typed_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                PlayerHitKind::LifeDrain,
                "current:typed-composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            ),
            Some(receipt)
        );
        assert!(
            states
                .apply_typed_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    PlayerHitKind::Mitigated,
                    "current:typed-composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, player, session).cloned(), after);
        runtime.retire_owner_cycle();
        assert!(
            states
                .apply_typed_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    PlayerHitKind::LifeDrain,
                    "current:typed-composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
    }

    #[test]
    fn secondary_only_has_no_hp_receipt_and_current_external_fence_blocks_reentry() {
        let (mut r, mut s, a, g, c, mut fence, stamp) = ready(0x7d);
        let root = GameplayDecisionRoot::from_bytes([12; 32]);
        let defs = definitions();
        let hp = s.get(&r, a, g).cloned();
        assert!(s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:0",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert_eq!(
            s.get(&r, a, g).map(|v| v.vitals()),
            hp.as_ref().map(|v| v.vitals())
        );
        assert!(s.source_damage.is_empty());
        assert_eq!(s.get(&r, a, g).unwrap().owned_invisible_at(0), Ok(true));
        assert!(s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:0",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert!(
            s.apply_attack_damage(
                &mut r,
                a,
                g,
                1,
                "secondary:0",
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
            )
            .is_none()
        );
        let before = s.get(&r, a, g).cloned();
        fence
            .apply_external_grant(ScopeOwnershipGeneration::new(2).unwrap())
            .unwrap();
        assert!(!s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:1",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                1,
                "empty:stale",
                c,
                &[],
                &facts(&root),
                &[],
                &fence,
                stamp
            )
            .is_none()
        );
        assert_eq!(s.get(&r, a, g).cloned(), before);
    }
}
