//! N07a client replay capture: the real CHARACTER_INFO QuerySelf, accepted Select, refused
//! Select of an unearned title and follow-up QuerySelf that feed the Cyclopedia title selector.
//! The consumer is `apply` in `apps/client/src/features/0097-character-info/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::character_info_panel as info;

use sha2::{Digest, Sha256};
use std::io::Write;

// Global Cyclopedia titles: level 50 earns Trolltrasher; Adept Armorer requires weapon mastery.
const EARNED_TITLES: [u8; 1] = [42];
const TITLE_REVISION: u64 = 1;

fn capture(
    session: [u8; 16],
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> (String, u64, u64, u8, &[u8]) {
    (
        uuid_text(&session),
        reply.command_id,
        reply.server_sequence,
        reply.status as u8,
        &reply.payload,
    )
}

async fn durable_title(scope: &SeamClients<'_>) -> TestResult<(Option<i16>, i64)> {
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let row = sqlx::query_as(
        "SELECT title, revision FROM game_character_title_selection
         WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_optional(&mut database)
    .await?;
    Ok(row.unwrap_or((None, 0)))
}

async fn durable_custody(scope: &SeamClients<'_>) -> TestResult<Vec<serde_json::Value>> {
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    // Wallet items and all nested placements belong to the same character custody tree.
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE edges AS (
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS placement
            FROM game_item_container_entries e WHERE world_id = encode($2, 'hex')::uuid
            UNION ALL
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
            FROM game_item_nested_entries e WHERE world_id = encode($2, 'hex')::uuid
         ), carried(item_instance_id, placement) AS (
            (SELECT item_instance_id, to_jsonb(s) FROM game_item_container_slots s
             WHERE character_id = encode($1, 'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
             WHERE character_id = encode($1, 'hex')::uuid
             UNION
             SELECT n.item_instance_id, to_jsonb(n)
             FROM game_item_character_inbox_locations p
             JOIN game_item_instances pouch USING (item_instance_id)
             JOIN game_item_nested_entries n ON n.parent_item_instance_id = p.item_instance_id
             WHERE p.character_id = encode($1, 'hex')::uuid
               AND p.world_id = encode($2, 'hex')::uuid
               AND pouch.definition_production_key = 'oteryn:item.tibia.i23721')
            UNION
            SELECT e.item_instance_id, e.placement FROM carried c JOIN edges e
            ON e.parent_item_instance_id = c.item_instance_id
         )
         SELECT jsonb_build_object('item', to_jsonb(i), 'placement', c.placement)
         FROM carried c JOIN game_item_instances i USING (item_instance_id)
         ORDER BY i.item_instance_id, c.placement LIMIT 501",
    )
    .bind(scope.characters[0].as_slice())
    .bind(scope.world.as_slice())
    .fetch_all(&mut database)
    .await?)
}

fn committed_capacity(
    custody: &[serde_json::Value],
) -> TestResult<(
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    u64,
)> {
    use crate::content::ReferenceItemField::Known;
    use crate::content::native_gameplay::{ItemProfilesDocument, NativeGameplayInput};
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

    let path = required("OTERYN_NATIVE_GAMEPLAY_MANIFEST")?;
    let manifest = NativeGameplayInput::from_manifest(Path::new(&path))?;
    let pin = manifest
        .item_profiles
        .ok_or("missing pinned item profiles")?;
    let profiles: ItemProfilesDocument = serde_json::from_slice(&pin.bytes)?;
    let mut carried = 0u64;
    for entry in custody {
        let item = &entry["item"];
        let profile = profiles
            .records
            .iter()
            .find(|record| {
                let definition = &record.production_definition;
                item["definition_family"].as_str() == Some(definition.family.as_str())
                    && item["definition_production_key"].as_str()
                        == Some(definition.production_key.as_str())
                    && item["definition_revision_ref"].as_str()
                        == Some(definition.revision_ref.as_str())
            })
            .ok_or("carried item has no pinned weight profile")?;
        let Known(physical) = &profile.semantics.physical else {
            return Err("carried item has no known physical data".into());
        };
        let Known(weight) = physical.weight else {
            return Err("carried item has no known weight".into());
        };
        let quantity = item["quantity"]
            .as_u64()
            .ok_or("invalid durable item quantity")?;
        carried = u64::from(weight)
            .checked_mul(quantity)
            .and_then(|weight| carried.checked_add(weight))
            .ok_or("carried weight overflow")?;
    }
    // Global's 600 oz base, plus 49 sorcerer levels at 10 oz.
    Ok((
        InventoryCapacity::from_carried(109_000, carried).ok_or("capacity out of range")?,
        carried,
    ))
}

fn capacity_baseline(
    client: &mut DevClientSession,
    (committed, carried): (
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
        u64,
    ),
) -> TestResult<harness_support::CapacityAssertions> {
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err("capacity capability was not negotiated".into());
    }
    let first_sequence = client
        .session_mut()
        .last_server_sequence()
        .checked_add(1)
        .ok_or("admission sequence overflow")?;
    harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        committed,
        carried,
        first_sequence,
    )
}

fn check_events(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    for event in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &event {
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
        }
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::NpcConversation(_)
                | SessionEvent::NpcTradeWindow(_)
                | SessionEvent::QuestLog(_)
        ) {
            return Err(format!("unexpected title journey event {event:?}").into());
        }
    }
    if !client.take_duplicate_outcomes().is_empty() {
        return Err("duplicate command outcome in title journey".into());
    }
    capacity.require_initial()
}

async fn send(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
    operation: info::CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let reply = client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &info::encode_operation(operation),
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "N07A_REFUSAL session={} command_id={} server_sequence={} status={:?} payload={:?}",
            uuid_text(client.join_snapshot().game_session_id.as_bytes()),
            reply.command_id,
            reply.server_sequence,
            reply.status,
            reply.payload
        ));
    }
    check_events(client, capacity)?;
    Ok(reply)
}

/// The earned title ids and the selected id of a QuerySelf reply.
fn titles(bytes: &[u8]) -> TestResult<(Vec<u8>, u8)> {
    if bytes.first() != Some(&0) || bytes.len() < 71 {
        return Err(format!("malformed character-info reply len={}", bytes.len()).into());
    }
    let count = usize::from(bytes[69]);
    if bytes.len() != 71 + count {
        return Err(format!("title projection count={count} len={}", bytes.len()).into());
    }
    Ok((bytes[70..70 + count].to_vec(), bytes[70 + count]))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing N07a capture directory")?;
    evidence("FIXTURE row=N07a.client profile=n07a-titles vocation=sorcerer level=50");
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_N07A_ACCOUNT").await?;
    let scope = identity.clients(clients);
    let mut prep = connect_character(&scope, 0xf7, 0).await?;
    request_fixture_control(
        uuid_text(prep.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "n07a-titles".to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut prep, scope.url).await?;
    drop(prep);

    let baseline = durable_custody(&scope).await?;
    if baseline.is_empty() || baseline.len() > 500 {
        return Err("N07a missing or oversized custody baseline".into());
    }
    let committed_capacity = committed_capacity(&baseline)?;
    let mut client = connect_character(&scope, 0xf8, 0).await?;
    let mut capacity = capacity_baseline(&mut client, committed_capacity)?;
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let level = full_e2ef7::player_level(&mut client).await?;
    check_events(&mut client, &mut capacity)?;
    if level != 50 {
        return Err(format!("N07a fixture level={level}, expected 50").into());
    }
    if durable_title(&scope).await? != (None, 0) {
        return Err("N07a title selection was already present before the command".into());
    }
    let expected_selection = (
        Some(i16::from(EARNED_TITLES[0])),
        i64::try_from(TITLE_REVISION)?,
    );
    let operation =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(0, 1).ok_or("page")?);
    let query = send(&mut client, &mut capacity, operation).await?;
    if query.status != CommandStatus::Accepted {
        return Err(format!("QuerySelf status={:?}", query.status).into());
    }
    let (earned, before) = titles(&query.payload)?;
    let chosen = info::CharacterTitle::Trolltrasher;
    let unearned = info::CharacterTitle::AdeptArmorer;
    if before != 0 || earned != EARNED_TITLES {
        return Err(format!("N07a pre-state earned={earned:?} selected={before}").into());
    }
    let select = send(
        &mut client,
        &mut capacity,
        info::CharacterInfoOperation::Select(Some(chosen)),
    )
    .await?;
    if select.status != CommandStatus::Accepted
        || select.payload.first() != Some(&3)
        || select.payload.get(1..) != Some(TITLE_REVISION.to_le_bytes().as_slice())
    {
        return Err(format!("N07a Select reply {select:?}").into());
    }
    if durable_title(&scope).await? != expected_selection {
        return Err("N07a selection was not durable at its first Accepted reply".into());
    }
    let selected = send(&mut client, &mut capacity, operation).await?;
    if selected.status != CommandStatus::Accepted
        || titles(&selected.payload)? != (EARNED_TITLES.to_vec(), chosen.id())
    {
        return Err(format!("N07a selected state {selected:?}").into());
    }
    let refused = send(
        &mut client,
        &mut capacity,
        info::CharacterInfoOperation::Select(Some(unearned)),
    )
    .await?;
    if refused.status != CommandStatus::Rejected
        || oteryn_protocol_oteryn::character_info::decode_ineligible_title(&refused.payload)
            != Some(unearned)
    {
        return Err(format!("N07a unearned Select reply {refused:?}").into());
    }
    let after = send(&mut client, &mut capacity, operation).await?;
    if after.status != CommandStatus::Accepted || after.payload != selected.payload {
        return Err(format!("N07a state changed after refusal {after:?}").into());
    }
    if durable_title(&scope).await? != expected_selection
        || durable_custody(&scope).await? != baseline
    {
        return Err("N07a refusal changed durable title or item custody".into());
    }
    harness_support::asserted_logout(&mut client, scope.url).await?;
    check_events(&mut client, &mut capacity)?;
    drop(client);
    let mut again = connect_character(&scope, 0xf9, 0).await?;
    let mut fresh_capacity = capacity_baseline(&mut again, committed_capacity)?;
    let fresh = *again.join_snapshot().game_session_id.as_bytes();
    if session == fresh {
        return Err("N07a relog reused the original session".into());
    }
    let durable = durable_title(&scope).await?;
    if durable != expected_selection {
        return Err(format!("N07a durable selection after relog {durable:?}").into());
    }
    let persisted = send(&mut again, &mut fresh_capacity, operation).await?;
    if persisted.status != CommandStatus::Accepted
        || titles(&persisted.payload)? != (EARNED_TITLES.to_vec(), chosen.id())
    {
        return Err(format!("N07a persisted state {persisted:?}").into());
    }
    harness_support::asserted_logout(&mut again, scope.url).await?;
    check_events(&mut again, &mut fresh_capacity)?;
    if durable_custody(&scope).await? != baseline {
        return Err("N07a title journey changed durable nested item custody".into());
    }
    let bytes = serde_json::to_vec(&[
        capture(session, &query),
        capture(session, &select),
        capture(session, &selected),
        capture(session, &refused),
        capture(session, &after),
        capture(fresh, &persisted),
    ])?;
    let file = Path::new(&root).join("n07a-wire.json");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)?;
    file.write_all(&bytes)?;
    file.flush()?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!(
        "session={} relog={} sha256={digest}",
        uuid_text(&session),
        uuid_text(&fresh)
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=N07a.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=N07a.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=N07a.client status=FAIL evidence=timeout"),
    }
}
