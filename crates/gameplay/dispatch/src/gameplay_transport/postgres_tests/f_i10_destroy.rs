//! Channel destruction through native targeted USE and the authored map timer.
//!
//! The durable destroy targets (2295, 2296, 4995) are House Items: no player path puts
//! one on a Channel cell. Bars a player cuts there are base map objects.

use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    WrongTool,
    Unbreakable,
    Residue,
    GroundDrop,
    ForcedRow,
}

#[test]
fn channel_destroy_refuses_the_wrong_tool_without_changing_the_bar() -> TestResult {
    run_case(
        Case::WrongTool,
        "channel_destroy_refuses_the_wrong_tool_without_changing_the_bar",
    )
}

#[test]
fn channel_destroy_refuses_an_unbreakable_map_target() -> TestResult {
    run_case(
        Case::Unbreakable,
        "channel_destroy_refuses_an_unbreakable_map_target",
    )
}

#[test]
fn channel_destroy_installs_the_donor_residue_then_restores_the_bar() -> TestResult {
    run_case(
        Case::Residue,
        "channel_destroy_installs_the_donor_residue_then_restores_the_bar",
    )
}

#[test]
fn channel_ground_refuses_a_drop_of_every_house_destroy_target() -> TestResult {
    run_case(
        Case::GroundDrop,
        "channel_ground_refuses_a_drop_of_every_house_destroy_target",
    )
}

#[test]
fn channel_destroy_leaves_a_forced_house_target_row_untouched() -> TestResult {
    run_case(
        Case::ForcedRow,
        "channel_destroy_leaves_a_forced_house_target_row_untouched",
    )
}

/// The Items the durable destroy rule admits (`house_furnishing::destroy_remains`).
const HOUSE_TARGETS: [&str; 3] = [
    "oteryn:item.tibia.i2295",
    "oteryn:item.tibia.i2296",
    "oteryn:item.tibia.i4995",
];

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            super::fixture::run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "f_i10_destroy", true, false)
                    .await?;
                let result = Box::pin(scenario(&h, case)).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I10 destroy scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    const START: (u16, u16) = (32809, 32580);
    const TARGET: (u16, u16) = (32809, 32581);
    const BAR: u16 = 2292;
    // Crystal 201189f8 data-global/scripts/lib/register_actions.lua:112 maps 2292 to 3146.
    const RESIDUE: u16 = 3146;
    let (start_x, start_y) = START;
    let (x, y) = TARGET;
    super::reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let start = TilePos {
        x: start_x,
        y: start_y,
        floor: -8,
    };
    let target = TilePos {
        x,
        y,
        floor: start.floor,
    };
    let boot = || {
        super::source_world_crop::world(
            TilePos {
                x: x.min(start_x),
                y: y.min(start_y),
                ..start
            },
            TilePos {
                x: x.max(start_x),
                y: y.max(start_y),
                ..start
            },
            start,
            native,
        )
    };
    let map = boot()?;
    super::arena_match_fixtures::fixture::runtime_at(
        &mut deps,
        active,
        &pin,
        &map,
        MovementLocalPosition {
            x: i32::from(start.x),
            y: i32::from(start.y),
            floor: 8,
        },
    )?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;

    let tool = if case == Case::WrongTool {
        "oteryn:item.tibia.i3457"
    } else {
        "oteryn:item.tibia.i3264"
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    // The backpack rows of the targets are a fixture: they cannot be picked up either.
    let mut carried = vec![(tool, 1)];
    if case == Case::GroundDrop {
        carried.extend(HOUSE_TARGETS.map(|key| (key, 1)));
    }
    super::item_look_fixtures::seed_main_backpack(h, &carried).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(map.frame_binding_digest(deps.admitted.world_id).as_slice())
            .execute(&h.pool).await?;

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("use and map capabilities")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;

    let key = placement_key(target, 1).ok_or("bar placement")?;
    let clicked = if case == Case::Unbreakable {
        placement_key(target, 0).ok_or("ground placement")?
    } else {
        key
    };
    let palette_id = *map
        .base()
        .tile(x, y, target.floor)
        .ok_or("bar tile")?
        .ids()
        .get(1)
        .ok_or("bar item")?;
    let current = || {
        map.facts()
            .base_entry(target, 1, palette_id)
            .map(|entry| entry.appearance_id)
    };
    if case == Case::GroundDrop {
        return refuse_ground_custody(h, &owner, admitted, start).await;
    }
    if case == Case::ForcedRow {
        return destroy_leaves_forced_ground_row(h, &owner, admitted, &map, &pin, start).await;
    }

    let state = async || -> TestResult<(i16, i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT lifecycle,quantity,(SELECT count(*) FROM game_house_furniture_destroy_receipts)
             FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(71).as_slice())
        .fetch_one(&h.pool)
        .await?)
    };
    let before = state().await?;
    assert_eq!(before, (1, 1, 0));
    assert_eq!(current(), Some(BAR));
    assert!(!map.enterable(target));
    let mut placement = map.base().digest().to_vec();
    placement.extend_from_slice(&clicked.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let tool_ref = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", tool, "definition-r1"))
        .ok_or("tool definition")?;
    if case != Case::Residue {
        let (_, reply, _) = super::item_craft_fixtures::exchange(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(tool_ref),
        )
        .await?;
        assert_eq!(reply, UseDisposition::NothingToUse);
        assert_eq!(map.facts().object_revision(clicked), 0);
        assert_eq!(map.facts().object_revision(key), 0);
        assert_eq!(map.facts().next_movement_decay_time(), None);
        assert_eq!(current(), Some(BAR));
        assert!(!map.enterable(target));
        assert_eq!(state().await?, before);
        return Ok(());
    }

    // Crystal rolls anew for each swing. Advance the owner clock by the use-with cooldown.
    let mut last_attempt_started = 0;
    for _ in 0..80 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN)
            .ok_or("owner clock")?;
        last_attempt_started = owner.owner_now().get();
        let (next, reply, _) = super::item_craft_fixtures::exchange(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(tool_ref),
        )
        .await?;
        assert_eq!(reply, UseDisposition::Committed);
        admitted = next;
        if map.facts().object_revision(key) != 0 {
            break;
        }
    }
    assert_eq!(current(), Some(RESIDUE));
    assert_eq!(map.facts().object_revision(key), 1);
    assert!(map.enterable(target));
    assert_eq!(state().await?, before);

    let due = map
        .facts()
        .next_movement_decay_time()
        .ok_or("residue deadline")?;
    // Crystal 201189f8 data/items/items.xml:7644-7647 gives residue 3146 a 120-second timer.
    let duration_us: u64 = Duration::from_secs(120).as_micros().try_into()?;
    assert!(
        (last_attempt_started + duration_us..=owner.owner_now().get() + duration_us).contains(&due)
    );
    assert_eq!(map.facts().expire_movement_items(due - 1), 0);
    assert_eq!(current(), Some(RESIDUE));
    assert_eq!(map.facts().expire_movement_items(due), 1);
    assert_eq!(current(), Some(BAR));
    assert_eq!(map.facts().object_revision(key), 2);
    assert!(!map.enterable(target));
    assert_eq!(state().await?, before);
    Ok(())
}

/// Neither a player drop nor a native ground mint can put a target on the Channel.
async fn refuse_ground_custody(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    tile: TilePos,
) -> TestResult {
    use crate::durability::native_world_items::QualifiedItemDefinition;

    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active Channel item catalogue")?;
    let custody = async || -> TestResult<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT
                (SELECT count(*) FROM game_item_container_entries JOIN game_item_instances
                    USING(item_instance_id)
                 WHERE definition_production_key=ANY($1) AND lifecycle=1 AND quantity=1),
                (SELECT count(*) FROM game_item_ground_locations JOIN game_item_instances
                    USING(item_instance_id)
                 WHERE definition_production_key=ANY($1))",
        )
        .bind(HOUSE_TARGETS.map(String::from).to_vec())
        .fetch_one(&h.pool)
        .await?)
    };
    assert_eq!(custody().await?, (3, 0));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            12,
            14,
            15,
            18,
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
        ],
    )
    .ok_or("item move capabilities")?;
    for key in HOUSE_TARGETS {
        let policy = native
            .item_policy(key, "definition-r1")
            .ok_or("target policy")?;
        assert!(QualifiedItemDefinition::from_native_policy(policy).is_err());
        let reference = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
            .ok_or("target reference")?;
        let command_id = admitted.continuity.next_command_id;
        let (next, result, _) = super::map_seed_planting_fixtures::drop_exchange_at(
            owner,
            admitted,
            command_id,
            None,
            reference,
            1,
            false,
            oteryn_protocol_oteryn::item_view::WorldTilePosition {
                x: i32::from(tile.x),
                y: i32::from(tile.y),
                floor: -i16::from(tile.floor),
            },
        )
        .await?;
        admitted = next;
        assert_eq!(
            result,
            Some(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::NotSupported)
        );
        assert_eq!(custody().await?, (3, 0));
    }
    Ok(())
}

/// A ground row forced past the guards is not destroyable on a Channel: nothing changes.
async fn destroy_leaves_forced_ground_row(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    map: &crate::map::boot::BundleWorld,
    pin: &crate::content::NativeEntryContentPin,
    tile: TilePos,
) -> TestResult {
    use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};

    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active Channel item catalogue")?;
    let source = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i3264", "definition-r1"))
        .ok_or("sword reference")?;
    let fence = admitted.item_fence.ok_or("Channel item fence")?;
    let position = crate::durability::map_item_mint_audit::map_item_spatial_position(
        tile.x, tile.y, tile.floor,
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
            definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',
            'oteryn:item.tibia.i2295','definition-r1',1,1,encode($3,'hex')::uuid)",
    ).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,
            content_revision,native_room_placement_context,stack_ordinal)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
            $4::text::numeric,$5,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),
            $6,$7,$8,nextval('game_item_ground_stack_ordinal_seq'))",
    )
    .bind(id(72).as_slice())
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(&position)
    .bind(crate::map::overlay::map_revision(map.base()))
    .bind(format!(
        "sha256:{}",
        native
            .source_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ))
    .bind(pin.frame_binding().digest().as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(std::num::NonZeroU64::MIN)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (_, reply, _) = exchange_with_operands(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        ExchangeOperands {
            current_source: Some(source),
            selected_target: Some(SelectedTarget::OnMap(
                i32::from(tile.x),
                i32::from(tile.y),
                -i16::from(tile.floor),
                2295,
            )),
            ..Default::default()
        },
    )
    .await?;
    let untouched: (i16, i64, bool) = sqlx::query_as(
        "SELECT lifecycle,quantity,
            EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=i.item_instance_id)
         FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(72).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        (reply, untouched),
        (UseDisposition::NothingToUse, (1, 1, true))
    );
    let on_cell: Vec<(String, i64)> = sqlx::query_as(
        "SELECT definition_production_key,quantity FROM game_item_instances
         JOIN game_item_ground_locations USING(item_instance_id)
         WHERE channel_id=encode($1,'hex')::uuid AND spatial_position=$2",
    )
    .bind(id(43).as_slice())
    .bind(position)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(on_cell, [("oteryn:item.tibia.i2295".into(), 1)]);
    Ok(())
}
