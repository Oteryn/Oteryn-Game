//! Slice: the opening torches and heavy crate have no bound quest actions.
//! Place the two NPCs within speaking distance, without granting any progress.
use super::classic_quest_native_fixtures::{p, use_object, walkable};
use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session, scenario_thread};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::planegazer_finale as finale;
use oteryn_protocol_oteryn::character_info::CharacterTitle;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::time::Instant;

#[test]
fn unstarted_quest_refuses_testimony_and_planegazer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async |admin| {
        let start = Instant::now();
        let h =
            Harness::create_with_admission_seed(admin, "opticording_slice", true, false).await?;
        let result = scenario(&h).await;
        h.cleanup().await?;
        result?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED opticording_slice duration={:?}",
            start.elapsed()
        );
        Ok(())
    })
}

fn required_level() -> TestResult<u32> {
    for (_, document) in
        oteryn_gameplay_quests::quest::authored_bindings::compiled_quest_documents()
    {
        if !document.contains(finale::QUEST) {
            continue;
        }
        let shard: serde_json::Value = serde_json::from_str(document)?;
        for row in shard["records"].as_array().ok_or("quest records")? {
            let definition = &row["definition"];
            if definition["identity"]["key"] == finale::QUEST {
                assert_eq!(definition["requirements"]["premium"], true);
                return Ok(serde_json::from_value(
                    definition["requirements"]["min_level"].clone(),
                )?);
            }
        }
    }
    Err("missing Opticording definition".into())
}

async fn scenario(h: &Harness) -> TestResult {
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
    // Ab'Dendriel forge entrance, content/world/placements/region-z08-x127-y123.b3.
    // Stand outside between the torch bearers, facing the secret passage.
    let start = p(32680, 31608, 8);
    let tile = |x, y| TilePos {
        x,
        y,
        floor: start.floor,
    };
    let map = super::source_world_crop::compiled_region(
        tile(32679, 31607),
        tile(32681, 31609),
        tile(start.x, start.y),
        generation.native_gameplay().ok_or("native")?,
    )?;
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
        8,
    )?;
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
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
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
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
        start
    );
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        required_level()?,
    )
    .await?;
    let passage = p(32679, 31608, 8);
    assert!(!walkable(&owner, passage));
    for (pos, appearance) in [(p(32679, 31607, 8), 2942), (p(32679, 31609, 8), 19080)] {
        let map = owner.bundle_map().ok_or("forge map")?;
        let cell = map
            .overlay
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .ok_or("torch tile")?;
        let ordinal = u8::try_from(cell.ids().len().checked_sub(1).ok_or("torch")?)?;
        let entry = map
            .facts
            .base_entry(
                tile(pos.x, pos.y),
                ordinal,
                cell.ids()[usize::from(ordinal)],
            )
            .ok_or("torch facts")?;
        assert_eq!(entry.appearance_id, appearance);
        let outcome = use_object(&mut owner, &mut admitted, pos, ordinal).await?;
        eprintln!("torch {appearance} {outcome:?}");
        assert_eq!(outcome, UseDisposition::NothingToUse);
        assert!(!walkable(&owner, passage));
    }
    super::classic_quest_native_fixtures::expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::West,
        StepDisposition::Blocked,
    )
    .await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
        start
    );
    let catalogue = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    assert!(
        catalogue
            .transition(finale::COMPLETE)
            .is_some_and(|t| t.quest == finale::QUEST && t.completes)
    );
    for key in [finale::READY, finale::CLAIMED] {
        assert_eq!(
            catalogue.track(key).ok_or("missing finale track")?.initial,
            0
        );
    }
    let [chest, planestrider] = install(
        &owner,
        &admitted,
        ["oteryn:npc.mysterious_ornate_chest", finale::NPC],
    )
    .await?;
    // Fandom's first testimony needs all five visions. Even the correct
    // final conversation, repeated in full, cannot substitute for the fight.
    let report = ["hi", "no", "yes", "no", "yes", "yes", "yes"];
    let mut command = 1000;
    for (npc, words) in [
        (chest, &["hi", "Zathroth"][..]),
        (planestrider, &report[..]),
        (planestrider, &report[..]),
    ] {
        for word in words {
            let lines = talk(&mut owner, &admitted, npc, command, word).await?;
            assert!(!lines.iter().any(|line| line.contains("Planegazer")));
            command += 1;
        }
        for key in [finale::READY, finale::CLAIMED] {
            assert_eq!(progress(&owner, &admitted, &authority, key).await?, 0);
        }
        let (completed, titled, rewarded): (bool, bool, bool) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
             AND completed_character_revision IS NOT NULL),
             EXISTS(SELECT 1 FROM game_character_titles
             WHERE character_id=encode($1,'hex')::uuid AND title=$3),
             EXISTS(SELECT 1 FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($4,'hex')::uuid) c
             JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND
             i.definition_production_key IN ('oteryn:item.tibia.i19063','oteryn:item.tibia.i33330'))",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(finale::QUEST)
        .bind(i16::from(CharacterTitle::Planegazer.id()))
        .bind(id(42).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(!completed && !titled && !rewarded);
    }
    Ok(())
}
