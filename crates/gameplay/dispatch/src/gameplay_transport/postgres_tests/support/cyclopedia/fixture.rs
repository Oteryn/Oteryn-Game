use super::*;
use tokio::io::AsyncWriteExt;

use crate::foundation::{MessageType, decode_wire_envelope};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};

use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};

async fn exchange_with_delta(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
    require_delta: bool,
    advance_lease: Option<&sqlx::PgPool>,
) -> TestResult<(CommandStatus, Vec<u8>, Vec<u8>)> {
    let before = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1024);
    let serving = async move {
        let ended = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        ended
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        if let Some(pool) = advance_lease {
            move_session_lease(pool, before.game_session_id, 1).await?;
        }
        write_frame(
            &mut client,
            &encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        let reply = loop {
            let frame = read_frame(&mut client).await?;
            let env = decode_wire_envelope(&frame).map_err(debug)?;
            if env.message_type() == MessageType::CommandResult {
                let r = decode_command_result(env.payload()).map_err(debug)?;
                assert_eq!(r.command_id, id);
                break (r.status, r.payload.to_vec(), frame);
            }
        };
        if require_delta {
            loop {
                let frame = read_frame(&mut client).await?;
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                if env.message_type() == MessageType::StateDelta {
                    let delta =
                        oteryn_protocol_oteryn::decode_state_delta(env.payload()).map_err(debug)?;
                    assert_eq!(
                        delta.domain_id, 9,
                        "the bank-fee coin change refreshes the inventory"
                    );
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(reply)
    };
    let (ended, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        harness_fixture::join_two(serving, driving),
    )
    .await?;
    match &ended {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current)
        | crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(current, _) => {
            *admitted = *current
        }
        _ => {}
    }
    result
        .map_err(|error| format!("cyclopedia command {id}/{kind} ended {ended:?}: {error}").into())
}

pub(in super::super) fn world(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
) -> TestResult<crate::map::boot::BundleWorld> {
    world_with_subareas(deps, generation, false)
}

pub(in super::super) fn world_with_subareas(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
    include_uncovered_area: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    build_world(deps, generation, include_uncovered_area, None)
}

pub(in super::super) fn world_with_raid_subarea(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
    raid_position: oteryn_gameplay_encounter_rules::raid::RaidPosition,
) -> TestResult<crate::map::boot::BundleWorld> {
    build_world(deps, generation, false, Some(raid_position))
}

fn build_world(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
    include_uncovered_area: bool,
    raid_position: Option<oteryn_gameplay_encounter_rules::raid::RaidPosition>,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{
        bundle,
        sector::{Attrs, Item, Tile},
        writer::Sector,
    };
    let index = generation
        .native_gameplay()
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let backpack = index
        .definition_ref("Item", "oteryn:item.tibia.i2854", "definition-r1")
        .ok_or("backpack definition")?;
    let gold = index
        .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
        .ok_or("coin definition")?;
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        ("oteryn:item.tibia.i2854", backpack.get() - 1),
        ("oteryn:item.tibia.i3031", gold.get() - 1),
    );
    let mut parsed = bundle::read(&bytes)?;
    // Two rows hold at most six POIs four tiles apart outside the entry window (x <= 10),
    // so x >= 11 extends to eight rows; walks to POIs stay on rows that exist.
    let mut tiles = Vec::new();
    for y in 0..9 {
        for x in (0..32).filter(|x| y < 2 || *x >= 11) {
            tiles.push(Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: vec![],
                items: vec![Item {
                    palette: 0,
                    depth: 0,
                    attrs: Attrs::default(),
                }],
            });
        }
    }
    parsed.sectors = vec![Sector {
        floor: -7,
        sx: 0,
        sy: 0,
        tiles,
    }];
    {
        use oteryn_world_bundle::subarea::{Area, Mask, Run, Table};
        let hash = "a".repeat(64);
        let area_ids = if include_uncovered_area { 1..=5 } else { 1..=3 };
        let mask_ids = [2, 3]
            .into_iter()
            .chain(include_uncovered_area.then_some(5));
        parsed.manifest.subareas = Table {
            client_version: "15.30".into(),
            candidate_sha256: hash.clone(),
            areas: area_ids
                .map(|id| Area {
                    id,
                    key: format!("oteryn:content.area.fixture{id}"),
                    name: format!("Area {id}"),
                    parent: match id {
                        2 | 3 => Some(1),
                        5 => Some(4),
                        _ => None,
                    },
                    source_record_sha256: hash.clone(),
                    town_id: None,
                    hometown: false,
                    temple: None,
                })
                .collect(),
            masks: mask_ids
                .map(|subarea| Mask {
                    subarea,
                    asset: format!("content/assets/files/subarea-{subarea:04}-{hash}.bmp.lzma"),
                    compressed_sha256: hash.clone(),
                    bmp_sha256: hash.clone(),
                    source_record_sha256: hash.clone(),
                    source_tiles: 256,
                    admitted_tiles: match subarea {
                        2 => 256,
                        3 => 7,
                        _ => 0,
                    },
                })
                .collect(),
            runs: (0..8)
                .map(|y| Run {
                    floor: -7,
                    y,
                    begin: 0,
                    end: 32,
                    subarea: 2,
                })
                .chain([Run {
                    floor: -7,
                    y: 8,
                    begin: 11,
                    end: 18,
                    subarea: 3,
                }])
                .collect(),
            ..Table::default()
        };
    }
    if let Some(position) = raid_position {
        let x = u16::try_from(position.x)?;
        let y = u16::try_from(position.y)?;
        // The admitted mask is on the surface even though Ferumbras spawns above it.
        let floor = -7;
        let table = &mut parsed.manifest.subareas;
        let tile = parsed.sectors[0]
            .tiles
            .first()
            .ok_or("fixture tile")?
            .clone();
        table.runs.push(oteryn_world_bundle::subarea::Run {
            floor,
            y,
            begin: x,
            end: x + 1,
            subarea: 3,
        });
        table.masks[1].admitted_tiles += 1;
        parsed.sectors.push(Sector {
            floor,
            sx: x / 32,
            sy: y / 32,
            tiles: vec![Tile { x, y, ..tile }],
        });
        table.runs.sort_by_key(|run| (run.floor, run.y, run.begin));
        parsed.manifest.world.max_x = parsed.manifest.world.max_x.max(x + 1);
        parsed.manifest.world.max_y = parsed.manifest.world.max_y.max(y + 1);
        parsed.sectors.sort_by_key(bundle::order);
    }
    let bytes =
        oteryn_world_bundle::writer::write(&parsed.manifest, &parsed.sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: true,
                door: false,
            })
        },
    )
    .map_err(debug)
}

pub(in super::super) async fn seed(h: &Harness, bundle: [u8; 32]) -> TestResult {
    // Explicit fixture seed, never a product writer. Runtime assertions below use the
    // normal restricted runtime role, including fee audit and revision constraints.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'fixture-cyclopedia',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
        .bind(id(42).as_slice()).bind(bundle.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(id(42).as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
        .execute(&mut *tx)
        .await?;
    let uuid = |n| crate::durability::item_fee_burn::test_support::uuid(n);
    let seed = format!(
        "INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES({}, {}, {},1,sha256('seed'),{},{},{},{},1,1000,0,1,sha256('seed'),0,{},{},{}); INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES({},{},{},{},1,1000,0,1000,{}); INSERT INTO game_account_bank_balances VALUES({},{},1000,{});",
        uuid(80),
        uuid(81),
        uuid(82),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(43),
        uuid(83),
        uuid(84),
        uuid(70),
        uuid(85),
        uuid(81),
        uuid(40),
        uuid(42),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(85)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    let seed = format!(
        "{}{} INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES({},{},{},{}); INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES({},{},{},{},1,{});",
        crate::durability::item_fee_burn::test_support::item(
            70,
            "oteryn:item.tibia.i2854",
            "definition-r1",
            1
        ),
        crate::durability::item_fee_burn::test_support::item(
            72,
            "oteryn:item.tibia.i3031",
            "definition-r1",
            5
        ),
        uuid(41),
        uuid(70),
        uuid(42),
        uuid(74),
        uuid(41),
        uuid(70),
        uuid(72),
        uuid(42),
        uuid(75)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn move_session_lease(
    pool: &sqlx::PgPool,
    session: crate::foundation::GameSessionId,
    by: i64,
) -> TestResult {
    let changed = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
         SET character_lease_generation = character_lease_generation + $2
         WHERE game_session_id = encode($1, 'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .bind(by)
    .execute(pool)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    Ok(())
}

/// The join proves the item fence itself, so the durable lease moves between the join and the
/// command. It is put back afterwards.
pub(in super::super) async fn exchange_frame_with_moved_lease(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
    pool: &sqlx::PgPool,
) -> TestResult<Vec<u8>> {
    let (_, _, frame) =
        exchange_with_delta(owner, admitted, id, kind, payload, false, Some(pool)).await?;
    move_session_lease(pool, admitted.game_session_id, -1).await?;
    Ok(frame)
}

pub(in super::super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let (status, payload, _) =
        exchange_with_delta(owner, admitted, id, kind, payload, false, None).await?;
    Ok((status, payload))
}

pub(in super::super) async fn exchange_frame(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (_, _, frame) =
        exchange_with_delta(owner, admitted, id, kind, payload, false, None).await?;
    Ok(frame)
}

pub(in super::super) async fn exchange_inventory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let (status, payload, _) =
        exchange_with_delta(owner, admitted, id, kind, payload, true, None).await?;
    Ok((status, payload))
}
