//! Slice through arrival. No physical game callback follows the ferry yet.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    prepare_current_session,
    quest_world_callbacks_fixtures::{callback, local, wire},
    questpc8_mystery_geometry_fixtures::arrive,
};
use crate::content::NativeEntryStart;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn festival_round_trip_requires_arrival_and_preserves_score() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "orcsoberfest_round_trip", false, false)
            .await?;
        scenario_thread::with_fixture(h, async move |h| exercise(h).await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED orcsoberfest_round_trip duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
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
    let ferry = callback("orcsoberfest/ferry")?;
    let policy = oteryn_gameplay_quests::quest::world_callbacks::event_minigames::policy(&ferry)?
        .ok_or("festival policy")?;
    let back = callback("orcsoberfest/return")?;
    let start = back.teleport.ok_or("Thais landing")?;
    let island = ferry.teleport.ok_or("island landing")?;
    let exit = back.selector.position.ok_or("return tile")?;
    let sites = [ferry.selector.position.ok_or("ferry tile")?, island, exit];
    let track = &ferry.storage.first().ok_or("arrival")?.track;
    let world = super::qc_pinned_world::crop(native, start, &sites)?;
    let origin = local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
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
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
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
        16,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    let journal_index = journal
        .content
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == ferry.quest)
        .ok_or("festival journal")?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest log")?,
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    let date = "2026-10-09";
    // Seed the active reset pointer; the normal fenced STEP writes the score and journal.
    sqlx::query(
                "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) \
                 VALUES(encode($1,'hex')::uuid,1,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1, \
                 ($7::text || ' 10:00 Europe/Berlin')::timestamptz,'2026-10')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(world.base().digest().as_slice())
            .bind(crate::map::overlay::map_revision(world.base()))
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice())
            .bind(date)
            .execute(&h.pool)
            .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    owner.reset_epoch = 1;
    // Prepare the island approach only for the out-of-order attempt.
    arrive(
        &owner,
        &admitted,
        TilePos {
            x: exit.x,
            y: exit.y - 1,
            floor: exit.floor,
        },
    )
    .await?;
    use StepDirection::{East, North, South};
    #[derive(Clone, Copy, Debug)]
    enum Trip {
        PrematureReturn,
        FirstBoarding,
        Return,
        Reboard,
    }
    for (trip, directions, expected) in [
        (Trip::PrematureReturn, &[South][..], exit),
        (Trip::FirstBoarding, &[South], island),
        (Trip::Return, &[North, North, North, East], start),
        (Trip::Reboard, &[South], island),
    ] {
        if matches!(trip, Trip::FirstBoarding) {
            arrive(
                &owner,
                &admitted,
                TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .await?;
        }
        for &direction in directions {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(2))
                .ok_or("movement clock")?;
            let command = admitted.continuity.next_command_id;
            let payload = encode_step_intent(direction);
            let reply = wire(
                &owner,
                &mut admitted,
                command,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload.clone(),
            )
            .await?;
            assert_eq!(
                decode_step_result(&reply).map_err(debug)?,
                StepDisposition::Moved,
                "{trip:?}"
            );
            if matches!(trip, Trip::FirstBoarding) {
                assert_eq!(
                    wire(
                        &owner,
                        &mut admitted,
                        command,
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        payload
                    )
                    .await?,
                    reply
                );
            }
        }
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            local(expected),
            "{trip:?}"
        );
        let scores: Vec<(String, serde_json::Value)> = sqlx::query_as(
            "SELECT season_start::text, score FROM game_event_minigame_scores WHERE event_key=$1",
        )
        .bind(&policy.event)
        .fetch_all(&h.pool)
        .await?;
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        if matches!(trip, Trip::PrematureReturn) {
            assert!(scores.is_empty());
            assert!(state.tracks().get(track).is_none_or(|value| *value == 0));
        } else {
            assert_eq!(state.tracks().get(track), Some(&1));
            assert_eq!(
                scores,
                vec![(
                    date.to_owned(),
                    serde_json::json!({
                        "joined": true,
                        "entry_points": 0,
                        "festive_points": 0,
                        "activities": {},
                        "feast": null
                    })
                )]
            );
        }
    }
    use oteryn_protocol_oteryn::quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    };
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1],
    )?;
    let command = admitted.continuity.next_command_id;
    let response = wire(
        &owner,
        &mut admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&response).map_err(debug)?.view else {
        return Err("festival quest log list".into());
    };
    assert_eq!(
        entries
            .iter()
            .find(|entry| usize::try_from(entry.quest_index).ok() == Some(journal_index))
            .map(|entry| entry.completed),
        Some(false),
    );
    Ok(())
}
