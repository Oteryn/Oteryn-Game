//! Permanent Winterlight slice. Prepare Premium, starter equipment and native positions.
//! The player obtains every quest item through the world commands.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::scenario::install_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use std::{sync::Arc, time::Instant};

#[test]
fn winterlight_solstice_through_base_outfit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "winterlight-solstice",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED winterlight-solstice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "winterlight_solstice", true).await?;
        let result = play(&h).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}

async fn play(h: &Harness) -> TestResult {
    let gather = super::quest_world_callbacks_fixtures::callback("authored-winterlight-gather")?;
    let mut start = gather.selector.position.ok_or("western bonfire")?;
    start.x += 1;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native policies")?;
    let world = super::questpc8_winterlight_fixtures::world()?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let entry = crate::content::NativeEntryStart {
        x: start.x.into(),
        y: start.y.into(),
        floor: -i16::from(start.floor),
    };
    let room = activated
        .qualified_room()
        .bundle_view(cells.clone(), frame, world.map_revision_digest(), entry)
        .ok_or("Winterlight Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut admitted = deps.admitted;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            super::quest_world_callbacks_fixtures::local(start),
        )
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &room, true);
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;

    // Includes refused fires without wood, the native guardian kill, exact base
    // unlock, disguise removal and a second claim with a fresh command id.
    Box::pin(super::questpc8_winterlight_fixtures::exercise(
        &mut owner,
        &mut admitted,
        h,
    ))
    .await?;

    assert_receipts(h, &gather.quest).await
}

async fn assert_receipts(h: &Harness, quest: &str) -> TestResult {
    // Read only changed tracks so a preserved gate is not counted as progress.
    let changes: Vec<(String, i64, i64, bool)> = sqlx::query_as(
        "SELECT t.key, t.previous, t.current_value, r.completes
         FROM game_character_quest_receipts r
         CROSS JOIN LATERAL unnest(r.track_keys, r.values_before, r.values_after)
             AS t(key, previous, current_value)
         WHERE r.character_id=encode($1,'hex')::uuid AND r.quest_key=$2
           AND t.previous <> t.current_value
         ORDER BY r.committed_character_revision LIMIT 14",
    )
    .bind(id(41).as_slice())
    .bind(quest)
    .fetch_all(&h.pool)
    .await?;
    let queen = oteryn_gameplay_quests::quest::death_objectives::load()?
        .iter()
        .find(|objective| objective.quest == quest)
        .ok_or("Winterlight Queen")?;
    let stage = &queen.stage;
    let branches =
        super::quest_world_callbacks_fixtures::callback("authored-winterlight-branches-1")?;
    let issued = &branches
        .storage
        .iter()
        .find(|gate| gate.track != *stage)
        .ok_or("branch issuance")?
        .track;
    let mut expected = vec![
        (stage, 0, 1, false),
        (stage, 1, 2, false),
        (stage, 2, 3, false),
    ];
    for fire in 1..=4 {
        expected.push((issued, fire - 1, fire, false));
        expected.push((stage, fire + 2, fire + 3, false));
    }
    expected.push((&queen.counter, 0, 1, false));
    expected.push((stage, 7, 8, true));
    assert_eq!(changes.len(), expected.len(), "{changes:?}");
    for ((key, before, after, completed), step) in changes.iter().zip(expected) {
        assert_eq!((key, *before, *after, *completed), step);
    }
    eprintln!("POSTGRES_WINTERLIGHT_ORDERED_RECEIPTS_PASS quest={}", quest);
    Ok(())
}
