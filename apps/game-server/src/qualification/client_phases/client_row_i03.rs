//! Captures the real I03 LOOK command-result payloads consumed by the native client.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::world_interaction::{
    Action, Command, Selection, Target, send_observing_result,
};
use oteryn_protocol_oteryn::item_look as wire;
use std::num::NonZeroU64;

fn capture(
    directory: &Path,
    name: &str,
    session: &str,
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> TestResult {
    use std::io::Write;
    let envelope = serde_json::to_vec(&serde_json::json!({
        "command_id": reply.command_id,
        "game_session_id": session,
        "payload": reply.payload,
        "server_sequence": reply.server_sequence,
        "status": reply.status as u32,
    }))?;
    std::fs::File::create_new(directory.join(name))?.write_all(&envelope)?;
    Ok(())
}

fn capacity_baseline(
    client: &DevClientSession,
    committed: &[super::full_row_i03::DurableItem],
) -> TestResult<harness_support::CapacityAssertions> {
    use oteryn_protocol_oteryn::inventory_capacity::{
        CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
    };
    let capabilities = client.selected_capabilities();
    if !capabilities.contains(&CAPABILITY_INVENTORY_CAPACITY_V1) {
        return Err("I03.client inventory capacity capability missing".into());
    }
    if committed.is_empty() {
        return Err("missing committed starter inventory".into());
    }
    let mut carried = 0_u64;
    for (_, key, quantity, ..) in committed {
        // Hundredths of an ounce from the named TibiaWiki/Fandom articles.
        // Scorcher uses Crystal 201189f8 data/items/items.xml (no Global weight found).
        let weight: u64 = match key.as_str() {
            "oteryn:item.tibia.i266" | "oteryn:item.tibia.i268" => 270, // Health and Mana Potion
            "oteryn:item.tibia.i2854" => 1_800,                         // Backpack
            "oteryn:item.tibia.i3003" => 1_800,                         // Rope
            "oteryn:item.tibia.i3031" => 1,                             // Gold Coin
            "oteryn:item.tibia.i3355" => 2_200,                         // Leather Helmet
            "oteryn:item.tibia.i3457" => 3_500,                         // Shovel
            "oteryn:item.tibia.i3552" => 900,                           // Leather Boots
            "oteryn:item.tibia.i3559" => 1_800,                         // Leather Legs
            "oteryn:item.tibia.i3561" => 2_400,                         // Jacket
            "oteryn:item.tibia.i3578" => 520,                           // Fish
            "oteryn:item.tibia.i21348" => 1_500,                        // Scorcher
            "oteryn:item.tibia.i21351" => 210,                          // Light Stone Shower Rune
            "oteryn:item.tibia.i21400" => 1_400,                        // Spellbook of the Novice
            "oteryn:item.tibia.i34017" => 500,                          // Lit Torch
            _ => return Err(format!("missing reference weight for {key}").into()),
        };
        carried = carried
            .checked_add(
                weight
                    .checked_mul(u64::try_from(*quantity)?)
                    .ok_or("carried weight overflow")?,
            )
            .ok_or("carried weight overflow")?;
    }
    // Global Newhaven increased the level-one base capacity to 600 oz.
    // docs/architecture/GAME-CHAR-01_STAGE_B_REFERENCE_EVIDENCE_RECONCILIATION.md:310
    let expected =
        InventoryCapacity::from_carried(60_000, carried).ok_or("invalid starter capacity")?;
    harness_support::CapacityAssertions::new(
        capabilities,
        expected,
        carried,
        client.last_server_sequence() + 1,
    )
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::fs::canonicalize(required("E2E_ALL_CAPTURE_DIR")?)?;
    for entry in directory.read_dir()? {
        if entry?.file_name().to_string_lossy().starts_with("i03") {
            return Err("I03 capture directory already contains I03 evidence".into());
        }
    }
    // First admission commits the starter grant before LOOK can inspect it.
    let mut client = connect_world(clients, 0x03).await?;
    let committed =
        super::full_row_i03::durable_items_for(clients.url, &clients.characters[1]).await?;
    let mut capacity = capacity_baseline(&client, &committed)?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let entities = client
        .world_entities()
        .ok_or("I03.client own actor view missing")?;
    let own = entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .ok_or("I03.client own actor missing")?;
    let (own, own_position) = (own.entity, own.position);
    let backpack = client
        .inventory()
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("I03.client starter backpack missing")?;

    let absent = NonZeroU64::new(u64::MAX).ok_or("I03.client invalid absent handle")?;
    let inventory_before = client.inventory().ok_or("missing I03 inventory")?.clone();
    let position_before = client.world_spatial().actor_position;
    if inventory_before
        .main_backpack
        .iter()
        .chain(&inventory_before.entries)
        .any(|entry| entry.handle == absent)
        || inventory_before
            .equipment
            .iter()
            .any(|entry| entry.item.handle == absent)
    {
        return Err("I03 negative handle is already present".into());
    }
    let assert_unchanged = |client: &mut DevClientSession,
                            capacity: &mut harness_support::CapacityAssertions,
                            step: &str|
     -> TestResult {
        for event in client.take_events() {
            use oteryn_dev_client::native_session::SessionEvent;
            if let SessionEvent::InventoryCapacity(delta) = event {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
                continue;
            }
            if matches!(
                event,
                SessionEvent::Inventory(_)
                    | SessionEvent::OpenContainer(_)
                    | SessionEvent::ContainerViews(_)
            ) {
                return Err(
                    format!("I03.client {step} published collateral event: {event:?}").into(),
                );
            }
        }
        if client.inventory() != Some(&inventory_before)
            || client.world_spatial().actor_position != position_before
        {
            return Err(format!("I03.client {step} changed inventory or position").into());
        }
        Ok(())
    };
    assert_unchanged(&mut client, &mut capacity, "at admission")?;
    let own_command = Command {
        action: Action::Look,
        target: Target::Creature(own),
        selection: Some(Selection {
            position: own_position,
            binding: None,
        }),
    };
    let mut own_result = None;
    let own_text = send_observing_result(client.session_mut(), &own_command, false, |reply| {
        own_result = Some(reply.clone());
    })
    .await?;
    let own_reply = own_result.ok_or("I03.client self LOOK did not dispatch")?;
    assert_unchanged(&mut client, &mut capacity, "self LOOK")?;
    let mut item_result = None;
    let item_command = Command {
        action: Action::Look,
        target: Target::Item(backpack.handle),
        selection: None,
    };
    let item_text = send_observing_result(client.session_mut(), &item_command, false, |reply| {
        item_result = Some(reply.clone());
    })
    .await?;
    let item_reply = item_result.ok_or("I03.client backpack LOOK did not dispatch")?;
    assert_unchanged(&mut client, &mut capacity, "backpack LOOK")?;
    let stale_command = Command {
        target: Target::Item(absent),
        ..item_command
    };
    let mut dispatched = false;
    let stale = send_observing_result(client.session_mut(), &stale_command, false, |_| {
        dispatched = true;
    })
    .await?;
    if dispatched || stale != "Target changed" {
        return Err(format!(
            "I03.client native stale selection: {stale:?} dispatched={dispatched}"
        )
        .into());
    }
    assert_unchanged(&mut client, &mut capacity, "native stale LOOK")?;
    // The authored upper step on the west staircase is an ordinary map
    // item selection. This item has no native inspection policy.
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
    const WEST_STEP: TilePos = TilePos {
        x: 32365,
        y: 32233,
        floor: -7,
    };
    if tile(position_before)? != TOWN {
        return Err(
            format!("I03.client expected admission at {TOWN:?}, got {position_before:?}").into(),
        );
    }
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("I03.client world map missing")?;
    let position = oteryn_protocol_oteryn::world_spatial::ActorPosition {
        x: i32::from(WEST_STEP.x),
        y: i32::from(WEST_STEP.y),
        floor: -i16::from(WEST_STEP.floor),
    };
    let definition = provisioning::item_reference(&provisioning::item_index()?, 1924)?;
    let stair = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .and_then(|tile| tile.items.last())
        .ok_or("I03.client west step missing")?;
    let MapOrigin::BaseOrdinal {
        ordinal: 1,
        object_revision: 0,
    } = stair.origin
    else {
        return Err("I03.client west step placement changed".into());
    };
    if stair.definition != MapDefinition::Item(definition) {
        return Err(format!("I03.client west step definition mismatch: {stair:?}").into());
    }
    let mut placement = map.header.bundle_digest.to_vec();
    placement.extend_from_slice(
        &crate::map::view::placement_key(WEST_STEP, 1)
            .ok_or("I03.client invalid west step placement key")?
            .to_be_bytes(),
    );
    let step_look = Command {
        action: Action::Look,
        target: Target::Object(oteryn_protocol_oteryn::world_object::WorldObjectTarget {
            placement,
            expected_revision: 0,
        }),
        selection: Some(Selection {
            position,
            binding: Some((
                map.header.content_generation,
                map.header.bundle_digest,
                map.header.reset_epoch,
            )),
        }),
    };
    let mut refusal_reply = None;
    let refusal_text = send_observing_result(client.session_mut(), &step_look, true, |reply| {
        refusal_reply = Some(reply.clone());
    })
    .await?;
    let refusal_reply = refusal_reply.ok_or("I03.client west step LOOK did not dispatch")?;
    let decoded = wire::decode_item_look_result_for(
        &refusal_reply.payload,
        wire::ItemLookSelection { extended: true },
    )
    .map_err(|error| format!("I03.client LOOK decode: {error:?}"))?;
    evidence(&format!(
        "I03_LOOK_REFUSAL command_id={} server_sequence={} status={:?} result={decoded:?}",
        refusal_reply.command_id, refusal_reply.server_sequence, refusal_reply.status
    ));
    if [own_reply.status, item_reply.status, refusal_reply.status]
        .into_iter()
        .any(|status| status != CommandStatus::Accepted)
        || decoded != wire::ItemLookResult::Refused(wire::ItemLookRefusal::NotAvailable)
        || refusal_text != "Look refused"
    {
        return Err(
            format!("I03.client west step LOOK: {decoded:?} feedback={refusal_text:?}").into(),
        );
    }
    assert_unchanged(&mut client, &mut capacity, "west step LOOK")?;
    let expected_own = "You see yourself (Level 1, sorcerer).";
    let expected_item = "You see backpack (Vol:20).\nImbuement slots: 1.\nIt weighs 18.00 oz.";
    if own_text != expected_own || item_text != expected_item {
        return Err(format!(
            "I03.client unexpected LOOK text: self={own_text:?} item={item_text:?}"
        )
        .into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_unchanged(&mut client, &mut capacity, "through asserted logout")?;
    capacity.require_initial()?;
    drop(client);
    let mut fresh = connect_world(clients, 0x03).await?;
    if uuid_text(fresh.join_snapshot().game_session_id.as_bytes()) == session {
        return Err("I03.client relog reused the LOOK session".into());
    }
    if super::full_row_i03::durable_items_for(clients.url, &clients.characters[1]).await?
        != committed
    {
        return Err("I03.client LOOK changed committed inventory through relog".into());
    }
    let mut capacity = capacity_baseline(&fresh, &committed)?;
    assert_unchanged(&mut fresh, &mut capacity, "post-relog LOOK state")?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    assert_unchanged(
        &mut fresh,
        &mut capacity,
        "through post-relog asserted logout",
    )?;
    capacity.require_initial()?;
    if super::full_row_i03::durable_items_for(clients.url, &clients.characters[1]).await?
        != committed
    {
        return Err("I03.client committed inventory changed after the final logout".into());
    }
    capture(&directory, "i03-self.json", &session, &own_reply)?;
    capture(&directory, "i03-item.json", &session, &item_reply)?;
    capture(&directory, "i03-refusal.json", &session, &refusal_reply)?;
    use std::io::Write;
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    if !head.status.success() {
        return Err("I03.client capture commit unavailable".into());
    }
    let head = std::str::from_utf8(&head.stdout)?.trim();
    std::fs::File::create_new(directory.join("i03-run.txt"))?
        .write_all(format!("{session}\n{head}\n{}\n", directory.display()).as_bytes())?;
    use sha2::{Digest, Sha256};
    for file in [
        "i03-self.json",
        "i03-item.json",
        "i03-refusal.json",
        "i03-run.txt",
    ] {
        let digest = Sha256::digest(std::fs::read(directory.join(file))?);
        let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        evidence(&format!("I03_CAPTURE_HASH {file} {hash}"));
    }
    evidence(&format!("I03_CAPTURE_SESSION {session}"));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(60), verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence("e2e_capture scenario=I03.client status=CAPTURED"),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=I03.client status=FAIL evidence={}",
            error.to_string().replace([' ', '\n'], "_")
        )),
        Err(_) => evidence("e2e_all scenario=I03.client status=FAIL evidence=timeout"),
    }
}
