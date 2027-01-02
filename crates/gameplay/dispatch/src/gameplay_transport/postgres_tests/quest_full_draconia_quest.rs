//! Draconia, with a second player for the pressure plates. Only funds,
//! backpack, level and travel between areas are prepared outside the puzzle.
use super::classic_quest_native_fixtures::{
    expect_step, p, reward, use_carried_key, use_object, walk_to, walkable,
};
use super::fixture::{Harness, debug, id};
use super::full_world_support::{
    ChannelContentPin, FreshAdmissionAuthority, NativeItemWeights, SelectedCapabilities,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc6_fibula_route_fixtures::level;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, FirstEntryOutcome, TestResult,
    prepare_current_session,
};
use crate::map::overlay::TilePos;
use crate::map::view::{compose_tile, placement_key};
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_from_source_owned,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition,
};
use std::{sync::Arc, time::Instant};

const NAME: &str = "draconia_quest_full_journey";

#[test]
fn draconia_quest_full_journey() -> TestResult {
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
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let (peer, _) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        70,
        now,
        None,
    )
    .await
    .map_err(debug)?;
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
    let world = super::qc_pinned_world::world_near(
        native,
        &[
            (32676, 31671),
            (32675, 31646),
            (32725, 31589),
            (32803, 31584),
            (32701, 31639),
        ],
    )?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(p(32676, 31672, 10));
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
        16,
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
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("classic quest capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;

    let mut helper = admitted;
    helper.game_session_id = peer.current_game_session_id();
    helper.item_fence = Some(crate::gameplay_transport::item_fence_of(peer).ok_or("helper fence")?);
    let other = {
        let mut runtime = deps.runtime.lock().await;
        let session = helper.game_session_id;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(other, local(p(32797, 31594, 5)))
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(other, session, peer.current_character_lease())
            .map_err(debug)?;
        other
    };
    helper.runtime_actor = Some(other);
    deps.initialize_player(&owner, other, helper.game_session_id)
        .await;
    owner.admit_quest_session(&helper).await;
    // Crystal elathriel.lua:193-219. Buy the same key used at both Hellgate doors.
    use super::classic_quests_fixtures::{install, talk};
    use super::item_forge_fusion_fixtures::fixture::{bank, seed_bank};
    let [elf] = install(&owner, &admitted, ["oteryn:npc.elathriel"]).await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    seed_bank(h).await?;
    let before = bank(h).await?;
    talk(&mut owner, &admitted, elf, 10, "hi").await?;
    talk(&mut owner, &admitted, elf, 11, "key").await?;
    assert_eq!(
        talk(&mut owner, &admitted, elf, 12, "no").await?,
        ["Believe me, it's better for you that way."]
    );
    assert_eq!(bank(h).await?, before);
    talk(&mut owner, &admitted, elf, 13, "key").await?;
    assert_eq!(
        talk(&mut owner, &admitted, elf, 14, "yes please").await?,
        ["Here it is."]
    );
    assert_eq!(bank(h).await?, before - 5_000);
    level(&owner, &mut admitted, 24).await?;
    journey(&mut owner, &mut admitted, &mut helper, h).await
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    helper: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let exit = callback("draconia-exit-35011")?;
    let quest = exit.quest.as_str();
    let claims: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/interactions/reward_claims/reward-claim-variants-00000-00099.json"
    )))?;
    let claim_at = |key: &str| -> TestResult<Position> {
        let claim = claims["records"]
            .as_array()
            .ok_or("reward claims")?
            .iter()
            .map(|row| &row["definition"])
            .find(|row| row["identity"]["key"] == key)
            .ok_or("Draconia claim")?;
        let cell = &claim["placements"][0]["source_binding"]["project_position"];
        Ok(p(
            serde_json::from_value(cell["x"].clone())?,
            serde_json::from_value(cell["y"].clone())?,
            serde_json::from_value(cell["z"].clone())?,
        ))
    };
    use_carried_key(owner, a, h, p(32676, 31671, 10), 3012).await?;
    let route: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1
         AND track_key='oteryn:quest-progress/m01c-draconia-route'",
    )
    .bind(quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(route, 1);
    assert!(!completed(owner, a, quest).await?);
    walk_to(owner, a, p(32675, 31650, 10), 0).await?;
    use_carried_key(owner, a, h, p(32675, 31649, 10), 3012).await?;
    walk_to(owner, a, p(32676, 31646, 10), 0).await?;
    step(owner, a, StepDirection::West).await?;
    assert_eq!(at(owner, a).await?, p(32725, 31589, 12));

    // Crystal door_key.lua:9-68 and chest.lua:1293-1302. The loose keys
    // are taken from their published handles, including those under fields.
    let positions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/movement/source-bindings.json"
    )))?;
    let keys: [(u16, u16, i8, u16); 6] = serde_json::from_value(positions["draconia"].clone())?;
    for (number, door) in [
        (3001, p(32814, 31597, 7)),
        (3002, p(32796, 31597, 7)),
        (3003, p(32811, 31597, 7)),
        (3004, p(32809, 31593, 6)),
        (3005, p(32794, 31582, 6)),
        (3006, p(32814, 31595, 6)),
        (3007, p(32797, 31592, 4)),
    ] {
        if number == 3003 {
            for name in ["draconia-lever-30006", "draconia-lever-30035"] {
                let lever = callback(name)?;
                let pos = lever.selector.position.ok_or("lever")?;
                let [wall] = lever.passages.as_slice() else {
                    return Err("lever obstacle".into());
                };
                approach(owner, a, pos).await?;
                assert!(has(owner, wall.position, wall.appearance)?);
                assert_eq!(
                    use_object(owner, a, pos, 1).await?,
                    UseDisposition::Committed
                );
                assert!(!has(owner, wall.position, wall.appearance)?);
            }
        }
        if number == 3002 {
            let coffin = claim_at("oteryn:reward-claim.quest.key.id3002")?;
            approach(owner, a, coffin).await?;
            reward(owner, a, coffin, 1).await?;
        } else {
            let &(x, y, floor, _) = keys.iter().find(|k| k.3 == number).ok_or("loose key")?;
            let key = Position { x, y, floor };
            if number == 3007 {
                plates(owner, a, helper, key).await?;
            } else {
                approach(owner, a, key).await?;
            }
            loose_key(owner, a, key, if number == 3001 { 2 } else { 1 }, number).await?;
            if number == 3007 {
                step(owner, a, StepDirection::North).await?;
                assert_eq!(at(owner, a).await?, p(32794, 31577, 5));
                release(owner, a, helper).await?;
            }
        }
        approach(owner, a, door).await?;
        assert!(!walkable(owner, door));
        use_carried_key(owner, a, h, door, number).await?;
    }
    let gate = p(32804, 31583, 2);
    relocate(owner, a, p(32804, 31584, 2)).await?;
    assert_eq!(use_object(owner, a, gate, 1).await?, UseDisposition::Locked);
    level(owner, a, 25).await?;
    assert_eq!(
        use_object(owner, a, gate, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, a).await?, gate);
    assert!(!completed(owner, a, quest).await?);
    for (i, chest) in [
        claim_at("oteryn:reward-claim.kv.draconia1")?,
        claim_at("oteryn:reward-claim.kv.draconia2")?,
    ]
    .into_iter()
    .enumerate()
    {
        reward(owner, a, chest, 1).await?;
        assert_eq!(completed(owner, a, quest).await?, i == 1);
    }
    type Bag = (String, i64, Vec<String>, Vec<i64>);
    let bags: Vec<Bag> = sqlx::query_as(
        "SELECT b.definition_production_key,b.quantity,
                array_agg(i.definition_production_key ORDER BY i.definition_production_key),
                array_agg(i.quantity ORDER BY i.definition_production_key)
         FROM game_reward_claim_mint_receipts r JOIN game_item_instances b USING(item_instance_id)
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=b.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         GROUP BY b.item_instance_id ORDER BY min(i.definition_production_key) LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        bags,
        [[3051, 3081], [3284, 3297]].map(|items| (
            "oteryn:item.tibia.i2853".into(),
            1,
            items.map(|i| format!("oteryn:item.tibia.i{i}")).to_vec(),
            vec![1, 1]
        ))
    );
    let bookcase = claim_at("oteryn:reward-claim.quest.key.id3008")?;
    approach(owner, a, bookcase).await?;
    reward(owner, a, bookcase, 1).await?;
    let door = p(32804, 31585, 1);
    let portal = exit.selector.position.ok_or("exit")?;
    let approach_portal = Position {
        x: portal.x - 1,
        ..portal
    };
    relocate(owner, a, approach_portal).await?;
    step(owner, a, StepDirection::East).await?;
    assert_eq!(Some(at(owner, a).await?), exit.failure_teleport);
    walk_to(owner, a, door, 1).await?;
    use_carried_key(owner, a, h, door, 3008).await?;
    walk_to(owner, a, door, 0).await?;
    for (i, lever) in exit.world_requirements.iter().enumerate() {
        if i % 2 == 1 {
            assert_eq!(
                use_object(owner, a, lever.position, 1).await?,
                UseDisposition::Committed
            );
        }
        assert!(has(owner, lever.position, lever.appearance)?);
    }
    walk_to(owner, a, approach_portal, 0).await?;
    step(owner, a, StepDirection::East).await?;
    assert_eq!(Some(at(owner, a).await?), exit.teleport);
    assert!(completed(owner, a, quest).await?);
    Ok(())
}

const fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn relocate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        owner,
        admitted.runtime_actor.ok_or("actor")?,
        admitted.game_session_id,
        at,
    )
    .await
    .map_err(|error| format!("classic quest fixture landing at {at:?}: {error}").into())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    expect_step(owner, admitted, direction, StepDisposition::Moved).await
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    object: Position,
) -> TestResult {
    for (dx, dy) in [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
        (0, 0),
    ] {
        let next = Position {
            x: u16::try_from(i32::from(object.x) + dx)?,
            y: u16::try_from(i32::from(object.y) + dy)?,
            ..object
        };
        if walkable(owner, next) {
            return relocate(owner, admitted, next).await;
        }
    }
    Err(format!("no usable approach to {object:?}").into())
}

fn has(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    position: Position,
    appearance: u16,
) -> TestResult<bool> {
    let map = owner.bundle_map().ok_or("scene map")?;
    Ok(compose_tile(&map.overlay, &map.facts, tile(position))
        .map_err(debug)?
        .ok_or("scene tile")?
        .entries
        .iter()
        .any(|entry| entry.facts.appearance_id == appearance))
}

async fn loose_key(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    ordinal: u8,
    number: u16,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    let map = owner.bundle_map().ok_or("loose key map")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 8_000 + u64::from(number),
        item_fence: admitted.item_fence,
    };
    let source = placement_key(tile(position), ordinal).ok_or("loose key")?;
    let visible = compose_tile(&map.overlay, &map.facts, tile(position))
        .map_err(debug)?
        .ok_or("loose key tile")?;
    assert!(
        visible.entries.iter().any(|entry| matches!(
            entry.source,
            crate::map::view::EntrySource::Base { placement_key, movable: true, .. }
                if placement_key == source
        )),
        "the map view must publish a handle for key {number}"
    );
    let intent = LoopMove {
        item: ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: source,
            reset_epoch: owner.reset_epoch,
        },
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    assert_eq!(
        owner
            .move_loop_item(admitted.runtime_actor.ok_or("actor")?, command, intent)
            .await,
        LoopMoveResult::Committed,
        "loose source key {number}"
    );
    Ok(())
}

async fn completed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    quest: &str,
) -> TestResult<bool> {
    let fence = admitted.item_fence.ok_or("claim fence")?;
    let snapshot = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    Ok(snapshot
        .states()
        .get(quest)
        .is_some_and(|state| state.completed))
}

fn plate(name: &str) -> TestResult<(Position, Position)> {
    let row = callback(name)?;
    let scene = row.effects.scene.as_ref().ok_or("pressure plate scene")?;
    let [wall] = scene.open.as_slice() else {
        return Err("one wall per plate".into());
    };
    Ok((
        row.selector.position.ok_or("pressure plate")?,
        wall.position,
    ))
}

// Crystal tile.lua:2273-2285. One player holds the south-west room open,
// the other holds the north-west portal room open until the key returns.
async fn plates(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    helper: &mut AdmittedSession,
    key: Position,
) -> TestResult {
    let (first, south) = plate("draconia-plate-29002-open")?;
    let (second, north) = plate("draconia-plate-29003-open")?;
    assert!(!walkable(owner, south));
    assert!(!walkable(owner, north));
    relocate(
        owner,
        a,
        Position {
            x: first.x - 1,
            ..first
        },
    )
    .await?;
    step(owner, a, StepDirection::East).await?;
    assert!(
        walkable(owner, south),
        "first pressure plate must open the helper's room"
    );
    walk_to(owner, helper, second, 0).await?;
    assert!(
        walkable(owner, north),
        "second pressure plate must open the portal room"
    );
    step(owner, a, StepDirection::West).await?;
    assert!(!walkable(owner, south));
    walk_to(owner, a, p(32795, 31576, 5), 0).await?;
    step(owner, a, StepDirection::West).await?;
    assert_eq!(
        at(owner, a).await?,
        Position {
            x: key.x - 1,
            y: key.y + 1,
            ..key
        }
    );
    Ok(())
}

async fn release(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    helper: &mut AdmittedSession,
) -> TestResult {
    let (first, south) = plate("draconia-plate-29002-open")?;
    let (_, north) = plate("draconia-plate-29003-open")?;
    walk_to(owner, a, first, 0).await?;
    assert!(walkable(owner, south));
    walk_to(owner, helper, p(32797, 31594, 5), 0).await?;
    assert!(!walkable(owner, north));
    step(owner, a, StepDirection::West).await?;
    assert!(!walkable(owner, south));
    Ok(())
}
