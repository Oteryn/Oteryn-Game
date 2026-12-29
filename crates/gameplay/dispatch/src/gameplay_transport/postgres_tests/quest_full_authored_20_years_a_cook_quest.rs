//! Prepare Premium, an empty backpack and travel between distant sites on the pinned map.
//! Cook's exercise drives Cheaty through the first breeding ground entry, checking
//! each stage, premature uses, both controller tiles and a refused reward replay.
use super::cook_journey_fixtures as cook;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::qengine_voucher_stories_fixtures::mask;
use super::questpc8_authored_programmes_fixtures::step;
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::{loader, log};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::time::Instant;

#[test]
fn cook_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        cook::NAME,
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_appearance(admin, "cookfull").await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED cook_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let start = cook::START;
    let map = cook::world(generation.native_gameplay().ok_or("native")?)?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    deps.runtime
        .lock()
        .await
        .use_classic_creature_deaths()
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
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    let quests = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            log::loader::load_embedded_quest_log(&quests)?.content,
        )
        .ok_or("Cook journal")?,
    );
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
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
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    Box::pin(cook::exercise(&mut owner, &mut admitted, h)).await?;

    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/20_years_a_cook_journey.json"
    ))?;
    let quest = &bindings["quests"][0];
    let stages = quest["stages"].as_array().ok_or("Cook stages")?;
    let destination = |key: &str| -> TestResult<Position> {
        let stage = stages
            .iter()
            .find(|s| s["key"] == key)
            .ok_or("Cook passage")?;
        Ok(serde_json::from_value(
            stage["trigger"]["callback"]["teleport"].clone(),
        )?)
    };

    // Walk straight back out, then verify that both earlier passages remain open.
    for (key, direction) in [
        ("s7-exit", StepDirection::South),
        ("s6-enter", StepDirection::West),
        ("s6-exit", StepDirection::South),
        ("s2-enter", StepDirection::East),
        ("s2-return", StepDirection::South),
    ] {
        let approach = match key {
            "s6-enter" => Some(destination("s6-exit")?),
            "s2-enter" => Some(destination("s2-return")?),
            _ => None,
        };
        if let Some(Position { x, y, floor }) = approach {
            arrive(&owner, &admitted, TilePos { x, y, floor }).await?;
        }
        let command = admitted.continuity.next_command_id;
        step(&mut owner, &mut admitted, command, direction).await?;
        assert_eq!(at(&owner, &admitted).await?, destination(key)?, "{key}");
    }
    mask(&owner, &admitted, "oteryn:outfit.draccoon_herald", 0).await?;
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(quest["quest"].as_str().ok_or("Cook key")?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completed, 1);
    Ok(())
}
