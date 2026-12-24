//! C16a client capture: real rune USE replies publish raw domain-17 map payloads.
use super::*;
use oteryn_dev_client::DevClientSession;

fn rune_handle(
    client: &DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("no carried rune handle for definition {reference}").into())
}

async fn rune_use(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    creature: Option<oteryn_dev_client::EntityRef>,
    position: Option<ActorPosition>,
) -> TestResult<(oteryn_protocol_oteryn::world_object::UseDisposition, u64)> {
    use oteryn_protocol_oteryn::{actor_spell::SpellTargetPosition, world_object as wire};
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_RUNE_USE_V1)
    {
        return Err("RUNE_USE_V1 not negotiated on admitted native client".into());
    }
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::Item(rune_handle(client, reference)?),
        use_with: creature,
        use_with_map_item: None,
        use_with_position: position.map(|at| SpellTargetPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        }),
    })
    .map_err(|error| format!("rune USE encode: {error:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    let (payload, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|error| format!("rune refusal decode: {error:?}"))?;
    let disposition =
        wire::decode_use_result(payload).map_err(|error| format!("rune USE decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native rune command status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    Ok((disposition, reply.server_sequence))
}

fn rune_corridor(world: &BundleWorld, from: TilePos) -> Option<Vec<TilePos>> {
    for direction in [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ] {
        let mut cells = vec![from];
        let mut at = from;
        for _ in 0..2 {
            let Some(next) = destination(world, at, direction) else {
                break;
            };
            if next.floor != from.floor
                || world.ground_speed(next) != world.ground_speed(from)
                || world
                    .base()
                    .tile(next.x, next.y, next.floor)
                    .is_none_or(|tile| tile.protection_zone())
            {
                break;
            }
            cells.push(next);
            at = next;
        }
        if cells.len() == 3
            && world
                .base()
                .tile(from.x, from.y, from.floor)
                .is_some_and(|tile| !tile.protection_zone())
        {
            return Some(cells);
        }
    }
    None
}
fn actor_position(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

fn capture_write(path: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    if let Err(error) = std::fs::write(path.join(name), bytes) {
        evidence(&format!("C16a.client capture write {name}: {error}"));
    }
}

struct CapturedMapDelta {
    server_sequence: u64,
    base_revision: u64,
    new_revision: u64,
    payload: Vec<u8>,
}

async fn capture_map_delta(client: &mut DevClientSession) -> TestResult<CapturedMapDelta> {
    let delta = client
        .session_mut()
        .read_gated_delta(
            oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
            1,
        )
        .await?;
    Ok(CapturedMapDelta {
        server_sequence: delta.server_sequence,
        base_revision: delta.base_revision,
        new_revision: delta.new_revision,
        payload: delta.payload,
    })
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    let result: TestResult = verdict::observe(async {
        let path = Path::new(&directory);
        character_prep::declare_seeded(
            "C16a.client",
            "carried-runes",
            "no reachable vendor sells Magic Wall or Wild Growth runes",
        );
        let mut client =
            character_prep::connect_world_with_items(clients, 0xc1, &[(3180, 2), (3156, 2)])
                .await?;
        let index = provisioning::item_index()?;
        let snapshot = client
            .session_mut()
            .gated_snapshot(oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
            .ok_or("C16a client map snapshot absent")?
            .clone();
        capture_write(path, "c16a-snapshot.bin", &snapshot.payload);
        capture_write(
            path,
            "c16a-snapshot-revision.txt",
            snapshot.revision.to_string(),
        );
        let snapshot_map =
            oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
                .map_err(|error| format!("C16a client snapshot decode: {error:?}"))?;
        let mut expected = String::new();
        for (rune_id, stem) in [(3180, "wall"), (3156, "growth")] {
            let reference = provisioning::item_reference(&index, rune_id)?;
            let path_to_site = route(world, tile(client.world_spatial().actor_position)?, |at| {
                rune_corridor(world, at).is_some()
            })
            .ok_or("C16a client has no barrier corridor")?;
            walk(&mut client, world, &path_to_site).await?;
            client.take_events();
            let from = tile(client.world_spatial().actor_position)?;
            let cells = rune_corridor(world, from).ok_or("C16a client corridor absent")?;
            let target = actor_position(cells[1]);
            let (reply, _) = rune_use(&mut client, reference, None, Some(target)).await?;
            if reply != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
                return Err(format!("C16a client rune {rune_id} refused: {reply:?}").into());
            }
            let placed = capture_map_delta(&mut client).await?;
            capture_write(path, &format!("c16a-{stem}-placed.bin"), &placed.payload);
            capture_write(
                path,
                &format!("c16a-{stem}-placed-meta.txt"),
                format!(
                    "{} {} {}",
                    placed.base_revision, placed.new_revision, placed.server_sequence
                ),
            );
            let visible = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                &snapshot_map.header,
                &placed.payload,
            )
            .map_err(|error| format!("C16a client placement decode: {error:?}"))?;
            let visible_reference = visible
                .tiles
                .iter()
                .find(|tile| tile.position == target)
                .and_then(|tile| {
                    tile.items
                        .iter()
                        .rev()
                        .find_map(|item| match item.definition {
                            oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) => {
                                Some(reference)
                            }
                            oteryn_protocol_oteryn::world_map::MapDefinition::Terrain(_) => None,
                        })
                })
                .ok_or("C16a client placement omitted barrier item")?;
            expected.push_str(&format!(
                "{stem} {} {} {} {}\n",
                target.x, target.y, target.floor, visible_reference
            ));
            let expired = capture_map_delta(&mut client).await?;
            capture_write(path, &format!("c16a-{stem}-expired.bin"), &expired.payload);
            capture_write(
                path,
                &format!("c16a-{stem}-expired-meta.txt"),
                format!(
                    "{} {} {}",
                    expired.base_revision, expired.new_revision, expired.server_sequence
                ),
            );
        }
        capture_write(path, "c16a-expected.txt", expected);
        Ok(())
    })
    .await;
    match result {
        Ok(()) => evidence(
            "e2e_all scenario=C16a.client status=PASS evidence=raw-domain-17-placement-and-expiry",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C16a.client status=FAIL evidence={error}"
        )),
    }
}
