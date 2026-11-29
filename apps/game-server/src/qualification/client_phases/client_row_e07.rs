//! E07 client replay capture: open the Supply Stash at an authored locker, stow a carried stack,
//! browse, withdraw a chosen unit and browse again. Client owner: the Stash panel in
//! `crates/client-ui/src/features/0062-stash`.
use super::*;
use harness_support::{CapacityAssertions, CapacityChange};
use oteryn_dev_client::client_ui::stash as ui;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};
use oteryn_protocol_oteryn::{item_view, stash};
use sha2::{Digest, Sha256};

fn capture(files: &[(&str, &[u8])]) -> TestResult<String> {
    let mut digest = Sha256::new();
    let root = required("E2E_ALL_CAPTURE_DIR")?;
    for &(name, bytes) in files {
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
        use std::io::Write;
        std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Sends the panel's own command and returns the decoded reply and the raw payload.
async fn send(
    client: &mut DevClientSession,
    panel: &mut ui::StashPanel,
    intent: ui::Intent,
    expected_inventory: &Backpack,
    weight_change: i64,
    capacity: &mut CapacityAssertions,
) -> TestResult<(stash::StashReply, Vec<u8>, [u64; 2])> {
    let command = ui::request(panel, intent).ok_or("stash request refused by the panel")?;
    let result = client
        .session_mut()
        .gated_command(
            stash::CAPABILITY_STASH_V1,
            stash::COMMAND_TYPE_STASH_INTENT,
            &command.payload,
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!(
            "stash transport refusal command_id={} server_sequence={} status={:?} payload={:?}",
            result.command_id, result.server_sequence, result.status, result.payload
        )
        .into());
    }
    let reply =
        stash::decode_stash_reply(&result.payload).map_err(|error| format!("decode {error:?}"))?;
    let expected_outcome = if weight_change == 0 {
        stash::StashOutcome::Opened
    } else {
        stash::StashOutcome::Committed
    };
    if reply.outcome != expected_outcome {
        return Err(format!(
            "E07 stash refusal command_id={} server_sequence={} expected={expected_outcome:?} reply={reply:?}",
            result.command_id, result.server_sequence,
        ).into());
    }
    let mut expected_capacity = (weight_change != 0)
        .then(|| CapacityChange::from_accepted_result(&result, weight_change))
        .transpose()?;
    await_publications(
        client,
        expected_inventory,
        &result.payload,
        result.server_sequence,
        weight_change != 0,
        capacity,
        &mut expected_capacity,
    )
    .await?;
    ui::apply_result(
        panel,
        &ui::StashResponse {
            status: result.status,
            reply: reply.clone(),
        },
    );
    Ok((reply, result.payload, [result.command_id, result.server_sequence]))
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    inventory: &Backpack,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("E07 planned step has no destination")?;
        let result = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if !harness_support::route_step(
            result.status,
            result.disposition,
            result.world_spatial_delta.is_some(),
            expected == actual,
        ) {
            let occupants = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entity| tile(entity.position).ok() == Some(expected))
                .map(|entity| entity.entity);
            let occupant = (result.disposition == StepDisposition::Blocked)
                .then(|| harness_support::route_occupant(before == actual, occupants));
            return Err(format!("E07 step direction={direction:?} before={before:?} expected={expected:?} actual={actual:?} occupant={occupant:?} reply={result:?}").into());
        }
        verdict::Harness::global().progress("walk");
        // Pace the next first attempt using the server's committed movement duration.
        client
            .service_liveness(Duration::from_millis(u64::from(result.step_wait_ms)))
            .await?;
        check_read_only_inventory(client, inventory, capacity)?;
    }
    Ok(())
}

fn exact_page(reply: &stash::StashReply, expected: Option<(&str, &str, u32)>) -> TestResult {
    let observed: Vec<_> = reply
        .rows
        .iter()
        .map(|row| {
            (
                row.definition_key.as_str(),
                row.definition_revision.as_str(),
                row.quantity,
            )
        })
        .collect();
    let expected = expected.as_slice();
    if reply.page != 0
        || reply.has_more
        || observed != expected
        || reply.rows.iter().any(|row| row.migration_required)
    {
        return Err(format!("E07 stash page expected={expected:?} actual={reply:?}").into());
    }
    Ok(())
}

type ItemFacts = (u32, u16, u32, u32);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Backpack {
    bag: Option<ItemFacts>,
    entries: Vec<ItemFacts>,
    equipment: Vec<(item_view::EquipmentSlot, ItemFacts)>,
}

fn item_facts(item: &item_view::ItemEntry) -> ItemFacts {
    (
        item.item_definition_ref.get(),
        item.appearance_id,
        item.sub_type,
        item.count.get(),
    )
}

fn backpack(inventory: &item_view::CharacterInventory) -> Backpack {
    let mut entries: Vec<_> = inventory.entries.iter().map(item_facts).collect();
    entries.sort_unstable();
    let mut equipment: Vec<_> = inventory
        .equipment
        .iter()
        .map(|equipped| (equipped.slot, item_facts(&equipped.item)))
        .collect();
    equipment.sort_unstable();
    Backpack {
        equipment,
        bag: inventory.main_backpack.as_ref().map(item_facts),
        entries,
    }
}

fn assert_inventory(expected: &Backpack, inventory: &item_view::CharacterInventory) -> TestResult {
    let observed = backpack(inventory);
    if &observed != expected {
        return Err(format!("E07 inventory expected={expected:?} observed={observed:?}").into());
    }
    Ok(())
}

async fn await_publications(
    client: &mut DevClientSession,
    expected: &Backpack,
    reply: &[u8],
    result_sequence: u64,
    inventory_changes: bool,
    capacity: &mut CapacityAssertions,
    expected_capacity: &mut Option<CapacityChange>,
) -> TestResult {
    let stash_sequence = result_sequence
        .checked_add(1)
        .ok_or("E07 sequence exhausted")?;
    let inventory_sequence = stash_sequence
        .checked_add(1)
        .ok_or("E07 sequence exhausted")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let mut stash_seen = false;
    let mut inventory_seen = false;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        for event in client.session_mut().wait_for_events(remaining).await? {
            match event {
                SessionEvent::GatedSnapshotReplaced(delta)
                    if delta.value.domain_id == stash::DOMAIN_STASH =>
                {
                    if stash_seen
                        || delta.server_sequence != stash_sequence
                        || delta.value.payload != reply
                    {
                        return Err(format!(
                            "E07 wrong stash publication at {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                    stash_seen = true;
                    verdict::Harness::global().progress("stash-publication");
                }
                SessionEvent::Inventory(delta) => {
                    if !inventory_changes
                        || !stash_seen
                        || inventory_seen
                        || delta.server_sequence != inventory_sequence
                    {
                        return Err(format!(
                            "E07 unexpected inventory publication at {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                    assert_inventory(expected, &delta.value)?;
                    inventory_seen = true;
                }
                SessionEvent::InventoryCapacity(delta) => {
                    capacity.observe_value(
                        delta.value,
                        delta.server_sequence,
                        expected_capacity,
                    )?;
                }
                other => check_collateral_event(&other)?,
            }
        }
        if stash_seen && inventory_seen == inventory_changes && expected_capacity.is_none() {
            capacity.assert_complete(expected_capacity)?;
            return assert_inventory(
                expected,
                client.inventory().ok_or("E07 inventory snapshot absent")?,
            );
        }
    }
}

fn check_collateral_event(event: &SessionEvent) -> TestResult {
    match event {
        SessionEvent::ContainerViews(delta) if !delta.value.views.is_empty() => Err(format!(
            "E07 unexpected open container views at {}",
            delta.server_sequence
        )
        .into()),
        SessionEvent::OpenContainer(delta) if delta.value != Default::default() => {
            Err(format!("E07 unexpected open corpse at {}", delta.server_sequence).into())
        }
        SessionEvent::GatedSnapshotReplaced(delta)
            if delta.value.domain_id == stash::DOMAIN_STASH =>
        {
            Err(format!(
                "E07 unsolicited stash publication at {}",
                delta.server_sequence
            )
            .into())
        }
        SessionEvent::AchievementEarned(delta) => {
            Err(format!("E07 unexpected achievement at {}", delta.server_sequence).into())
        }
        _ => Ok(()),
    }
}

fn publish_inventory(
    client: &mut DevClientSession,
    panel: &mut ui::StashPanel,
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    let sources = oteryn_dev_client::client_runtime::depot::items(client.session_mut());
    let session = client.session_mut();
    let inventory = session
        .gated_snapshot(item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
        .ok_or("E07 original inventory payload absent")?
        .payload
        .clone();
    let views = session
        .gated_snapshot(oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS)
        .ok_or("E07 original container views payload absent")?
        .payload
        .clone();
    ui::publish_carried(panel, sources);
    Ok((inventory, views))
}

fn mutation_receipt(reply: &stash::StashReply) -> TestResult<[u8; 16]> {
    reply
        .transaction
        .filter(|id| *id != [0; 16])
        .ok_or_else(|| "E07 mutation receipt missing".into())
}

fn changed_version(before: [u8; 16], after: [u8; 16]) -> TestResult {
    if before == after {
        return Err("E07 withdrawal retained the obsolete stash row version".into());
    }
    Ok(())
}

fn check_unchanged_handles(
    initial: &item_view::CharacterInventory,
    actual: &item_view::CharacterInventory,
    changed: std::num::NonZeroU32,
) -> TestResult {
    let unchanged = |inventory: &item_view::CharacterInventory| {
        let mut items: Vec<_> = inventory
            .entries
            .iter()
            .copied()
            .filter(|item| item.item_definition_ref != changed)
            .collect();
        items.sort_unstable_by_key(|item| item.handle);
        items
    };
    if initial.main_backpack != actual.main_backpack
        || initial.equipment != actual.equipment
        || unchanged(initial) != unchanged(actual)
    {
        return Err("E07 stash mutation changed the identity of unrelated carried items".into());
    }
    Ok(())
}

fn check_retired_handle(panel: &ui::StashPanel, handle: item_view::ItemHandle) -> TestResult {
    if panel.carried.iter().any(|item| item.handle == handle) {
        return Err("E07 retired stow handle still published".into());
    }
    Ok(())
}

fn check_read_only_inventory(
    client: &mut DevClientSession,
    expected: &Backpack,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    let events = client.take_events();
    let inventory = client.inventory().ok_or("E07 inventory snapshot absent")?;
    check_inventory_boundary(events, inventory, expected, capacity)
}

fn check_inventory_boundary(
    events: impl IntoIterator<Item = SessionEvent>,
    inventory: &item_view::CharacterInventory,
    expected: &Backpack,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    for event in events {
        match event {
            SessionEvent::Inventory(delta) => {
                return Err(format!(
                    "E07 unsolicited inventory publication at {}",
                    delta.server_sequence
                )
                .into());
            }
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_value(delta.value, delta.server_sequence, &mut None)?;
            }
            other => check_collateral_event(&other)?,
        }
    }
    assert_inventory(expected, inventory)
}

const POTION_WEIGHT: i64 = 270;

async fn capacity_baseline(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    custody: &[Custody],
) -> TestResult<CapacityAssertions> {
    use sqlx::Connection;
    let session = client.session_mut();
    if !session.is_selected(CAPABILITY_INVENTORY_CAPACITY_V1) {
        return Err("E07 did not negotiate inventory capacity".into());
    }
    let mut pg = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut pg)
    .await?;
    if vocation != "sorcerer" {
        return Err(format!("E07 expected a sorcerer capacity profile, got {vocation}").into());
    }
    // Formulae's sorcerer gain is 10 oz per level, with the current Global
    // common base of 600 oz at level 1 recorded in ITEM-LOOP-1 D1199.
    let total = u64::try_from(59000 + 1000 * level)?;
    // Global item article weights in centi-oz. TibiaWiki revisions 1175624
    // (Gold Coin) and 1204796 (The Scorcher) are retained in items-stats.json.
    let mut weight = 0;
    for (_, key, _, count, _) in custody {
        let each = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("266") => POTION_WEIGHT,
            Some("268") => 270,
            Some("2854" | "3003" | "3559") => 1800,
            Some("3031") => 1,
            Some("3355") => 2200,
            Some("34017") => 500,
            Some("3457") => 3500,
            Some("3552") => 900,
            Some("3561") => 2400,
            Some("3578") => 520,
            Some("21348") => 1500,
            Some("21351") => 210,
            Some("21400") => 1400,
            _ => return Err(format!("E07 no independent weight for carried item {key}").into()),
        };
        weight += u64::try_from(each * count)?;
    }
    let expected = InventoryCapacity::from_carried(total, weight)
        .ok_or("E07 committed capacity out of wire range")?;
    let sequence = session
        .last_server_sequence()
        .checked_add(1)
        .ok_or("E07 sequence exhausted")?;
    CapacityAssertions::new(session.selected_capabilities(), expected, weight, sequence)
}

fn check_carried_potions(
    panel: &ui::StashPanel,
    potion: std::num::NonZeroU32,
    expected: Option<u32>,
) -> TestResult {
    if !panel
        .carried
        .iter()
        .filter(|item| item.item_definition_ref == potion)
        .map(|item| item.count.get())
        .eq(expected)
    {
        return Err(format!(
            "E07 incorrect published potion choices: {:?}",
            panel.carried
        )
        .into());
    }
    Ok(())
}

/// Exact durable custody, including intermediate parent identity and nested contents.
type Custody = (String, String, String, i64, Option<String>);

async fn durable_inventory(clients: &SeamClients<'_>) -> TestResult<Vec<Custody>> {
    use sqlx::Connection;
    let mut pg = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE roots(item_instance_id) AS (
            SELECT item_instance_id FROM game_item_container_slots
            WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id FROM game_character_equipment_slots
            WHERE character_id=encode($1,'hex')::uuid
         ), owned(item_instance_id, parent_id) AS (
            SELECT item_instance_id, NULL::uuid FROM roots
            UNION ALL
            SELECT child.item_instance_id, child.parent_item_instance_id
            FROM owned JOIN (
                SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries
            ) child ON child.parent_item_instance_id=owned.item_instance_id
         ) CYCLE item_instance_id SET cycle USING path
         SELECT i.item_instance_id::text, i.definition_production_key,
            i.definition_revision_ref, i.quantity, owned.parent_id::text
         FROM owned JOIN game_item_instances i USING(item_instance_id)
         ORDER BY i.item_instance_id",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut pg)
    .await?)
}

async fn check_committed_stash(
    clients: &SeamClients<'_>,
    key: &str,
    revision: &str,
    stow_receipt: [u8; 16],
    withdraw_receipt: [u8; 16],
    before: &[Custody],
) -> TestResult {
    use sqlx::Connection;
    let mut pg = sqlx::PgConnection::connect(clients.url).await?;
    let balances: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT definition_key, definition_revision, quantity
         FROM game_character_stash_balances
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut pg)
    .await?;
    if balances != [(key.to_owned(), revision.to_owned(), 1)] {
        return Err(format!("E07 unexpected durable stash balances: {balances:?}").into());
    }
    let ledger: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT transaction_id::text, amount, quantity_before, quantity_after
         FROM game_character_stash_entries
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
         ORDER BY created_xact_id",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut pg)
    .await?;
    if ledger
        != [
            (uuid_text(&stow_receipt), 2, 0, 2),
            (uuid_text(&withdraw_receipt), 1, 2, 1),
        ]
    {
        return Err(format!("E07 unexpected durable stash ledger: {ledger:?}").into());
    }
    let lines: Vec<(String, String, String, i64, String)> = sqlx::query_as(
        "SELECT item_instance_id::text, definition_key, definition_revision,
            quantity, parent_item_instance_id::text
         FROM game_character_stash_item_lines
         WHERE transaction_id=encode($1,'hex')::uuid",
    )
    .bind(withdraw_receipt.as_slice())
    .fetch_all(&mut pg)
    .await?;
    let [returned] = lines.as_slice() else {
        return Err(format!("E07 unexpected withdrawal item lines: {lines:?}").into());
    };
    let source = before
        .iter()
        .filter(|item| item.1 == key)
        .collect::<Vec<_>>();
    let [source] = source.as_slice() else {
        return Err(
            "E07 durable pre-browse inventory did not have exactly one Health Potion stack".into(),
        );
    };
    if source.2 != revision
        || source.3 != 2
        || source.0 == returned.0
        || returned.1 != key
        || returned.2 != revision
        || returned.3 != 1
        || source.4.as_deref() != Some(returned.4.as_str())
    {
        return Err(format!(
            "E07 withdrawal custody mismatch: source={source:?} returned={returned:?}"
        )
        .into());
    }
    let stowed_lines: Vec<(String, String, String, i64, String)> = sqlx::query_as(
        "SELECT item_instance_id::text, definition_key, definition_revision,
            quantity, parent_item_instance_id::text
         FROM game_character_stash_item_lines
         WHERE transaction_id=encode($1,'hex')::uuid",
    )
    .bind(stow_receipt.as_slice())
    .fetch_all(&mut pg)
    .await?;
    if stowed_lines
        != [(
            source.0.clone(),
            key.to_owned(),
            revision.to_owned(),
            2,
            returned.4.clone(),
        )]
    {
        return Err(format!(
            "E07 stow receipt did not retire the original stack: {stowed_lines:?}"
        )
        .into());
    }
    let mut expected: Vec<_> = before
        .iter()
        .filter(|item| item.0 != source.0)
        .cloned()
        .collect();
    expected.push((
        returned.0.clone(),
        key.to_owned(),
        revision.to_owned(),
        1,
        Some(returned.4.clone()),
    ));
    expected.sort();
    let mut actual = durable_inventory(clients).await?;
    actual.sort();
    if actual != expected {
        return Err(
            format!("E07 durable carried custody expected={expected:?} actual={actual:?}").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let definitions = provisioning::item_index()?;
    let mut client = connect_character(clients, 0x39, 1).await?;
    let initial_wire_inventory = client
        .inventory()
        .ok_or("E07 admission inventory absent")?
        .clone();
    let initial_inventory = backpack(&initial_wire_inventory);
    let initial_custody = durable_inventory(clients).await?;
    let mut capacity = capacity_baseline(clients, &mut client, &initial_custody).await?;
    check_read_only_inventory(&mut client, &initial_inventory, &mut capacity)?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("no reachable authored depot locker")?;
    walk_once(&mut client, world, &path, &initial_inventory, &mut capacity).await?;
    let mut panel = ui::StashPanel {
        selected: true,
        ..Default::default()
    };
    let (opened, open_bytes, [open_command, open_sequence]) = send(
        &mut client,
        &mut panel,
        ui::Intent::Refresh,
        &initial_inventory,
        0,
        &mut capacity,
    )
    .await?;
    if opened.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash open {:?}", opened.outcome).into());
    }
    exact_page(&opened, None)?;
    check_read_only_inventory(&mut client, &initial_inventory, &mut capacity)?;
    // Global opens stow and chosen-count withdrawal to Free accounts (news 8076).
    // The two-unit starter stack makes a one-unit withdrawal into the backpack distinct.
    // https://tibia.fandom.com/wiki/Your_Supply_Stash
    let potion = provisioning::item_reference(&definitions, 266)?;
    let item = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == potion && entry.count.get() == 2)
        })
        .copied()
        .ok_or("E07 requires the starter stack of two Health Potions")?;
    let key = "oteryn:item.tibia.i266";
    let revision = "definition-r1";
    let sources = oteryn_dev_client::client_runtime::depot::items(client.session_mut());
    assert_inventory(&initial_inventory, &sources.inventory)?;
    let mut after_stow = initial_inventory.clone();
    let gold = provisioning::item_reference(&definitions, 3031)?;
    if after_stow.bag.is_none()
        || after_stow
            .entries
            .iter()
            .filter(|entry| entry.0 == potion.get())
            .count()
            != 1
        || !after_stow.entries.iter().any(|entry| entry.0 == gold.get())
    {
        return Err(
            "E07 fixture must carry one potion stack and starter gold in its backpack".into(),
        );
    }
    after_stow.entries.retain(|entry| entry.0 != potion.get());
    let mut after_withdraw = after_stow.clone();
    let mut returned = item_facts(&item);
    returned.3 = 1;
    after_withdraw.entries.push(returned);
    after_withdraw.entries.sort_unstable();
    let (inventory_bytes, views_bytes) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, Some(2))?;
    let displayed = panel.carried.clone();
    let row = displayed
        .iter()
        .position(|entry| *entry == item)
        .ok_or("E07 potion missing from Stash projection")?;
    let intent =
        ui::carried_intent(&panel, &displayed, row).ok_or("E07 stow selection unavailable")?;
    check_read_only_inventory(&mut client, &initial_inventory, &mut capacity)?;
    let (stowed, stow_bytes, [stow_command, stow_sequence]) = send(
        &mut client,
        &mut panel,
        intent,
        &after_stow,
        -2 * POTION_WEIGHT,
        &mut capacity,
    )
    .await?;
    if stowed.outcome != stash::StashOutcome::Committed
        || stowed.stowed_quantity != item.count.get()
    {
        return Err(format!("stow reply {stowed:?}").into());
    }
    let stow_receipt = mutation_receipt(&stowed)?;
    exact_page(&stowed, Some((key, revision, 2)))?;
    check_unchanged_handles(
        &initial_wire_inventory,
        client.inventory().ok_or("E07 inventory snapshot absent")?,
        potion,
    )?;
    let (stow_inventory, stow_views) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, None)?;
    check_retired_handle(&panel, item.handle)?;
    let (browsed, browse_bytes, [browse_command, browse_sequence]) = send(
        &mut client,
        &mut panel,
        ui::Intent::Refresh,
        &after_stow,
        0,
        &mut capacity,
    )
    .await?;
    if browsed.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash browse after stow {:?}", browsed.outcome).into());
    }
    exact_page(&browsed, Some((key, revision, 2)))?;
    check_read_only_inventory(&mut client, &after_stow, &mut capacity)?;
    let prior_version = browsed.rows[0].handle;
    if prior_version != stowed.rows[0].handle {
        return Err("E07 read-only browse changed the stowed row version".into());
    }
    let intent = ui::visible_withdraw(&panel, 0, 1).ok_or("E07 visible withdrawal unavailable")?;
    let (withdrawn, withdraw_bytes, [withdraw_command, withdraw_sequence]) = send(
        &mut client,
        &mut panel,
        intent,
        &after_withdraw,
        POTION_WEIGHT,
        &mut capacity,
    )
    .await?;
    if withdrawn.outcome != stash::StashOutcome::Committed
        || withdrawn.stowed_quantity != 0
        || panel.pending
        || panel.feedback.is_some()
    {
        return Err(format!(
            "E07 immediate withdrawal reply={withdrawn:?} feedback={:?}",
            panel.feedback
        )
        .into());
    }
    if mutation_receipt(&withdrawn)? == stow_receipt {
        return Err("E07 reused the stow receipt for withdrawal".into());
    }
    exact_page(&withdrawn, Some((key, revision, 1)))?;
    let current_version = withdrawn.rows[0].handle;
    changed_version(prior_version, current_version)?;
    check_unchanged_handles(
        &initial_wire_inventory,
        client.inventory().ok_or("E07 inventory snapshot absent")?,
        potion,
    )?;
    let (withdraw_inventory, withdraw_views) = publish_inventory(&mut client, &mut panel)?;
    check_carried_potions(&panel, potion, Some(1))?;
    check_retired_handle(&panel, item.handle)?;
    let (after, after_bytes, [after_command, after_sequence]) = send(
        &mut client,
        &mut panel,
        ui::Intent::Refresh,
        &after_withdraw,
        0,
        &mut capacity,
    )
    .await?;
    if after.outcome != stash::StashOutcome::Opened {
        return Err(format!("stash browse after withdrawal {:?}", after.outcome).into());
    }
    exact_page(&after, Some((key, revision, 1)))?;
    if after.rows[0].handle != current_version {
        return Err("E07 browse did not return the current withdrawal row version".into());
    }
    check_read_only_inventory(&mut client, &after_withdraw, &mut capacity)?;
    let previous_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_read_only_inventory(&mut client, &after_withdraw, &mut capacity)?;
    let mut fresh = connect_character(clients, 0x3a, 1).await?;
    if fresh.join_snapshot().game_session_id == previous_session {
        return Err("E07 relog reused the old session".into());
    }
    assert_inventory(
        &after_withdraw,
        fresh.inventory().ok_or("E07 relog inventory absent")?,
    )?;
    let fresh_custody = durable_inventory(clients).await?;
    let mut fresh_capacity = capacity_baseline(clients, &mut fresh, &fresh_custody).await?;
    check_read_only_inventory(&mut fresh, &after_withdraw, &mut fresh_capacity)?;
    let mut panel = ui::StashPanel {
        selected: true,
        ..Default::default()
    };
    let (persisted, persisted_bytes, [relog_command, relog_sequence]) = send(
        &mut fresh,
        &mut panel,
        ui::Intent::Refresh,
        &after_withdraw,
        0,
        &mut fresh_capacity,
    )
    .await?;
    check_read_only_inventory(&mut fresh, &after_withdraw, &mut fresh_capacity)?;
    if persisted.outcome != stash::StashOutcome::Opened {
        return Err(format!("E07 relog stash browse {:?}", persisted.outcome).into());
    }
    exact_page(&persisted, Some((key, revision, 1)))?;
    let (relog_inventory, relog_views) = publish_inventory(&mut fresh, &mut panel)?;
    check_carried_potions(&panel, potion, Some(1))?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_read_only_inventory(&mut fresh, &after_withdraw, &mut fresh_capacity)?;
    check_committed_stash(
        clients,
        key,
        revision,
        stow_receipt,
        mutation_receipt(&withdrawn)?,
        &initial_custody,
    )
    .await?;
    let session = uuid_text(previous_session.as_bytes());
    let sequences = format!(
        "{open_sequence},{stow_sequence},{browse_sequence},{withdraw_sequence},{after_sequence}"
    );
    let commands = format!(
        "{open_command},{stow_command},{browse_command},{withdraw_command},{after_command}"
    );
    let fresh_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    let relog = format!("{fresh_session}:{relog_command}:{relog_sequence}");
    let expected = format!(
        "key={key}\nrevision={revision}\nstowed={}\nsession={session}\nsequences={sequences}\ncommands={commands}\nrelog={relog}\nhandle={}\ndefinition_ref={}\n",
        item.count.get(),
        item.handle,
        item.item_definition_ref
    );
    let digest = capture(&[
        ("e07-inventory.bin", &inventory_bytes),
        ("e07-carried-views.bin", &views_bytes),
        ("e07-stow-inventory.bin", &stow_inventory),
        ("e07-stow-views.bin", &stow_views),
        ("e07-withdraw-inventory.bin", &withdraw_inventory),
        ("e07-withdraw-views.bin", &withdraw_views),
        ("e07-open.bin", &open_bytes),
        ("e07-stow.bin", &stow_bytes),
        ("e07-browse.bin", &browse_bytes),
        ("e07-withdraw.bin", &withdraw_bytes),
        ("e07-after.bin", &after_bytes),
        ("e07-expected.txt", expected.as_bytes()),
        ("e07-relog.bin", &persisted_bytes),
        ("e07-relog-inventory.bin", &relog_inventory),
        ("e07-relog-views.bin", &relog_views),
    ])?;
    Ok(format!(
        "session={session} sequences={sequences} commands={commands} relog={relog} digest={digest} key={key} stowed={} after_stow=2 after_withdraw=1",
        item.count.get()
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=E07.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=E07.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=E07.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e07_first_wrong_inventory_cannot_be_repaired_by_a_later_delta() -> TestResult {
        let equipped = item_view::EquippedItem {
            slot: item_view::EquipmentSlot::Head,
            item: item_view::ItemEntry {
                appearance_id: 0,
                handle: std::num::NonZeroU64::MIN,
                item_definition_ref: std::num::NonZeroU32::MIN,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            },
        };
        let correct = item_view::CharacterInventory {
            equipment: vec![equipped],
            ..Default::default()
        };
        let expected = backpack(&correct);
        let event = |server_sequence, value| {
            SessionEvent::Inventory(oteryn_dev_client::AppliedDelta {
                server_sequence,
                base_revision: server_sequence - 1,
                new_revision: server_sequence,
                value,
            })
        };
        let wrong = item_view::CharacterInventory::default();
        let mut capacity = CapacityAssertions::new(&[], InventoryCapacity::default(), 0, 1)?;
        // A bad browse update cannot be masked by a valid snapshot or a later update.
        assert!(
            check_inventory_boundary(
                [event(11, wrong.clone()), event(12, correct.clone())],
                &correct,
                &expected,
                &mut capacity,
            )
            .is_err()
        );
        // A late frame is still invalid if it repeats the right inventory.
        assert!(
            check_inventory_boundary(
                [event(13, correct.clone())],
                &correct,
                &expected,
                &mut capacity,
            )
            .is_err()
        );
        assert!(check_inventory_boundary([], &wrong, &expected, &mut capacity).is_err());
        check_inventory_boundary([], &correct, &expected, &mut capacity)?;
        Ok(())
    }

    #[test]
    fn e07_full_backpack_rejects_collateral_gold_loss() -> TestResult {
        let gold = item_view::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::new(3031).ok_or("gold ref")?,
            count: std::num::NonZeroU32::new(50).ok_or("gold count")?,
            sub_type: 0,
        };
        let potion = item_view::ItemEntry {
            item_definition_ref: std::num::NonZeroU32::new(266).ok_or("potion ref")?,
            count: std::num::NonZeroU32::MIN,
            ..gold
        };
        let mut inventory = item_view::CharacterInventory {
            entries: vec![gold, potion],
            ..Default::default()
        };
        let expected = backpack(&inventory);
        inventory.entries.reverse();
        assert_eq!(backpack(&inventory), expected);
        inventory.entries.pop();
        assert_ne!(backpack(&inventory), expected);
        inventory.entries.push(item_view::ItemEntry {
            count: std::num::NonZeroU32::MIN,
            ..gold
        });
        assert_ne!(backpack(&inventory), expected);
        Ok(())
    }

    #[test]
    fn e07_first_step_refusals_cannot_count_as_movement() {
        for disposition in [
            StepDisposition::Rejected,
            StepDisposition::Blocked,
            StepDisposition::TooEarly,
        ] {
            assert!(!harness_support::route_step(CommandStatus::Accepted, disposition, true, true));
        }
        assert!(!harness_support::route_step(CommandStatus::Accepted, StepDisposition::Moved, false, true));
        assert!(!harness_support::route_step(CommandStatus::Accepted, StepDisposition::Moved, true, false));
        assert!(harness_support::route_step(CommandStatus::Accepted, StepDisposition::Moved, true, true));
    }

    #[test]
    fn e07_stash_rejects_equal_total_replacements_and_extra_rows() -> TestResult {
        let mut reply = stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: 0,
            has_more: false,
            rows: vec![],
        };
        exact_page(&reply, None)?;
        let potion = ("potion", "r1", 2);
        reply.rows.push(stash::StashRow {
            handle: [1; 16],
            definition_key: "unrelated".into(),
            definition_revision: "r1".into(),
            quantity: 2,
            migration_required: false,
        });
        assert!(exact_page(&reply, None).is_err());
        assert!(exact_page(&reply, Some(potion)).is_err());
        reply.rows[0].definition_key = "potion".into();
        exact_page(&reply, Some(potion))?;
        reply.has_more = true;
        assert!(exact_page(&reply, Some(potion)).is_err());
        Ok(())
    }
}
