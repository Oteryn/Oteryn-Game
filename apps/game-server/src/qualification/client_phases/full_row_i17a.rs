//! I17a: hotkey equip, a worn item by definition id from the backpack and from a nested ordinary Bag.
//! Prepares a dedicated character with its starter leather helmet (3355) and buys a Bag (2853) with starter gold,
//! equips the helmet from the backpack (Moved, Head slot, backpack debit), toggles it back,
//! then moves it into the bag and equips from there: with capability 180 (carried selection)
//! the server must equip it; without it the server must refuse `NotSupported` with no change
//! (FAIL `needed:capability-180`). The worn state is re-read after logout and a fresh admission.
use super::*;
use oteryn_dev_client::DevClientSession;
use std::collections::BTreeMap;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => (
            "FAIL",
            token(&format!(
                "{detail} mandatory I17a.client replay and live Store Inbox loot-pouch coverage unavailable"
            )),
        ),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I17a.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn quantities(inventory: &oteryn_dev_client::CharacterInventory) -> BTreeMap<u32, u64> {
    let mut values = BTreeMap::new();
    for item in &inventory.entries {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    values
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(
        *quantities(client.inventory().ok_or("inventory snapshot absent")?)
            .get(&reference.get())
            .unwrap_or(&0),
    )
}

// TibiaWiki Bag (revision 2025-12-08): these vendors sell exactly one Bag
// per unit at the listed price. https://tibia.fandom.com/wiki/Bag
const BAG_SELLERS: &[(&str, &str, u64)] = &[
    ("al_dee", "Al Dee", 4),
    ("iriana", "Iriana", 5),
    ("lee_delle", "Lee'Delle", 4),
    ("pompan", "Pompan", 5),
    ("richard", "Richard", 4),
    ("zora", "Zora", 5),
];

async fn buy_bag(
    client: &mut DevClientSession,
    world: &BundleWorld,
    bag: std::num::NonZeroU32,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let here = tile(client.world_spatial().actor_position)?;
    let (name, price, path) = BAG_SELLERS
        .iter()
        .filter_map(|(key, name, price)| {
            let npc = metadata
                .npcs
                .npcs
                .iter()
                .find(|npc| npc.key == format!("oteryn:npc.{key}"))?;
            let path = route(world, here, |at| {
                npc.placements
                    .iter()
                    .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
            })?;
            Some((*name, *price, path))
        })
        .min_by_key(|(_, _, path)| path.len())
        .ok_or("I17a: no route to a Global Bag seller")?;
    walk(client, world, &path).await?;
    let visible = client
        .world_entities()
        .ok_or("I17a: visible entities absent")?;
    let mut matches = visible.iter().filter(|entry| {
        entry.kind == oteryn_dev_client::EntityKind::Npc
            && entry
                .display_name
                .as_ref()
                .and_then(|name| name.as_str().ok())
                == Some(name)
    });
    let actor = matches
        .next()
        .ok_or("I17a: exact NPC seller not visible")?
        .entity;
    if matches.next().is_some() {
        return Err("I17a: multiple live NPCs match the seller identity".into());
    }

    drop(matches);
    for text in ["hi", "trade"] {
        let reply = npc_shop::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("I17a: NPC {name} {actor:?} {text}: {reply:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = wire::decode_npc_trade_window(&delta.payload)
        .map_err(|error| format!("I17a: trade window: {error:?}"))?;
    let (window_actor, revision) = window.open.ok_or("I17a: trade window closed")?;
    if window_actor != actor {
        return Err("I17a: trade window belongs to another NPC".into());
    }
    let mut offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == bag.get()
    });
    let (index, offer) = offers.next().ok_or("I17a: Bag offer absent")?;
    if offers.next().is_some() || offer.count != 1 || u64::from(offer.unit_price) != price {
        return Err(format!("I17a: expected one Bag offer at {price} gold, got {offer:?}").into());
    }
    let gold = reference(3031)?;
    let baseline = client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .clone();
    for event in client.take_events() {
        if let oteryn_dev_client::SessionEvent::Inventory(delta) = event {
            if delta.value != baseline {
                return Err("I17a: inventory changed before purchase".into());
            }
        }
    }
    let expected_gold = quantity(client, gold)?
        .checked_sub(price)
        .ok_or("I17a: insufficient starter gold")?;
    let reply = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: revision,
            offer_index: u32::try_from(index)?,
            side: wire::NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if reply != wire::NpcIntentDisposition::Ok {
        return Err(format!("I17a: Bag purchase from {name} {actor:?}: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut seen = false;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::Inventory(delta) = event {
                if seen || !purchase_matches(&baseline, &delta.value, bag, gold, price) {
                    return Err(format!(
                        "I17a: unexpected purchase inventory at sequence {}: {:?}",
                        delta.server_sequence, delta.value
                    )
                    .into());
                }
                seen = true;
            }
        }
        if seen {
            return Ok(expected_gold);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I17a: purchase inventory was not published".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

fn purchase_matches(
    before: &oteryn_dev_client::CharacterInventory,
    after: &oteryn_dev_client::CharacterInventory,
    bag: std::num::NonZeroU32,
    gold: std::num::NonZeroU32,
    price: u64,
) -> bool {
    let mut expected = before.clone();
    let Some(stack) = expected
        .entries
        .iter_mut()
        .find(|item| item.item_definition_ref == gold)
    else {
        return false;
    };
    let Some(count) = u64::from(stack.count.get())
        .checked_sub(price)
        .and_then(|n| u32::try_from(n).ok())
        .and_then(std::num::NonZeroU32::new)
    else {
        return false;
    };
    stack.count = count;
    let mut actual = after.clone();
    let mut bags = actual
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == bag);
    let Some(entry) = bags.next() else {
        return false;
    };
    if bags.next().is_some()
        || entry.count.get() != 1
        || entry.appearance_id != 2853
        || entry.sub_type != 0
        || before
            .entries
            .iter()
            .any(|item| item.handle == entry.handle)
    {
        return false;
    }
    actual
        .entries
        .retain(|item| item.item_definition_ref != bag);
    actual == expected
}

async fn open_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

fn reference(id: u32) -> TestResult<std::num::NonZeroU32> {
    let index = provisioning::item_index()?;
    provisioning::item_reference(&index, id)
}

fn worn(client: &DevClientSession, definition: std::num::NonZeroU32) -> Option<String> {
    client
        .inventory()?
        .equipment
        .iter()
        .find(|entry| entry.item.item_definition_ref == definition)
        .map(|entry| format!("{:?}", entry.slot))
}

// Global Leather Helmet appearance and slot: https://tibia.fandom.com/wiki/Leather_Helmet
fn unique_helmet(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
    equipped: bool,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemEntry> {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let inventory = client.inventory().ok_or("inventory snapshot absent")?;
    let mut matching = inventory
        .entries
        .iter()
        .map(|item| (None, item))
        .chain(
            inventory
                .equipment
                .iter()
                .map(|item| (Some(item.slot), &item.item)),
        )
        .filter(|(_, item)| item.item_definition_ref == definition);
    let (slot, item) = matching.next().ok_or("expected helmet handle absent")?;
    if slot != equipped.then_some(EquipmentSlot::Head)
        || item.count.get() != 1
        || item.appearance_id != 3355
        || matching.next().is_some()
    {
        return Err(format!("unexpected helmet custody slot={slot:?} item={item:?}").into());
    }
    Ok(*item)
}

fn unrelated_inventory(
    client: &DevClientSession,
    checked: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    let mut inventory = client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .clone();
    inventory
        .entries
        .retain(|item| item.item_definition_ref != checked);
    inventory
        .equipment
        .retain(|item| item.item.item_definition_ref != checked);
    Ok(inventory)
}

async fn expect_custody(
    client: &mut DevClientSession,
    helmet: oteryn_protocol_oteryn::item_view::ItemEntry,
    before: oteryn_protocol_oteryn::item_view::CharacterInventory,
    step: &str,
    in_head: bool,
    in_backpack: bool,
    bag: Option<(
        oteryn_dev_client::ItemHandle,
        &[oteryn_dev_client::ItemEntry],
        u64,
    )>,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut seen = false;
    let mut seen_bag = false;
    loop {
        for event in client.take_events() {
            if let SessionEvent::OpenContainer(ref delta) = event {
                let (handle, contents, after) = bag.ok_or("unexpected Bag publication")?;
                if seen_bag || delta.server_sequence <= after {
                    return Err(format!("step={step} stale or duplicate Bag publication").into());
                }
                check_bag_publication(&delta.value, handle, contents)?;
                seen_bag = true;
            }
            if let SessionEvent::Inventory(delta) = event {
                let mut unrelated = delta.value;
                let backpack = unrelated
                    .entries
                    .iter()
                    .filter(|item| item.item_definition_ref == helmet.item_definition_ref)
                    .copied()
                    .collect::<Vec<_>>();
                let equipped = unrelated
                    .equipment
                    .iter()
                    .filter(|item| item.item.item_definition_ref == helmet.item_definition_ref)
                    .map(|item| (item.slot, item.item))
                    .collect::<Vec<_>>();
                unrelated
                    .entries
                    .retain(|item| item.item_definition_ref != helmet.item_definition_ref);
                unrelated
                    .equipment
                    .retain(|item| item.item.item_definition_ref != helmet.item_definition_ref);
                if seen
                    || unrelated != before
                    || backpack.as_slice()
                        != if in_backpack {
                            std::slice::from_ref(&helmet)
                        } else {
                            &[]
                        }
                    || equipped
                        != if in_head {
                            vec![(EquipmentSlot::Head, helmet)]
                        } else {
                            vec![]
                        }
                {
                    return Err(format!("step={step} unexpected inventory at server_sequence={} backpack={backpack:?} equipped={equipped:?}", delta.server_sequence).into());
                }
                seen = true;
            }
        }
        if seen && (bag.is_none() || seen_bag) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} first inventory publication absent").into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn hotkey(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    step: &str,
) -> TestResult<oteryn_dev_client::ItemMoveOutcome> {
    let command_id = client.next_command_id();
    let outcome = oteryn_dev_client::client_runtime::hotkey_equip::equip_definition(
        client.session_mut(),
        definition,
    )
    .await?;
    if outcome != oteryn_dev_client::ItemMoveOutcome::Moved {
        evidence(&format!(
            "I17A_REFUSAL step={step} command_id={command_id} server_sequence={} outcome={outcome:?}",
            client.last_server_sequence()
        ));
    }
    Ok(outcome)
}

async fn expect(
    client: &mut DevClientSession,
    helmet: oteryn_protocol_oteryn::item_view::ItemEntry,
    step: &str,
    in_head: bool,
) -> TestResult {
    let before = unrelated_inventory(client, helmet.item_definition_ref)?;
    let outcome = hotkey(client, helmet.item_definition_ref, step).await?;
    if outcome != oteryn_dev_client::ItemMoveOutcome::Moved {
        return Err(format!("step={step} observed={outcome:?};needed=Moved").into());
    }
    expect_custody(client, helmet, before, step, in_head, !in_head, None).await
}

async fn relog(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<DevClientSession> {
    harness_support::asserted_logout(client, clients.url).await?;
    connect_character(clients, tag, 0).await
}

async fn durable_custody(
    clients: &SeamClients<'_>,
    expected_slot: &str,
) -> TestResult<(String, String, i64)> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "WITH custody AS (
            SELECT item_instance_id, world_id, 'backpack' AS slot
              FROM game_item_container_entries
              WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, world_id,
                   CASE WHEN slot=1 THEN 'head' ELSE slot::text END
              FROM game_character_equipment_slots
              WHERE character_id=encode($1,'hex')::uuid
         )
         SELECT i.item_instance_id::text, i.definition_production_key, c.slot, i.quantity
         FROM custody c JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE i.lifecycle=1 AND i.definition_production_key IN
               ('oteryn:item.tibia.i3355','oteryn:item.tibia.i2853','oteryn:item.tibia.i3031')
         ORDER BY i.definition_production_key LIMIT 4",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    let [bag, gold, helmet] = rows.as_slice() else {
        return Err(format!("I17a: unexpected durable custody {rows:?}").into());
    };
    if bag.1 != "oteryn:item.tibia.i2853"
        || bag.2 != "backpack"
        || bag.3 != 1
        || gold.1 != "oteryn:item.tibia.i3031"
        || gold.2 != "backpack"
        || helmet.1 != "oteryn:item.tibia.i3355"
        || helmet.2 != expected_slot
        || helmet.3 != 1
    {
        return Err(format!("I17a: incorrect durable item locations {rows:?}").into());
    }
    let children: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=$1::uuid)",
    )
    .bind(&bag.0)
    .fetch_one(&mut database)
    .await?;
    if children {
        return Err("I17a: durable Bag has unexpected contents".into());
    }
    Ok((bag.0.clone(), helmet.0.clone(), gold.3))
}

fn check_bag_publication(
    view: &oteryn_dev_client::OpenContainer,
    bag: oteryn_dev_client::ItemHandle,
    contents: &[oteryn_dev_client::ItemEntry],
) -> TestResult {
    if view.container_handle != Some(bag) || view.entries != contents {
        return Err(format!(
            "I17a: first Bag publication expected handle={bag} entries={contents:?}; got {view:?}"
        )
        .into());
    }
    Ok(())
}

async fn expect_bag_publication(
    client: &mut DevClientSession,
    bag: oteryn_dev_client::ItemHandle,
    contents: &[oteryn_dev_client::ItemEntry],
    after: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut seen = false;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::OpenContainer(delta) = event {
                if seen || delta.server_sequence <= after {
                    return Err(format!(
                        "I17a: stale or duplicate Bag publication sequence={}",
                        delta.server_sequence
                    )
                    .into());
                }
                check_bag_publication(&delta.value, bag, contents)?;
                seen = true;
            }
        }
        if seen {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I17a: first Bag publication absent".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use oteryn_dev_client::ItemMoveOutcome as Out;
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I17A_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let helmet = reference(3355)?;
    let bag = reference(2853)?;
    let mut client = connect_character(clients, 0xe1, 0).await?;
    let expected_gold = buy_bag(&mut client, open_world(clients).await?, bag).await?;
    let purchased = durable_custody(clients, "head").await?;
    if u64::try_from(purchased.2)? != expected_gold {
        return Err("I17a: durable debit differs from the purchase oracle".into());
    }
    let spare = quantity(&client, helmet)?;
    if spare != 0
        || worn(&client, helmet).as_deref() != Some("Head")
        || quantity(&client, bag)? != 1
    {
        return Err(format!("step=precondition observed=helmet-backpack:{spare};needed:one-worn-starter-helmet-and-one-bag").into());
    }
    let worn_helmet = unique_helmet(&client, helmet, true)?;
    let before = unrelated_inventory(&client, helmet)?;
    let moved = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: worn_helmet.handle,
            destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != Out::Moved {
        return Err(format!("step=prepare-helmet observed={moved:?};needed=Moved").into());
    }
    expect_custody(
        &mut client,
        worn_helmet,
        before,
        "prepare-helmet",
        false,
        true,
        None,
    )
    .await?;
    expect(&mut client, worn_helmet, "equip-from-backpack", true).await?;
    expect(&mut client, worn_helmet, "toggle-back", false).await?;
    let bag_handle = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == bag)
        })
        .map(|item| item.handle)
        .ok_or("step=bag observed=no-bag-handle")?;
    let before_open = client.last_server_sequence();
    let used = client.use_item(bag_handle).await?;
    if used.status != oteryn_protocol_oteryn::CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("step=open-bag observed={used:?}").into());
    }
    expect_bag_publication(&mut client, bag_handle, &[], before_open).await?;
    let helmet_handle = unique_helmet(&client, helmet, false)?.handle;
    let before = unrelated_inventory(&client, helmet)?;
    let moved = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: helmet_handle,
            destination: oteryn_dev_client::ItemMoveDestination::Container(bag_handle, None),
        })
        .await?;
    if moved.outcome != Out::Moved {
        return Err(format!("step=into-bag observed={:?};needed=Moved", moved.outcome).into());
    }
    expect_custody(
        &mut client,
        worn_helmet,
        before.clone(),
        "into-bag",
        false,
        false,
        Some((
            bag_handle,
            std::slice::from_ref(&worn_helmet),
            moved.result_server_sequence,
        )),
    )
    .await?;
    let before_equip = client.last_server_sequence();
    let carried = client.selected_capabilities().contains(&180);
    let outcome = hotkey(&mut client, helmet, "equip-from-bag").await?;
    if !carried {
        if outcome != Out::NotSupported
            || worn(&client, helmet).is_some()
            || quantity(&client, helmet)? != 0
        {
            return Err(format!(
                "step=nested-bag-refusal observed={outcome:?};needed=NotSupported-and-unchanged"
            )
            .into());
        }
        for event in client.take_events() {
            if matches!(
                event,
                oteryn_dev_client::SessionEvent::Inventory(_)
                    | oteryn_dev_client::SessionEvent::OpenContainer(_)
            ) {
                return Err("I17a: refused equip published an inventory or Bag change".into());
            }
        }
        check_bag_publication(
            client
                .open_container()
                .ok_or("Bag view missing after refusal")?,
            bag_handle,
            std::slice::from_ref(&worn_helmet),
        )?;
        harness_support::asserted_logout(&mut client, clients.url).await?;
        return Err(format!("step=equip-from-bag observed={outcome:?};unchanged=true;needed:capability-180-carried-selection").into());
    }
    if outcome != Out::Moved {
        return Err(format!("step=equip-from-bag observed={outcome:?};needed=Moved").into());
    }
    expect_custody(
        &mut client,
        worn_helmet,
        before,
        "equip-from-bag",
        true,
        false,
        Some((bag_handle, &[], before_equip)),
    )
    .await?;
    if worn(&client, helmet).as_deref() != Some("Head") || quantity(&client, helmet)? != 0 {
        return Err("step=equip-from-bag observed=wrong-helmet-custody".into());
    }
    let session = client.join_snapshot().game_session_id;
    let mut client = relog(&mut client, clients, 0xe1).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("step=fresh-admission observed=reused-session".into());
    }
    if worn(&client, helmet).as_deref() != Some("Head") {
        return Err("step=fresh-admission observed=helmet-not-worn".into());
    }
    let fresh_helmet = unique_helmet(&client, helmet, true)?;
    let durable = durable_custody(clients, "head").await?;
    let gold = reference(3031)?;
    if durable != purchased
        || quantity(&client, bag)? != 1
        || quantity(&client, gold)? != expected_gold
    {
        return Err("I17a: first fresh admission inventory differs from PostgreSQL".into());
    }
    expect(&mut client, fresh_helmet, "restore", false).await?;
    let session = client.join_snapshot().game_session_id;
    let mut client = relog(&mut client, clients, 0xe1).await?;
    if client.join_snapshot().game_session_id == session
        || worn(&client, helmet).is_some()
        || quantity(&client, helmet)? != 1
    {
        return Err("step=restore-relog needed=fresh-session-with-one-helmet-in-backpack".into());
    }
    unique_helmet(&client, helmet, false)?;
    if durable_custody(clients, "backpack").await? != durable
        || quantity(&client, bag)? != 1
        || quantity(&client, gold)? != expected_gold
    {
        return Err("I17a: final item identities, custody or gold differ after relog".into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok("equipped-from-backpack-and-nested-bag-and-durable".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_dev_client::{CharacterInventory, ItemEntry, OpenContainer};

    fn item(definition: u32, handle: u64, count: u32) -> TestResult<ItemEntry> {
        Ok(ItemEntry {
            appearance_id: u16::try_from(definition)?,
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: count.try_into()?,
            sub_type: 0,
        })
    }

    #[test]
    fn purchase_rejects_same_totals_with_replaced_item_handles() -> TestResult {
        let gold = item(3031, 1, 50)?;
        let unrelated = item(3355, 2, 1)?;
        let bag = item(2853, 3, 1)?;
        let before = CharacterInventory {
            entries: vec![gold, unrelated],
            ..Default::default()
        };
        let mut after = CharacterInventory {
            entries: vec![bag, item(3031, 1, 46)?, unrelated],
            ..Default::default()
        };
        let matches = |inventory: &CharacterInventory| {
            purchase_matches(
                &before,
                inventory,
                bag.item_definition_ref,
                gold.item_definition_ref,
                4,
            )
        };
        assert!(matches(&after));
        after.entries[2].handle = 4_u64.try_into()?;
        assert!(!matches(&after));
        after.entries[2] = unrelated;
        after.entries[1].count = 47_u32.try_into()?;
        assert!(!matches(&after));
        Ok(())
    }

    #[test]
    fn bag_publication_rejects_wrong_first_contents_and_substituted_handle() -> TestResult {
        let bag = item(2853, 1, 1)?;
        let helmet = item(3355, 2, 1)?;
        let mut first = OpenContainer {
            container_handle: Some(bag.handle),
            entries: vec![],
        };
        assert!(check_bag_publication(&first, bag.handle, &[helmet]).is_err());
        first.entries = vec![item(3355, 3, 1)?];
        assert!(check_bag_publication(&first, bag.handle, &[helmet]).is_err());
        first.entries = vec![helmet];
        check_bag_publication(&first, bag.handle, &[helmet])?;
        Ok(())
    }
}
