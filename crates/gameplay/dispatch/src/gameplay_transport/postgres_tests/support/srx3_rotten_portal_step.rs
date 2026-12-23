//! Genuine movement delivery into the physical source-created action50001 Item.

use super::{
    TestResult,
    fixture::{Harness, debug},
    srx3_native_source_cast_fixtures::NativeOwnerClock,
};

use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};

use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

use oteryn_protocol_oteryn::world_spatial::{StepDirection as D, StepDisposition};

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("actual portal step fence")?;
    let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope else {
        return Err("portal step Instance".into());
    };
    let player = admitted.runtime_actor.ok_or("actual portal Player")?;
    let registered = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("actual portal scope")?;
    let clock_view = owner.runtime_view(&registered);
    let clock = NativeOwnerClock::new(&clock_view);
    // Leave wall-clock scheduling out of the source movement and portal deadlines.
    clock.set(clock_view.owner_now().get());
    super::srx3_activity_source_fixture::drive_native_cycle(&clock_view).await?;
    super::first_step_statics::load_first_step_statics(&clock_view)?;
    // Move the real target away, allowing the native boss to vacate the centre.
    for direction in [D::West] {
        clock.set(clock_view.owner_now().get() + 1_000_000);
        let view = owner.runtime_view(&registered);
        // The owner clock advance can select an older Item continuation before onMove.
        super::srx3_activity_source_fixture::settle_native_work(&view).await?;
        let (step, _) = view
            .ordinary_paced_step(player, admitted.game_session_id, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "actual source portal approach"
        );
        super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
    }
    clock.set(clock_view.owner_now().get() + 90_000_000);
    {
        let view = owner.runtime_view(&registered);
        super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
        view.drain_rotten_portal_callbacks().await;
    }
    {
        let view = owner.runtime_view(&registered);
        let runtime = view.runtime.lock().await;
        let states = view.states.spell_states.lock().await;
        eprintln!(
            "SRX3_PORTAL_BEFORE_PHYSICAL_ASSERT now_us={} {:?}",
            view.owner_now().get(),
            states
                .rotten_blood_callbacks
                .portal_diagnostics_for_test(&runtime)
        );
    }
    let present:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) JOIN game_spell_item_receipts r ON r.transaction_id=i.minted_transaction_id WHERE g.scope_kind=2 AND g.instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i37000' AND r.cause_kind=3")
        .bind(instance_id.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        present, 1,
        "actual source90s callback physically created the portal"
    );
    let centre = MovementLocalPosition {
        x: 33043,
        y: 32335,
        floor: 15,
    };
    // Approach the room centre without crossing the active charge.
    let approach = {
        let view = owner.runtime_view(&registered);
        let runtime = view.runtime.lock().await;
        let mut occupied = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .map(|c| runtime.read_actor_position(c.actor).map(|p| p.position()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(debug)?;
        occupied.push(centre);
        super::srx3_primal_terminal::source_route(
            view.effective_movement_cells(),
            runtime
                .read_actor_position(player)
                .map_err(debug)?
                .position(),
            MovementLocalPosition {
                x: 33042,
                y: 32336,
                floor: 15,
            },
            &occupied,
            false,
        )?
    };
    assert!(
        approach.len() <= 5,
        "actual Elder lure stays inside the portal lifetime"
    );
    for direction in approach {
        clock.set(clock_view.owner_now().get() + 1_000_000);
        let view = owner.runtime_view(&registered);
        super::srx3_activity_source_fixture::settle_native_work(&view).await?;
        let (step, _) = view
            .ordinary_paced_step(player, admitted.game_session_id, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "actual paced Elder lure"
        );
        super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
    }
    let route = {
        let view = owner.runtime_view(&registered);
        let runtime = view.runtime.lock().await;
        let occupied = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .map(|c| runtime.read_actor_position(c.actor).map(|p| p.position()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(debug)?;
        super::srx3_primal_terminal::source_route(
            view.effective_movement_cells(),
            runtime
                .read_actor_position(player)
                .map_err(debug)?
                .position(),
            centre,
            &occupied,
            false,
        )?
    };
    assert!(
        route.len() < 10,
        "source portal must be approached within its real15s lifetime"
    );
    let mut step_window = None;
    let step_count = route.len();
    for (index, direction) in route.into_iter().enumerate() {
        clock.set(clock_view.owner_now().get() + 1_000_000);
        let view = owner.runtime_view(&registered);
        let started = view.owner_now().get();
        // The owner clock advance can select an older Item continuation before onMove.
        super::srx3_activity_source_fixture::settle_native_work(&view).await?;
        if index + 1 == step_count {
            place_elder_for_ingress(&view, centre).await?;
        }
        let (step, _) = view
            .ordinary_paced_step(player, admitted.game_session_id, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "real committed STEP into source action50001"
        );
        super::srx3_activity_source_fixture::settle_native_work(&view).await?;
        step_window = Some((started, view.owner_now().get()));
    }
    let (step_started, step_finished) = step_window.ok_or("actual portal ingress interval")?;
    let consumed:i64=sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts r JOIN game_spell_item_lines l USING(transaction_id) WHERE r.cause_kind=3 AND r.instance_id=encode($1,'hex')::uuid AND convert_from(r.intent,'UTF8')::jsonb->'source_event'->>'rule'='rotten-blood.portal.step' AND l.operation_kind=2 AND l.definition_production_key='oteryn:item.tibia.i37000'")
        .bind(instance_id.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        consumed, 1,
        "real portal StepIn consumes the actual current action50001 Item through its canonical owner"
    );
    let deadlines = {
        let view = owner.runtime_view(&registered);
        let states = view.states.spell_states.lock().await;
        let state = states
            .rotten_blood_callbacks
            .massive_state_for_test(centre, player);
        assert!(
            state.paused,
            "the committed source STEP pauses both boss systems"
        );
        assert_eq!(state.commits, 0);
        assert_eq!(
            state.deadlines.len(),
            2,
            "both source callbacks are retained"
        );
        for ((phase, due), (expected_phase, delay)) in state
            .deadlines
            .iter()
            .zip([(1, 5_000_000), (2, 15_000_000)])
        {
            assert_eq!(*phase, expected_phase);
            assert!(
                *due >= step_started + delay && *due <= step_finished + delay,
                "the deadline belongs to the original committed STEP, not the portal MINT or a later retry"
            );
        }
        assert_eq!(state.deadlines[1].1 - state.deadlines[0].1, 10_000_000);
        state.deadlines
    };
    for (phase, seconds, percent) in [(1, 5, 15_u64), (2, 10, 25)] {
        for _ in 0..seconds {
            {
                let view = owner.runtime_view(&registered);
                let runtime = view.runtime.lock().await;
                let mut states = view.states.spell_states.lock().await;
                let maximum = states
                    .get(&runtime, player, admitted.game_session_id)
                    .ok_or("live massive attack fixture Player")?
                    .vitals()
                    .max_health;
                // Ordinary native attacks continue during the source-global
                // pause. Keep this witness alive through the existing health
                // owner; both original callbacks must still inflict their HP hit.
                states
                    .apply_health_gain(
                        &runtime,
                        player,
                        admitted.game_session_id,
                        u64::from(maximum),
                    )
                    .ok_or("current massive attack fixture health credit")?;
            }
            clock.set(clock_view.owner_now().get() + 1_000_000);
            let view = owner.runtime_view(&registered);
            super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
            let states = view.states.spell_states.lock().await;
            let due = deadlines[usize::from(phase - 1)].1;
            if view.owner_now().get() < due {
                assert!(
                    states
                        .rotten_blood_callbacks
                        .actual_massive_commit_for_test(player, phase)
                        .is_none(),
                    "a source callback cannot commit HP before its original deadline"
                );
            }
        }
        let view = owner.runtime_view(&registered);
        let runtime = view.runtime.lock().await;
        let states = view.states.spell_states.lock().await;
        let maximum = states
            .get(&runtime, player, admitted.game_session_id)
            .ok_or("source massive attack current Player")?
            .vitals()
            .max_health;
        let (amount, before, after) = states
            .rotten_blood_callbacks
            .actual_massive_commit_for_test(player, phase)
            .ok_or_else(|| {
                let current = states
                    .get(&runtime, player, admitted.game_session_id)
                    .map(|state| state.vitals());
                let retained = states
                    .rotten_blood_callbacks
                    .massive_state_for_test(centre, player);
                let target = runtime.visible_entities().creatures.into_iter().find_map(|c| {
                    runtime
                        .matches_live_creature_identity(c.actor, b"oteryn:creature.vemiath")
                        .then(|| states.monster_melee.creature_ai.state(c.actor).and_then(|ai| ai.target()))
                });
                format!(
                    "actual source massive attack HP receipt at its retained deadline: phase={phase} now={} vitals={current:?} deadlines={:?} commits={} paused={} target={target:?}",
                    view.owner_now().get(), retained.deadlines, retained.commits, retained.paused
                )
            })?;
        assert_eq!(
            u64::from(amount),
            (u64::from(maximum) * percent).div_ceil(100)
        );
        assert!(
            after < before,
            "source Energy massive attack commits actual current target HP"
        );
    }
    let elders = {
        let view = owner.runtime_view(&registered);
        let runtime = view.runtime.lock().await;
        let states = view.states.spell_states.lock().await;
        let state = states
            .rotten_blood_callbacks
            .massive_state_for_test(centre, player);
        assert!(
            state.deadlines.is_empty(),
            "both original callbacks completed"
        );
        assert!(
            !state.paused,
            "the second callback resumes both boss systems"
        );
        assert_eq!(state.commits, 2, "one physical hit per original callback");
        let elders: Vec<_> = runtime
            .source_registered_creature_census()
            .map_err(debug)?
            .into_iter()
            .filter_map(|(actor, at)| {
                (at.position().floor == centre.floor
                    && at.position().x.abs_diff(centre.x) <= 15
                    && at.position().y.abs_diff(centre.y) <= 15
                    && runtime.companion_snapshot(actor).is_ok_and(|snapshot| {
                        snapshot.health > 0
                            && snapshot.state.policy.definition_key
                                == "oteryn:creature.elder_bloodjaw"
                    }))
                .then_some(actor)
            })
            .collect();
        assert_eq!(
            elders.len(),
            2,
            "the fresh zero-taint room respawns two actual Elders"
        );
        elders
    };
    {
        let view = owner.runtime_view(&registered);
        super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
        view.drain_rotten_portal_callbacks().await;
        let runtime = view.runtime.lock().await;
        let states = view.states.spell_states.lock().await;
        let state = states
            .rotten_blood_callbacks
            .massive_state_for_test(centre, player);
        assert_eq!(
            state.commits, 2,
            "a repeated owner turn cannot replay either HP hit"
        );
        assert!(state.deadlines.is_empty());
        assert!(!state.paused);
        assert!(
            elders
                .iter()
                .all(|actor| runtime.contains_live_creature(*actor))
        );
    }
    Ok(())
}

async fn place_elder_for_ingress(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    centre: MovementLocalPosition,
) -> TestResult {
    let mut runtime = view.runtime.lock().await;
    let elders = |runtime: &crate::foundation::ChannelRuntimeV1| {
        runtime.positioned_actor_census().map(|census| {
            census
                .into_iter()
                .filter(|(actor, _, session)| {
                    session.is_none()
                        && runtime.companion_snapshot(*actor).is_ok_and(|snapshot| {
                            snapshot.health > 0
                                && snapshot.state.policy.definition_key
                                    == "oteryn:creature.elder_bloodjaw"
                        })
                })
                .collect::<Vec<_>>()
        })
    };
    let in_step_range = |at: MovementLocalPosition| {
        at.floor == centre.floor && at.x.abs_diff(centre.x) <= 2 && at.y.abs_diff(centre.y) <= 2
    };
    let live = elders(&runtime).map_err(debug)?;
    if !live.iter().any(|(_, at, _)| in_step_range(at.position())) {
        let (elder, _, _) = live.first().ok_or("actual source Elder for portal STEP")?;
        // The 90s callback can mint with Elders farther away. Stage an actual
        // room Elder on the west flank after the last AI drain, clear of ingress.
        crate::movement::relocate::relocate_creature(
            &mut runtime,
            *elder,
            view.effective_movement_cells(),
            &std::collections::BTreeSet::new(),
            MovementLocalPosition {
                x: centre.x - 2,
                ..centre
            },
        )
        .map_err(debug)?;
    }
    let elders: Vec<_> = elders(&runtime)
        .map_err(debug)?
        .into_iter()
        .map(|(_, at, _)| at.position())
        .collect();
    assert!(
        elders.iter().copied().any(in_step_range),
        "source STEP requires a current Elder within2, not merely the90s creator's15: {elders:?}"
    );
    Ok(())
}
