//! S07 full row exercises the fixed pillow in Upper Swamp Lane 4. The owner
//! walks in, uses the pillow through world interaction, and chooses magic
//! training in the modal. The authorized guest walks to the same pillow and
//! receives the occupied-bed refusal. A fresh owner admission verifies the
//! saved position and releases the pair for another sleep.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::UseDisposition;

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
const DOOR: ActorPosition = ActorPosition {
    x: 32360,
    y: 32253,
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
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let members = |world: [u8; 16]| {
        sqlx::query_scalar::<_, Vec<String>>(
            "SELECT ARRAY(SELECT character_id::text FROM game_house_acl_entries
             WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND list_key='guest'
             ORDER BY character_id LIMIT 2)",
        )
        .bind(world.to_vec())
        .bind(house)
    };
    if !members(clients.world)
        .fetch_one(&mut database)
        .await?
        .is_empty()
    {
        return Err("step=guest-acl expected-empty-guest-list".into());
    }
    let request = house::mutation(
        clients.world,
        house,
        1,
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
                2,
            )
    {
        return Err(format!("step=guest-acl status={:?} result={result:?}", reply.status).into());
    }
    if members(clients.world).fetch_one(&mut database).await? != [uuid_text(&clients.characters[1])]
    {
        return Err("step=guest-acl expected-exact-durable-guest".into());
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
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    travel(clients, &mut sleeper, "step-1").await?;
    let sleep_session = sleeper.join_snapshot().game_session_id;
    let saved_position = sleeper.world_spatial().actor_position;
    let has_receipt: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_house_bed_sleep_receipts
         WHERE game_session_id=encode($1,'hex')::uuid)",
    )
    .bind(sleep_session.as_bytes().as_slice())
    .fetch_one(&mut database)
    .await?;
    if has_receipt {
        return Err("step-2:sleep-receipt-existed-before-first-attempt".into());
    }
    let (first, first_command) = sleep(&mut sleeper, "step-2").await?;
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
    let peer_position = peer.world_spatial().actor_position;
    let (occupied, refused_command) = sleep(&mut peer, "step-3").await?;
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
    let (again, _) = sleep(&mut woke, "step-4").await?;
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
    let door = tile(DOOR)?;
    let approach = tile(APPROACH)?;
    if world.facts().house_id(entrance).is_some()
        || world.facts().house_door(door, HOUSE_ID).is_none()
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
    let channel_session = client.join_snapshot().game_session_id;
    let reply = client
        .session_mut()
        .gated_command(
            transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("{step}:house-entry-at-{entrance:?}-reply-{reply:?}").into());
    }
    let ack = transfer::decode_house_transfer_ack(&reply.payload)
        .map_err(|error| format!("{step}:house-entry-decode-{error:?}-reply-{reply:?}"))?;
    let current_session = client.join_snapshot().game_session_id;
    if ack.house.as_deref() != Some(house)
        || current_session == channel_session
        || &ack.session != current_session.as_bytes()
    {
        return Err(format!("{step}:house-entry-session-or-scope-{ack:?}").into());
    }
    let inside = tile(client.world_spatial().actor_position)?;
    if inside != door || world.facts().house_id(inside) != Some(HOUSE_ID) {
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
        verdict::Harness::global().progress("walk-to-bed");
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

async fn sleep(client: &mut DevClientSession, step: &str) -> TestResult<(UseDisposition, u64)> {
    use oteryn_dev_client::client_runtime::world_interaction as interaction;
    use oteryn_protocol_oteryn::server_modal as modal;
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
    let session = client.session_mut();
    let opt_in = session
        .gated_command(
            modal::CAPABILITY_SERVER_MODAL_V1,
            modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
            modal::QUERY_WITH_TERMINAL_REPLY,
        )
        .await?;
    if opt_in.status != CommandStatus::Accepted
        || modal::Reply::decode(&opt_in.payload) != Ok(modal::Reply::None)
    {
        return Err(format!("{step}:modal-opt-in-{opt_in:?}").into());
    }
    let definitions = provisioning::item_index()?;
    let revision = definitions
        .revision(BED_DEFINITION)
        .ok_or("S07 pillow revision")?;
    let pillow = definitions
        .definition_ref("Item", BED_DEFINITION, revision)
        .ok_or("S07 pillow definition")?;
    let map = session
        .world_map_snapshot()
        .ok_or("S07 missing world map at approach")?;
    let origin = map
        .tiles
        .iter()
        .find(|entry| entry.position == BED)
        .and_then(|entry| {
            entry
                .items
                .iter()
                .find(|item| item.definition == MapDefinition::Item(pillow))
        })
        .map(|item| item.origin)
        .ok_or("S07 fixed pillow missing from the live map")?;
    let MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = origin
    else {
        return Err(format!("{step}:fixed-pillow-origin-{origin:?}").into());
    };
    let mut placement = map.header.bundle_digest.to_vec();
    let key =
        crate::map::view::placement_key(tile(BED)?, ordinal).ok_or("S07 pillow placement key")?;
    placement.extend_from_slice(&key.to_be_bytes());
    let command = interaction::Command {
        target: interaction::Target::Object(WorldObjectTarget {
            placement,
            expected_revision: object_revision,
        }),
        action: interaction::Action::BedInteract,
        selection: Some(interaction::Selection {
            position: BED,
            binding: Some((
                map.header.content_generation,
                map.header.bundle_digest,
                map.header.reset_epoch,
            )),
        }),
    };
    let use_command = session.next_command_id();
    let result = interaction::send(session, &command).await?;
    match result.as_str() {
        "Bed: this bed is occupied" => return Ok((UseDisposition::BedOccupied, use_command)),
        "Bed: choose an offline training skill in the server dialog" => {}
        _ => return Err(format!("{step}:fixed-pillow-use-observed-{result:?}").into()),
    }
    let query = session
        .gated_command(
            modal::CAPABILITY_SERVER_MODAL_V1,
            modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
            &[],
        )
        .await?;
    let Ok(modal::Reply::Dialog(dialog)) = modal::Reply::decode(&query.payload) else {
        return Err(format!("{step}:bed-modal-observed-{query:?}").into());
    };
    if query.status != CommandStatus::Accepted
        || dialog.title != "Choose a Skill"
        || dialog.buttons.iter().map(|(id, _)| *id).ne([1, 2])
        || dialog.choices.iter().map(|(id, _)| *id).ne([4, 2, 5, 1, 6, 3])
    {
        return Err(format!("{step}:bed-modal-content-{dialog:?}").into());
    }
    let answer = modal::Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: Some(6),
    };
    let reply = session
        .gated_command(
            modal::CAPABILITY_SERVER_MODAL_V1,
            modal::COMMAND_TYPE_SERVER_MODAL_ANSWER,
            &answer.encode()?,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || modal::Reply::decode(&reply.payload) != Ok(modal::Reply::AnsweredAndLoggedOut(answer))
    {
        return Err(format!("{step}:bed-modal-answer-{reply:?}").into());
    }
    Ok((UseDisposition::OfflineTraining, reply.command_id))
}

pub(super) async fn logout(client: &mut DevClientSession, step: &str) -> TestResult {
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
        let target = oteryn_protocol_oteryn::item_view::encode_item_target(handle);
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
