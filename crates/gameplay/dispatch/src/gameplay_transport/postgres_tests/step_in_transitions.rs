use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{callback, local, wire, world_cells};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{ChannelRuntimeV1, GameSessionId, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_quests::quest::{loader, world_callbacks::Position};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};

#[test]
fn step_in_north_temple_ramp_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("north-temple-ramp", || {
        exercise("marapur-north-temple-ramp", false)
    })
}

#[test]
fn step_in_counterspell_passage_and_occupied_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("counterspell-barrier", || {
        for eligible in [false, true] {
            exercise("shattered-isles-energy-barrier-32576", eligible)?;
        }
        Ok(())
    })
}

fn exercise(name: &str, eligible: bool) -> TestResult {
    let callback = callback(name)?;
    let source = callback.selector.position.ok_or("StepIn source")?;
    let landing = callback.failure_teleport;
    let (origin, direction) = if landing.is_some() {
        (
            Position {
                x: source.x + 1,
                ..source
            },
            StepDirection::West,
        )
    } else {
        (
            Position {
                x: source.x - 1,
                ..source
            },
            StepDirection::East,
        )
    };
    let expected = callback
        .teleport
        .or(landing.filter(|_| !eligible))
        .unwrap_or(source);
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "qstep_step_in", false, false).await?;
        prepare_current_session(&h).await?;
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
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let world = if let Some(binding) = &callback.selector.native {
            let destination = callback.teleport.ok_or("ramp landing")?;
            let native_landing = Position {
                y: source.y - 1,
                floor: destination.floor,
                ..source
            };
            // Ground, retained border slot, and the native north-ramp item.
            assert_eq!(binding.ordinal, 2);
            world_cells(
                &callback,
                source,
                100,
                1,
                &[],
                &[],
                Some((native, &[(source, u32::from(binding.appearance))])),
                &[native_landing],
            )?
        } else {
            world_cells(&callback, source, 100, 1, &[], &[], None, &[])?
        };
        let cells = world.movement_cells(activated.qualified_room().movement_cells())?;
        let frame = activated.frame_binding().digest();
        let origin = local(origin);
        deps.combat_room = Some(
            activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    NativeEntryStart {
                        x: origin.x,
                        y: origin.y,
                        floor: origin.floor,
                    },
                )
                .ok_or("qualified StepIn bundle room")?,
        );
        let server = generation.identity().server_artifact_digest();
        let client = generation.identity().client_artifact_digest();
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            server,
            client,
            frame,
            world.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime.initialize_first_entry_position(deps.actor)?;
        if let Some(landing) = landing {
            let other = GameSessionId::decode(&id(51)).map_err(debug)?;
            let reserved = runtime.reserve_fresh_session(other).map_err(debug)?;
            let other = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime.initialize_pinned_test_position(other, local(landing))?;
        }
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(std::sync::Arc::new(
            loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence")?
            .ok_or("character fence")?;
        admitted.item_fence = Some(fence.item_fence());

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
            .bind(server.as_slice()).bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;
        if eligible {
            let guard = callback.storage.first().ok_or("Counterspell guard")?;
            let inserted = sqlx::query(
                "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
                 SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(&guard.track)
            .bind(&callback.quest)
            .bind(guard.minimum)
            .execute(&h.pool)
            .await?;
            assert_eq!(inserted.rows_affected(), 1);
        }
        let before = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await?;
        let command = admitted.continuity.next_command_id;
        let response = wire(
            &owner,
            &mut admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&response).map_err(debug)?,
            StepDisposition::Moved
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)?
                .position(),
            local(expected)
        );
        let after = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await?;
        assert_eq!(before, after);
        Ok(())
    })
}
