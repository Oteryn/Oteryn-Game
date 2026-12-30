//! Free character with a backpack, rope and shovel. Walk every floor on the source map.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug},
    quest_catalogue_chests_fixtures::cases_including,
    stealth_ring_quest_journey_fixtures::{claim, local, position, tile, walk},
    tibia_tales_fixtures::use_tool_at,
};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::StepDirection::{East, North, South, West},
};
use std::{sync::Arc, time::Instant};

#[test]
fn dead_archer_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "dead_archer",
        256 << 20,
        || {
            super::fixture::run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "dead_archer", false, false).await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED dead_archer duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let binding: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/qmech-m01c-dead-archer.json"
    )))?;
    let row = &binding["quests"][0];
    let quest = row["quest"].as_str().ok_or("quest")?;
    let track = row["tracks"][0]["key"].as_str().ok_or("route")?;
    let usage = &row["stages"][0]["trigger"]["usage"];
    let shovel = usage["tools"][0]["key"].as_str().ok_or("shovel")?;
    let tool = shovel
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("tool id")?
        .parse()?;
    let key = usage["placement_key"].as_u64().ok_or("entrance")?;
    let (entrance, ordinal) = crate::map::view::placement_of(key).ok_or("entrance placement")?;
    let hole = Position {
        x: entrance.x,
        y: entrance.y,
        floor: entrance.floor,
    };
    let start = tile(hole.x - 1, hole.y, hole.floor);
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let definition = definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|d| d["identity"]["key"] == quest)
        .ok_or("Dead Archer definition")?;
    let reward = definition["claims"][0]["key"].as_str().ok_or("reward")?;
    let chest = cases_including(|k| k == reward)?
        .into_iter()
        .find(|c| c.claim == reward && c.servable)
        .ok_or("body")?;
    let (x, y, floor) = chest.position;
    let body = tile(x, y, floor);
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = super::source_world_crop::compiled_regions(
        tile(start.x, start.y - 5, floor),
        tile(x + 5, y + 5, start.floor),
        start,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        2,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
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
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    for (index, item) in [shovel, "oteryn:item.tibia.i3003"].iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: oteryn_gameplay_quests::quest::world_callbacks::Position {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                item: (*item).to_owned(),
                count: 1,
            },
            90_000 + u64::try_from(index)?,
            true,
        )
        .await?;
    }

    let state = async || {
        h.root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)
    };
    assert_eq!(state().await?.tracks().get(track), None);
    // A rope cannot open the closed entrance.
    assert_ne!(
        use_tool_at(&mut owner, &mut admitted, hole, ordinal, 3003).await?,
        UseDisposition::Committed
    );
    assert_eq!(state().await?.tracks().get(track), None);
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, hole, ordinal, tool).await?,
        UseDisposition::Committed
    );
    assert_eq!(state().await?.tracks().get(track), Some(&1));
    walk(&mut owner, &mut admitted, &[East]).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(hole.x, hole.y, hole.floor - 1))
    );
    // Follow the two open holes (385, 432) in the committed cave regions.
    walk(
        &mut owner,
        &mut admitted,
        &[South, East, East, East, East, East],
    )
    .await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(32498, 32260, -9))
    );
    walk(&mut owner, &mut admitted, &[North; 4]).await?;
    walk(&mut owner, &mut admitted, &[East; 9]).await?;
    walk(&mut owner, &mut admitted, &[South, East, East, East, East]).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(32511, 32257, -10))
    );
    // Circle the wall north of the landing, cross the bridge and follow the
    // west branch of the tunnels to the poison fields.
    walk(&mut owner, &mut admitted, &[North; 3]).await?;
    walk(&mut owner, &mut admitted, &[East; 6]).await?;
    walk(&mut owner, &mut admitted, &[South; 17]).await?;
    walk(&mut owner, &mut admitted, &[East; 2]).await?;
    walk(&mut owner, &mut admitted, &[South; 15]).await?;
    // The stalagmite at 32511,32286 closes the straight way west; pass it two tiles south.
    walk(&mut owner, &mut admitted, &[West; 7]).await?;
    walk(&mut owner, &mut admitted, &[South; 2]).await?;
    walk(&mut owner, &mut admitted, &[West; 8]).await?;
    walk(&mut owner, &mut admitted, &[South; 14]).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(x - 10, y - 1, floor))
    );
    walk(&mut owner, &mut admitted, &[South; 5]).await?;
    walk(&mut owner, &mut admitted, &[East; 6]).await?;
    // Pass south of the wall at 32510,32306 and the stone at 32511,32307.
    walk(&mut owner, &mut admitted, &[South]).await?;
    walk(&mut owner, &mut admitted, &[East; 4]).await?;
    walk(&mut owner, &mut admitted, &[North; 4]).await?;
    assert_eq!(
        position(&owner, admitted).await?,
        local(tile(x, y + 1, floor))
    );
    let before = state().await?;
    assert_eq!(before.tracks().get(track), Some(&1));
    assert!(!before.states().get(quest).is_some_and(|q| q.completed));
    for disposition in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        claim(&mut owner, &mut admitted, body, disposition).await?;
        let after = state().await?;
        assert!(after.states().get(quest).is_some_and(|q| q.completed));
        let roots: Vec<(Vec<u8>,String,i64)> = sqlx::query_as(
            "SELECT uuid_send(i.item_instance_id),i.definition_production_key,i.quantity
            FROM game_reward_claims c JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
            JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
            WHERE c.character_id=encode($1,'hex')::uuid AND c.claim_production_key=$2",
        )
            .bind(fence.character_id.as_bytes().as_slice()).bind(reward).fetch_all(&h.pool).await?;
        let [(root, item, quantity)] = roots.as_slice() else {
            return Err("expected one bag".into());
        };
        assert_eq!(item, &chest.root);
        assert_eq!(*quantity, i64::from(chest.quantity));
        let contents: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e
            JOIN game_item_instances i USING(item_instance_id)
            WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
        )
        .bind(root)
        .fetch_all(&h.pool)
        .await?;
        let intents = definition["oteryn_recipe"]["payload"]["recipe"]["reward_intents"]
            .as_array()
            .ok_or("reward intents")?;
        assert_eq!(contents.len(), intents.len());
        for ((item, count), intent) in contents.iter().zip(intents) {
            assert_eq!(intent["item"]["key"], *item);
            assert_eq!(intent["count"], *count);
        }
    }
    Ok(())
}
