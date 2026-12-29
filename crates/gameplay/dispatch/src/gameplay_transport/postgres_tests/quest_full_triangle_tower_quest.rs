//! Triangle Tower on the retained map. The wall is shared, only the chest is personal.
use super::classic_quest_native_fixtures::{expect_step, reward, use_object, walk_to};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_paradox_native_fixtures::at;
use super::quest_catalogue_chests_fixtures::cases;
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
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, StepDirection, StepDisposition,
};

/// The journey runs in three cases, because each STEP opens its own connection and the
/// whole walk does not fit one case.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Leg {
    /// From the sealed entrance to the lever.
    Entrance,
    /// From the lever back through the opened wall.
    Return,
    /// From the lever through the opened wall up to the chest.
    Chest,
}

#[test]
fn triangle_tower_full_journey() -> TestResult {
    leg(Leg::Entrance)
}

#[test]
fn triangle_tower_return_journey() -> TestResult {
    leg(Leg::Return)
}

#[test]
fn triangle_tower_chest_journey() -> TestResult {
    leg(Leg::Chest)
}

fn leg(leg: Leg) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "triangle_tower", false, false).await?;
        scenario_thread::with_fixture(h, async move |h| play(h, leg).await).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED triangle_tower {leg:?} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(h: &Harness, leg: Leg) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let callback = world_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == "oteryn:quest-callback/triangle-tower-lever")
        .ok_or("tower lever")?;
    let lever = callback.selector.position.ok_or("lever tile")?;
    let wall = callback
        .effects
        .item_cycle
        .as_ref()
        .ok_or("wall cycle")?
        .position;
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = definitions["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|row| &row["definition"])
        .find(|row| row["identity"]["key"] == callback.quest)
        .ok_or("tower quest")?;
    assert_eq!(
        quest["requirements"],
        serde_json::json!({"min_level":0,"premium":false})
    );
    let [key] = quest["claims"].as_array().ok_or("tower claims")?.as_slice() else {
        return Err("one tower reward".into());
    };
    let mut claims = cases()?.into_iter().filter(|row| key["key"] == row.claim);
    let claim = claims.next().ok_or("tower chest")?;
    assert!(claims.next().is_none());
    assert!(claim.servable);
    let (x, y, floor) = claim.position;
    let chest = Position { x, y, floor };
    // Start one step east of the sealed entrance. Include both wings of the tower.
    let start = TilePos {
        x: wall.x + 1,
        y: wall.y,
        floor: wall.floor,
    };
    let minimum = TilePos {
        x: wall.x - 10,
        y: wall.y - 7,
        floor: wall.floor,
    };
    let maximum = TilePos {
        x: lever.x + 2,
        y: lever.y + 5,
        floor: chest.floor,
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
    let (world, diagnostics) = super::source_world_crop::compiled_regions_with_diagnostics(
        minimum, maximum, start, native,
    )?;
    // The retained region includes unresolved decorations over solid corner walls.
    // No such tile may supply walkable ground anywhere along the journey.
    for d in diagnostics.iter().filter(|d| {
        (minimum.floor..=maximum.floor).contains(&d.floor)
            && (minimum.x..=maximum.x).contains(&d.x)
            && (minimum.y..=maximum.y).contains(&d.y)
    }) {
        assert_eq!(d.key, "donor:crystalserver@00ce02a5:item/12415");
        assert!(
            !world.enterable(TilePos {
                x: d.x,
                y: d.y,
                floor: d.floor
            }),
            "unresolved walkable tile {d:?}"
        );
    }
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
    let outside = at(&owner, &admitted).await?;
    expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::West,
        StepDisposition::Blocked,
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, outside);
    assert!(!world.enterable(TilePos {
        x: wall.x,
        y: wall.y,
        floor: wall.floor
    }));
    if leg == Leg::Entrance {
        walk_to(&mut owner, &mut admitted, lever, 1).await?;
    } else {
        // The first case walks here from the entrance.
        let beside = (lever.y - 1..=lever.y + 1)
            .flat_map(|y| (lever.x - 1..=lever.x + 1).map(move |x| (x, y)))
            .map(|(x, y)| TilePos {
                x,
                y,
                floor: lever.floor,
            })
            .find(|&at| world.enterable(at))
            .ok_or("tile beside the lever")?;
        arrive(&owner, &admitted, beside).await?;
    }
    assert_eq!(
        use_object(&mut owner, &mut admitted, lever, 1).await?,
        UseDisposition::Committed
    );
    match leg {
        Leg::Entrance => return Ok(()),
        Leg::Return => {
            walk_to(&mut owner, &mut admitted, outside, 0).await?;
        }
        Leg::Chest => arrive(&owner, &admitted, start).await?,
    }
    expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::West,
        StepDisposition::Moved,
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, wall);
    if leg == Leg::Return {
        return Ok(());
    }
    // walk_to verifies the authoritative landing of every STEP, including each stair.
    walk_to(&mut owner, &mut admitted, chest, 1).await?;
    assert_eq!(at(&owner, &admitted).await?.floor, chest.floor);
    // This reward-only quest stores the once flag on the claim, with no journal stages.
    let claim_count = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid AND claim_production_key=$2",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&claim.claim)
        .fetch_one(&h.pool)
    };
    assert_eq!(claim_count().await?, 0);
    reward(&mut owner, &mut admitted, chest, 1).await?;
    assert_eq!(claim_count().await?, 1);

    let roots: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_instances i USING (item_instance_id) LIMIT 2",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(roots, vec![(claim.root.clone(), i64::from(claim.quantity))]);
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         ORDER BY i.definition_production_key LIMIT 4",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut expected: Vec<_> = claim
        .contents
        .iter()
        .map(|(key, count, _)| (key.clone(), *count))
        .collect();
    expected.sort();
    assert_eq!(children, expected);
    Ok(())
}
