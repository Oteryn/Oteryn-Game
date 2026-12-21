#![allow(
    clippy::panic,
    reason = "test-only native outcome destructuring asserts impossible fixture variants; same scope as adjacent canonical owner tests"
)]
use super::*;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;
use oteryn_gameplay_foundation::foundation::condition::DamageSegment;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
fn ready(
    tag: u8,
) -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    ExactActorRef,
    GameSessionId,
) {
    let (mut r, a, g) = super::tests::runtime_with_player(tag);
    assert!(r.initialize_first_entry_position(a).is_ok());
    let mut s = ChannelSpellStates::default();
    assert!(
        s.initialize(
            &r,
            a,
            g,
            super::tests::FACTS,
            (0, 0),
            SemanticTimeMicros::from_micros(0)
        )
        .is_some()
    );
    (r, s, a, g)
}
fn install(
    s: &mut ChannelSpellStates,
    r: &ChannelRuntimeV1,
    a: ExactActorRef,
    g: GameSessionId,
    defs: &[ConditionDefinition],
) {
    let root = GameplayDecisionRoot::from_bytes([111; 32]);
    let facts = ApplicationFacts {
        now: 0,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([111; 16]),
    };
    let Some(before) = s.get(r, a, g) else {
        panic!("native state")
    };
    let Some(next) = before.stage_owned_test_conditions(defs, &facts) else {
        panic!("typed fixture")
    };
    assert!(s.commit(r, a, g, next));
}
fn poison(amount: u32) -> ConditionDefinition {
    damage_schedule(DotElement::Poison, amount)
}
fn damage_schedule(element: DotElement, amount: u32) -> ConditionDefinition {
    let Some(d) = ConditionDefinition::new_damage_schedule(
        "test.source.poison",
        1,
        element,
        DamageSchedule::Fixed {
            delayed: true,
            segments: vec![DamageSegment {
                count: 3,
                interval_ms: 1000,
                amount,
            }],
        },
    ) else {
        panic!("source schedule")
    };
    d
}
// TEST_PARAMETERS: real captured monster regeneration count is zero, NOT_APPLICABLE.
fn regen() -> ConditionDefinition {
    let Some(d) = ConditionDefinition::new(
        "test.typed.native.regeneration",
        1,
        ConditionValues::SpellRegeneration {
            duration_ms: 10000,
            sub_id: 0,
            health_gain: 5,
            health_interval_ms: 1000,
            mana_gain: 7,
            mana_interval_ms: 2000,
        },
    ) else {
        panic!("typed regeneration")
    };
    d
}
fn pass(
    s: &mut ChannelSpellStates,
    r: &mut ChannelRuntimeV1,
    a: ExactActorRef,
    g: GameSessionId,
    t: u64,
    f: TickFacts,
) -> Option<NativeOwnedPlayerTickReceipt> {
    s.tick_source_player_conditions(
        r,
        a,
        g,
        DecisionOccurrenceId::from_bytes([112; 16]),
        f,
        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(t),
    )
}
fn wheel_resistant_condition_state(valid_until: u64) -> Result<PlayerSpellState, String> {
    let mut state = PlayerSpellState::new(
        crate::spell::cast::CharacterCastFacts {
            vocation: crate::spell::Vocation::Knight,
            level: 500,
            magic_level: 10,
            max_health: 1_000,
            max_mana: 500,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or_else(|| "Wheel condition fixture".to_owned())?;
    state
        .apply_owner_promotion_transition(true, true, Some(valid_until))
        .map_err(|error| format!("{error:?}"))?;
    let mut effects = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
    effects
        .sockets
        .gem_values_milli
        .insert(("Earth Resistance".to_owned(), String::new()), 25_000);
    state.install_wheel_effects(effects);
    Ok(state)
}

#[test]
fn periodic_preparation_binds_current_element_and_premium_without_consuming_refused_ticks()
-> Result<(), String> {
    let (mut runtime, _, actor, session) = ready(0xb7);
    let root = GameplayDecisionRoot::from_bytes([114; 32]);
    let facts = ApplicationFacts {
        now: 0,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([114; 16]),
    };
    for (element, valid_until, expected) in [
        (DotElement::Poison, 2_000_000, 30),
        (DotElement::Fire, 2_000_000, 40),
        (DotElement::Poison, 1_000_000, 40),
    ] {
        let state = wheel_resistant_condition_state(valid_until)?
            .stage_owned_test_conditions(&[damage_schedule(element, 40)], &facts)
            .ok_or_else(|| "install periodic condition".to_owned())?;
        let before = state.clone();
        let stamp = runtime
            .issue_owner_work()
            .map_err(|error| format!("{error:?}"))?;
        let now = SemanticTimeMicros::from_micros(1_000_000);
        let refused = crate::spell::periodic_execution::stage_player_periodic_turn(
            &runtime,
            &state,
            actor,
            session,
            stamp,
            now,
            TickFacts::default(),
            |_| false,
        );
        assert_eq!(refused.err(), Some(SpellCastDisposition::TargetIllegal));
        assert_eq!(
            state, before,
            "refusal preserves the condition cursor and vitals"
        );
        let prepared = crate::spell::periodic_execution::stage_player_periodic_turn(
            &runtime,
            &state,
            actor,
            session,
            stamp,
            now,
            TickFacts::default(),
            |_| true,
        )
        .map_err(|error| format!("{error:?}"))?
        .ok_or_else(|| "due periodic occurrence".to_owned())?;
        assert_eq!(prepared.predecessor(), &before);
        assert_eq!(prepared.ticks().len(), 1);
        let (next, publish) = prepared.into_successor();
        assert!(publish);
        assert_eq!(next.vitals().health, 1_000 - expected, "{element:?}");
        assert_eq!(next.revision(), state.revision() + 1);
        assert_eq!(state, before, "preparation does not publish a successor");
    }
    Ok(())
}

#[test]
fn creature_field_entry_uses_the_issued_element_and_preserves_state_if_hit_is_refused()
-> Result<(), String> {
    let (runtime, _, actor, _) = ready(0xb6);
    let root = GameplayDecisionRoot::from_bytes([115; 32]);
    let facts = ApplicationFacts {
        now: 0,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([115; 16]),
    };
    for (element, expected) in [(DotElement::Poison, 30), (DotElement::Fire, 40)] {
        let state = wheel_resistant_condition_state(2_000_000)?;
        let before = state.clone();
        let definition = ConditionDefinition::new_damage_schedule(
            "test.wheel.field.entry",
            1,
            element,
            DamageSchedule::Fixed {
                delayed: false,
                segments: vec![DamageSegment {
                    count: 3,
                    interval_ms: 1_000,
                    amount: 40,
                }],
            },
        )
        .ok_or_else(|| "initial field condition".to_owned())?;
        let refused = state.stage_creature_field_contact(
            "creature:field:test-wheel".to_owned(),
            &definition,
            &facts,
            element,
            |_, _, _, _| None,
        );
        assert!(refused.is_none());
        assert_eq!(state, before);
        let mut observed = Vec::new();
        let (next, damage) = state
            .stage_creature_field_contact(
                "creature:field:test-wheel".to_owned(),
                &definition,
                &facts,
                element,
                |state, amount, hit_element, now| {
                    observed.push((hit_element, amount, now));
                    crate::spell::actor_conditions::stage_typed_hit_in_world(
                        &runtime,
                        actor,
                        state,
                        amount,
                        crate::player_lethal::PlayerHitKind::from_dot(hit_element),
                        now,
                    )
                    .ok()
                },
            )
            .ok_or_else(|| "typed field entry".to_owned())?;
        assert_eq!(observed, vec![(element, 40, 0)]);
        assert_eq!(damage, expected);
        assert_eq!(next.vitals().health, 1_000 - expected);
        assert_eq!(next.revision(), state.revision() + 1);
        assert_eq!(state, before);
    }
    Ok(())
}

#[test]
fn owned_source_damage_and_food_clock_commit_once_at_the_same_now() {
    for fed in [false, true] {
        for in_protection_zone in [false, true] {
            let (mut runtime, mut states, actor, session) = ready(0xbe);
            let mut definitions = vec![poison(10)];
            if fed {
                let Some(food) = ConditionDefinition::new(
                    "food.regeneration",
                    1,
                    ConditionValues::FoodRegeneration {
                        added_ms: 120_000,
                        interval_ms: 1_000,
                    },
                ) else {
                    panic!("food condition");
                };
                definitions.push(food);
            }
            install(&mut states, &runtime, actor, session, &definitions);
            let facts = TickFacts {
                in_protection_zone,
                standing_on_field: None,
            };
            let now = 1_000_000;
            let Some(receipt) = pass(&mut states, &mut runtime, actor, session, now, facts) else {
                panic!("damage and regeneration commit");
            };
            assert_eq!(receipt.damage, 10);
            let before = states.get(&runtime, actor, session).cloned();
            assert!(before.as_ref().is_some_and(|state| {
                crate::spell::actor_conditions::stage_source_owner_cycle(
                    state,
                    SemanticTimeMicros::from_micros(now),
                    Some(facts),
                    None,
                )
                .is_ok_and(|cycle| cycle.is_none())
            }));
            assert!(pass(&mut states, &mut runtime, actor, session, now, facts).is_some());
            assert_eq!(states.get(&runtime, actor, session), before.as_ref());
        }
    }
}

#[test]
fn actual_creature_field_periodic_routes_to_death_owner_and_failed_mint_keeps_cursor() {
    let (mut runtime, mut states, actor, session) = ready(0xb8);
    install(&mut states, &runtime, actor, session, &[poison(200)]);
    let before = states.get(&runtime, actor, session).cloned();
    let mint = states.mint_death;
    states.mint_death = || None;
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1_000_000);
    assert_eq!(
        states.tick_current_creature_field_damage(
            &mut runtime,
            actor,
            session,
            now,
            TickFacts::default(),
            None
        ),
        Some(None)
    );
    assert_eq!(states.get(&runtime, actor, session), before.as_ref());
    assert!(states.deaths.is_empty());
    states.mint_death = mint;
    let result = states.tick_current_creature_field_damage(
        &mut runtime,
        actor,
        session,
        now,
        TickFacts::default(),
        None,
    );
    assert!(matches!(
        result,
        Some(Some((_, ActorVitals { health: 0, .. })))
    ));
    assert!(states.player_death(&runtime, actor, session).is_some());
    assert!(
        states
            .get(&runtime, actor, session)
            .is_some_and(|s| s.owned_conditions().instances().is_empty())
    );
    let retained = states.player_death(&runtime, actor, session);
    assert!(
        states
            .tick_current_creature_field_damage(
                &mut runtime,
                actor,
                session,
                now,
                TickFacts::default(),
                None
            )
            .is_none()
    );
    assert_eq!(states.player_death(&runtime, actor, session), retained);
}
#[test]
fn actual_lethal_creature_agony_routes_to_the_death_owner() {
    let (mut runtime, mut states, actor, session) = ready(0xbb);
    let Some(agony) = ConditionDefinition::new(
        "test.source.agony",
        1,
        ConditionValues::Agony {
            total_min: 100_000,
            total_max: 100_000,
            per_tick: 100_000,
            interval_ms: 1_000,
            delayed: true,
        },
    ) else {
        panic!("agony fixture")
    };
    install(&mut states, &runtime, actor, session, &[agony]);
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1_000_000);
    let result = states.tick_current_creature_field_damage(
        &mut runtime,
        actor,
        session,
        now,
        TickFacts::default(),
        None,
    );
    assert!(matches!(
        result,
        Some(Some((_, ActorVitals { health: 0, .. })))
    ));
    assert!(states.player_death(&runtime, actor, session).is_some());
    assert!(
        states
            .get(&runtime, actor, session)
            .is_some_and(|s| s.owned_conditions().instances().is_empty())
    );
}
#[test]
fn actual_malformed_creature_field_origin_refuses_without_hp_or_cursor_write() {
    let (mut runtime, mut states, actor, session) = ready(0xba);
    let before = states.get(&runtime, actor, session).cloned();
    let Some(state) = before.as_ref() else {
        panic!("actual player owner");
    };
    let root = GameplayDecisionRoot::from_bytes([113; 32]);
    let facts = ApplicationFacts {
        now: 0,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([113; 16]),
    };
    let Some((next, _)) = state.stage_creature_field_contact(
        "creature:field:{malformed}".into(),
        &poison(10),
        &facts,
        DotElement::Poison,
        |state, amount, element, now| {
            crate::spell::actor_conditions::stage_typed_hit_in_world(
                &runtime,
                actor,
                state,
                amount,
                crate::player_lethal::PlayerHitKind::from_dot(element),
                now,
            )
            .ok()
        },
    ) else {
        panic!("TEST_PARAMETERS malformed historical source in actual canonical store");
    };
    assert!(states.commit(&runtime, actor, session, next));
    let before = states.get(&runtime, actor, session).cloned();
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1_000_000);
    assert_eq!(
        states.tick_current_creature_field_damage(
            &mut runtime,
            actor,
            session,
            now,
            TickFacts::default(),
            None
        ),
        Some(None)
    );
    assert_eq!(states.get(&runtime, actor, session), before.as_ref());
    assert!(states.deaths.is_empty());
}
#[test]
fn actual_creature_field_pz_deals_damage_then_due_residual_uses_same_store() {
    let (mut runtime, mut states, actor, session) = ready(0xb9);
    install(&mut states, &runtime, actor, session, &[poison(10)]);
    let health = states
        .get(&runtime, actor, session)
        .map(|s| s.vitals().health);
    let pz = TickFacts {
        in_protection_zone: true,
        standing_on_field: None,
    };
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1_000_000);
    assert!(
        states
            .tick_current_creature_field_damage(&mut runtime, actor, session, now, pz, None)
            .is_some()
    );
    assert_eq!(
        states
            .get(&runtime, actor, session)
            .map(|s| s.vitals().health),
        // NIGHT-W1 #1: the poison tick damages the player even in PZ.
        health.map(|hp| hp - 10)
    );
    let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000);
    assert!(
        states
            .tick_current_creature_field_damage(
                &mut runtime,
                actor,
                session,
                now,
                TickFacts::default(),
                None
            )
            .is_some()
    );
    assert!(
        states
            .get(&runtime, actor, session)
            .is_some_and(|s| Some(s.vitals().health) < health)
    );
    assert!(
        runtime
            .actor_conditions(actor, Some(session))
            .is_ok_and(|s| s.instances().is_empty())
    );
}

#[test]
fn owned_tick_failed_mint_keeps_entire_state_then_lethal_stops_regeneration() {
    let (mut r, mut s, a, g) = ready(0xa1);
    install(&mut s, &r, a, g, &[poison(200), regen()]);
    let before = s.get(&r, a, g).cloned();
    let mint = s.mint_death;
    s.mint_death = || None;
    assert!(pass(&mut s, &mut r, a, g, 1000000, TickFacts::default()).is_none());
    assert_eq!(s.get(&r, a, g), before.as_ref());
    assert!(s.deaths.is_empty());
    s.mint_death = mint;
    let Some(receipt) = pass(&mut s, &mut r, a, g, 1000000, TickFacts::default()) else {
        panic!("owned lethal")
    };
    assert_eq!(receipt.damage, 185);
    assert!(receipt.death.is_some());
    let Some(state) = s.get(&r, a, g) else {
        panic!("nativeHP")
    };
    assert_eq!(state.vitals().health, 0);
    assert!(state.owned_conditions().instances().is_empty());
    assert_eq!(s.deaths.len(), 1);
    assert!(pass(&mut s, &mut r, a, g, 1000000, TickFacts::default()).is_none());
    assert_eq!(s.deaths.len(), 1);
}
#[test]
fn owned_typed_regeneration_distinct_intervals_and_unknown_gain_refuses_without_cursor() {
    let (mut r, mut s, a, g) = ready(0xa2);
    super::tests::wound(&mut s, a, g, 100);
    let Some(state) = s.get(&r, a, g) else {
        panic!("current MP")
    };
    let Some((wounded, _)) = state.after_creature_mana_drain(20) else {
        panic!("MP stage")
    };
    assert!(s.commit(&r, a, g, wounded));
    install(&mut s, &r, a, g, &[regen()]);
    let Some(first) = pass(&mut s, &mut r, a, g, 1000000, TickFacts::default()) else {
        panic!("first interval")
    };
    assert_eq!(first.damage, 0);
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().health), Some(105));
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().mana), Some(70));
    let Some(_) = pass(&mut s, &mut r, a, g, 2000000, TickFacts::default()) else {
        panic!("second interval")
    };
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().health), Some(110));
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().mana), Some(77));
    let Some(unknown) = ConditionDefinition::new(
        "test.unknown.recovery",
        1,
        ConditionValues::Recovery {
            duration_ms: 10000,
            interval_ms: 1000,
        },
    ) else {
        panic!("unknown source")
    };
    let (mut r, mut s, a, g) = ready(0xa3);
    install(&mut s, &r, a, g, &[unknown]);
    let before = s.get(&r, a, g).cloned();
    assert!(pass(&mut s, &mut r, a, g, 1000000, TickFacts::default()).is_none());
    assert_eq!(s.get(&r, a, g), before.as_ref());
}
#[test]
fn owned_tick_pz_deals_damage_and_field_retains_compressed_source_budget() {
    let (mut r, mut s, a, g) = ready(0xa4);
    install(&mut s, &r, a, g, &[poison(5)]);
    let Some(receipt) = pass(
        &mut s,
        &mut r,
        a,
        g,
        1000000,
        TickFacts {
            in_protection_zone: true,
            standing_on_field: None,
        },
    ) else {
        panic!("current PZ")
    };
    // NIGHT-W1 #1 permits poison damage in PZ.
    assert_eq!(receipt.damage, 5);
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().health), Some(180));
    let (mut r, mut s, a, g) = ready(0xa5);
    install(&mut s, &r, a, g, &[poison(5)]);
    let Some(_) = pass(
        &mut s,
        &mut r,
        a,
        g,
        3000000,
        TickFacts {
            in_protection_zone: false,
            standing_on_field: Some(DotElement::Poison),
        },
    ) else {
        panic!("actual field facts")
    };
    assert_eq!(s.get(&r, a, g).map(|v| v.vitals().health), Some(170));
    assert_eq!(
        s.get(&r, a, g)
            .map(|v| v.owned_conditions().instances().len()),
        Some(1)
    );
}
#[test]
fn owned_old_staged_state_rejected_after_current_revision_commit() {
    let (r, mut s, a, g) = ready(0xa6);
    let Some(state) = s.get(&r, a, g) else {
        panic!("current")
    };
    let Some((stale, _)) = state.after_creature_mana_drain(1) else {
        panic!("staged")
    };
    let current = stale.clone();
    assert!(s.commit(&r, a, g, current));
    let before = s.get(&r, a, g).cloned();
    assert!(!s.commit(&r, a, g, stale));
    assert_eq!(s.get(&r, a, g), before.as_ref());
}

#[test]
fn monster_poison_in_protection_zone_lowers_player_health_and_exhausts_ticks() {
    let (mut runtime, mut states, actor, session) = ready(0xbc);
    install(&mut states, &runtime, actor, session, &[poison(10)]);
    let pz = TickFacts {
        in_protection_zone: true,
        standing_on_field: Some(DotElement::Poison),
    };
    for second in 1..=3u32 {
        let Some(receipt) = pass(
            &mut states,
            &mut runtime,
            actor,
            session,
            u64::from(second) * 1_000_000,
            pz,
        ) else {
            panic!("qualified monster poison in PZ");
        };
        assert_eq!(receipt.damage, 10);
        let Some(state) = states.get(&runtime, actor, session) else {
            panic!("player owner");
        };
        assert_eq!(state.vitals().health, 185 - 10 * second);
        if second < 3 {
            assert_eq!(
                state.owned_conditions().instances()[0].remaining_total(),
                30 - 10 * second
            );
        } else {
            assert!(state.owned_conditions().instances().is_empty());
        }
    }
    let Some(receipt) = pass(&mut states, &mut runtime, actor, session, 4_000_000, pz) else {
        panic!("exhausted pass");
    };
    assert_eq!(receipt.damage, 0);
    assert_eq!(
        states
            .get(&runtime, actor, session)
            .map(|s| s.vitals().health),
        Some(155)
    );
}

#[test]
fn environment_tick_on_qualified_pz_tile_respects_elements_and_records_lethal_damage() {
    use crate::foundation::{ChannelContentPin, NodeId};
    use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};

    let (template, _, session) = super::tests::runtime_with_player(0xbd);
    let world = template.binding().world_id();
    // W02: preserve the existing Channel-only environment fixture.
    let Some(channel) = template.binding().channel_id() else {
        panic!("W02: pinned Channel fixture");
    };
    let Ok(room) = crate::content::qualify_native_entry_room(world) else {
        panic!("qualified entry content");
    };
    let (bytes, pins) = teleport_bundle();
    let Ok(map) = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
    else {
        panic!("qualified bundle");
    };
    let Ok(cells) = map.movement_cells(room.movement_cells()) else {
        panic!("bundle cells");
    };
    let mut node = [0xbd; 16];
    node[6] = 0x70;
    node[8] = 0x80;
    let Ok(node) = NodeId::decode(&node) else {
        panic!("node identity");
    };
    // The existing teleport bundle's destination (5, 1, 8) carries the real PZ flag.
    for (element, amount, expected) in [
        (DotElement::Poison, 10, 175),
        (DotElement::Poison, 200, 0),
        (DotElement::Drown, 10, 185),
        (DotElement::Freezing, 10, 185),
    ] {
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (5, 1, 8),
        );
        let Ok(mut runtime) = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        ) else {
            panic!("Channel");
        };
        let Ok(reservation) = runtime.reserve_fresh_session(session) else {
            panic!("session reservation");
        };
        let Ok(actor) = runtime.commit_fresh_session(reservation) else {
            panic!("session commit");
        };
        assert!(runtime.initialize_first_entry_position(actor).is_ok());
        assert_eq!(
            qualified_protection_zone(&mut runtime, &cells, actor),
            Some(true)
        );
        let mut states = ChannelSpellStates::default();
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    super::tests::FACTS,
                    (0, 0),
                    SemanticTimeMicros::from_micros(0),
                )
                .is_some()
        );
        install(
            &mut states,
            &runtime,
            actor,
            session,
            &[damage_schedule(element, amount)],
        );
        let now = SemanticTimeMicros::from_micros(1_000_000);
        let result = states.tick_in_environment(&mut runtime, &cells, actor, session, now);
        assert!(matches!(result, Some((_, ActorVitals { health, .. })) if health == expected));
        let Some(state) = states.get(&runtime, actor, session) else {
            panic!("current player owner");
        };
        if expected == 0 {
            assert!(state.owned_conditions().instances().is_empty());
            assert!(states.player_death(&runtime, actor, session).is_some());
        } else {
            assert_eq!(
                state.owned_conditions().instances()[0].remaining_total(),
                20
            );
            assert!(states.player_death(&runtime, actor, session).is_none());
            let before = states.get(&runtime, actor, session).cloned();
            assert!(
                states
                    .tick_in_environment(&mut runtime, &cells, actor, session, now)
                    .is_none()
            );
            assert_eq!(states.get(&runtime, actor, session), before.as_ref());
        }
    }
}

#[test]
fn elite_creature_poison_tick_scales_damage_from_historical_provenance() -> Result<(), String> {
    let (mut runtime, mut states, actor, session) = ready(0xc1);
    states.set_elite_bounty(&runtime, session, Some("oteryn:creature.rat"));
    let root = GameplayDecisionRoot::from_bytes([111; 32]);
    let facts = ApplicationFacts {
        now: 0,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([111; 16]),
    };
    let history = crate::foundation::condition::ConditionHistoricalSource::Creature {
        key: "oteryn:creature.rat".into(),
        name: "Rat".into(),
    };
    let before = states.get(&runtime, actor, session).ok_or("player")?;
    let next = before
        .stage_source_player_conditions_with_history(
            "creature:test.fixture".into(),
            &[poison(10)],
            &[],
            &facts,
            Some(&history),
        )
        .ok_or("source condition")?;
    assert!(states.commit(&runtime, actor, session, next));
    let receipt = pass(
        &mut states,
        &mut runtime,
        actor,
        session,
        1_000_000,
        TickFacts::default(),
    )
    .ok_or("poison tick owner")?;
    assert_eq!(receipt.damage, 17);
    Ok(())
}

#[test]
fn later_field_entry_ruse_dodge_keeps_the_first_hit() -> Result<(), &'static str> {
    use super::actor_movement::creature_field_step_tests::{contact, ready};

    let (runtime, mut states, _, actor, session) = ready();
    let mut field = contact(&runtime);
    let immediate = |key, element, amount| {
        ConditionDefinition::new_damage_schedule(
            key,
            1,
            element,
            DamageSchedule::Fixed {
                delayed: false,
                segments: vec![DamageSegment {
                    count: 3,
                    interval_ms: 1_000,
                    amount,
                }],
            },
        )
        .ok_or("field condition")
    };
    let first = immediate("test.field.first", DotElement::Poison, 10)?;
    field.definition = immediate("test.field.second", DotElement::Fire, 40)?;
    field.element = Some(DotElement::Fire);
    let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
    let health = state.vitals().health;
    let mut offence = state.equipped_offence();
    offence.armor_tier = 10;
    state.install_equipped_offence(offence);
    let now = (0..1_024)
        .find(|now| {
            let occurrence = format!("field-entry:{}:{now}", field.source);
            let dodges = |index| {
                crate::spell::actor_conditions::ruse_dodges(
                    &runtime,
                    actor,
                    state,
                    occurrence.as_bytes(),
                    index,
                )
            };
            !dodges(0) && dodges(1)
        })
        .ok_or("a landed hit followed by a dodge")?;
    let root = GameplayDecisionRoot::from_bytes(field.content);
    *state = state
        .stage_source_player_conditions(
            field.source.clone(),
            &[first],
            &[],
            &ApplicationFacts {
                now,
                base_speed: 1,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([115; 16]),
            },
        )
        .ok_or("first application pending at the field timestamp")?;

    let prepared = states
        .prepare_non_player_field_contact(
            &runtime,
            actor,
            session,
            now,
            crate::foundation::MovementLocalPosition {
                x: 1,
                y: 0,
                floor: 7,
            },
            field,
        )
        .map_err(|_| "field contact")?;
    assert_eq!(prepared.next.vitals().health, health - 10);
    assert_eq!(prepared.next.owned_conditions().instances().len(), 2);
    Ok(())
}

#[test]
fn field_entry_ruse_moves_without_installing_condition() -> Result<(), &'static str> {
    use super::actor_movement::creature_field_step_tests::{contact, ready};

    for origin in [
        NonPlayerFieldOrigin::Creature,
        NonPlayerFieldOrigin::Environment,
    ] {
        let (mut runtime, mut states, room, actor, session) = ready();
        let mut field = contact(&runtime);
        if matches!(origin, NonPlayerFieldOrigin::Environment) {
            field.source = "environment:field:owner-component-fixture".into();
        }
        field.origin = origin;
        let state = states.get_mut(&runtime, actor, session).ok_or("player")?;
        let health = state.vitals().health;
        let mut offence = state.equipped_offence();
        offence.armor_tier = 10;
        state.install_equipped_offence(offence);
        let now = (0..1_024)
            .find(|now| {
                let occurrence = format!("field-entry:{}:{now}", field.source);
                crate::spell::actor_conditions::ruse_dodges(
                    &runtime,
                    actor,
                    state,
                    occurrence.as_bytes(),
                    0,
                )
            })
            .ok_or("a dodged field occurrence")?;

        states
            .step_with_non_player_field_contact(
                &mut runtime,
                room.movement_cells(),
                actor,
                session,
                now,
                crate::movement::CardinalStep::East,
                &std::collections::BTreeSet::new(),
                None,
                None,
                Some(field),
                &|| now,
            )
            .map_err(|_| "field step")?;

        let next = states
            .get(&runtime, actor, session)
            .ok_or("player after step")?;
        assert_eq!(next.vitals().health, health, "{origin:?}");
        assert!(next.owned_conditions().instances().is_empty(), "{origin:?}");
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(|_| "position")?
                .position()
                .x,
            1,
        );
    }
    Ok(())
}
