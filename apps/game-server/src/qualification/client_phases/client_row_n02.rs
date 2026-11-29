//! N02 client replay capture: a real accepted Wheel allocation Save (and the current-state query
//! before it) for the named-build, export and import path. Client owner:
//! `apps/client/src/features/0148-wheel-allocation/presets.rs` over client-ui `settings.rs`.
//!
//! The Save writes the core slot, the replies are captured, then the original allocation is
//! restored on the dedicated character after verifying its durable state.
use super::*;
use harness_support::{CapacityAssertions, CapacityChange};
use oteryn_dev_client::client_runtime::wheel_allocation::WheelResponse;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::wheel;

const CORE_SLOT: usize = 20;
// Global Knight capacity, 25 oz per level plus 470 oz after vocation selection.
const LEVEL_75_CAPACITY: u64 = 234_500;
const CRYSTAL_COIN_WEIGHT: i64 = 10;
// TibiaWiki Global, Winter Update 2026, Wheel of Destiny § Slots de Gemas.
const GLOBAL_VESSEL_NODES: [u8; 8] = [5, 7, 10, 15, 22, 27, 30, 32];
const GLOBAL_QUALITIES: [u8; 8] = [0, 1, 2, 0, 2, 1, 2, 2];
const SAVED_POINTS: [u16; 36] = {
    let mut points = [0; 36];
    points[CORE_SLOT] = 25;
    points
};

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let root = std::env::var_os("N02_CAPTURE_DIR").ok_or("missing fresh N02_CAPTURE_DIR")?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join(name))?
        .write_all(bytes)?;
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    evidence(&format!("N02_CAPTURE_DIGEST {digest}  {name}"));
    Ok(())
}

fn request(action: u8, occurrence: [u8; 16], revision: u64, points: [u16; 36]) -> Vec<u8> {
    wheel::encode_wheel_request(&wheel::WheelAllocationRequest {
        action,
        occurrence,
        expected_revision: revision,
        points,
        vessels: None,
    })
    .unwrap_or_default()
}

async fn send(
    client: &mut DevClientSession,
    payload: Vec<u8>,
    name: &str,
    keep: bool,
) -> TestResult<(WheelResponse, wheel::WheelAllocationReply)> {
    if payload.is_empty() {
        return Err(format!("{name} request did not encode").into());
    }
    use oteryn_protocol_oteryn::atelier::{resources, v2};
    let before_sequence = client.last_server_sequence();
    let result = wheel_frame(
        client,
        name,
        "receipt",
        wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        &payload,
    )
    .await?;
    let current = wheel_frame(
        client,
        name,
        "wheel",
        wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        &[8, 0],
    )
    .await?;
    let atelier = wheel_frame(
        client,
        name,
        "atelier",
        v2::CAPABILITY_GEM_ATELIER_V2,
        v2::COMMAND_TYPE_ATELIER_V2_QUERY,
        &v2::encode_query(),
    )
    .await?;
    let resources = wheel_frame(
        client,
        name,
        "resources",
        resources::CAPABILITY_ATELIER_RESOURCES_V1,
        resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
        &resources::encode_query(),
    )
    .await?;
    let correlated = [
        (result.command_id, result.server_sequence),
        (current.command_id, current.server_sequence),
        (atelier.command_id, atelier.server_sequence),
        (resources.command_id, resources.server_sequence),
    ];
    if correlated
        .windows(2)
        .any(|pair| pair[0].0 + 1 != pair[1].0 || pair[0].1 >= pair[1].1)
    {
        return Err(format!("N02 {name} out-of-order replies {correlated:?}").into());
    }
    let response = WheelResponse {
        kind: wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        status: result.status,
        payload: result.payload,
        wheel: Some(current.payload),
        atelier: Some(atelier.payload),
        resources: Some(resources.payload),
    };
    let receipt = wheel::decode_wheel_reply(&response.payload)
        .map_err(|error| format!("{name} receipt: {error:?}"))?;
    let current = response
        .wheel
        .as_deref()
        .ok_or("current Wheel frame absent")?;
    let current = wheel::decode_wheel_reply(current)
        .map_err(|error| format!("{name} current Wheel: {error:?}"))?;
    if response.atelier.is_none() || (!receipt.refused && receipt != current) {
        return Err(format!("{name} frames inconsistent: {receipt:?} {current:?}").into());
    }
    if keep {
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let sequence = client.last_server_sequence();
        if sequence <= before_sequence {
            return Err("Wheel response did not advance the server sequence".into());
        }
        let atelier_v2 = client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::atelier::v2::CAPABILITY_GEM_ATELIER_V2);
        capture(&format!("n02-{name}-request.bin"), &payload)?;
        let atelier = atelier_view(&response)?;
        use oteryn_protocol_oteryn::wheel_presentation as diagram;
        let request = diagram::Request {
            nonce: if name == "save" { 3 } else { 1 },
            wheel_revision: receipt.revision,
            atelier_revision: atelier.revision,
            points: receipt.points,
            vessels: [None; 4],
        };
        let display = presentation(client, request).await?;
        capture(&format!("n02-{name}-diagram.bin"), &display.payload)?;
        let capture_sequence = display.server_sequence;
        capture(
            &format!("n02-{name}-wire.txt"),
            format!(
                "{session} {capture_sequence} {} {} {} {}\n",
                response.kind,
                response.status as u32,
                u8::from(atelier_v2),
                display.command_id,
            )
            .as_bytes(),
        )?;
        capture(&format!("n02-{name}-receipt.bin"), &response.payload)?;
        for (suffix, frame) in [
            ("wheel", &response.wheel),
            ("atelier", &response.atelier),
            ("resources", &response.resources),
        ] {
            if let Some(bytes) = frame {
                capture(&format!("n02-{name}-{suffix}.bin"), bytes)?;
            }
        }
    }
    Ok((response, receipt))
}

async fn presentation(
    client: &mut DevClientSession,
    request: oteryn_protocol_oteryn::wheel_presentation::Request,
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    use oteryn_protocol_oteryn::wheel_presentation as diagram;
    let payload = request
        .encode()
        .ok_or("N02 Wheel presentation request did not encode")?;
    let display = client
        .session_mut()
        .gated_command(
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            diagram::COMMAND_TYPE_WHEEL_PRESENTATION,
            &payload,
        )
        .await?;
    let view =
        diagram::Reply::decode(&display.payload).ok_or("N02 invalid Wheel presentation reply")?;
    if display.status != CommandStatus::Accepted
        || view.request != request
        || view.available != 25
        || !view.eligible
        || !view.draft_valid
    {
        return Err(format!(
            "N02 Wheel presentation expected an eligible and valid 25-point draft: {display:?}"
        )
        .into());
    }
    Ok(display)
}

async fn wheel_frame(
    client: &mut DevClientSession,
    phase: &str,
    name: &str,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    let result = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if result.status != CommandStatus::Accepted || result.payload.is_empty() {
        return Err(format!("N02 {phase} {name} expected populated Accepted: {result:?}").into());
    }
    Ok(result)
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<String> {
    character_prep::declare_seeded(
        "N02.client",
        "level-75,premium,promotion-gold",
        "Wheel Save",
    );
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_N02_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    evidence(
        "FIXTURE row=N02.client account=NODE_BOOT_N02_ACCOUNT profile=n02-knight level=75 item=3043 quantity=2",
    );
    let mut prepare = connect_world(clients, 0xad).await?;
    check_stats(&mut prepare, "knight", false).await?;
    request_fixture_control(
        uuid_text(prepare.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "n02-knight".to_owned(),
    )
    .await?;
    evidence("FIXTURE row=N02.client entitlement=Premium source=qualification-control");
    character_prep::grant_premium(&prepare).await?;
    harness_support::asserted_logout(&mut prepare, clients.url).await?;
    drop(prepare);
    let initial_loadout = inventory_storage(clients.url, &characters[1]).await?;
    let mut client = connect_world(clients, 0xad).await?;
    let mut audit = EventAudit::new(&client, &initial_loadout)?;
    let start = tile(client.world_spatial().actor_position)?;
    if start != TOWN {
        return Err(
            format!("N02 expected the dedicated character at {TOWN:?}, got {start:?}").into(),
        );
    }
    evidence(&format!(
        "N02 walk session={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes())
    ));
    check_stats(&mut client, "knight", true).await?;
    audit.check(&mut client)?;
    audit.capacity.require_initial()?;
    cross_castle_door(&mut client, world, StepDirection::North, &mut audit).await?;
    let placement = TilePos {
        x: 32311,
        y: 32172,
        floor: -6,
    };
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.king_tibianus")
        .ok_or("missing King Tibianus placement")?;
    if !npc
        .placements
        .iter()
        .any(|p| (p.x, p.y, p.floor) == (placement.x, placement.y, placement.floor))
    {
        return Err("King Tibianus is absent from his authored placement".into());
    }
    walk_route(&mut client, world, &mut audit, |at| {
        at.floor == placement.floor
            && at.x.abs_diff(placement.x).max(at.y.abs_diff(placement.y)) <= 3
    })
    .await?;
    let visible = client.world_entities().ok_or("missing named NPC view")?;
    let mut kings = visible.iter().filter(|actor| {
        actor.kind == oteryn_dev_client::EntityKind::Npc
            && actor
                .display_name
                .as_ref()
                .and_then(|name| name.as_str().ok())
                == Some("King Tibianus")
            && tile(actor.position).ok() == Some(placement)
    });
    let king = kings
        .next()
        .ok_or("King Tibianus was not visible at his authored placement")?
        .entity;
    if kings.next().is_some() {
        return Err("ambiguous King Tibianus actor identity".into());
    }
    harness_support::exact_visible_actor(visible.iter(), king, "King Tibianus")?;
    drop(kings);
    evidence(&format!(
        "N02 King Tibianus actor={king:?} position={placement:?}"
    ));
    talk(
        &mut client,
        &mut audit,
        king,
        "Hail King",
        "I greet thee, my loyal subject.",
    )
    .await?;
    talk(
        &mut client,
        &mut audit,
        king,
        "promotion",
        "Do you want to be promoted for 20000 gold coins?",
    )
    .await?;
    check_gold(&mut client, 20_050).await?;
    let before_promotion = inventory_storage(clients.url, &characters[1]).await?;
    check_promotion_inventory(&before_promotion, 2)?;
    let mut expected_wire_inventory = client
        .inventory()
        .ok_or("N02 inventory snapshot absent before promotion")?
        .clone();
    let mut crystal_stacks = expected_wire_inventory
        .entries
        .iter()
        .filter(|item| item.appearance_id == 3043);
    let crystal = crystal_stacks
        .next()
        .ok_or("N02 live Crystal Coin handle absent")?;
    if crystal.count.get() != 2 || crystal_stacks.next().is_some() {
        return Err("N02 live Crystal Coins must be exactly one stack of two".into());
    }
    expected_wire_inventory
        .entries
        .retain(|item| item.appearance_id != 3043);
    audit.expected_inventory = Some(expected_wire_inventory);
    talk(
        &mut client,
        &mut audit,
        king,
        "yes",
        "You are now promoted.",
    )
    .await?;
    let conversation_sequence = client.last_server_sequence();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while audit.expected_change.is_some() || audit.expected_inventory.is_some() {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("N02 timed out waiting for promotion publications")?;
        let events = client.wait_for_events(remaining).await?;
        audit.observe(events, Some(conversation_sequence))?;
    }
    check_gold(&mut client, 50).await?;
    audit.check(&mut client)?;
    let after_promotion = inventory_storage(clients.url, &characters[1]).await?;
    check_promotion_inventory(&after_promotion, 0)?;
    let untouched: Vec<_> = before_promotion
        .into_iter()
        .filter(|entry| entry["item"]["definition_production_key"] != "oteryn:item.tibia.i3043")
        .collect();
    if untouched != after_promotion {
        return Err("N02 promotion changed inventory outside its two Crystal Coins".into());
    }
    check_stats(&mut client, "elite_knight", true).await?;
    cross_castle_door(&mut client, world, StepDirection::South, &mut audit).await?;
    walk_route(&mut client, world, &mut audit, |at| at == start).await?;
    if !client
        .selected_capabilities()
        .contains(&wheel::CAPABILITY_WHEEL_ALLOCATION_V1)
    {
        return Err("admission omitted Wheel capability 148".into());
    }
    require_protection_zone(&client, world)?;
    use oteryn_protocol_oteryn::atelier::v2;
    let premium = wheel_frame(
        &mut client,
        "eligibility",
        "atelier",
        v2::CAPABILITY_GEM_ATELIER_V2,
        v2::COMMAND_TYPE_ATELIER_V2_QUERY,
        &v2::encode_query(),
    )
    .await?;
    let eligibility = v2::decode_reply(&premium.payload)
        .map_err(|error| format!("N02 live Premium readback: {error:?}"))?;
    assert_global_atelier(&eligibility)?;
    evidence(&format!(
        "N02 live Premium=true command_id={} server_sequence={}",
        premium.command_id, premium.server_sequence
    ));
    audit.check(&mut client)?;
    // The replay begins with a real admission to the Wheel's Protection Zone.
    let promoted_inventory = inventory_storage(clients.url, &characters[1]).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit.check(&mut client)?;
    drop(client);
    let mut client = connect_character_with_capture(clients, 0xad, 1).await?;
    require_protection_zone(&client, world)?;
    let mut audit = EventAudit::new(&client, &promoted_inventory)?;
    capture("n02-admission-character.bin", &characters[1])?;
    let (initial_frames, initial) = send(&mut client, vec![8, 0], "query", true).await?;
    let query_sequence = client.last_server_sequence();
    if initial.refused || initial.revision != 0 || initial.points != [0; 36] {
        return Err(format!("query refused: {initial:?}").into());
    }
    let initial_atelier = atelier_view(&initial_frames)?;
    assert_global_atelier(&initial_atelier)?;
    let preview = presentation(
        &mut client,
        oteryn_protocol_oteryn::wheel_presentation::Request {
            nonce: 2,
            wheel_revision: initial.revision,
            atelier_revision: initial_atelier.revision,
            points: SAVED_POINTS,
            vessels: [None; 4],
        },
    )
    .await?;
    capture("n02-preview-diagram.bin", &preview.payload)?;
    let before_save_inventory = inventory_storage(clients.url, &characters[1]).await?;
    let target = SAVED_POINTS;
    let (saved_frames, saved) = send(
        &mut client,
        request(1, v7(0xad, 1), initial.revision, target),
        "save",
        true,
    )
    .await?;
    if saved.refused || saved.revision != initial.revision + 1 || saved.points != target {
        return Err(format!("save was not accepted exactly: {saved:?}").into());
    }
    let save_sequence = client.last_server_sequence();
    audit.check(&mut client)?;
    audit.capacity.require_initial()?;
    capture(
        "n02-save-stream.bin",
        &client
            .captured_server_bytes()
            .ok_or("missing live Save stream")?,
    )?;
    let saved_atelier = atelier_view(&saved_frames)?;
    if initial_atelier.gems != saved_atelier.gems
        || initial_atelier.vessels != saved_atelier.vessels
        || initial_atelier.vessel_nodes != saved_atelier.vessel_nodes
        || initial_frames.resources != saved_frames.resources
    {
        return Err("N02 Wheel Save changed Atelier or resources".into());
    }
    let session = client.join_snapshot().game_session_id;
    let saved_inventory = inventory_storage(clients.url, &characters[1]).await?;
    if before_save_inventory != saved_inventory {
        return Err("N02 Wheel Save changed committed inventory or nested contents".into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit.check(&mut client)?;
    drop(client);
    let mut client = connect_character_with_capture(clients, 0xad, 1).await?;
    let mut audit = EventAudit::new(&client, &saved_inventory)?;
    let (durable_frames, durable) = send(&mut client, vec![8, 0], "relog", true).await?;
    audit.check(&mut client)?;
    audit.capacity.require_initial()?;
    let relog_session = client.join_snapshot().game_session_id;
    let relog_sequence = client.last_server_sequence();
    capture(
        "n02-relog-stream.bin",
        &client
            .captured_server_bytes()
            .ok_or("missing live relog stream")?,
    )?;
    if relog_session == session || durable != saved {
        return Err(format!("fresh Wheel differs from saved allocation: {durable:?}").into());
    }
    check_wheel_storage(clients.url, &characters[1], 1, &[(21, 25)]).await?;
    if inventory_storage(clients.url, &characters[1]).await? != saved_inventory {
        return Err("N02 inventory or nested contents changed across relog".into());
    }
    let db = sqlx::PgPool::connect(clients.url).await?;
    let (vocation, bank): (String, String) = sqlx::query_as(
        "SELECT build.vocation, COALESCE(bank.balance, 0)::text
           FROM game_character_build_state build
           JOIN game_character_roots root USING (character_id)
           LEFT JOIN game_account_bank_balances bank
             ON bank.account_id = root.account_id AND bank.world_id = root.world_id
          WHERE build.character_id = encode($1,'hex')::uuid",
    )
    .bind(characters[1].as_slice())
    .fetch_one(&db)
    .await?;
    db.close().await;
    if vocation != "elite_knight" || bank != "0" {
        return Err(format!(
            "N02 committed vocation={vocation} bank={bank} expected elite_knight and zero"
        )
        .into());
    }
    check_gold(&mut client, 50).await?;
    check_stats(&mut client, "elite_knight", true).await?;
    require_protection_zone(&client, world)?;
    let durable_atelier = atelier_view(&durable_frames)?;
    if saved_atelier.refused
        || durable_atelier.refused
        || saved_atelier.wheel_revision != saved.revision
        || durable_atelier.wheel_revision != durable.revision
        || saved_frames.resources != durable_frames.resources
        || saved_atelier.gems != durable_atelier.gems
        || saved_atelier.vessels != durable_atelier.vessels
        || saved_atelier.vessel_nodes != durable_atelier.vessel_nodes
    {
        return Err(format!(
            "N02 relog Atelier mismatch: saved={saved_atelier:?} relog={durable_atelier:?}"
        )
        .into());
    }
    assert_global_atelier(&durable_atelier)?;

    let (_, restored) = send(
        &mut client,
        request(1, v7(0xad, 2), saved.revision, initial.points),
        "restore",
        false,
    )
    .await?;
    if restored.refused
        || restored.points != initial.points
        || restored.revision != saved.revision + 1
    {
        return Err(format!("Wheel restore was not accepted exactly: {restored:?}").into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit.check(&mut client)?;
    drop(client);
    let mut client = connect_character(clients, 0xad, 1).await?;
    let mut audit = EventAudit::new(&client, &saved_inventory)?;
    let (restored_frames, reopened) =
        send(&mut client, vec![8, 0], "restored-relog", false).await?;
    if reopened != restored
        || client.join_snapshot().game_session_id == relog_session
        || tile(client.world_spatial().actor_position)? != start
        || inventory_storage(clients.url, &characters[1]).await? != saved_inventory
        || saved_frames.resources != restored_frames.resources
    {
        return Err("N02 restored state, position or collateral differed after relog".into());
    }
    assert_global_atelier(&atelier_view(&restored_frames)?)?;
    check_wheel_storage(clients.url, &characters[1], 2, &[]).await?;
    audit.check(&mut client)?;
    audit.capacity.require_initial()?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit.check(&mut client)?;
    Ok(format!(
        "live_session={} query_sequence={query_sequence} save_sequence={save_sequence} relog_session={} relog_sequence={relog_sequence} evidence=revision={}->{}|core_slot={}->{}",
        uuid_text(session.as_bytes()),
        uuid_text(relog_session.as_bytes()),
        initial.revision,
        saved.revision,
        initial.points[CORE_SLOT],
        saved.points[CORE_SLOT]
    ))
}

async fn check_stats(
    client: &mut DevClientSession,
    expected_vocation: &str,
    seeded: bool,
) -> TestResult {
    let stats = client
        .session_mut()
        .gated_command(
            oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            388,
            &[
                oteryn_protocol_oteryn::cyclopedia_character::CharacterTab::GeneralStats as u8,
                0,
                0,
                1,
            ],
        )
        .await?;
    let selection = general_stats::selected(client);
    let vocation = general_stats::validate(&stats.payload, selection)?;
    let expected = oteryn_protocol_oteryn::cyclopedia_character::vocation_id(expected_vocation)
        .ok_or("unknown N02 expected vocation")?;
    if vocation != Some(expected) {
        return Err(format!(
            "N02 vocation expected {expected_vocation} ({expected}), got {vocation:?}"
        )
        .into());
    }
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    let xp = u64::from_le_bytes(stats.payload[1..9].try_into()?);
    if stats.status != CommandStatus::Accepted || (seeded && (level != 75 || xp != 6_489_800)) {
        return Err(format!("seeded stats level={level} xp={xp}").into());
    }
    Ok(())
}

fn require_protection_zone(client: &DevClientSession, world: &BundleWorld) -> TestResult {
    let at = tile(client.world_spatial().actor_position)?;
    if !world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.protection_zone())
    {
        return Err(format!("N02 Wheel mutation outside protection zone at {at:?}").into());
    }
    Ok(())
}

fn atelier_view(
    response: &WheelResponse,
) -> TestResult<oteryn_protocol_oteryn::atelier::v2::AtelierReply> {
    oteryn_protocol_oteryn::atelier::v2::decode_reply(
        response
            .atelier
            .as_deref()
            .ok_or("missing Atelier v2 frame")?,
    )
    .map_err(|error| format!("N02 Atelier v2 decode: {error:?}").into())
}

fn assert_global_atelier(view: &oteryn_protocol_oteryn::atelier::v2::AtelierReply) -> TestResult {
    let qualities: Vec<_> = view.vessels.iter().map(|slot| slot.quality).collect();
    if view.refused
        || qualities != GLOBAL_QUALITIES
        || view.vessel_nodes != GLOBAL_VESSEL_NODES
        || !view.premium
        || !view.in_temple
        || !view.gems.is_empty()
        || view
            .vessels
            .iter()
            .any(|slot| slot.open || slot.gem.is_some())
    {
        return Err(format!(
            "N02 Global Atelier slot order mismatch: expected={GLOBAL_QUALITIES:?} qualities={qualities:?} nodes={:?} premium={} temple={}",
            view.vessel_nodes, view.premium, view.in_temple
        ).into());
    }
    Ok(())
}

async fn check_gold(client: &mut DevClientSession, expected_carried: u64) -> TestResult {
    use oteryn_protocol_oteryn::atelier::resources as wire;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ATELIER_RESOURCES_V1,
            wire::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            &wire::encode_query(),
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("N02 balance status={:?} expected Accepted", reply.status).into());
    }
    let balance = wire::decode_reply(&reply.payload)
        .map_err(|error| format!("N02 balance decode: {error:?}"))?;
    if (balance.carried_gold, balance.bank_gold) != (expected_carried, 0) {
        return Err(format!(
            "N02 balance carried={} bank={} expected_carried={expected_carried} expected_bank=0",
            balance.carried_gold, balance.bank_gold
        )
        .into());
    }
    Ok(())
}

async fn talk(
    client: &mut DevClientSession,
    audit: &mut EventAudit,
    npc: EntityRef,
    text: &str,
    expected: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service as wire;
    tokio::time::sleep(Duration::from_millis(260)).await;
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("N02 {text:?} talk encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = wire::decode_npc_intent_result(&reply.payload)
        .map_err(|error| format!("N02 {text:?} talk decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || disposition != wire::NpcIntentDisposition::Ok {
        return Err(
            format!("N02 {text:?} talk disposition={disposition:?} reply={reply:?}").into(),
        );
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("N02 {text:?} conversation decode: {error:?}"))?;
    if delta.server_sequence <= reply.server_sequence
        || conversation.open != Some((npc, wire::NpcConversationState::Open))
        || conversation.lines != [expected]
    {
        return Err(format!("N02 {text:?} expected {expected:?}, got {conversation:?}").into());
    }
    if text == "yes" {
        if reply.server_sequence.checked_add(2) != Some(delta.server_sequence) {
            return Err(format!(
                "N02 promotion publications must start at the receipt: reply={reply:?} conversation_sequence={}",
                delta.server_sequence
            )
            .into());
        }
        audit.expected_change = Some(CapacityChange::after_receipt(
            reply.status,
            reply.command_id,
            reply.server_sequence,
            -2 * CRYSTAL_COIN_WEIGHT,
        )?);
    } else {
        audit.check(client)?;
    }
    evidence(&format!(
        "N02 dialogue actor={npc:?} command_id={} server_sequence={} text={expected:?}",
        reply.command_id, delta.server_sequence
    ));
    Ok(())
}

async fn step_once(
    client: &mut DevClientSession,
    direction: StepDirection,
    expected: TilePos,
    audit: &mut EventAudit,
) -> TestResult {
    harness_support::route_step(client, direction, expected).await?;
    verdict::Harness::global().progress("walk");
    audit.check(client)
}

async fn walk_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    audit: &mut EventAudit,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let mut at = tile(client.world_spatial().actor_position)?;
    let path = route(world, at, goal).ok_or_else(|| format!("castle route absent from {at:?}"))?;
    for direction in path {
        at = destination(world, at, direction).ok_or("missing planned castle landing")?;
        step_once(client, direction, at, audit).await?;
    }
    Ok(())
}

async fn cross_castle_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    direction: StepDirection,
    audit: &mut EventAudit,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    const DOOR: TilePos = TilePos {
        x: 32314,
        y: 32180,
        floor: -7,
    };
    let (from, to) = match direction {
        StepDirection::North => (32181, 32179),
        StepDirection::South => (32179, 32181),
        _ => return Err("invalid castle doorway direction".into()),
    };
    let doors = world.facts().doors();
    let mut keys = doors
        .keys()
        .filter(|&key| crate::map::view::placement_of(key).is_some_and(|(at, _)| at == DOOR));
    let key = keys.next().ok_or("missing fixed castle door")?;
    if keys.next().is_some() || doors.authored_closed(key).is_none() {
        return Err("ambiguous or unsupported fixed castle door".into());
    }
    let (_, ordinal) =
        crate::map::view::placement_of(key).ok_or("invalid castle door placement")?;
    let appearance = world
        .base()
        .tile(DOOR.x, DOOR.y, DOOR.floor)
        .and_then(|tile| tile.appearance(ordinal));
    if appearance != Some(1632) {
        return Err(
            format!("N02 castle door at {DOOR:?} appearance={appearance:?} expected=1632").into(),
        );
    }
    walk_route(client, world, audit, |at| at == TilePos { y: from, ..DOOR }).await?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    // The ordinary door stays open after the committed northbound USE.
    // The return STEP proves that state directly through the modern map session.
    if direction == StepDirection::North {
        let result = client.use_object(&placement, 0).await?;
        if result.status != CommandStatus::Accepted
            || result.disposition != UseDisposition::Committed
        {
            return Err(format!("castle door at {DOOR:?} item=1632 refused: {result:?}").into());
        }
    }
    step_once(client, direction, DOOR, audit).await?;
    step_once(client, direction, TilePos { y: to, ..DOOR }, audit).await
}

struct EventAudit {
    capacity: CapacityAssertions,
    expected_change: Option<CapacityChange>,
    expected_inventory: Option<oteryn_protocol_oteryn::item_view::CharacterInventory>,
}

impl EventAudit {
    fn new(client: &DevClientSession, inventory: &[serde_json::Value]) -> TestResult<Self> {
        // Centi-ounce weights of the declared qualification loadout. Gold uses the
        // pinned starter profile's 0.10 oz per coin for the committed-capacity check.
        let carried = inventory.iter().try_fold(0, |total, row| {
            let item = &row["item"];
            let weight = match item["definition_production_key"].as_str() {
                Some("oteryn:item.tibia.i266" | "oteryn:item.tibia.i268") => 270,
                Some(
                    "oteryn:item.tibia.i2854"
                    | "oteryn:item.tibia.i3003"
                    | "oteryn:item.tibia.i3559",
                ) => 1_800,
                Some("oteryn:item.tibia.i3031" | "oteryn:item.tibia.i3043") => 10,
                Some("oteryn:item.tibia.i3272") => 1_500,
                Some("oteryn:item.tibia.i3355") => 2_200,
                Some("oteryn:item.tibia.i3412") => 4_000,
                Some("oteryn:item.tibia.i3457") => 3_500,
                Some("oteryn:item.tibia.i3552") => 900,
                Some("oteryn:item.tibia.i3561") => 2_400,
                Some("oteryn:item.tibia.i3578") => 520,
                Some("oteryn:item.tibia.i34017") => 500,
                key => return Err(format!("N02 unknown committed loadout item: {key:?}")),
            };
            let quantity = item["quantity"]
                .as_u64()
                .ok_or("invalid loadout item quantity")?;
            Ok(total + weight * quantity)
        })?;
        Ok(Self {
            capacity: harness_support::capacity_baseline(client, LEVEL_75_CAPACITY, carried)?,
            expected_change: None,
            expected_inventory: None,
        })
    }

    fn check(&mut self, client: &mut DevClientSession) -> TestResult {
        self.observe(client.take_events(), None)
    }

    fn observe(
        &mut self,
        events: Vec<oteryn_dev_client::SessionEvent>,
        promotion: Option<u64>,
    ) -> TestResult {
        use oteryn_dev_client::SessionEvent;
        for event in events {
            match event {
                SessionEvent::InventoryCapacity(delta) => {
                    if self.expected_change.is_some()
                        && promotion.and_then(|sequence| sequence.checked_add(1))
                            != Some(delta.server_sequence)
                    {
                        return Err(format!(
                            "N02 promotion capacity was not published immediately: {delta:?}"
                        )
                        .into());
                    }
                    self.capacity.observe_capacity(
                        delta.value,
                        delta.server_sequence,
                        &mut self.expected_change,
                    )?;
                }
                SessionEvent::Inventory(delta)
                    if promotion.and_then(|sequence| sequence.checked_sub(1))
                        == Some(delta.server_sequence)
                        && self.expected_inventory.is_some() =>
                {
                    if self.expected_inventory.take().as_ref() != Some(&delta.value) {
                        return Err(format!(
                            "N02 first promotion inventory differs from exact coin debit: {delta:?}"
                        )
                        .into());
                    }
                }
                SessionEvent::NpcConversation(_)
                | SessionEvent::NpcTradeWindow(_)
                | SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::QuestLog(_)
                | SessionEvent::AchievementEarned(_) => {
                    return Err(format!("N02 unexpected publication: {event:?}").into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn check_promotion_inventory(items: &[serde_json::Value], crystal: u64) -> TestResult {
    let mut coins = [0, 0, 0];
    for row in items {
        if row["cycle"] != false {
            return Err("N02 captured a cyclic inventory tree".into());
        }
        let item = &row["item"];
        let denomination = match item["definition_production_key"].as_str() {
            Some("oteryn:item.tibia.i3031") => 0,
            Some("oteryn:item.tibia.i3035") => 1,
            Some("oteryn:item.tibia.i3043") => 2,
            _ => continue,
        };
        coins[denomination] += item["quantity"].as_u64().ok_or("invalid coin quantity")?;
    }
    if coins != [50, 0, crystal] {
        return Err(
            format!("N02 durable coin counts={coins:?} expected [50, 0, {crystal}]").into(),
        );
    }
    Ok(())
}

async fn inventory_storage(url: &str, character: &[u8; 16]) -> TestResult<Vec<serde_json::Value>> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE roots AS (
           SELECT item_instance_id, to_jsonb(s) AS location
             FROM game_item_container_slots s WHERE character_id = encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(s)
             FROM game_character_equipment_slots s WHERE character_id = encode($1,'hex')::uuid
         ), edges AS (
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS location
             FROM game_item_container_entries e
           UNION ALL
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
             FROM game_item_nested_entries e
         ), inventory AS (
           SELECT item_instance_id, location FROM roots
           UNION ALL
           SELECT e.item_instance_id, e.location
             FROM inventory i JOIN edges e ON e.parent_item_instance_id = i.item_instance_id
         ) CYCLE item_instance_id SET cycle USING path
         SELECT jsonb_build_object('item', to_jsonb(item), 'location', location, 'cycle', cycle)
           FROM inventory JOIN game_item_instances item USING (item_instance_id)
          ORDER BY item_instance_id",
    )
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?)
}

async fn check_wheel_storage(
    url: &str,
    character: &[u8; 16],
    revision: u64,
    slots: &[(i16, i16)],
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(url).await?;
    let state: (String, i32, i64) = sqlx::query_as(
        "SELECT wheel_revision::text, allocated_total,
            (SELECT count(*) FROM game_character_wheel_receipts WHERE character_id = state.character_id)
         FROM game_character_wheel_state state WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    let stored_slots: Vec<(i16, i16)> = sqlx::query_as(
        "SELECT slot, points FROM game_character_wheel_slots
         WHERE character_id = encode($1,'hex')::uuid ORDER BY slot",
    )
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?;
    let total = slots.iter().map(|(_, points)| i32::from(*points)).sum();
    if state != (revision.to_string(), total, i64::try_from(revision)?) || stored_slots != slots {
        return Err(format!("N02 durable Wheel state={state:?} slots={stored_slots:?}").into());
    }
    Ok(())
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) {
    let started = std::time::Instant::now();
    // The live outbound walk took about four minutes. Budget both legs plus
    // the Wheel sessions here; the individual step checks still use server pacing.
    match verdict::indexed_timeout(
        Duration::from_secs(600),
        verdict::observe(journey(clients, world, npcs)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=N02.client status=CAPTURED seconds={:.3} {observed}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N02.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=N02.client status=FAIL evidence=timeout"),
    }
}
