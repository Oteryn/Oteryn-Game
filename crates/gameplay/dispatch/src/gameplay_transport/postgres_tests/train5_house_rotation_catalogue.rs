//! W18 catalogue admission and rotation through the composed House owner.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use super::{TestResult, item_look_fixtures::seed_main_backpack};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::house_rotation::execute;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::map::{boot, overlay::TilePos, view::placement_key};
use oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_V1;
use oteryn_protocol_oteryn::house_rotation::{self as wire, Reply, Request, Target};
use oteryn_protocol_oteryn::house_transfer::{
    CAPABILITY_HOUSE_TRANSFER_V1, decode_house_transfer_refusal,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const CHAIR: &str = "oteryn:item.tibia.i2358";
const DRAWER: &str = "oteryn:item.tibia.i17358";
const WARDROBE: &str = "oteryn:item.tibia.i17356";
const VERDANT_HEAD: &str = "oteryn:item.tibia.i26096";
const DECORATION_KIT: &str = "oteryn:item.tibia.i23398";
const DORMANT_DRACOYLE: &str = "oteryn:item.tibia.i9040";
const DORMANT_DRACOYLE_ROTATED: &str = "oteryn:item.tibia.i9035";
const SOURCES: [&str; 4] = [
    "oteryn:item.tibia.i26099",
    "oteryn:item.tibia.i34276",
    "oteryn:item.tibia.i37782",
    "oteryn:item.tibia.i34278",
];

#[test]
fn train5_house_rotation_catalogue_omits_bound_placements() -> TestResult {
    run_case(None, CHAIR)
}

#[test]
fn train5_house_rotation_catalogue_keeps_crystal_noops() -> TestResult {
    run_case(Some(SOURCES[3]), CHAIR)
}

#[test]
fn w18_house_static_drawer_rotates_to_wardrobe_and_replays() -> TestResult {
    run_case(None, DRAWER)
}

#[test]
fn w18_house_placed_drawer_rotation_keeps_children_and_eight_slots() -> TestResult {
    run_case(Some(DRAWER), CHAIR)
}

#[test]
fn w18_house_placed_verdant_head_rotates_into_kit_in_the_same_custody() -> TestResult {
    run_case(Some(VERDANT_HEAD), CHAIR)
}

#[test]
fn w18_house_static_verdant_head_rotates_into_kit_and_opens_its_tile() -> TestResult {
    run_case(None, VERDANT_HEAD)
}

#[test]
fn w18_house_placed_dormant_dracoyle_rotates_without_charging() -> TestResult {
    run_case(Some(DORMANT_DRACOYLE), CHAIR)
}

#[test]
fn w18_house_static_dormant_dracoyle_rotates_without_charging() -> TestResult {
    run_case(None, DORMANT_DRACOYLE)
}

fn run_case(placed_root: Option<&'static str>, base_definition: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("train5-house-rotation", move || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "train5_rotation", true, false).await?;
            let result = scenario(&h, placed_root, base_definition).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn scenario(h: &Harness, placed_root: Option<&str>, base_definition: &str) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let reference = index
        .definition_ref("Item", base_definition, "definition-r1")
        .ok_or("furniture definition")?;
    let solid = native
        .item_policy(base_definition, "definition-r1")
        .ok_or("furniture policy")?
        .record()
        .attributes
        .blocks_movement;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: CAPABILITY_HOUSE_V1,
            requires: &[],
        },
        OfferedCapability {
            id: CAPABILITY_HOUSE_TRANSFER_V1,
            requires: &[],
        },
        OfferedCapability {
            id: wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
            requires: &[CAPABILITY_HOUSE_V1],
        },
    ];
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        crate::foundation::RuntimeScopeRefV1::channel(
            deps.admitted.world_id,
            deps.admitted.channel_id,
        ),
        1,
        "policy-1",
        OFFERS,
    )
    .map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    source.continuity.selected_capabilities = SelectedCapabilities::select(
        OFFERS,
        &[
            CAPABILITY_HOUSE_V1,
            CAPABILITY_HOUSE_TRANSFER_V1,
            wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
        ],
    )
    .ok_or("House rotation capabilities")?;
    let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    transfer.extend(HOUSE.as_bytes());
    let (inside, transfer_reply) = owner
        .transfer_house(source, 1, &transfer)
        .await
        .ok_or("House transfer")?;
    let admitted = inside.ok_or_else(|| {
        format!(
            "House admission: {:?}",
            decode_house_transfer_refusal(&transfer_reply)
        )
    })?;
    let position = {
        let runtime = owner.runtime.lock().await;
        runtime
            .house_actor_state(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id,
            )
            .map_err(debug)?
            .position
    };
    let arrival = TilePos {
        x: u16::try_from(position.x)?,
        y: u16::try_from(position.y)?,
        floor: i8::try_from(-position.floor)?,
    };
    let neighbor = TilePos {
        x: arrival.x.checked_add(1).ok_or("neighbor tile")?,
        ..arrival
    };
    let north = TilePos {
        y: arrival.y.checked_sub(1).ok_or("bound furniture tile")?,
        ..arrival
    };
    let world = furniture_world(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        (base_definition, reference, solid),
        arrival,
        neighbor,
        north,
    )?;
    let furniture_cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    owner.movement_cells = (&furniture_cells).into();

    if let Some(root) = placed_root {
        seed_portable(h, root, [position.x, position.y, i32::from(position.floor)]).await?;
    }
    if matches!(placed_root, Some(DRAWER | "oteryn:item.tibia.i34278")) {
        assert_eq!(
            owner
                .move_loop_item(
                    admitted.runtime_actor.ok_or("House actor")?,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: admitted.item_fence
                    },
                    LoopMove {
                        item: ItemKey::Instance(id(75)),
                        count: None,
                        target: LoopTarget::Container(ItemKey::Instance(id(74))),
                        slot: None
                    },
                )
                .await,
            LoopMoveResult::Committed,
        );
    }
    // A busy holder parks the query; it was answered as a refusal (node run 51227611967, G07).
    let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
    let busy = crate::gameplay_transport::detect_parked_command(execute(
        &owner,
        admitted,
        2,
        Request::Query(0),
    ))
    .await;
    assert!(busy.is_err(), "a busy holder must park the House query");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let Some(Reply::Catalogue(catalogue)) = execute(&owner, admitted, 2, Request::Query(0)).await
    else {
        return Err("House rotation catalogue".into());
    };
    let base_target = |at| -> TestResult<Target> {
        let key = placement_key(at, 1).ok_or("furniture placement")?;
        Ok(Target::Base(WorldObjectTarget {
            placement: world
                .base()
                .digest()
                .into_iter()
                .chain(key.to_be_bytes())
                .collect(),
            expected_revision: 0,
        }))
    };
    let bound = base_target(north)?;
    let eligible = base_target(neighbor)?;
    if placed_root == Some(DRAWER) {
        assert_placed_drawer_rotation(h, &owner, admitted, &catalogue).await?;
    } else if placed_root == Some(VERDANT_HEAD) {
        assert_placed_rotation(h, &owner, admitted, &catalogue, DECORATION_KIT).await?;
    } else if placed_root == Some(DORMANT_DRACOYLE) {
        assert_placed_rotation(h, &owner, admitted, &catalogue, DORMANT_DRACOYLE_ROTATED).await?;
        let timer: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid)",
        )
        .bind(id(74).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(!timer);
    } else if placed_root.is_some() {
        assert_portable_rotation(h, &owner, admitted, &catalogue).await?;
    } else {
        assert!(
            catalogue
                .entries
                .iter()
                .all(|entry| matches!(entry.target, Target::Base(_)))
        );
    }
    let installed: Vec<_> = catalogue
        .entries
        .into_iter()
        .filter_map(|entry| matches!(entry.target, Target::Base(_)).then_some(entry.target))
        .collect();
    assert_eq!(
        installed,
        [eligible],
        "{base_definition} rotation catalogue"
    );
    assert!(!catalogue.more);
    assert_eq!(
        execute(&owner, admitted, 7, Request::Rotate(bound)).await,
        Some(Reply::Applied(UseDisposition::NothingToUse)),
    );
    let writes: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_house_base_decorations),
                (SELECT count(*) FROM game_house_base_decoration_receipts)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(writes, (0, 0));
    if base_definition == DRAWER {
        assert_static_rotation(h, &owner, admitted, &installed[0], neighbor, WARDROBE).await?;
    }
    if base_definition == DORMANT_DRACOYLE {
        assert_static_rotation(
            h,
            &owner,
            admitted,
            &installed[0],
            neighbor,
            DORMANT_DRACOYLE_ROTATED,
        )
        .await?;
        let deadline: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_house_base_decorations WHERE decay_deadline_ms IS NOT NULL)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert!(!deadline);
    }
    if base_definition == VERDANT_HEAD {
        use crate::gameplay_transport::world_spatial::{StepDirection, StepDisposition};
        let actor = admitted.runtime_actor.ok_or("House actor")?;
        let session = admitted.game_session_id;
        let (before, _) = owner
            .house_paced_step(actor, session, StepDirection::East)
            .await;
        assert_ne!(before.disposition, StepDisposition::Moved);
        assert_static_rotation(h, &owner, admitted, &installed[0], neighbor, DECORATION_KIT)
            .await?;
        let (after, _) = owner
            .house_paced_step(actor, session, StepDirection::East)
            .await;
        assert_eq!(after.disposition, StepDisposition::Moved);
        eprintln!("POSTGRES_CASE_COMPLETED verdant head releases its solid placement");
    }
    assert_receipt_read_refusals(h, &owner, admitted, base_target(neighbor)?).await?;
    eprintln!("POSTGRES_CASE_COMPLETED House catalogue only advertises the eligible placement");
    Ok(())
}

async fn assert_receipt_read_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: Target,
) -> TestResult {
    let Target::Base(placement) = &target else {
        return Err("House base placement".into());
    };
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    super::receipt_all_use_fixtures::fail_route_receipt_reads(h).await?;
    assert_eq!(
        execute(owner, admitted, 10, Request::Rotate(target.clone())).await,
        Some(Reply::Applied(UseDisposition::Rejected)),
        "explicit House rotation receipt read failure"
    );
    let wire = oteryn_protocol_oteryn::item_rotate::encode(
        &oteryn_protocol_oteryn::world_object::UseTarget::WorldObject(placement.clone()),
    )
    .map_err(debug)?;
    assert_eq!(
        owner
            .rotate_item(
                admitted,
                11,
                crate::gameplay_transport::item_rotate::Target::Map(placement.clone()),
                &wire,
            )
            .await,
        Some(UseDisposition::Rejected),
        "generic item rotation receipt read failure"
    );
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 12,
        item_fence: admitted.item_fence,
    };
    let refusal = owner
        .use_house_base_decoration(actor, command, placement)
        .await
        .ok_or("House decoration receipt read refusal")?;
    assert_eq!(refusal.disposition, UseDisposition::Rejected);
    Ok(())
}

async fn assert_static_rotation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: &Target,
    position: TilePos,
    destination: &str,
) -> TestResult {
    let position: Vec<u8> = [
        i32::from(position.x),
        i32::from(position.y),
        -i32::from(position.floor),
    ]
    .into_iter()
    .flat_map(i32::to_be_bytes)
    .collect();
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(admitted.world_id.as_bytes().as_slice())
    .bind(HOUSE)
    .bind(position)
    .execute(&h.pool)
    .await?;
    let request = Request::Rotate(target.clone());
    let committed = Some(Reply::Applied(UseDisposition::Committed));
    assert_eq!(
        execute(owner, admitted, 8, request.clone()).await,
        committed
    );
    assert_eq!(
        execute(owner, admitted, 8, request.clone()).await,
        committed
    );
    assert_eq!(
        execute(owner, admitted, 9, request).await,
        Some(Reply::Applied(UseDisposition::StaleState)),
    );
    let after: Vec<(String, String)> =
        sqlx::query_as("SELECT definition_key, revision::text FROM game_house_base_decorations")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(after, [(destination.into(), "1".into())]);
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_base_decoration_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, 1);
    eprintln!("POSTGRES_CASE_COMPLETED static rotation to {destination}");
    Ok(())
}

async fn assert_portable_rotation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &wire::Catalogue,
) -> TestResult {
    let contents = nested_contents(h).await?;
    assert_eq!(contents.len(), 1, "the cupboard starts populated");
    for ((command, item), source) in (3..).zip(71..=74).zip(SOURCES) {
        let before = item_state(h, item).await?;
        assert_eq!(before, (source.into(), 1));
        let target = Target::Item {
            item: id(item),
            expected_revision: before.1,
        };
        assert!(
            catalogue.entries.iter().any(|entry| entry.target == target),
            "{target:?}"
        );
        assert_eq!(
            execute(owner, admitted, command, Request::Rotate(target)).await,
            Some(Reply::Applied(UseDisposition::Committed)),
            "{source}",
        );
        let after = item_state(h, item).await?;
        if item == 74 {
            assert_eq!(after, (SOURCES[1].into(), before.1 + 1));
        } else {
            assert_eq!(after, before);
        }
    }
    assert_eq!(nested_contents(h).await?, contents);
    eprintln!("POSTGRES_CASE_COMPLETED Crystal no-ops and populated cupboard rotation");
    Ok(())
}

async fn assert_placed_drawer_rotation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &wire::Catalogue,
) -> TestResult {
    use crate::gameplay_transport::container_view::ContainerObservation;
    let contents = nested_contents(h).await?;
    assert_eq!(contents.len(), 1);
    let target = Target::Item {
        item: id(74),
        expected_revision: 1,
    };
    assert!(
        catalogue.entries.iter().any(|entry| entry.target == target),
        "placed drawer must be offered for rotation"
    );
    let committed = Some(Reply::Applied(UseDisposition::Committed));
    let request = Request::Rotate(target);
    assert_eq!(
        execute(owner, admitted, 3, request.clone()).await,
        committed
    );
    assert_eq!(execute(owner, admitted, 3, request).await, committed);
    assert_eq!(item_state(h, 74).await?, (WARDROBE.into(), 2));
    assert_eq!(nested_contents(h).await?, contents);
    let request = Request::Rotate(Target::Item {
        item: id(74),
        expected_revision: 2,
    });
    assert_eq!(execute(owner, admitted, 4, request).await, committed);
    assert_eq!(
        item_state(h, 74).await?,
        ("oteryn:item.tibia.i17355".into(), 3)
    );
    assert_eq!(nested_contents(h).await?, contents);
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let parent = ItemKey::Instance(id(74));
    assert!(matches!(
        owner.observe_container(actor, admitted.item_fence, parent).await,
        Some(ContainerObservation::Container { capacity: 8, entries, .. })
            if entries.len() == 1 && entries[0].key == ItemKey::Instance(id(75))
    ));
    for (command_id, target) in [
        (5, LoopTarget::MainBackpack),
        (6, LoopTarget::Container(parent)),
    ] {
        assert_eq!(
            owner
                .move_loop_item(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id,
                        item_fence: admitted.item_fence,
                    },
                    LoopMove {
                        item: ItemKey::Instance(id(75)),
                        count: None,
                        target,
                        slot: None,
                    }
                )
                .await,
            LoopMoveResult::Committed
        );
    }
    let capacity: i16 = sqlx::query_scalar(
        "SELECT capacity FROM game_house_container_roots WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(74).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(capacity, 8);
    eprintln!("POSTGRES_CASE_COMPLETED placed drawer retains eight slots");
    Ok(())
}

async fn assert_placed_rotation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &wire::Catalogue,
    destination: &str,
) -> TestResult {
    let target = Target::Item {
        item: id(74),
        expected_revision: 1,
    };
    assert!(
        catalogue.entries.iter().any(|entry| entry.target == target),
        "placed rotation to {destination} must be offered"
    );
    let item = id(74);
    let custody = || {
        sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT jsonb_build_array(to_jsonb(l),to_jsonb(p)) FROM game_item_house_interior_locations l
         JOIN game_item_house_reclaim_provenance p USING(item_instance_id)
         WHERE l.item_instance_id=encode($1,'hex')::uuid",
    ).bind(item.as_slice()).fetch_one(&h.pool)
    };
    let before = custody().await?;
    let request = Request::Rotate(target);
    let committed = Some(Reply::Applied(UseDisposition::Committed));
    assert_eq!(
        execute(owner, admitted, 3, request.clone()).await,
        committed
    );
    assert_eq!(execute(owner, admitted, 3, request).await, committed);
    assert_eq!(item_state(h, 74).await?, (destination.into(), 2));
    assert_eq!(custody().await?, before);
    eprintln!("POSTGRES_CASE_COMPLETED placed rotation to {destination}");
    Ok(())
}

async fn seed_portable(h: &Harness, root: &str, position: [i32; 3]) -> TestResult {
    let mut entries = SOURCES.map(|source| (source, 1)).to_vec();
    entries[3].0 = root;
    entries.push((super::house_balloon_fixtures::INNER, 1));
    seed_main_backpack(h, &entries).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id IN (SELECT encode(ids,'hex')::uuid FROM unnest($1::bytea[]) AS ids)")
        .bind((71..=74).map(|n| id(n).to_vec()).collect::<Vec<_>>()).execute(&mut *tx).await?;
    let position: Vec<u8> = position.into_iter().flat_map(i32::to_be_bytes).collect();
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    for item in 71..=74 {
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,encode($1,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position)
            .bind(i64::from(item - 70)).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($1,'hex')::uuid,1)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn item_state(h: &Harness, item: u8) -> TestResult<(String, u64)> {
    let (key, revision): (String, String) = sqlx::query_as(
        "SELECT definition_production_key, state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(item).as_slice()).fetch_one(&h.pool).await?;
    Ok((key, revision.parse()?))
}

async fn nested_contents(h: &Harness) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_array(to_jsonb(n), to_jsonb(i), to_jsonb(p)) FROM game_item_nested_entries n
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_house_nested_reclaim_provenance p USING (item_instance_id)
         WHERE n.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY n.placement_ordinal",
    )
    .bind(id(74).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

fn furniture_world(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    (key, reference, solid): (&str, std::num::NonZeroU32, Option<bool>),
    arrival_position: TilePos,
    neighbor: TilePos,
    bound_position: TilePos,
) -> TestResult<boot::BundleWorld> {
    use boot::tests as fixture;
    use oteryn_world_bundle::{bundle, sector::Item};
    let (bytes, mut pins) =
        fixture::bundle_with_item_ids(("oteryn:item.tibia.i1629", 0), (key, reference.get() - 1));
    let mut data = bundle::read(&bytes).map_err(debug)?;
    let sector = data.sectors.first_mut().ok_or("sector")?;
    let mut arrival = sector
        .tiles
        .iter()
        .find(|tile| tile.x == 7)
        .ok_or("House tile")?
        .clone();
    let item = arrival.items.pop().ok_or("furniture")?;
    arrival.x = arrival_position.x;
    arrival.y = arrival_position.y;
    arrival.house =
        crate::gameplay_transport::house_query::source_house_id(HOUSE).ok_or("source House")?;
    let mut furniture = arrival.clone();
    furniture.x = neighbor.x;
    furniture.y = neighbor.y;
    let mut bound_tile = arrival.clone();
    bound_tile.x = bound_position.x;
    bound_tile.y = bound_position.y;
    let mut bound = Item {
        attrs: Default::default(),
        ..item
    };
    bound.attrs.description = Some("Bound fixture furniture".into());
    bound_tile.items.push(bound);
    furniture.items.push(Item {
        attrs: Default::default(),
        ..item
    });
    sector.tiles = vec![bound_tile, arrival, furniture];
    sector.sx = 1009;
    sector.sy = 1025;
    data.manifest.world.min_x = 32288;
    data.manifest.world.min_y = 32800;
    data.manifest.world.max_x = 32320;
    data.manifest.world.max_y = 32832;
    let bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,
        &data.sectors,
        &data.spawns,
        &data.npcs,
    )
    .map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: arrival_position,
        },
        world,
        channel,
        |candidate| {
            if candidate == key {
                Some(crate::map::facts::ItemDefinition {
                    reference,
                    solid,
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                })
            } else {
                fixture::door_items(candidate)
            }
        },
    )
    .map_err(debug)
}
