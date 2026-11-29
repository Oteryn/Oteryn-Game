//! P14 client replay capture: the real OFFLINE_TRAINING replies for an unknown handle (refused)
//! and for a walked-to authored statue (disposition 3). The consumer is `apply` in
//! `apps/client/src/features/0054-training/protocol.rs`.
use super::client_row_p15::training_reply;
use super::full_row_p14::{
    TrainingCollateral, general_stats, offline_payload, offline_status_matches, prepare_premium,
    training_receipt, verify_no_training_collateral, verify_statue_close, verify_training_relog,
    walk_first_attempt,
};
use super::*;
use oteryn_dev_client::{DevClientSession, native_session::GatedCommandResult};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::loop_training::{
    CAPABILITY_TRAINING_V1, COMMAND_TYPE_OFFLINE_TRAINING, TrainingResult,
};
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin, MapTile};
use std::num::{NonZeroU32, NonZeroU64};

const STATUE_BUDGET: Duration = Duration::from_secs(120);
const RELOG_BUDGET: Duration = Duration::from_secs(40);

pub(super) const STATUE_KEY: &str = "oteryn:item.tibia.i16201";
pub(super) const STATUE: TilePos = TilePos {
    x: 32350,
    y: 32238,
    floor: -7,
};

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::write(root.join(name), bytes)?;
    Ok(())
}

fn adjacent(a: TilePos, b: TilePos) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

pub(super) fn verify_statue_placement(bytes: &[u8], reference: NonZeroU32) -> TestResult {
    let mut matches = 0;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        if sector.floor == STATUE.floor {
            for tile in sector.tiles {
                if (tile.x, tile.y) == (STATUE.x, STATUE.y) {
                    matches += tile
                        .items
                        .iter()
                        .filter(|item| {
                            manifest.palette[item.palette as usize].id + 1 == reference.get()
                        })
                        .count();
                }
            }
        }
        Ok(())
    })?;
    if matches != 1 {
        return Err(format!("expected one {STATUE_KEY} at {STATUE:?}, found {matches}").into());
    }
    Ok(())
}

pub(super) fn map_statue_handle(
    client: &mut DevClientSession,
    reference: NonZeroU32,
) -> TestResult<ItemHandle> {
    let player = tile(client.world_spatial().actor_position)?;
    if !adjacent(player, STATUE) {
        return Err("player did not reach the pinned statue".into());
    }
    let snapshot = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("missing map snapshot")?;
    pinned_statue_handle(&snapshot.tiles, reference)
}

fn pinned_statue_handle(tiles: &[MapTile], reference: NonZeroU32) -> TestResult<ItemHandle> {
    let mut handles = tiles
        .iter()
        .filter(|map_tile| tile(map_tile.position).is_ok_and(|at| at == STATUE))
        .flat_map(|map_tile| &map_tile.items)
        .filter_map(|item| match (item.definition, item.origin) {
            (MapDefinition::Item(actual), MapOrigin::Handle(handle)) if actual == reference => {
                Some(handle)
            }
            _ => None,
        });
    let handle = handles.next().ok_or("pinned statue has no live handle")?;
    if handles.next().is_some() {
        return Err("pinned statue tile published more than one matching handle".into());
    }
    Ok(handle)
}

pub(super) async fn durable_training_state(
    database_url: &str,
    character: &[u8; 16],
) -> TestResult<(i32, i16)> {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(database_url).await?;
    let state = sqlx::query_as(
        "SELECT offline_pool_s, offline_skill FROM game_character_build_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(state)
}

pub(super) fn verify_pinned_skill(skill: i16) -> TestResult {
    // TibiaWiki Skill Trainer (Distance) identifies item 16201.
    // The durable offline-training family for distance is 5.
    const DISTANCE_TRAINING_FAMILY: i16 = 5;
    if skill != DISTANCE_TRAINING_FAMILY {
        return Err(format!(
            "pinned distance statue persisted skill {skill}, expected {DISTANCE_TRAINING_FAMILY}"
        )
        .into());
    }
    Ok(())
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn offline(
    client: &mut DevClientSession,
    payload: &[u8],
    expected: CommandStatus,
) -> TestResult<(GatedCommandResult, TrainingResult, Vec<u8>)> {
    let (reply, envelope) = client
        .session_mut()
        .gated_command_with_envelope(
            CAPABILITY_TRAINING_V1,
            COMMAND_TYPE_OFFLINE_TRAINING,
            payload,
        )
        .await?;
    if !offline_status_matches(reply.status, expected) {
        return Err(format!(
            "offline training expected={expected:?} status={:?} typed={:?} command_id={} server_sequence={} payload={:?}",
            reply.status, training_reply(&reply.payload), reply.command_id, reply.server_sequence, reply.payload
        )
        .into());
    }
    let decoded = training_reply(&reply.payload).ok_or("malformed training reply")?;
    Ok((reply, decoded, envelope))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let started = tokio::time::Instant::now();
    let capture_dir = required("E2E_ALL_CAPTURE_DIR")?;
    let capture_dir = Path::new(&capture_dir);
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let reference = index
        .definition_ref("Item", STATUE_KEY, "definition-r1")
        .ok_or("pinned statue definition missing")?;
    verify_statue_placement(&bytes, reference)?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_P14_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let character = &scope.characters[0];
    let (before_session, refused_frame, refused_request, refused_envelope, selected_frame, selected_request, selected_envelope, selected, statue) =
        verdict::indexed_timeout(STATUE_BUDGET.saturating_sub(started.elapsed()), async {
            let mut client = connect_character(&scope, 0x40, 0).await?;
            let mut collateral = TrainingCollateral::new(&client)?;
            collateral.require_baseline(&mut client).await?;
            prepare_premium(&mut client, "P14.client").await?;
            let before_session = client.join_snapshot().game_session_id;
            let before_position = client.world_spatial().actor_position;
            let before_pool = general_stats(&mut client).await?;
            let before_training = durable_training_state(clients.url, character).await?;
            if before_training.1 != -1 {
                return Err(format!("P14 precondition already had a selected skill: {before_training:?}").into());
            }
            let inventory = client.session_mut().inventory().cloned().ok_or("missing initial inventory")?;
            collateral.begin(&mut client)?;
            let refused_request = offline_payload(NonZeroU64::MAX);
            let (refused_frame, refused, refused_envelope) =
                offline(&mut client, &refused_request, CommandStatus::Rejected).await?;
            evidence(&format!("P14_REFUSAL command_id={} server_sequence={} result={refused:?}", refused_frame.command_id, refused_frame.server_sequence));
            if refused != TrainingResult::REFUSED {
                return Err(format!("unknown handle reply={refused:?}").into());
            }
            let after_pool = general_stats(&mut client).await?;
            let after_training = durable_training_state(clients.url, character).await?;
            if client.join_snapshot().game_session_id != before_session
                || client.session_mut().inventory() != Some(&inventory)
                || after_pool != before_pool
                || after_training != before_training
            {
                return Err(format!(
                    "unknown handle changed session, inventory, or exact training state: {before_training:?}->{after_training:?}"
                ).into());
            }
            verify_no_training_collateral(&mut client, before_position)?;
            capture(capture_dir, "p14-refused.bin", &refused_envelope)?;

            let from = tile(client.world_spatial().actor_position)?;
            let path = route(world, from, |at| {
                adjacent(at, STATUE)
            })
            .ok_or("no reachable authored statue")?;
            walk_first_attempt(&mut client, world, &path, &mut collateral).await?;
            let statue = map_statue_handle(&mut client, reference)?;
            let statue_position = client.world_spatial().actor_position;
            if training_receipt(clients.url, character, before_session.as_bytes()).await?.is_some() {
                return Err("P14 client session already had a training logout receipt".into());
            }
            collateral.begin(&mut client)?;
            let selected_request = offline_payload(statue);
            let (selected_frame, selected, selected_envelope) = offline(&mut client, &selected_request, CommandStatus::Accepted).await?;
            if selected.disposition != 3
                || selected.revision == 0
                || selected.charges != 0
                || selected.pool_seconds != super::full_row_p14::MAX_TRAINING_POOL_SECONDS
            {
                return Err(format!("statue reply={selected:?}").into());
            }
            verify_statue_close(&mut client, clients.url, statue_position, selected_frame.command_id, selected_frame.server_sequence).await?;
            capture(capture_dir, "p14-selected.bin", &selected_envelope)?;
            Ok::<_, Box<dyn std::error::Error>>((
                before_session, refused_frame, refused_request, refused_envelope, selected_frame,
                selected_request, selected_envelope, selected, statue,
            ))
        }).await.map_err(|_| "P14 statue phase timed out")??;

    let relog_pool = verdict::indexed_timeout(RELOG_BUDGET, async {
        let mut fresh = connect_character(&scope, 0x41, 0).await?;
        let mut collateral = TrainingCollateral::new(&fresh)?;
        collateral.require_baseline(&mut fresh).await?;
        let (relog_pool, relog_skill) = verify_training_relog(
            &mut fresh,
            clients.url,
            character,
            *before_session.as_bytes(),
            selected,
        )
        .await?;
        verify_pinned_skill(relog_skill)?;
        super::full_row_p14::verify_cleanup_logout(&mut fresh, clients.url, &mut collateral)
            .await?;
        Ok::<_, Box<dyn std::error::Error>>(relog_pool)
    })
    .await
    .map_err(|_| "P14 fresh-login phase timed out")??;
    evidence(&format!(
        "P14_CHECK row=P14.client step=relog pool_minutes={relog_pool} receipt_revision={}",
        selected.revision
    ));
    let expected = format!(
        "refused_disposition={}\nselected_disposition={}\nselected_pool_seconds={}\nselected_charges={}\nsession={}\nrefused_status={}\nrefused_command_id={}\nrefused_sequence={}\nselected_status={}\nselected_command_id={}\nselected_sequence={}\nrelog_pool_minutes={}\nselected_revision={}\nselected_handle={}\nrefused_request={}\nselected_request={}\nrefused_envelope={}\nselected_envelope={}\n",
        TrainingResult::REFUSED.disposition,
        selected.disposition,
        selected.pool_seconds,
        selected.charges,
        uuid_text(before_session.as_bytes()),
        refused_frame.status as u32,
        refused_frame.command_id,
        refused_frame.server_sequence,
        selected_frame.status as u32,
        selected_frame.command_id,
        selected_frame.server_sequence,
        relog_pool,
        selected.revision,
        statue.get(),
        hex_bytes(&refused_request),
        hex_bytes(&selected_request),
        hex_bytes(&refused_envelope),
        hex_bytes(&selected_envelope),
    );
    capture(capture_dir, "p14-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        STATUE_BUDGET + RELOG_BUDGET,
        verdict::observe(journey(clients)),
    )
    .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P14.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P14.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P14.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::world_map::MapItem;

    #[test]
    fn live_handle_from_a_neighbor_or_the_wrong_statue_cannot_satisfy_p14() -> TestResult {
        let reference = NonZeroU32::new(10).ok_or("test statue reference")?;
        let other = NonZeroU32::new(11).ok_or("test neighboring statue reference")?;
        let handle = NonZeroU64::new(12).ok_or("test live handle")?;
        let item = MapItem {
            definition: MapDefinition::Item(reference),
            origin: MapOrigin::BaseOrdinal {
                ordinal: 1,
                object_revision: 0,
            },
            count: 1,
            sub_type: 0,
            appearance_id: 0,
        };
        let pinned = ActorPosition {
            x: i32::from(STATUE.x),
            y: i32::from(STATUE.y),
            floor: -i16::from(STATUE.floor),
        };
        let neighbor = ActorPosition {
            x: pinned.x + 1,
            ..pinned
        };
        let mut tiles = [
            MapTile {
                position: pinned,
                items: vec![item],
                more: false,
                ground_speed: 100,
            },
            MapTile {
                position: neighbor,
                items: vec![MapItem {
                    origin: MapOrigin::Handle(handle),
                    ..item
                }],
                more: false,
                ground_speed: 100,
            },
        ];
        assert!(pinned_statue_handle(&tiles, reference).is_err());
        tiles[0].items.push(MapItem {
            definition: MapDefinition::Item(other),
            origin: MapOrigin::Handle(handle),
            ..item
        });
        assert!(pinned_statue_handle(&tiles, reference).is_err());
        tiles[0].items[0].origin = MapOrigin::Handle(handle);
        assert_eq!(pinned_statue_handle(&tiles, reference)?, handle);
        Ok(())
    }
}
