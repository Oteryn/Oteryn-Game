//! S07 full-row player scenario, derived from the S07 matrix/audit row and the
//! production owner in `gameplay_transport/bed_sleep_production.rs`:
//! 1. Walk an ordinarily admitted, Premium character into its House and beside the
//!    reciprocal bed pair; obtain the bed's session-local handle from WORLD_MAP.
//! 2. Send BED_SLEEP_INTENT (magic-level training) and require an Accepted command
//!    carrying OfflineTraining; this proves ACL approval, canonical pair reservation,
//!    saved rest/position, and the sleep-triggered session release.
//! 3. Admit the other provisioned character, walk it to the same pair, send the same
//!    player command, and require BedOccupied without a logout or reservation delta.
//! 4. Freshly admit the sleeper (the wake action), require its new session and world
//!    snapshot, then use the same bed again. OfflineTraining proves the prior durable
//!    reservation was released and that sleep/wake state survived logout/admission.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::bed::COMMAND_TYPE_BED_SLEEP_INTENT;
use oteryn_protocol_oteryn::item_view::{ItemHandle, encode_item_target};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};

// The served Upper Swamp Lane 4 tile has authored pillow i2487 and foot i2488
// one cell south. The approach is clear floor, immediately north of the pillow.
pub(super) const BED: ActorPosition = ActorPosition {
    x: 32354,
    y: 32255,
    floor: 7,
};
const APPROACH: ActorPosition = ActorPosition {
    x: 32354,
    y: 32254,
    floor: 7,
};
const ENTRANCE: ActorPosition = ActorPosition {
    x: 32360,
    y: 32252,
    floor: 7,
};
const HOUSE_ID: u32 = 2987;
const BED_DEFINITION: &str = "oteryn:item.tibia.i2487";

pub(super) async fn fixture_ids(
    clients: &SeamClients<'_>,
) -> TestResult<([String; 2], [[u8; 16]; 2])> {
    let accounts = [
        required("NODE_BOOT_S07_OWNER_ACCOUNT")?,
        required("NODE_BOOT_S07_PEER_ACCOUNT")?,
    ];
    let characters = [
        full_row_g01::fixture_character(clients, &accounts[0]).await?,
        full_row_g01::fixture_character(clients, &accounts[1]).await?,
    ];
    Ok((accounts, characters))
}

pub(super) async fn prepare_house(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "S07",
        "house-ownership,house-scope,premium",
        "the row exercises sleeping and wake, not property acquisition",
    );
    full_row_g01::prepare_owned_house(clients).await?;
    full_row_g07::assign_fixture_scope(clients).await
}

pub(super) async fn authorize_peer(
    owner: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    use oteryn_dev_client::client_runtime::{house, raw_feature};
    let house = full_row_g01::HOUSE;
    let request = house::mutation(
        clients.world,
        house,
        0,
        &house::Action::Guests(vec![clients.characters[1]]),
    )
    .map_err(|error| format!("step=guest-acl encode={error:?}"))?;
    let reply = raw_feature::send(owner.session_mut(), &request).await?;
    let result = house::result(&reply.payload)
        .map_err(|error| format!("step=guest-acl decode={error:?}"))?;
    if reply.status != CommandStatus::Accepted
        || result
            != (
                oteryn_protocol_oteryn::house::HouseDisposition::Ok as u64,
                1,
            )
    {
        return Err(format!("step=guest-acl status={:?} result={result:?}", reply.status).into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
            .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("step-1:timeout-walking-to-authored-bed".into()),
    };
    match result {
        Ok(()) => evidence(&format!(
            "e2e_all scenario=S07.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Err(error) => {
            let detail = error.to_string().replace(' ', "-");
            evidence(&format!("S07_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=S07.full status=FAIL seconds={:.3} evidence={detail}",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let (accounts, characters) = fixture_ids(clients).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prepare_house(clients).await?;
    let mut sleeper = connect_character(clients, 0xb7, 0).await?;
    character_prep::grant_premium(&sleeper).await?;
    authorize_peer(&mut sleeper, clients).await?;
    let sleep_session = sleeper.join_snapshot().game_session_id;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    travel(clients, &mut sleeper, "step-1").await?;
    let handle = bed_handle(&mut sleeper, "step-1")?;
    let saved_position = sleeper.world_spatial().actor_position;
    let first_command = sleeper.session_mut().next_command_id();
    if sleep_receipt(&mut database, sleep_session.as_bytes(), first_command)
        .await?
        .is_some()
    {
        return Err("step-2:sleep-receipt-existed-before-first-attempt".into());
    }
    let (first, actual_command) = sleep(&mut sleeper, handle, "step-2").await?;
    if actual_command != first_command {
        return Err("step-2:sleep-command-id-changed".into());
    }
    if first != UseDisposition::OfflineTraining {
        return Err(format!("step-2:sleep-observed-{first:?}-need-OfflineTraining").into());
    }
    let release = sleeper.service_liveness(Duration::from_secs(2)).await;
    if release.is_ok() {
        return Err(
            "step-2:sleep-release-observed-session-live-after-OfflineTraining-need-closed".into(),
        );
    }
    let receipt = sleep_receipt(&mut database, sleep_session.as_bytes(), first_command)
        .await?
        .ok_or("step-2:missing-durable-sleep-receipt")?;
    let expected_character = uuid_text(&clients.characters[0]);
    let expected_world = uuid_text(&clients.world);
    if receipt.0[0].as_str() != Some(expected_character.as_str())
        || receipt.0[1].as_str() != Some(expected_world.as_str())
        || receipt.0[7].as_i64() != Some(i64::from(BED.x))
        || receipt.0[8].as_i64() != Some(i64::from(BED.y))
        || receipt.0[9].as_i64() != Some(i64::from(BED.floor))
        || receipt.0[11].as_u64() != Some(6)
        || receipt.1 <= 0
    {
        return Err("step-2:sleep-receipt-does-not-match-character-world-bed-and-skill".into());
    }

    let mut peer = connect_character(clients, 0xb8, 1).await?;
    character_prep::grant_premium(&peer).await?;
    travel(clients, &mut peer, "step-3").await?;
    let peer_bed = bed_handle(&mut peer, "step-3")?;
    let peer_position = peer.world_spatial().actor_position;
    peer.take_events();
    let (occupied, refused_command) = sleep(&mut peer, peer_bed, "step-3").await?;
    if occupied != UseDisposition::BedOccupied {
        return Err(
            format!("step-3:reservation-refusal-observed-{occupied:?}-need-BedOccupied").into(),
        );
    }
    let liveness = peer.service_liveness(Duration::from_millis(100)).await;
    if liveness.is_err() || peer.world_spatial().actor_position != peer_position {
        return Err(format!(
            "step-3:occupied-refusal-observed-liveness-{liveness:?}-position-{:?}-need-live-session-position-{peer_position:?}",
            peer.world_spatial().actor_position
        )
        .into());
    }
    if sleep_receipt(
        &mut database,
        peer.join_snapshot().game_session_id.as_bytes(),
        refused_command,
    )
    .await?
    .is_some()
        || sleep_receipt(&mut database, sleep_session.as_bytes(), first_command)
            .await?
            .as_ref()
            != Some(&receipt)
    {
        return Err("step-3:occupied-refusal-changed-sleep-receipts".into());
    }
    logout(&mut peer, "step-3").await?;

    let mut woke = connect_character(clients, 0xb9, 0).await?;
    if woke.join_snapshot().game_session_id == sleeper.join_snapshot().game_session_id {
        return Err("step-4:fresh-admission-reused-sleep-session".into());
    }
    if woke.world_spatial().actor_position != saved_position {
        return Err(format!(
            "step-4:saved-position-observed-{:?}-need-{saved_position:?}",
            woke.world_spatial().actor_position
        )
        .into());
    }
    if sleep_receipt(&mut database, sleep_session.as_bytes(), first_command).await? != Some(receipt)
    {
        return Err("step-4:sleep-receipt-changed-across-fresh-admission".into());
    }
    let woke_bed = bed_handle(&mut woke, "step-4")?;
    let (again, _) = sleep(&mut woke, woke_bed, "step-4").await?;
    if again != UseDisposition::OfflineTraining {
        return Err(format!("step-4:wake-release-observed-{again:?}-need-OfflineTraining").into());
    }
    Ok(())
}

async fn sleep_receipt(
    database: &mut sqlx::PgConnection,
    session: &[u8; 16],
    command: u64,
) -> TestResult<Option<(serde_json::Value, i64)>> {
    Ok(sqlx::query_as(
        "SELECT binding, slept_at FROM game_house_bed_sleep_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
    )
    .bind(session.as_slice())
    .bind(command.to_string())
    .fetch_optional(database)
    .await?)
}

pub(super) async fn travel(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    step: &str,
) -> TestResult {
    use oteryn_dev_client::client_runtime::house_transfer as transfer;
    let world = full_e2ef7::qualification_world(clients)?;
    let entrance = tile(ENTRANCE)?;
    let approach = tile(APPROACH)?;
    if world.facts().house_id(entrance).is_some()
        || world.facts().house_id(approach) != Some(HOUSE_ID)
        || world.facts().house_id(tile(BED)?) != Some(HOUSE_ID)
        || !world.enterable(approach)
    {
        return Err(format!("{step}:authored-house-or-bed-approach-mismatch").into());
    }
    let outside = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(
        world,
        outside,
        |at| at == entrance,
        |at| world.facts().house_id(at).is_none(),
    )
    .ok_or_else(|| format!("{step}:no-exterior-route-from-{outside:?}-to-{entrance:?}"))?;
    if path.is_empty() {
        return Err(format!("{step}:fixture-start-already-at-house-entrance").into());
    }
    walk_once(client, world, outside, path, step).await?;
    let house = full_row_g01::HOUSE;
    let payload = transfer::encode_house_transfer_intent(&transfer::HouseTransferIntent {
        exit: false,
        house: house.into(),
    })
    .map_err(|error| format!("{step}:house-entry-encode-{error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &payload,
        )
        .await?;
    let ack = transfer::decode_house_transfer_ack(&reply.payload)
        .map_err(|error| format!("{step}:house-entry-decode-{error:?}"))?;
    if reply.status != CommandStatus::Accepted || ack.house.as_deref() != Some(house) {
        return Err(format!("{step}:house-entry-observed-{reply:?}").into());
    }
    let inside = tile(client.world_spatial().actor_position)?;
    if world.facts().house_id(inside) != Some(HOUSE_ID) || inside == approach {
        return Err(format!("{step}:house-entry-position-{inside:?}").into());
    }
    let path = route_avoiding(
        world,
        inside,
        |at| at == approach,
        |at| world.facts().house_id(at) == Some(HOUSE_ID),
    )
    .ok_or_else(|| format!("{step}:no-interior-route-from-{inside:?}-to-{approach:?}"))?;
    walk_once(client, world, inside, path, step).await
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    mut from: TilePos,
    path: Vec<StepDirection>,
    step: &str,
) -> TestResult {
    for direction in path {
        let expected = destination(world, from, direction)
            .ok_or_else(|| format!("{step}:missing-authored-step-from-{from:?}-{direction:?}"))?;
        let reply = client.step(direction).await?;
        let observed = tile(client.world_spatial().actor_position)?;
        if reply.status != CommandStatus::Accepted
            || reply.disposition != StepDisposition::Moved
            || observed != expected
            || observed == from
        {
            return Err(format!("{step}:walk-from-{from:?}-{direction:?}-observed-{observed:?}-expected-{expected:?}-reply-{reply:?}").into());
        }
        from = observed;
        if reply.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(reply.step_wait_ms)))
                .await?;
        }
    }
    Ok(())
}

pub(super) fn bed_handle(client: &mut DevClientSession, step: &str) -> TestResult<ItemHandle> {
    let definitions = provisioning::item_index()?;
    let revision = definitions
        .revision(BED_DEFINITION)
        .ok_or("S07 pillow revision")?;
    let pillow = definitions
        .definition_ref("Item", BED_DEFINITION, revision)
        .ok_or("S07 pillow definition")?;
    let snapshot = client
        .session_mut()
        .gated_snapshot(oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
        .ok_or_else(|| format!("{step}:missing-world-map-at-bed"))?;
    let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(|error| format!("{step}:bed-map-decode-{error:?}"))?;
    map.tiles
        .iter()
        .find(|tile| tile.position == BED)
        .and_then(|tile| {
            tile.items
                .iter()
                .filter(|item| item.definition == MapDefinition::Item(pillow))
                .find_map(|item| match item.origin {
                    oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => Some(handle),
                    _ => None,
                })
        })
        .ok_or_else(|| format!("{step}:no-active-bed-pair-handle-in-house-scope").into())
}

async fn sleep(
    client: &mut DevClientSession,
    handle: ItemHandle,
    step: &str,
) -> TestResult<(UseDisposition, u64)> {
    let target = encode_item_target(handle);
    let mut payload = vec![0x0a, u8::try_from(target.len())?];
    payload.extend(target);
    payload.extend([0x10, 6]);
    let reply = client
        .session_mut()
        .gated_command(
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            COMMAND_TYPE_BED_SLEEP_INTENT,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "{step}:bed-command-observed-status-{:?}-payload-{:02x?}",
            reply.status, reply.payload
        )
        .into());
    }
    let disposition = decode_use_result(&reply.payload)
        .map_err(|error| format!("{step}:bed-command-reply-decode-{error:?}"))?;
    Ok((disposition, reply.command_id))
}

async fn logout(client: &mut DevClientSession, step: &str) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("{step}:logout-observed-{:?}", reply.result).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_and_map_lookup_use_the_surface_wire_floor() -> TestResult {
        assert_eq!(tile(BED)?.floor, -7);
        assert_eq!(tile(APPROACH)?.floor, tile(BED)?.floor);
        Ok(())
    }

    #[test]
    fn bed_payload_round_trips_through_the_native_decoder() -> TestResult {
        let handle = ItemHandle::new(41).ok_or("handle")?;
        let target = encode_item_target(handle);
        let mut payload = vec![0x0a, u8::try_from(target.len())?];
        payload.extend(target);
        payload.extend([0x10, 6]);
        let decoded = oteryn_protocol_oteryn::bed::decode_bed_sleep_intent(&payload)
            .map_err(|error| format!("bed payload: {error:?}"))?;
        assert_eq!(
            decoded,
            oteryn_protocol_oteryn::bed::BedSleepIntent {
                target: handle,
                skill: 6
            }
        );
        Ok(())
    }
}
