//! The playable prefix ends at the east landing, before the painting supplies.
//! Prepare Premium, promotion, blessings, level and a purchased flower. Shorten
//! only the walk from the Temporal Tides arrival pad to the western lion.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread::{run_async_with_stack, with_fixture},
    qengine_m03_use_fixtures as machine,
    quest_world_callbacks_fixtures::{input_item, local},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, connection::FirstEntryOutcome,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{Callback, Offering, Position, resolved_callbacks},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};

#[test]
fn time_machine_then_white_silk_flower_passage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "anniversary_passage", false, false).await?;
        with_fixture(h, journey).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED anniversary_passage duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let entry = machine::callback()?;
    let level = entry.minimum_level.ok_or("machine level")?;
    let requirements = entry
        .character_requirements
        .as_ref()
        .ok_or("machine requirements")?;
    assert!(requirements.promoted && requirements.premium);
    // Opening the authority refuses a promotion without its paid NPC receipt
    // (npc_purchase/recovery.rs), so the prepared purchase follows it.
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_promotions(character_id,purchase_occurrence_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(id(91).as_slice())
    .execute(&mut *tx)
    .await?;
    for blessing in &requirements.blessings {
        sqlx::query(
            "INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
                     VALUES(encode($1,'hex')::uuid,$2,'anniversary-passage')",
        )
        .bind(id(41).as_slice())
        .bind(blessing)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = machine::world(native)?;
    let start = local(Position {
        x: world.start().x,
        y: world.start().y,
        floor: world.start().floor,
    });
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);
    let mut player = deps.admitted;
    let session = player.game_session_id;
    owner.admit_premium(id(40), session);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    player.first_entry = FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    player.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("USE capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut player).await;
    owner.admit_quest_session(&player).await;
    deps.initialize(&owner).await;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &player, &authority, level).await?;
    owner.refresh_quest_session(session, false).await;
    let actor = player.runtime_actor.ok_or("admitted actor")?;
    let target = |callback: &Callback| -> TestResult<_> {
        let selector = callback.selector.native.as_ref().ok_or("native selector")?;
        let Position { x, y, floor } = selector.position;
        Ok((TilePos { x, y, floor }, selector.ordinal))
    };
    let (at, ordinal) = target(&entry)?;
    let machine = object_target(&owner, at, ordinal)?;
    assert_eq!(
        use_target(&mut owner, &mut player, 1, &machine).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        super::full_world_support::position(&owner, actor).await?,
        local(entry.teleport.ok_or("Temporal Tides")?)
    );
    assert_progress(h, &entry, 1).await?;

    let callbacks = resolved_callbacks(loaded.catalogue())?;
    let mut lions: Vec<_> = callbacks
        .iter()
        .filter(|c| c.quest == entry.quest && c.key.contains("/lion-statue-"))
        .collect();
    lions.sort_by_key(|c| c.selector.position.map(|p| p.x));
    let [west, east] = lions.as_slice() else {
        return Err("paired lion statues".into());
    };
    let approach = east.teleport.ok_or("west landing")?;
    super::l6_native_signs_fixtures::relocate(&owner, actor, session, approach).await?;
    let (at, ordinal) = target(west)?;
    let statue = object_target(&owner, at, ordinal)?;
    assert_eq!(
        use_target(&mut owner, &mut player, 2, &statue).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        super::full_world_support::position(&owner, actor).await?,
        local(approach)
    );
    assert_progress(h, &entry, 1).await?;

    let [flower] = west.present.as_slice() else {
        return Err("white silk flower requirement".into());
    };
    let item = flower
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("flower appearance")?
        .parse()?;
    let current = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("flower fence")?;
    input_item(
        &owner,
        current.item_fence(),
        &Offering {
            position: approach,
            item: flower.item.clone(),
            count: flower.count,
        },
        610,
        true,
    )
    .await?;
    // Replay the identical command. Only one crossing can earn a receipt.
    for _ in 0..2 {
        assert_eq!(
            use_target(&mut owner, &mut player, 3, &statue).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            super::full_world_support::position(&owner, actor).await?,
            local(west.teleport.ok_or("east landing")?)
        );
        assert_eq!(
            super::m39_bone_journey_fixtures::carried(h, item).await?,
            i64::from(flower.count)
        );
        assert_progress(h, &entry, 2).await?;
    }
    Ok(())
}

async fn assert_progress(h: &Harness, entry: &Callback, receipts: i64) -> TestResult {
    let [stage] = entry.storage.as_slice() else {
        return Err("entry progress".into());
    };
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2),
         count(*), count(*) FILTER (WHERE completes) FROM game_character_quest_receipts WHERE quest_key=$1"
    )
    .bind(&entry.quest)
    .bind(&stage.track)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, (stage.set, receipts, 0));
    Ok(())
}
