use super::fixture::{Harness, debug, id, run};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::condition::{
    ConditionRefusal, ConditionType, ConditionValues, ConflictKey, DotElement,
};
use crate::foundation::owner_timer::SemanticTimeMicros;
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, TickFacts, TickKind,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[test]
fn native_field_curves_consume_each_pulse_with_original_attribution() -> TestResult {
    run_on_stack(scenario)
}

#[test]
fn lethal_poison_preempts_later_regeneration_at_the_same_deadline() -> TestResult {
    run_on_stack(lethal)
}

fn run_on_stack(case: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C08 periodic PostgreSQL thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c08_periodic", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let generation = controller.active().ok_or("active generation")?;
        let content = generation.native_gameplay().ok_or("active native rules")?;

        // TibiaWiki Fire Field Rune rev 1189770 and Electrified rev 1040087
        // give the fire/energy intervals. Energy Field (Field) rev 1011133
        // gives 30 on contact and 25 after leaving. Poisoned rev 937846 gives
        // the 4 s interval. The accepted 2026-10-30 Global measurement sets the
        // poison amounts (Crystal 201189f8 data/items/items.xml:33-41 uses 5 s).
        let poison = [4; 5]
            .into_iter()
            .chain([3; 5])
            .chain([2; 7])
            .chain([1; 10])
            .collect::<Vec<_>>();
        for (item, element, interval, pulses) in [
            (105, DotElement::Poison, 4_000_000, poison.as_slice()),
            (
                2118,
                DotElement::Fire,
                9_000_000,
                &[20, 10, 10, 10, 10, 10, 10, 10],
            ),
            (2122, DotElement::Energy, 11_000_000, &[30, 25]),
        ] {
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let clock = NativeOwnerClock::new(&owner);
            let start = 1_000_000;
            clock.set(start);
            let actor = deps.actor;
            let session = deps.admitted.game_session_id;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            deps.initialize(&owner).await;

            let key = format!("oteryn:item.tibia.i{item}");
            let policy = content
                .item_policy(&key, "definition-r1")
                .ok_or("admitted field policy")?;
            let definition = ConditionDefinition::new(
                &key,
                1,
                policy
                    .record()
                    .attributes
                    .field_condition
                    .as_ref()
                    .ok_or("field recipe")?
                    .condition_values()
                    .map_err(debug)?
                    .ok_or("damaging field")?,
            )
            .ok_or("native field definition")?;
            let source = format!("creature:c08-{item}");
            let root = GameplayDecisionRoot::from_bytes([8; 32]);
            let application = DecisionOccurrenceId::from_bytes(id(8));
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("player owner")?;
            let health = state.vitals().health;
            let facts = ApplicationFacts {
                now: start,
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: application,
            };
            // Crystal 201189f8 src/creatures/creature.cpp:1290-1308 rejects a
            // suppressed condition before insertion. condition.cpp:1695-1709
            // retains the previous damage schedule against weaker damage.
            let empty = state.owned_conditions().clone();
            assert_eq!(
                state.conditions.apply(
                    &definition,
                    Some(source.clone()),
                    ConditionSourceKind::Creature,
                    &[ConditionType::DamageOverTime(element)],
                    &facts,
                ),
                Err(ConditionRefusal::Immune)
            );
            assert_eq!(state.owned_conditions(), &empty);
            let weak = ConditionDefinition::new(
                "oteryn:test.weaker-field",
                1,
                ConditionValues::DamageOverTime {
                    element,
                    total_min: 1,
                    total_max: 1,
                    per_tick: 1,
                    interval_ms: u32::try_from(interval / 1_000)?,
                    delayed: true,
                },
            )
            .ok_or("weak field fixture")?;
            let predecessor = state
                .conditions
                .apply(
                    &weak,
                    Some("creature:c08-weak".to_owned()),
                    ConditionSourceKind::Creature,
                    &[],
                    &facts,
                )
                .map_err(debug)?;
            assert!(!predecessor.replaced);
            let replacement = state
                .conditions
                .apply(
                    &definition,
                    Some(source.clone()),
                    ConditionSourceKind::Creature,
                    &[],
                    &facts,
                )
                .map_err(debug)?;
            assert!(replacement.replaced);
            let existing = state.owned_conditions().clone();
            assert_eq!(
                state.conditions.apply(
                    &weak,
                    Some("creature:c08-weak".to_owned()),
                    ConditionSourceKind::Creature,
                    &[],
                    &facts,
                ),
                Err(ConditionRefusal::KeptCurrent)
            );
            assert_eq!(state.owned_conditions(), &existing);
            assert_eq!(state.vitals().health, health);

            let tick = |states: &mut crate::gameplay_transport::actor_spell::ChannelSpellStates,
                        runtime: &mut crate::foundation::ChannelRuntimeV1,
                        at| {
                states.tick_source_player_conditions(
                    runtime,
                    actor,
                    session,
                    application,
                    TickFacts::default(),
                    SemanticTimeMicros::from_micros(at),
                )
            };
            for (ordinal, amount) in pulses.iter().copied().enumerate() {
                let at = start + u64::try_from(ordinal)? * interval;
                if ordinal > 0 {
                    assert!(
                        tick(&mut states, &mut runtime, at - 1).is_none_or(|r| r.ticks.is_empty()),
                        "{key} pulse {ordinal} arrived early"
                    );
                }
                // The pre-deadline turn also drives the independent hungry
                // regeneration clock. Measure the pulse from that turn's HP.
                let health_before = states
                    .get(&runtime, actor, session)
                    .ok_or("player before pulse")?
                    .vitals()
                    .health;
                let receipt =
                    tick(&mut states, &mut runtime, at).ok_or("scheduled damage pulse")?;
                assert_eq!(receipt.damage, amount, "{key} pulse {ordinal}");
                let [pulse] = receipt.ticks.as_slice() else {
                    return Err(format!("{key} pulse {ordinal} did not settle exactly once").into());
                };
                assert_eq!(
                    pulse.kind,
                    TickKind::Damage {
                        element,
                        amount,
                        refused: false
                    }
                );
                assert_eq!(pulse.provenance.source.as_deref(), Some(source.as_str()));
                assert_eq!(pulse.provenance.source_kind, ConditionSourceKind::Creature);
                assert_eq!(pulse.provenance.definition_key, key);
                let state = states
                    .get(&runtime, actor, session)
                    .ok_or("ticked condition owner")?;
                assert_eq!(
                    state.vitals().health,
                    health_before - amount,
                    "{key} pulse {ordinal}"
                );
                assert_eq!(
                    state
                        .owned_conditions()
                        .get(ConflictKey::Element(element))
                        .is_some(),
                    ordinal + 1 < pulses.len(),
                );
                assert!(
                    tick(&mut states, &mut runtime, at).is_none_or(|r| r.ticks.is_empty()),
                    "{key} pulse {ordinal} was repeated at the same instant"
                );
            }
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED native_field_curves_consume_each_pulse_with_original_attribution"
        );
        Ok(())
    })
}

fn lethal() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c08_lethal", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        let clock = NativeOwnerClock::new(&owner);
        clock.set(1_000_000);
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        deps.initialize(&owner).await;

        {
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("player owner")?;
            state.restore_saved_vitals(10, 40);
            // Crystal 201189f8 src/creatures/creature.cpp:1290-1308,1454-1469:
            // new conditions append and execute in the active list's order.
            let decision = GameplayDecisionRoot::from_bytes([7; 32]);
            let occurrence = DecisionOccurrenceId::from_bytes(id(7));
            let facts = ApplicationFacts {
                now: owner.owner_now().get(),
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &decision,
                occurrence,
            };
            let poison = ConditionDefinition::new(
                "c08.lethal-poison",
                1,
                ConditionValues::DamageOverTime {
                    element: DotElement::Poison,
                    total_min: 39,
                    total_max: 39,
                    per_tick: 13,
                    interval_ms: 1_000,
                    delayed: true,
                },
            )
            .ok_or("lethal poison definition")?;
            let regeneration = ConditionDefinition::new(
                "c08.late-regeneration",
                1,
                ConditionValues::SpellRegeneration {
                    duration_ms: 3_000,
                    sub_id: 1,
                    health_gain: 5,
                    health_interval_ms: 1_000,
                    mana_gain: 2,
                    mana_interval_ms: 1_000,
                },
            )
            .ok_or("regeneration definition")?;
            let source = "creature:c08-terminal";
            state
                .conditions
                .apply(
                    &poison,
                    Some(source.to_owned()),
                    ConditionSourceKind::Creature,
                    &[],
                    &facts,
                )
                .map_err(debug)?;
            state
                .conditions
                .apply(
                    &regeneration,
                    None,
                    ConditionSourceKind::SelfUse,
                    &[],
                    &facts,
                )
                .map_err(debug)?;

            clock.set(2_000_000);
            let death = states
                .tick_source_player_conditions(
                    &mut runtime,
                    actor,
                    session,
                    occurrence,
                    TickFacts::default(),
                    SemanticTimeMicros::from_micros(owner.owner_now().get()),
                )
                .ok_or("lethal condition turn")?;
            assert_eq!(death.damage, 10);
            let first = death.ticks.first().ok_or("first due tick")?;
            assert_eq!(first.provenance.source.as_deref(), Some(source));
            assert_eq!(
                first.kind,
                TickKind::Damage {
                    element: DotElement::Poison,
                    amount: 13,
                    refused: false,
                }
            );
            assert!(death.death.is_some());
            let state = states
                .get(&runtime, actor, session)
                .ok_or("dead actor state")?;
            assert_eq!((state.vitals().health, state.vitals().mana), (0, 40));
            assert!(state.owned_conditions().instances().is_empty());

            clock.set(3_000_000);
            assert!(
                states
                    .tick_source_player_conditions(
                        &mut runtime,
                        actor,
                        session,
                        occurrence,
                        TickFacts::default(),
                        SemanticTimeMicros::from_micros(owner.owner_now().get()),
                    )
                    .is_none()
            );
            assert_eq!(states.player_death(&runtime, actor, session), death.death);
        }
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED lethal_poison_preempts_later_regeneration_at_the_same_deadline"
        );
        Ok(())
    })
}
