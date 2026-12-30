//! Free characters start south of the source forcefield without prepared quest state.
use super::{
    Dependencies, TestResult,
    classic_quest_native_fixtures::{expect_step, use_object, walk_to},
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    l6_paradox_native_fixtures::at,
    q3_reward_fixtures,
    quest_world_callbacks_fixtures::{callback, local},
};
use crate::{
    foundation::ChannelContentPin,
    gameplay_transport::{capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority},
    map::{
        overlay::TilePos,
        view::{MapFacts, placement_key},
    },
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{StepDirection, StepDisposition},
};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

const NAME: &str = "isle_of_the_mists";

#[test]
fn forcefield_chest_and_book() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let knight =
            Harness::create_with_admission_seed(admin.clone(), "mists_knight", false, false)
                .await?;
        scenario_thread::with_fixture(knight, async |h| journey(h, "knight").await).await?;
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        scenario_thread::with_fixture(h, async |h| journey(h, "druid").await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn position(row: &Value, floor: &str) -> TestResult<Position> {
    Ok(Position {
        x: serde_json::from_value(row["x"].clone())?,
        y: serde_json::from_value(row["y"].clone())?,
        floor: -serde_json::from_value::<i8>(row[floor].clone())?,
    })
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn journey(h: &Harness, vocation: &'static str) -> TestResult {
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let read = |path: &str| -> TestResult<Value> {
        Ok(serde_json::from_slice(&std::fs::read(content.join(path))?)?)
    };
    let islands = read("world/areas/islands/islands-00000-00062.json")?;
    let island = islands["records"]
        .as_array()
        .ok_or("islands")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["name"] == "Isle of the Mists")
        .ok_or("island")?;
    let portals = read("world/transitions/teleports-00000-00499.json")?;
    let portal = portals["records"]
        .as_array()
        .ok_or("teleports")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["to"] == island["anchor"])
        .ok_or("island portal")?;
    let field = position(&portal["from"], "floor")?;
    let landing = position(&portal["to"], "floor")?;
    let start = Position {
        y: field.y + 1,
        ..field
    };
    let book = callback("isle-of-the-mists-book")?;
    let page = book.selector.position.ok_or("book location")?;
    let appearance = book.selector.appearance.ok_or("book appearance")?;
    let quests = read("quests/definitions/quests-00000-00099.json")?;
    let quest = quests["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .map(|r| &r["definition"])
        .find(|r| r["identity"]["key"] == book.quest)
        .ok_or("quest")?;
    assert_eq!(quest["requirements"]["min_level"], 0);
    assert_eq!(quest["requirements"]["premium"], false);
    let claim = quest["claims"][0]["key"].as_str().ok_or("claim")?;
    let claims = read("interactions/reward_claims/reward-claims-00000-00099.json")?;
    let placement = &claims["records"]
        .as_array()
        .ok_or("claims")?
        .iter()
        .map(|r| &r["definition"])
        .find(|r| r["identity"]["key"] == claim)
        .ok_or("reward")?["placements"][0];
    let chest = position(&placement["source_binding"]["project_position"], "z")?;
    let admission = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("active content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world =
        super::source_world_crop::node_regions(tile(field), tile(landing), tile(start), native)?;
    let ordinal = |p: Position, appearance, unique| {
        super::qc_pinned_world::ordinal(
            world.base().tile(p.x, p.y, p.floor).ok_or("source tile")?,
            appearance,
            unique,
        )
    };
    let chest_slot = ordinal(
        chest,
        serde_json::from_value(placement["appearance_tibia_id"].clone())?,
        Some(serde_json::from_value(
            placement["source_binding"]["legacy_unique_ids"][0]["unique_id"].clone(),
        )?),
    )?;
    assert_eq!(chest_slot, 2, "chest above the shore object");
    let book_slot = ordinal(page, appearance, None)?;
    let origin = local(start);
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let content_pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        content_pin,
        pin.qualified_room().clone(),
        native.spell_book().clone(),
        32,
    )?;
    deps.combat_room = Some(
        pin.qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
            )
            .ok_or("source combat room")?,
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    let mut a = deps.admitted;
    super::srx3_activity_source_fixture::prepare_player_with_operation(
        h,
        &owner,
        &mut a,
        40,
        vocation,
        admission.operation(),
    )
    .await?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    owner.admit_quest_session(&a).await;
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 371])
            .ok_or("capabilities")?;
    assert_eq!(at(&owner, &a).await?, start);
    assert_eq!(
        use_object(&mut owner, &mut a, chest, chest_slot).await?,
        UseDisposition::TooFar
    );
    expect_step(
        &mut owner,
        &mut a,
        StepDirection::North,
        StepDisposition::Moved,
    )
    .await?;
    if vocation == "knight" {
        assert_eq!(
            at(&owner, &a).await?,
            start,
            "wrong vocation returns to origin"
        );
        expect_step(
            &mut owner,
            &mut a,
            StepDirection::North,
            StepDisposition::Moved,
        )
        .await?;
        assert_eq!(at(&owner, &a).await?, start, "retry cannot bypass the gate");
        return Ok(());
    }
    assert_eq!(at(&owner, &a).await?, landing);
    // The existing Q3 route proves the box's one emerald, both replay refusals
    // and the persisted mint receipt. The second emerald needs the absent drawer
    // (docs/agents/tasks/QA-REWARD-CHESTS-1.md, open fact 6).
    let route = q3_reward_fixtures::route("q3-isle-of-the-mists").ok_or("box route")?;
    assert_eq!(route.chest, chest);
    walk_to(&mut owner, &mut a, route.start, 0).await?;
    q3_reward_fixtures::exercise(&mut owner, &mut a, h, route).await?;
    walk_to(&mut owner, &mut a, page, 1).await?;
    assert_eq!(
        use_object(&mut owner, &mut a, page, book_slot).await?,
        UseDisposition::Committed
    );
    let key = placement_key(tile(page), book_slot).ok_or("book placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let text = map.facts.base_text(key).ok_or("inscription")?;
    assert_eq!(Some(text), book.success_message.as_deref());
    let authored: Value = read(
        "../tools/content-schema/world-authoring/samples/quest-chest-bindings/classic-quests.json",
    )?;
    let inscription = authored["wiki_items"]
        .as_array()
        .ok_or("written placements")?
        .iter()
        .find(|row| row["read_callback"] == "isle-of-the-mists-book")
        .ok_or("book placement")?;
    assert_eq!(inscription["items"][0]["attrs"]["text"], text);
    assert!(text.starts_with("... ...ut we have to ... ..."));
    let id = map
        .overlay
        .base()
        .tile(page.x, page.y, page.floor)
        .ok_or("book tile")?
        .ids()[usize::from(book_slot)];
    assert_eq!(
        map.facts.pickup_entry(tile(page), book_slot, id).err(),
        Some(oteryn_gameplay_items::map_pickup::Ineligible::Text)
    );
    // Plain pickups cannot preserve writing. MOVE must use the text-preserving mint.
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    let inscription = text.to_owned();
    assert!(
        !map.facts
            .base_entry(tile(page), book_slot, id)
            .ok_or("book view")?
            .bound
    );
    let request = LoopMove {
        item: ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: key,
            reset_epoch: owner.reset_epoch,
        },
        target: LoopTarget::MainBackpack,
        count: None,
        slot: None,
    };
    let actor = a.runtime_actor.ok_or("actor")?;
    let fence = a.item_fence.ok_or("item fence")?;
    let command = |command_id| UseCommand {
        game_session_id: a.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    assert_eq!(
        owner
            .move_loop_item(actor, command(1_000_000), request)
            .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        owner.committed_loop_move(actor, command(1_000_000)).await,
        crate::gameplay_transport::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
        )
    );
    assert!(matches!(
        owner
            .move_loop_item(actor, command(1_000_001), request)
            .await,
        LoopMoveResult::Refused(LoopMoveRefusal::Stale)
    ));
    let bag = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?;
    assert_eq!(bag.entries.len(), 2);
    let copy = bag
        .entries
        .iter()
        .find(|entry| {
            entry.item.definition.production_key == format!("oteryn:item.tibia.i{appearance}")
        })
        .ok_or("collected book")?;
    assert_eq!(copy.item.quantity, 1);
    let written: String = sqlx::query_scalar(
        "SELECT text FROM game_item_texts WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(copy.item.item_instance_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(written, inscription);
    Ok(())
}
