//! C10 committed kill XP, live soul hook, and the transport vitals cadence.
use super::*;
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::soul_kill_live::soul_hook;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_simulation_determinism::ExactI64;
use std::sync::atomic::Ordering;

#[test]
fn exact_level_experience_opens_the_kill_soul_window_and_replay_cannot_renew_it() -> TestResult {
    run_cadence(
        false,
        "exact_level_experience_opens_the_kill_soul_window_and_replay_cannot_renew_it",
    )
}

#[test]
fn promoted_premium_kill_cadence_credits_one_soul_every_fifteen_seconds_up_to_cap() -> TestResult {
    run_cadence(
        true,
        "promoted_premium_kill_cadence_credits_one_soul_every_fifteen_seconds_up_to_cap",
    )
}

fn run_cadence(promoted: bool, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c10_kill", true, false).await?;
        let result = exercise(&h, promoted).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn exercise(h: &Harness, promoted: bool) -> TestResult {
    prepare_current_session(h).await?;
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
        (5, 0, 8),
    );
    let deps = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        assert_eq!(
            crate::gameplay_transport::actor_spell::qualified_protection_zone(
                &mut runtime,
                owner.movement_cells(),
                actor
            ),
            Some(false)
        );
    }
    if promoted {
        use crate::durability::npc_purchase::PurchaseOutcome;
        use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
        let fence = owner
            .current_quest_fence_durable(session)
            .await?
            .ok_or("promotion fence")?;
        let purchase = super::atelier_fixtures::fixture::prepare(h).await?;
        let gate =
            SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
        let outcome = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &gate)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, PurchaseOutcome::Committed(_)),
            "{outcome:?}"
        );
    }
    owner.admit_promotion(session, None).await.map_err(debug)?;
    deps.initialize(&owner).await;
    let initial_soul = if promoted { 198 } else { 97 };
    let _clock = owner.freeze_owner_clock_for_test();
    let start = owner.owner_now().get();
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("initial actor")?;
        state
            .apply_owner_promotion_transition(promoted, promoted, promoted.then_some(u64::MAX))
            .map_err(debug)?;
        assert_eq!(
            state.character_facts().max_soul,
            if promoted { 200 } else { 100 }
        );
        state
            .restore_bed_rest([initial_soul, 0, 0, 0], start)
            .ok_or("initial soul")?;
    }
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("current XP fence")?;
    let mut below = super::fixture::xp_request(91)?;
    below.amount = ExactI64::new(49);
    let below = h
        .root
        .commit_character_experience(&authority, &h.node, fence, below)
        .await
        .map_err(debug)?;
    let ExperienceCommitOutcome::Committed(ref award) = below else {
        return Err("expected a new durable award".into());
    };
    assert_eq!(
        (award.level_before, award.experience_awarded.get()),
        (50, 49)
    );
    owner.states.soul_kills.mark(soul_hook(&below));
    Box::pin(owner.tick_actor_vitals(actor, session, &deps.admitted.continuity)).await;
    assert_eq!(
        live_soul(&owner, actor, session).await?,
        (initial_soul, false)
    );

    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("successor XP fence")?;
    let mut threshold = super::fixture::xp_request(92)?;
    threshold.amount = ExactI64::new(50);
    let committed = h
        .root
        .commit_character_experience(&authority, &h.node, fence, threshold.clone())
        .await
        .map_err(debug)?;
    let ExperienceCommitOutcome::Committed(ref award) = committed else {
        return Err("expected a new threshold award".into());
    };
    assert_eq!(
        (award.level_before, award.experience_awarded.get()),
        (50, 50)
    );
    owner.states.soul_kills.mark(soul_hook(&committed));
    Box::pin(owner.tick_actor_vitals(actor, session, &deps.admitted.continuity)).await;
    assert_eq!(
        live_soul(&owner, actor, session).await?,
        (initial_soul, true)
    );

    // https://www.tibiawiki.com.br/wiki/Soul_Points specifies a four-minute window
    // starting at XP >= level, with gains every 120 s or 15 s. Crystal 201189f8
    // data/XML/vocations.xml:36,91 pins the corresponding druid caps at 100 and 200.
    let schedule: &[(u64, (u32, bool))] = if promoted {
        &[
            (14_999_999, (198, true)),
            (15_000_000, (199, true)),
            (29_999_999, (199, true)),
            (30_000_000, (199, true)),
            (30_000_001, (200, true)),
            (45_000_001, (200, true)),
            (240_000_000, (200, false)),
        ]
    } else {
        &[
            (119_999_999, (97, true)),
            (120_000_000, (98, true)),
            (240_000_000, (99, false)),
        ]
    };
    for &(offset, expected) in schedule {
        use crate::foundation::MovementLocalPosition;
        // Hold the second promoted hunting tick in the protection zone until exit.
        let y = match offset {
            30_000_000 => Some(1),
            30_000_001 => Some(0),
            _ => None,
        };
        if let Some(y) = y {
            super::qengine_kill_stories_fixtures::move_actor(
                &owner,
                actor,
                MovementLocalPosition { x: 5, y, floor: 8 },
            )
            .await?;
        }
        owner
            .states
            .test_owner_time
            .store(start + offset + 1, Ordering::Relaxed);
        Box::pin(owner.tick_actor_vitals(actor, session, &deps.admitted.continuity)).await;
        assert_eq!(
            live_soul(&owner, actor, session).await?,
            expected,
            "elapsed {offset} µs"
        );
    }
    let replay = h
        .root
        .commit_character_experience(&authority, &h.node, fence, threshold)
        .await
        .map_err(debug)?;
    assert_eq!(
        replay,
        ExperienceCommitOutcome::AlreadyCommitted(award.clone())
    );
    owner.states.soul_kills.mark(soul_hook(&replay));
    Box::pin(owner.tick_actor_vitals(actor, session, &deps.admitted.continuity)).await;
    assert_eq!(
        live_soul(&owner, actor, session).await?,
        (if promoted { 200 } else { 99 }, false)
    );
    let saved = h
        .root
        .read_character_progression(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("durable XP")?;
    assert_eq!((saved.level, saved.total_experience.get()), (50, 1099));
    Ok(())
}

async fn live_soul(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(u32, bool)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, actor, session)
        .ok_or("observed actor")?;
    Ok((state.vitals().soul, state.soul_window().is_some()))
}
