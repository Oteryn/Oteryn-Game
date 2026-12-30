//! The southern switch opens the approach from Thais. Use native map cells throughout.
use super::classic_quest_native_fixtures::{expect_step, use_object, walk_to};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::{callback, input_item};
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{Callback, Offering, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, StepDirection, StepDisposition,
};

#[test]
fn life_ring_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "life_ring_full", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED life_ring_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn site(c: &Callback) -> TestResult<(Position, u8)> {
    Ok((
        c.selector.position.ok_or("position")?,
        c.selector.ordinal.ok_or("ordinal")?.try_into()?,
    ))
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn play(h: &Harness) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let bridge = callback("authored-life-ring-bridge-south")?;
    let entry = callback("authored-life-ring-entry")?;
    let pick = callback("authored-life-ring-pick")?;
    let cache = callback("authored-life-ring-cache")?;
    for c in [&bridge, &pick, &cache] {
        assert_eq!(c.quest, entry.quest);
    }
    let (lever, lever_slot) = site(&bridge)?;
    let west = bridge
        .effects
        .scene
        .as_ref()
        .ok_or("bridge")?
        .relocations
        .first()
        .ok_or("west bank")?
        .to;
    let (entrance, _) = site(&entry)?;
    let (hole, hole_slot) = site(&pick)?;
    let (box_at, box_slot) = site(&cache)?;
    let track = &entry.storage.first().ok_or("entry stage")?.track;
    let start = tile(west);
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
    let tool = pick.item_on_target.as_ref().ok_or("pick")?;
    let down = tool.target_replacement.ok_or("open floor")?;
    let scene = bridge.effects.scene.as_ref().ok_or("bridge")?;
    let deck = scene
        .open
        .first()
        .and_then(|cell| cell.create)
        .ok_or("deck")?;
    // The regional map starts closed. Load the same catalogue appearances used after USE.
    let world = super::questpc8_native_slice::world_with_production_items(
        native,
        &[
            (
                west.x - 1,
                west.y - 1,
                box_at.x + 1,
                lever.y + 1,
                west.floor,
            ),
            (hole.x - 1, box_at.y, box_at.x, hole.y + 1, box_at.floor),
        ],
        &[down, deck, bridge.lever.ok_or("switch")?[1]],
        start,
    )?;
    use crate::content::ReferenceItemField::Known;
    let necklace = native
        .item_policy("oteryn:item.tibia.i3085", "definition-r1")
        .ok_or("necklace policy")?;
    assert!(
        matches!(&necklace.record().semantics.charges, Known(charges) if charges.count == Known(200))
    );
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
        2,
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
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let caps = &[4, 6, 13, 15, 16, CAPABILITY_DIAGONAL_MOVEMENT_V1];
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
    use StepDirection::{East, South};
    use StepDisposition::{Blocked, Moved};
    owner.premium_coordinator = None;
    assert_eq!(stage(h, track).await?, None);
    expect_step(&mut owner, &mut admitted, East, Blocked).await?;
    // Prepare only the distant walk down the side passage and back.
    arrive(
        &owner,
        &admitted,
        tile(Position {
            y: lever.y - 1,
            ..lever
        }),
    )
    .await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, lever, lever_slot).await?,
        UseDisposition::Committed
    );
    arrive(&owner, &admitted, start).await?;
    let east = site(&callback("authored-life-ring-bridge")?)?.0;
    for _ in west.x..east.x {
        expect_step(&mut owner, &mut admitted, East, Moved).await?;
    }
    assert_eq!(at(&owner, &admitted).await?, Position { x: east.x, ..west });
    assert_eq!(stage(h, track).await?, None);
    // Resume beyond the eastern Bonelords, one step before the exploration trigger.
    arrive(
        &owner,
        &admitted,
        tile(Position {
            x: entrance.x - 1,
            ..entrance
        }),
    )
    .await?;
    expect_step(&mut owner, &mut admitted, East, Moved).await?;
    assert_eq!(at(&owner, &admitted).await?, entrance);
    assert_eq!(stage(h, track).await?, Some(1));
    let key = crate::map::view::placement_key(tile(hole), hole_slot).ok_or("hole key")?;
    let map = owner.bundle_map().ok_or("map")?;
    assert!(
        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches(
            map, &pick, key
        )
    );
    assert!(
        map.facts
            .quest_callback_replacement(key, down)
            .is_some_and(|entry| map.facts.walkable_floor_change(entry))
    );
    assert_eq!(
        use_object(&mut owner, &mut admitted, hole, hole_slot).await?,
        UseDisposition::Rejected
    );
    assert_eq!(stage(h, track).await?, Some(1));
    assert_eq!(tool.item, "oteryn:item.tibia.i3456");
    input_item(
        &owner,
        fence.item_fence(),
        &Offering {
            position: entrance,
            item: tool.item.clone(),
            count: 1,
        },
        60,
        true,
    )
    .await?;
    assert_eq!(carried(h, 3456).await?, 1);
    assert_eq!(
        use_object(&mut owner, &mut admitted, hole, hole_slot).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, track).await?, Some(2));
    assert_eq!(carried(h, 3456).await?, 1);
    expect_step(&mut owner, &mut admitted, South, Moved).await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        Position {
            floor: box_at.floor,
            ..hole
        }
    );
    walk_to(&mut owner, &mut admitted, box_at, 1).await?;
    assert!(contents(h).await?.is_empty());
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        assert_eq!(
            use_object(&mut owner, &mut admitted, box_at, box_slot).await?,
            expected
        );
        assert_eq!(stage(h, track).await?, Some(4));
        let done:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
          .bind(id(41).as_slice()).bind(&entry.quest).fetch_one(&h.pool).await?;
        assert!(done);
        assert_eq!(
            contents(h).await?,
            vec![
                ("oteryn:item.tibia.i3052".into(), 1),
                ("oteryn:item.tibia.i3085".into(), 1)
            ]
        );
        assert_eq!(carried(h, 3456).await?, 1);
    }
    Ok(())
}

async fn contents(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as("SELECT child.definition_production_key, child.quantity
         FROM game_item_nested_entries e
         JOIN game_item_instances child USING (item_instance_id, world_id)
         JOIN game_item_instances bag ON bag.item_instance_id=e.parent_item_instance_id AND bag.world_id=e.world_id
         JOIN game_item_container_entries carried ON carried.item_instance_id=bag.item_instance_id AND carried.world_id=bag.world_id
         WHERE bag.definition_production_key='oteryn:item.tibia.i2853'
           AND carried.character_id=encode($1,'hex')::uuid
         ORDER BY child.definition_production_key LIMIT 3")
    .bind(id(41).as_slice()).fetch_all(&h.pool).await?)
}
