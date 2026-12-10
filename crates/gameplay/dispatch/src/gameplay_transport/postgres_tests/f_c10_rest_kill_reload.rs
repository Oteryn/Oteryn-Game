//! C10 movement, rest and a creature kill feed the last-position checkpoint.
use super::*;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
use oteryn_protocol_oteryn::{
    CommandStatus,
    rest_status::{CAPABILITY_REST_STATUS_V1, COMMAND_TYPE_REST_STATUS_QUERY, RestStatus},
    world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    },
};
use std::sync::atomic::Ordering;

#[test]
fn stepping_into_rest_then_killing_outside_saves_both_soul_grants_for_reload() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("rest-kill-reload", || {
        let admin =
            crate::bestiary_postgres_harness::configured_admin().ok_or("PostgreSQL admin route")?;
        let rt = crate::bestiary_postgres_harness::runtime()?;
        let h = rt.block_on(Harness::create_with_admission_seed(
            admin,
            "f_c10_rest_kill",
            false,
            false,
        ))?;
        let _event_clock = test_clock::set(Schedule::default(), 0);
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(exercise(&h))));
        rt.block_on(h.cleanup())?;
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED stepping_into_rest_then_killing_outside_saves_both_soul_grants_for_reload"
        );
        Ok(())
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let request = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let (content, native_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = content.active().ok_or("native content")?;
    let native = active.native_gameplay().ok_or("native creature policies")?;
    let room = native_pin.qualified_room().clone();
    let (bytes, pins) = teleport_bundle();
    let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
        .map_err(debug)?;
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        native_pin.identity().server_artifact_digest(),
        native_pin.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (5, 0, 8),
    );
    let deps = Dependencies::with_content(
        pin.clone(),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    let (actor, session) = (deps.actor, admitted.game_session_id);
    let (placement, fence, _) = Box::pin(owner.initialize_first_entry(
        &request,
        session,
        request.operation().authorization.transport,
        actor,
    ))
    .await;
    assert_eq!(placement, FirstEntryOutcome::Positioned);
    admitted.first_entry = placement;
    admitted.item_fence = fence;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_REST_STATUS_V1,
            requires: &[],
        }],
        &[CAPABILITY_REST_STATUS_V1],
    )
    .ok_or("rest capability")?;
    let _clock = owner.freeze_owner_clock_for_test();
    let start = owner.owner_now().get();
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("live admitted actor")?;
        state
            .apply_owner_premium_transition(true, Some(u64::MAX))
            .map_err(debug)?;
        state
            .restore_bed_rest([97, 0, 0, 0], start)
            .ok_or("initial soul")?;
    }
    owner.states.resting_areas.install(session, actor, 7);
    assert!(!rest_query(&owner, &mut admitted).await?.inside_resting_area);
    step(&owner, &mut admitted, StepDirection::South).await?;
    assert_eq!(
        rest_query(&owner, &mut admitted).await?,
        RestStatus {
            inside_resting_area: true,
            streak: 7,
            health_multiplier: 2,
            mana_multiplier: 2,
            stamina: true,
            soul: true,
            food_remaining_ms: 0,
        }
    );

    // The framed step and query can already run a vitals cycle. Start this
    // cadence from a known zero after verifying the wire projection.
    owner.states.resting_areas.install(session, actor, 7);
    // https://www.tibiawiki.com.br/wiki/Soul_Points: one unpromoted soul every 120 s.
    for _ in 0..119 {
        assert_eq!(
            owner
                .states
                .resting_areas
                .cadence(session, actor, true, true, 2520, 120),
            (false, false)
        );
    }
    let rest = Box::pin(owner.tick_actor_vitals(actor, session, &admitted.continuity))
        .await
        .ok_or("rest grant vitals")?
        .1;
    assert_eq!(rest.soul, 98);

    owner
        .states
        .test_owner_time
        .store(start + 120_000_000, Ordering::Relaxed);
    step(&owner, &mut admitted, StepDirection::North).await?;
    assert_eq!(
        rest_query(&owner, &mut admitted).await?,
        RestStatus {
            streak: 7,
            ..RestStatus::default()
        }
    );
    owner.active_generation = Some(active);
    Box::pin(owner.admit_progression_session(&mut admitted)).await;
    assert!(
        owner.progression_binding(session).is_some(),
        "the kill uses the real XP settlement policy"
    );
    native
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;
    let target = Box::pin(super::qengine_kill_stories_fixtures::queue_death_at(
        &owner,
        &admitted,
        "oteryn:creature.rat",
        92,
        None,
        Some(crate::foundation::MovementLocalPosition {
            x: 4,
            y: 0,
            floor: 8,
        }),
    ))
    .await?;
    super::qengine_kill_stories_fixtures::drain_deaths(&owner, &admitted, &[target]).await?;
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("kill checkpoint fence")?;
    let xp = h
        .root
        .read_character_progression(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("durable kill XP")?;
    // The rat's 5 base XP goes through the active hunting policy before the
    // player's durable progression and soul window observe the reward.
    let (base, awarded): (i64, i64) = sqlx::query_as(
        "SELECT base_xp, xp_awarded FROM game_party_kill_xp_receipts
         JOIN game_party_kill_xp_members USING (death_key)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((base, awarded), (5, 15));
    assert_eq!((xp.level, xp.total_experience.get()), (1, awarded));
    Box::pin(owner.tick_actor_vitals(actor, session, &admitted.continuity)).await;
    owner
        .states
        .test_owner_time
        .store(start + 240_000_000, Ordering::Relaxed);
    let kill = Box::pin(owner.tick_actor_vitals(actor, session, &admitted.continuity))
        .await
        .ok_or("kill grant vitals")?
        .1;
    assert_eq!(
        (kill.health, kill.mana, kill.soul),
        (rest.health, rest.mana, 99)
    );

    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    assert_eq!(owner.write_due_last_positions(true).await, 0);
    let saved: (i32, i32, i32) = sqlx::query_as(
        "SELECT health,mana,rest[1] FROM game_character_last_positions WHERE character_id=$1::uuid",
    )
    .bind(crate::gameplay_transport::canonical_uuid(
        fence.character_id.as_bytes(),
    ))
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        saved,
        (i32::try_from(rest.health)?, i32::try_from(rest.mana)?, 99)
    );

    let restarted = Dependencies::with_content(
        pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut reloaded = restarted.owner(h, &authority);
    reloaded.movement_cells = (&cells).into();
    super::tutorial_vitals_fixture::admit(&reloaded, &restarted, &request).await?;
    {
        let runtime = restarted.runtime.lock().await;
        let states = reloaded.states.spell_states.lock().await;
        let restored = states
            .get(&runtime, restarted.actor, session)
            .ok_or("restored live actor")?
            .vitals();
        assert_eq!(
            (restored.health, restored.mana, restored.soul),
            (rest.health, rest.mana, 99)
        );
    }
    let mut restored_session = restarted.admitted;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    restored_session.item_fence = crate::gameplay_transport::item_fence_of(current);
    restored_session.first_entry = FirstEntryOutcome::Positioned;
    restored_session.continuity.selected_capabilities = admitted.continuity.selected_capabilities;
    let restored_status = reloaded
        .rest_status_page(
            restored_session,
            restored_session.continuity.next_command_id,
        )
        .await
        .ok_or("resting projection after admission reload")?;
    assert_eq!(
        RestStatus::decode(&restored_status),
        Some(RestStatus::default())
    );
    Ok(())
}

async fn step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    let (status, payload) = super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(direction),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_step_result(&payload).map_err(debug)?,
        StepDisposition::Moved
    );
    Ok(())
}

async fn rest_query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<RestStatus> {
    let command = admitted.continuity.next_command_id;
    let (status, payload) = super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        command,
        COMMAND_TYPE_REST_STATUS_QUERY,
        &[],
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    RestStatus::decode(&payload).ok_or_else(|| "rest status reply".into())
}
