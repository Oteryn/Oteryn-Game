use super::*;
use crate::gameplay_transport::{ComposedFreshAdmission, actor_spell};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use crate::spell::{Vocation, cast::CharacterCastFacts};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy)]
enum Case {
    PremiumExpiry,
    Fenced,
    ReplayedTick,
    StaleGeneration,
    Parity,
}

#[test]
fn f_p10_premium_expiring_on_due_second_refuses_soul_and_stamina() -> TestResult {
    run_case(Case::PremiumExpiry)
}

#[test]
fn f_p10_fenced_actor_cannot_receive_due_soul_or_stamina() -> TestResult {
    run_case(Case::Fenced)
}

#[test]
fn f_p10_reconnect_preserves_partial_cadence_and_duplicate_tick_credits_once() -> TestResult {
    run_case(Case::ReplayedTick)
}

#[test]
fn f_p10_stale_transport_tick_cannot_credit_the_reconnected_actor() -> TestResult {
    run_case(Case::StaleGeneration)
}

#[test]
fn f_p10_resting_cadence_tracks_promotion_stamina_thresholds_caps_and_fractional_carry()
-> TestResult {
    run_case(Case::Parity)
}

fn run_case(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "resting cadence thread panicked")??;
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_p10_cadence", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, pins) = teleport_bundle();
        let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .map_err(debug)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (5, 1, 8),
        );
        // https://tibia.fandom.com/wiki/Soul_Points gives 120 s / 100 and 15 s / 200.
        // https://tibia.fandom.com/wiki/Stamina gives 3 min and 6 min at 39 h,
        // with a 42 h cap.
        let rows = match case {
            Case::Parity => &[
                (Vocation::Monk, 2339, 120, 180, 100),
                (Vocation::ExaltedMonk, 2340, 15, 360, 200),
                (Vocation::ExaltedMonk, 2519, 15, 360, 200),
                (Vocation::ExaltedMonk, 2520, 15, 360, 200),
            ][..],
            _ => &[(Vocation::Monk, 2339, 120, 180, 100)],
        };
        for &(vocation, stamina, soul_interval, stamina_interval, cap) in rows {
            let deps = Dependencies::with_content(
                pin.clone(),
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner
                .states
                .test_owner_time
                .store(1_000_001, Ordering::Relaxed);
            owner.movement_cells = (&cells).into();
            let (actor, session) = (deps.actor, deps.admitted.game_session_id);
            let continuity = deps.admitted.continuity;
            owner.states.resting_areas.install(session, actor, 0);
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                assert_eq!(
                    actor_spell::qualified_protection_zone(&mut runtime, &cells, actor),
                    Some(true)
                );
                let mut states = owner.states.spell_states.lock().await;
                states
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        CharacterCastFacts {
                            vocation,
                            max_soul: cap,
                            ..actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .ok_or("spell state")?;
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                let near_cap = vocation == Vocation::ExaltedMonk;
                state.restore_saved_vitals(
                    if near_cap { 184 } else { 100 },
                    if near_cap { 89 } else { 10 },
                );
                state
                    .restore_bed_rest([cap - 1, 0, 0, 0], owner.owner_now().get())
                    .ok_or("initial soul")?;
                state
                    .apply_owner_promotion_transition(
                        vocation == Vocation::ExaltedMonk,
                        true,
                        Some(u64::MAX),
                    )
                    .map_err(debug)?;
                states.load_stamina_at(&runtime, actor, session, stamina, owner.owner_now().get());
            }

            let mut active = continuity;
            let mut before_fence = None;
            let until = if matches!(case, Case::Parity) {
                stamina_interval + soul_interval
            } else if matches!(case, Case::PremiumExpiry | Case::Fenced) {
                180
            } else {
                soul_interval
            };
            for second in 1..=until {
                owner
                    .states
                    .test_owner_time
                    .store((second + 1) * 1_000_000 + 1, Ordering::Relaxed);
                if matches!(case, Case::PremiumExpiry) && second == 120 {
                    let runtime = deps.runtime.lock().await;
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .get_mut(&runtime, actor, session)
                        .ok_or("actor")?
                        .apply_owner_premium_transition(true, Some(owner.owner_now().get()))
                        .map_err(debug)?;
                }
                if matches!(case, Case::Fenced) && second == 120 {
                    before_fence = Some(observe(&owner, actor, session).await?.0);
                    let mut runtime = deps.runtime.lock().await;
                    let transition = runtime.mint_transition_fence().map_err(debug)?;
                    runtime
                        .fence_player_writes(
                            actor,
                            session,
                            crate::foundation::ChannelRuntimeV1::transition_fence(transition),
                        )
                        .map_err(debug)?;
                }
                if matches!(case, Case::StaleGeneration) && second == soul_interval {
                    active.connection_generation += 1;
                    restore_resume(&owner, deps.admitted, active).await?;
                }
                if matches!(case, Case::Parity)
                    && vocation == Vocation::Monk
                    && let Some(x) = match second {
                        12 => Some(6),
                        13 => Some(5),
                        _ => None,
                    }
                {
                    let mut runtime = deps.runtime.lock().await;
                    let mut positions = runtime.borrow_movement_position();
                    let current = positions.read(actor).map_err(debug)?;
                    let mut next = current.position();
                    next.x = x;
                    positions.commit_cardinal(current, next).map_err(debug)?;
                }
                let transport = if matches!(case, Case::StaleGeneration) {
                    &continuity
                } else {
                    &active
                };
                let reply = Box::pin(owner.tick_actor_vitals(actor, session, transport)).await;
                if matches!(case, Case::ReplayedTick) && second == soul_interval - 1 {
                    active.connection_generation += 1;
                    restore_resume(&owner, deps.admitted, active).await?;
                    // A reply can be lost after the owner has consumed this observation.
                    Box::pin(owner.tick_actor_vitals(actor, session, &active)).await;
                }
                let (vitals, minutes) = observe(&owner, actor, session).await?;
                if vocation == Vocation::ExaltedMonk && second >= soul_interval {
                    assert_eq!((vitals.health, vitals.mana), (185, 90), "second {second}");
                }
                let zone_reset = if matches!(case, Case::Parity) && vocation == Vocation::Monk {
                    12
                } else {
                    0
                };
                if zone_reset != 0
                    && let Some(expected) = match second {
                        // Crystal 201189f8 src/creatures/combat/condition.cpp:1348-1356,1385-1391
                        // doubles the integer credit in the zone. With 0.375 HP per
                        // 4 seconds, the third period pays 1 outside and leaves 0.125.
                        // Mana pays 1 then 2 from alternating 1.5-point periods.
                        6 => Some((100, 12)),
                        11 => Some((100, 12)),
                        12 => Some((101, 14)),
                        20 => Some((101, 16)),
                        24 => Some((103, 20)),
                        _ => None,
                    }
                {
                    assert_eq!((vitals.health, vitals.mana), expected, "second {second}");
                }
                let expected_soul = if matches!(case, Case::Parity | Case::ReplayedTick)
                    && second >= soul_interval + zone_reset
                {
                    cap
                } else {
                    cap - 1
                };
                assert_eq!(vitals.soul, expected_soul, "{vocation:?}, second {second}");
                let expected_stamina =
                    if matches!(case, Case::Parity) && second >= stamina_interval + zone_reset {
                        (stamina + 1).min(2520)
                    } else {
                        stamina
                    };
                assert_eq!(minutes, expected_stamina, "{vocation:?}, second {second}");
                if let Some(before) = before_fence {
                    assert_eq!((vitals.health, vitals.mana), (before.health, before.mana));
                }
                if matches!(case, Case::StaleGeneration) && second == soul_interval {
                    assert!(reply.is_none(), "a stale tick published live vitals");
                    let live = Box::pin(owner.tick_actor_vitals(actor, session, &active))
                        .await
                        .ok_or("current transport did not receive its due soul point")?;
                    assert_eq!(live.1.soul, cap);
                }
                if matches!(case, Case::Parity | Case::ReplayedTick)
                    && second == soul_interval + zone_reset
                {
                    assert_eq!(reply.ok_or("missing due soul reply")?.1.soul, cap);
                }
            }
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        let name = match case {
            Case::PremiumExpiry => "f_p10_premium_expiring_on_due_second_refuses_soul_and_stamina",
            Case::Fenced => "f_p10_fenced_actor_cannot_receive_due_soul_or_stamina",
            Case::ReplayedTick => {
                "f_p10_reconnect_preserves_partial_cadence_and_duplicate_tick_credits_once"
            }
            Case::StaleGeneration => {
                "f_p10_stale_transport_tick_cannot_credit_the_reconnected_actor"
            }
            Case::Parity => {
                "f_p10_resting_cadence_tracks_promotion_stamina_thresholds_caps_and_fractional_carry"
            }
        };
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn restore_resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    continuity: SessionContinuity,
) -> TestResult {
    let predecessor = admitted.continuity.connection_generation;
    admitted.continuity = continuity;
    owner
        .restore_committed_resume(
            admitted,
            crate::foundation::ControlLossEpochRefV1::new(1).map_err(debug)?,
            false,
            predecessor,
        )
        .await
        .map_err(debug)?;
    Ok(())
}

async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(actor_spell::ActorVitals, u16)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok((
        states
            .get(&runtime, actor, session)
            .ok_or("actor")?
            .vitals(),
        states.live_stamina(actor, session).ok_or("stamina")?,
    ))
}
