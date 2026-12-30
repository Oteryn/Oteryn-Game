//! Grimvale marks on the actual paced STEP owner and fenced Character deadline writer.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{ChannelRuntimeV1, CharacterId, CharacterLease, NodeId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::sync::atomic::Ordering::Relaxed;

#[test]
fn grimvale_glowing_marks_paced_step_keeps_independent_reuse_deadlines() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("grimvale-glowing-marks", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "grimvale_glowing_marks", false, false)
                    .await?;
            let result = scenario(&h).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn scenario(h: &Harness) -> TestResult {
    use super::quest_world_callbacks_fixtures::{local, world_with_extra};
    let heal = Position {
        x: 33430,
        y: 31537,
        floor: -11,
    };
    let haste = Position {
        x: heal.x + 1,
        ..heal
    };
    let callback: Callback = serde_json::from_value(serde_json::json!({
        "key": "oteryn:quest-callback/grimvale-marks-fixture",
        "quest": "oteryn:quest.grimvale_quest",
        "trigger": "step_in",
        "selector": {"position": heal, "appearance": 22076},
        "reversible": false, "passages": [], "storage": [], "offerings": [],
        "return_on_failure": false,
        "sources": ["crystalserver:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/grimvale/movements_strangely_glowing_mark.lua:1-35"]
    }))?;
    let world = world_with_extra(&callback, heal, 22076, 1, &[(haste, 22077)], &[22077], None)?;
    prepare_current_session(h).await?;
    h.root.set_test_quest_clock(1_000)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let origin = local(Position {
        x: heal.x - 1,
        ..heal
    });
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                activated.frame_binding().digest(),
                world.map_revision_digest(),
                NativeEntryStart {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
            )
            .ok_or("bundle room")?,
    );
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&super::fixture::id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let session = deps.admitted.game_session_id;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            session,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    owner.states.test_owner_time.store(1, Relaxed);
    deps.initialize(&owner).await;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, deps.actor, session)
            .ok_or("actor state")?;
        state.health = 1;
    }
    let map = owner.bundle_map().ok_or("bundle map")?;
    let deadlines = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT deadline_second FROM game_character_step_in_reuse
             WHERE character_id=encode($1,'hex')::uuid ORDER BY reuse_key LIMIT 3",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_all(&h.pool)
        .await
    };
    super::first_step_statics::load_first_step_statics(&owner)?;
    for (direction, expected_effects, expected_deadlines) in [
        (StepDirection::East, 1, &[1060][..]),
        (StepDirection::East, 2, &[1060, 1060][..]),
        (StepDirection::West, 2, &[1060, 1060][..]),
        (StepDirection::East, 2, &[1060, 1060][..]),
    ] {
        owner.states.test_owner_time.fetch_add(1_000_000, Relaxed);
        assert_eq!(
            owner
                .paced_step(deps.actor, session, direction)
                .await
                .0
                .disposition,
            StepDisposition::Moved
        );
        // STEP may acknowledge the tile before its publication applies the mark.
        assert!(
            crate::gameplay_transport::within_operation(
                tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
                owner.settle_step_publications(deps.actor, session),
            )
            .await?,
            "glowing mark publication must settle"
        );
        assert_eq!(map.facts.movement_effects_since(0).len(), expected_effects);
        assert_eq!(deadlines().await?, expected_deadlines);
    }
    {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, deps.actor, session)
            .ok_or("actor state")?;
        assert_eq!(state.health, 251.min(state.character_facts().max_health));
        assert_eq!(
            state.conditions.active_speed_delta(owner.owner_now().get()),
            90
        );
    }
    h.root.advance_test_quest_clock(60)?;
    owner.states.test_owner_time.fetch_add(60_000_000, Relaxed);
    assert_eq!(
        owner
            .paced_step(deps.actor, session, StepDirection::West)
            .await
            .0
            .disposition,
        StepDisposition::Moved
    );
    assert_eq!(deadlines().await?, [1060, 1060]);
    h.root.advance_test_quest_clock(1)?;
    for direction in [StepDirection::West, StepDirection::East] {
        owner.states.test_owner_time.fetch_add(1_000_000, Relaxed);
        assert_eq!(
            owner
                .paced_step(deps.actor, session, direction)
                .await
                .0
                .disposition,
            StepDisposition::Moved
        );
    }
    assert_eq!(deadlines().await?, [1060, 1121]);
    assert_eq!(map.facts.movement_effects_since(0).len(), 3);
    Ok(())
}
