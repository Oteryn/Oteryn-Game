//! Native-map slice. Prepare a starter backpack and shorten travel. The shared
//! route realizes the published leader spawn directly, without a Fire Bug.
use super::{
    Dependencies, FirstEntryOutcome, TestResult,
    classic_quests_fixtures::progress,
    fixture::{Harness, debug, id},
    full_world_support::{ChannelContentPin, EntityRef, NativeItemWeights},
    kill_reward_e2e_fixtures::scenario_thread,
    m39_bone_journey_fixtures::carried,
    prepare_current_session,
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::local,
    tower_defence_journey_fixtures as tower,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, reward_callbacks};
use std::{sync::Arc, time::Instant};

const NAME: &str = "tower_defence_native_reward_replay_slice";

#[test]
fn tower_defence_native_reward_replay_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = tower::world(native)?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(tower::START);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        active_pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("journey character fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice()).bind(client.as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;

    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    eprintln!("POSTGRES_CASE_STARTED {NAME}");

    // Refuse early entry, earn and surrender the parcel, pass the door,
    // kill the leader, report back and check every stage and reward.
    Box::pin(tower::exercise(&mut owner, &mut admitted, h, &authority)).await?;

    let parcel = reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/tower-defence-parcel")
        .ok_or("courier callback")?;
    let track = &parcel.storage.first().ok_or("courier track")?.track;
    let bunny = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find_map(|npc| {
                (runtime.npc_key(npc.actor) == Some(parcel.npc.as_str())).then_some(EntityRef {
                    identity: npc.actor.placement_identity(),
                    generation: npc.generation,
                })
            })
            .ok_or("Bunny after delivery")?
    };
    for (id, words) in [(613, "hail general"), (614, "mission"), (615, "password")] {
        let reply = talk_outcome(&mut owner, &mut admitted, bunny, id, words).await?;
        assert!(!reply.conversation.is_some_and(|c| {
            c.lines
                .iter()
                .any(|line| line.contains("Here is your reward"))
        }));
    }
    assert_eq!(progress(&owner, &admitted, &authority, track).await?, 5);
    assert_eq!(carried(h, 140).await?, 0);
    for arrow in [761, 762, 763, 774] {
        assert_eq!(carried(h, arrow).await?, 50);
    }
    Ok(())
}
