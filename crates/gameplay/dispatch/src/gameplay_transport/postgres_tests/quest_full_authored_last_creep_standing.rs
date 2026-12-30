//! Prepare only the native arena, starting position, starter bag and event clock.
//! The competitive fixture earns the tool, all eight forms, ring and box on the wire.
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, FirstEntryOutcome, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_quests::quest::last_creep_native::{QUEST, document};
use std::time::Instant;

#[test]
fn last_creep_standing_through_box_delivery_slice_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_quest_reward(admin, "last_creep_journey", true).await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let world = super::m23_last_creep_fixtures::world(native)?;
    let marker = document()?.start;
    let origin = local(oteryn_gameplay_quests::quest::world_callbacks::Position {
        x: marker.x + 1,
        ..marker
    });
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &room, true);
    owner.reset_epoch = 1;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    super::seasonal_callbacks_fixtures::seed(
        &mut owner,
        h,
        oteryn_gameplay_world_change::seasonal::LAST_CREEP,
        true,
    )
    .await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    super::competitive_notices::exercise(&owner, h, admitted.game_session_id).await?;
    Box::pin(super::m23_last_creep_fixtures::exercise(
        &mut owner,
        &mut admitted,
        h,
        true,
        super::m23_last_creep_fixtures::TrialScenario::Winner,
    ))
    .await?;

    // The shared journey checks each portal in sequence and the final claim tracks.
    let intake: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(QUEST)
    .bind(&document()?.forms.first().ok_or("first disguise")?.previous)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(intake, 1);
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2",
    ).bind(id(40).as_slice()).bind("oteryn:achievement/master_shapeshifter").fetch_all(&h.pool).await?;
    assert_eq!(achievements, ["oteryn:achievement/master_shapeshifter"]);
    assert_eq!(carried(h, 12251).await?, 1);
    assert_eq!(carried(h, 907).await?, 1);
    assert_eq!(carried(h, 12057).await?, 1);
    for prize in [3178, 3053, 3079] {
        assert_eq!(carried(h, prize).await?, 0, "unopened box granted {prize}");
    }
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let (command, payload, result) = super::m23_last_creep_fixtures::exchange_carried(
        "oteryn:item.tibia.i12057",
        &owner,
        &mut admitted,
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed);
    let (end, replay, _) =
        super::rust_lottery_fixtures::exchange(&owner, admitted, command, &payload, None, None)
            .await?;
    assert_eq!(replay, UseDisposition::Committed);
    let (_, refused, _) = super::rust_lottery_fixtures::exchange(
        &owner,
        end,
        end.continuity.next_command_id,
        &payload,
        None,
        None,
    )
    .await?;
    assert_ne!(refused, UseDisposition::Committed);
    assert_eq!(carried(h, 12057).await?, 0);
    let plans: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT r.plan FROM game_quest_reward_sources r JOIN game_quest_callback_consumptions c
         USING(character_id,cause_id,cause_ordinal,transition_key)
         WHERE r.plan->>'carried_item'='oteryn:item.tibia.i12057'
         AND convert_from(c.proof,'UTF8')::jsonb->'reward_callback'=r.plan",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(plans.len(), 1);
    let draw = plans[0]["reward_percentile"]
        .as_u64()
        .ok_or("missing draw")?;
    let callback = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == plans[0]["key"])
        .ok_or("open box")?;
    let mut outcomes = std::collections::BTreeSet::new();
    for index in 0..callback.reward_draws() {
        let prize = callback
            .reward_for_percentile(u8::try_from(index)?)
            .ok_or("missing prize")?;
        outcomes.insert((prize.item.as_str(), prize.count));
    }
    let mut expected = (4..=16)
        .map(|n| ("oteryn:item.tibia.i3178", n))
        .collect::<std::collections::BTreeSet<_>>();
    expected.insert(("oteryn:item.tibia.i3053", 1));
    assert_eq!(outcomes, expected);
    let reward = callback
        .reward_for_percentile(u8::try_from(draw)?)
        .ok_or("invalid draw")?;
    assert_eq!(plans[0]["give"], serde_json::to_value(reward)?);
    for prize in [3178, 3053, 3079] {
        let selected = reward.item == format!("oteryn:item.tibia.i{prize}");
        assert_eq!(
            carried(h, prize).await?,
            if selected { i64::from(reward.count) } else { 0 }
        );
    }
    Ok(())
}

async fn carried(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?)
}
