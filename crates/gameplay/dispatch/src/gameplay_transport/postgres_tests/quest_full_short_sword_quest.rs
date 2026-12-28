//! The dock notebook itself pays Amber. No quest flags or exchange items are seeded.
use super::annihilator_route_fixtures::use_target;
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::quest_catalogue_chests_fixtures::{CatalogueChest, cases_including};
use super::{ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection,
};
use std::time::Instant;

#[test]
fn short_sword_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "short_sword_full_journey",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "short_sword_journey", false, false)
                        .await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED short_sword_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let quest = serde_json::from_str::<serde_json::Value>(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let definition = &quest["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .find(|row| row["definition"]["identity"]["key"] == "oteryn:quest.short_sword_quest")
        .ok_or("Short Sword Quest")?["definition"];
    let claim = definition["claims"][0]["key"]
        .as_str()
        .ok_or("notebook claim")?;
    let cases = cases_including(|key| key == claim)?;
    let chest = cases
        .iter()
        .find(|case| case.claim == claim && case.servable)
        .ok_or("dock chest")?;
    let callbacks = reward_callbacks::load()?;
    let trade = callbacks
        .iter()
        .find(|c| c.quest == definition["identity"]["key"])
        .ok_or("Amber exchange")?;
    let [book] = trade.take.as_slice() else {
        return Err("expected only the notebook".into());
    };
    let sword = trade.give.as_ref().ok_or("short sword")?;
    assert!(trade.repeatable);
    assert_eq!(chest.root, book.item);
    assert_eq!(chest.quantity, u32::from(book.count));
    assert_eq!(book.item, "oteryn:item.tibia.i2821");
    assert_eq!(sword.item, "oteryn:item.tibia.i3294");
    let placement =
        super::npc_placement_fixtures::published(&trade.npc)?.ok_or("Amber placement")?;
    let cell = &placement["cell"];
    let contact = Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let (x, y, floor) = chest.position;
    // Start north-west of the chest on the dock. Only the trip back to the Academy is repositioned.
    let start = TilePos {
        x: x.checked_sub(1).ok_or("dock approach")?,
        y: y.checked_sub(1).ok_or("dock approach")?,
        floor,
    };
    let admission = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = super::source_world_crop::compiled_regions(
        TilePos {
            x: contact.x,
            y: contact.y,
            floor: contact.floor,
        },
        TilePos { x, y, floor },
        start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        pin,
    )
    .map_err(debug)?;
    let reserved = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let caps = &[4, 6, 13, 15, 16];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), caps)
            .ok_or("journey capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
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

    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));

    let character = fence.character_id.as_bytes();
    assert!(backpack_entries(h, character).await?.is_empty());
    super::desert_earned_route_fixtures::step(&mut owner, &mut admitted, StepDirection::South)
        .await?;
    let target = chest_target(&owner, chest)?;
    let notebook = [(book.item.clone(), i64::from(book.count))];
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            expected
        );
        assert_eq!(backpack_entries(h, character).await?, notebook);
    }
    let texts: Vec<(String, String)> = sqlx::query_as(
        "SELECT i.definition_production_key, t.text FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_item_texts t USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert!(!texts.is_empty());
    assert_eq!(texts, chest.texts);

    super::l6_native_signs_fixtures::relocate(
        &owner,
        deps.actor,
        admitted.game_session_id,
        Position {
            x: contact.x.checked_add(1).ok_or("Academy approach")?,
            ..contact
        },
    )
    .await?;
    let [amber] = install_positions(&owner, &admitted, [&trade.npc], [contact]).await?;
    let command = admitted.continuity.next_command_id;
    let greeting = talk(&mut owner, &admitted, amber, command, "hi").await?;
    assert!(
        greeting
            .iter()
            .any(|line| line.contains("Oh hello, nice to see you")),
        "{greeting:?}"
    );
    let prompt = talk(&mut owner, &admitted, amber, command + 1, "book").await?;
    assert_eq!(prompt, ["Do you bring me my notebook?"]);
    assert_eq!(backpack_entries(h, character).await?, notebook);
    assert_eq!(
        talk(&mut owner, &admitted, amber, command + 2, "yes").await?,
        trade.reply
    );
    let reward = [(sword.item.clone(), i64::from(sword.count))];
    assert_eq!(backpack_entries(h, character).await?, reward);

    // The exchange is repeatable only with another book.
    assert_eq!(
        talk(&mut owner, &admitted, amber, command + 3, "notebook").await?,
        prompt
    );
    assert_eq!(
        talk_expecting(
            &mut owner,
            &admitted,
            amber,
            command + 4,
            "yes",
            NpcIntentDisposition::Rejected
        )
        .await?,
        trade.failure_reply
    );
    assert_eq!(backpack_entries(h, character).await?, reward);
    let farewell = talk(&mut owner, &admitted, amber, command + 5, "bye").await?;
    assert!(
        farewell.iter().any(|line| line.contains("See you later")),
        "{farewell:?}"
    );
    Ok(())
}

fn chest_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    chest: &CatalogueChest,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("source map")?;
    let bound = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let key = bound
        .served
        .iter()
        .find(|claim| claim.key.as_str() == chest.claim)
        .and_then(|claim| {
            claim.placements.iter().find(|placement| {
                (placement.cell.x, placement.cell.y, placement.cell.floor) == chest.position
            })
        })
        .ok_or("canonical chest missing from source map")?
        .bundle_placement_key;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn backpack_entries(h: &Harness, character: &[u8; 16]) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid ORDER BY i.definition_production_key, i.quantity"
    ).bind(character.as_slice()).fetch_all(&h.pool).await?)
}
