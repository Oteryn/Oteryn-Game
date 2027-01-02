//! Ordinary acquisition and item lifecycle checks for the E2EF3 item rows.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::npc_shop;
use oteryn_protocol_oteryn::world_map::MapOrigin;
use oteryn_protocol_oteryn::world_object::{self, MapUseTarget, UseIntent, UseTarget};
use oteryn_protocol_oteryn::{item_view as items, npc_service as npc, timed_item as timed};
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const I08: &str = "I08";
const I12: &str = "I12";
const I13: &str = "I13";
const I15: &str = "I15";
pub(super) const COVERED_ROWS: &[&str] = &[I08, I12, I13, I15];

struct Check {
    id: &'static str,
    action: &'static str,
    started: std::time::Instant,
}

impl Check {
    fn new(id: &'static str, action: &'static str) -> Self {
        Self {
            id,
            action,
            started: std::time::Instant::now(),
        }
    }

    fn finish(self, result: TestResult<()>) {
        let seconds = self.started.elapsed().as_secs_f64();
        let id = self.id;
        match result {
            Ok(()) => evidence(&format!(
                "e2e_all scenario={id}.full status=PASS seconds={seconds:.3}"
            )),
            Err(error) => {
                let cause =
                    verdict::classify(error.as_ref()).suffix(&format!("{id}/{}", self.action));
                evidence(&format!(
                    "e2e_all scenario={id}.full status=FAIL seconds={seconds:.3}{cause}"
                ));
                let observed = error.to_string().replace(['\r', '\n'], " ");
                evidence(&format!(
                    "E2EF3_GAP row={id} unexecuted={} observed={observed}",
                    self.action
                ));
            }
        }
    }
}

const SEEDED_BAGS: [(&str, u32, &str, &str); 2] = [
    (I08, 39546, "PRIMAL_BAG", "primal-bag"),
    (I13, 43895, "BAG_YOU_COVET", "bag-you-covet"),
];

pub(super) async fn run(
    observations: TestResult<DevClientSession>,
    clients: &SeamClients<'_>,
    primal: bool,
    covet: bool,
    starter_seconds: f64,
) -> TestResult<DevClientSession> {
    let mut mining = Check::new(I12, "obtain-pick-and-shiny-stone");
    let mut ring = Check::new(I15, "obtain-energy-ring");
    let mut client = match observations {
        Ok(client) => client,
        Err(error) => match connect_world(clients, 0x79).await {
            Ok(client) => client,
            Err(rejoin) => {
                let detail = format!("starter={error}; recovery-admission={rejoin}");
                for (row, _, _, _) in SEEDED_BAGS {
                    Check::new(row, "seed-use-and-reload-bag").finish(Err(detail.clone().into()));
                }
                mining.finish(Err(detail.clone().into()));
                ring.finish(Err(detail.into()));
                return Err(rejoin);
            }
        },
    };
    // I07 can end far from the temple, where neither the bag rows nor the gold route start.
    reset_to_town(&mut client, clients).await;
    for ((row, id, constant, prerequisite), used) in SEEDED_BAGS.into_iter().zip([primal, covet]) {
        if used {
            evidence(&format!(
                "e2e_all scenario={row}.full status=PASS seconds={starter_seconds:.3} evidence=use-consume-pinned-reward-fresh-admission-quantities"
            ));
            continue;
        }
        character_prep::declare_seeded(row, prerequisite, "bag conversion and persistence");
        let check = Check::new(row, "seed-use-and-reload-bag");
        let result: TestResult = async {
            character_prep::grant_item(&client, id, 1).await?;
            super::e2ei_a::relogin_starter(&mut client, clients).await?;
            if !super::reward_bag(&mut client, constant).await? {
                return Err("seeded reward bag missing from backpack".into());
            }
            let quantities = super::quantities(&client)?;
            let backpack = super::backpack_inspection(&mut client).await?;
            super::e2ei_a::relogin_starter(&mut client, clients).await?;
            if super::quantities(&client)? != quantities
                || super::backpack_inspection(&mut client).await? != backpack
            {
                return Err("reward conversion changed across fresh admission".into());
            }
            Ok(())
        }
        .await;
        let failed = result.is_err();
        check.finish(result);
        // A fixture grant's command id does not depend on the item: the next needs a new session.
        if failed {
            reset_to_town(&mut client, clients).await;
        }
    }
    let setup = load_hunt_world(clients)
        .and_then(|(metadata, world)| Ok((metadata, world, provisioning::item_index()?)));
    match setup {
        Ok((metadata, world, index)) => {
            let result = refine(&mut client, clients, &mut mining, &index).await;
            mining.finish(result);
            let result =
                paladin_energy_ring(&mut client, clients, &mut ring, world, &metadata, &index)
                    .await;
            ring.finish(result);
        }
        Err(error) => {
            mining.finish(Err(error.to_string().into()));
            ring.finish(Err(error));
        }
    }
    Ok(client)
}

/// Put the character back at the temple in a new session. The rows report their own failures.
async fn reset_to_town(client: &mut DevClientSession, clients: &SeamClients<'_>) {
    if let Err(error) = rejoin(client, clients, Some(TOWN)).await {
        evidence(&format!(
            "E2EF3_OBSERVATION reset-to-town=failed observed={error}"
        ));
    }
}

pub(super) fn load_hunt_world(
    clients: &SeamClients<'_>,
) -> TestResult<(
    oteryn_world_bundle::bundle::Visited,
    &'static QualificationWorld,
)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world_generation(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    Ok((metadata, world))
}

pub(super) async fn hunt_for_carried_gold(
    client: &mut DevClientSession,
    world: &'static QualificationWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    gold: NonZeroU32,
    minimum: u64,
) -> TestResult {
    hunt_for(client, world, spawns, 3031, |client| {
        quantities(client).is_ok_and(|stock| carried_coin_count(&stock, gold) >= minimum)
    })
    .await
}

pub(super) fn carried_coin_count(stock: &BTreeMap<u32, u64>, coin: NonZeroU32) -> u64 {
    stock.get(&coin.get()).copied().unwrap_or(0)
}

fn carried(client: &DevClientSession, reference: NonZeroU32) -> Option<items::ItemHandle> {
    client
        .inventory()?
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == reference)
        .map(|entry| entry.handle)
}

async fn rejoin(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    stage: Option<TilePos>,
) -> TestResult<()> {
    let before = client.join_snapshot().game_session_id;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    verdict::Harness::global().bounded_wait(deadline, "relog-after-combat");
    // An earlier row can lose its session: an accepted logout, then a refused login. There is
    // nothing left to log out, so the player only logs in again.
    if client.session_mut().is_usable() {
        loop {
            use oteryn_protocol_oteryn::logout::LogoutResult;
            let (result, logout, attempts, busy_timed_out) = logout_once(client).await?;
            match result {
                Some(LogoutResult::Accepted) => break,
                Some(LogoutResult::InFight { .. }) if tokio::time::Instant::now() < deadline => {
                    client.service_liveness(Duration::from_millis(250)).await?;
                    client.take_events();
                }
                _ => {
                    return Err(format!(
                        "logout={logout} attempts={attempts} busy_timed_out={busy_timed_out}"
                    )
                    .into());
                }
            }
        }
    } else {
        evidence("E2EF3_OBSERVATION rejoin=session-lost action=fresh-login");
    }
    let position = if let Some(at) = stage {
        let position = full_e2ef3_e2ei_b::position(at);
        reset_core_fixture_position(clients, position).await?;
        position
    } else {
        client.world_spatial().actor_position
    };
    *client = connect_world(clients, 0x79).await?;
    if client.world_spatial().actor_position != position {
        return Err(format!(
            "fresh admission moved character from {position:?} to {:?}",
            client.world_spatial().actor_position
        )
        .into());
    }
    if client.join_snapshot().game_session_id == before {
        return Err(format!("reused game session {before:?}").into());
    }
    Ok(())
}

pub(super) async fn buy_from_lubo(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    item: NonZeroU32,
    coin: NonZeroU32,
    quantity: u32,
    unit_price: u64,
) -> TestResult<()> {
    // Crystal's Lubo sells the pick (50 gp) and five-slot presents (6 gp).
    let from = tile(client.world_spatial().actor_position)?;
    let route = off_session_task(client, move || lubo_route(world, from))
        .await?
        .ok_or_else(|| format!("no authored route from {from:?} to {LUBO_SHOP:?}"))?;
    town_actions::walk_town_actions(client, world, &route).await?;
    let target = e2ei_c::approach_vendor(client, world, "Lubo", |at| {
        e2ei_c::near_vendor_placement(at, LUBO_SHOP)
    })
    .await?;
    for text in ["hi", "trade"] {
        let response = npc_shop::talk(
            client.session_mut(),
            &npc::NpcTalkIntent {
                npc_actor: target,
                text: text.into(),
            },
        )
        .await?;
        if response != npc::NpcIntentDisposition::Ok {
            return Err(format!("Lubo {text}: {response:?}").into());
        }
    }
    let delta = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client
            .session_mut()
            .read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1),
    )
    .await??;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("Lubo trade window: {error:?}"))?;
    let (offer_index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == npc::NpcTradeSide::Buy
                && offer.item_definition_ref == item.get()
                && u64::from(offer.unit_price) == unit_price
        })
        .ok_or_else(|| format!("Lubo live window lacks definition={item} at price={unit_price}"))?;
    let mut expected = quantities(client)?;
    *expected.entry(item.get()).or_default() += u64::from(quantity) * u64::from(offer.count);
    let cost = u64::from(quantity) * unit_price;
    let before = carried_coin_count(&expected, coin);
    let after = before
        .checked_sub(cost)
        .ok_or_else(|| format!("Lubo requires {cost} carried gold; observed {before}"))?;
    if after == 0 {
        expected.remove(&coin.get());
    } else {
        expected.insert(coin.get(), after);
    }
    let intent = npc::NpcTradeIntent {
        npc_actor: target,
        catalogue_revision: window.open.ok_or("Lubo trade window closed")?.1,
        offer_index: u32::try_from(offer_index)?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    };
    // Lubo's picks and presents are non-stackable. Each needs its own trade.
    for unit in 1..=quantity {
        // A refused trade commits nothing, and a busy durable holder is refused the same way, so
        // the player clicks again. The exact inventory check below still catches a double sale.
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        let response = loop {
            let response = npc_shop::buy(client.session_mut(), &intent).await?;
            if response != npc::NpcIntentDisposition::Rejected
                || tokio::time::Instant::now() >= until
            {
                break response;
            }
            client.service_liveness(Duration::from_millis(250)).await?;
        };
        if response != npc::NpcIntentDisposition::Ok {
            return Err(format!(
                "Lubo buy definition={item} unit={unit}/{quantity}: reply={response:?} starting_gold={before} price={unit_price}"
            ).into());
        }
    }
    wait(client, Duration::from_secs(5), |client| {
        (quantities(client).ok()? == expected).then_some(())
    })
    .await?;
    Ok(())
}

const LUBO_SHOP: TilePos = TilePos {
    x: 32489,
    y: 32119,
    floor: -7,
};

fn lubo_route(world: &BundleWorld, from: TilePos) -> Option<Vec<TownAction>> {
    town_actions::town_action_route_avoiding(
        world,
        from,
        |at| e2ei_c::near_vendor_placement(at, LUBO_SHOP),
        true,
        |at| route_available(at) && at != WOLF_BLOCKED_LANDING,
    )
}

#[test]
fn qualification_e2ef3_lubo_route_reaches_the_served_shop() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_lubo_route().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Lubo route check panicked")??;
    Ok(())
}

#[cfg(test)]
fn check_lubo_route() -> TestResult {
    let (world, metadata, _) = super::super::compiled_town_bundle()?;
    let from = TilePos {
        y: TOWN.y - 1,
        ..TOWN
    };
    let path =
        lubo_route(&world, from).ok_or("Lubo is unreachable from the saved town position")?;
    let landing = path
        .into_iter()
        .try_fold(from, |at, action| match action {
            TownAction::Step(direction) => destination(&world, at, direction),
            TownAction::OpenDoor { key, .. } => {
                crate::map::view::placement_of(key).map(|(at, _)| at)
            }
            TownAction::ChangeFloor { landing, .. } => Some(landing),
        })
        .ok_or("Lubo route crosses a missing landing")?;
    let lubo = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.lubo")
        .ok_or("town bundle has no Lubo placement")?;
    assert!(lubo.placements.iter().any(|placed| {
        e2ei_c::near_vendor_placement(
            landing,
            TilePos {
                x: placed.x,
                y: placed.y,
                floor: placed.floor,
            },
        )
    }));
    Ok(())
}

async fn wait<T>(
    client: &mut DevClientSession,
    limit: Duration,
    mut observe: impl FnMut(&DevClientSession) -> Option<T>,
) -> TestResult<T> {
    let deadline = tokio::time::Instant::now() + limit;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        if let Some(value) = observe(client) {
            return Ok(value);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "deadline; inventory={:?} vitals={:?}",
                client.inventory(),
                client.actor_vitals()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

pub(super) const WOLF_BLOCKED_LANDING: TilePos = TilePos {
    x: 32428,
    y: 32158,
    floor: -7,
};

async fn hunt_for(
    client: &mut DevClientSession,
    world: &'static QualificationWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    item: u32,
    ready: impl Fn(&DevClientSession) -> bool,
) -> TestResult<()> {
    if ready(client) {
        return Ok(());
    }
    let key = format!("oteryn:item.tibia.i{item}");
    let sources: BTreeSet<_> = spawns
        .creatures
        .iter()
        .filter(|creature| {
            world.rewards.row(&creature.key).is_ok_and(|reward| {
                reward.loot_table.entries.iter().any(|entry| {
                    entry.item.production_key == key && entry.probability_ppm != Some(0)
                })
            })
        })
        .map(|creature| creature.key.as_str())
        .collect();
    if sources.is_empty() {
        return Err(format!(
            "{key}: no compiled creature has this item in its admitted loot table"
        )
        .into());
    }
    let reference = provisioning::item_reference(&provisioning::item_index()?, item)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "item-loot-budget");
    let hunt = e2ei_c::Hunt {
        world: &world.bundle,
        spawns,
    };
    let mut attempts = 0;
    while tokio::time::Instant::now() < deadline {
        let corpse = hunt
            .hunt_sources(client, deadline, &sources)
            .await
            .map_err(|error| {
                format!("{key}: acquisition after {attempts} kills from {sources:?}: {error}")
            })?;
        attempts += 1;
        for entry in corpse
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == reference)
        {
            let mut expected = quantities(client)?;
            *expected.entry(reference.get()).or_default() += u64::from(entry.count.get());
            let reply = client
                .move_item(&items::ItemMoveIntent {
                    source: entry.handle,
                    destination: items::ItemMoveDestination::MainBackpack,
                })
                .await?;
            if reply.outcome != items::ItemMoveOutcome::Moved {
                return Err(format!("{key}: corpse loot refused: {reply:?}").into());
            }
            wait(client, Duration::from_secs(5), |client| {
                (quantities(client).ok()? == expected).then_some(())
            })
            .await?;
            if ready(client) {
                return Ok(());
            }
        }
    }
    Err(format!("{key}: acquisition budget exhausted after {attempts} kills from {sources:?}; inventory={:?}", client.inventory()).into())
}

async fn refine(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    check: &mut Check,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<()> {
    let pick = provisioning::item_reference(index, 3456)?;
    let stone = provisioning::item_reference(index, 10310)?;
    let mut missing = Vec::new();
    if carried(client, pick).is_none() {
        character_prep::declare_seeded(I12, "pick", "tool for shiny stone refinement");
        missing.push((3456, 1));
    }
    if carried(client, stone).is_none() {
        character_prep::declare_seeded(
            I12,
            "shiny-stone",
            "the creatures that drop it have no walking route from Thais",
        );
        missing.push((10310, 1));
    }
    if !missing.is_empty() {
        character_prep::grant_items(client, &missing).await?;
        super::e2ei_a::relogin_starter(client, clients).await?;
    }
    let source = carried(client, pick).ok_or("pick 3456 absent after acquisition")?;
    let target = carried(client, stone).ok_or("Shiny Stone 10310 absent after acquisition")?;
    let mut expected = quantities(client)?;
    let quantity = expected
        .get_mut(&stone.get())
        .ok_or("stone quantity absent")?;
    *quantity -= 1;
    if *quantity == 0 {
        expected.remove(&stone.get());
    }
    let allowed = [3043, 3031, 3035, 3028]
        .map(|id| provisioning::item_reference(index, id))
        .into_iter()
        .collect::<TestResult<Vec<_>>>()?;
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(target)),
        use_with_position: None,
    })
    .map_err(|error| format!("pick USE intent: {error:?}"))?;
    check.action = "use-with";
    let (response, disposition) = use_unless_busy(client, &payload).await?;
    if response.status != CommandStatus::Accepted
        || disposition != world_object::UseDisposition::Committed
    {
        return Err(format!(
            "pick 3456 USE with stone 10310: {:?}/{disposition:?}",
            response.status
        )
        .into());
    }
    check.action = "stone-consumed";
    let saved = wait(client, Duration::from_secs(5), |client| {
        let observed = quantities(client).ok()?;
        (observed.get(&stone.get()) == expected.get(&stone.get())).then_some(observed)
    })
    .await?;
    check.action = "retained-draw";
    if !allowed.into_iter().any(|reference| {
        let mut candidate = expected.clone();
        *candidate.entry(reference.get()).or_default() += 1;
        candidate == saved
    }) {
        return Err(
            format!("pick refinement before reward={expected:?} observed={saved:?}").into(),
        );
    }
    let replay = client
        .session_mut()
        .replay_acknowledged_world_use(response.command_id, &payload)
        .await?;
    if replay.status != CommandStatus::DuplicateReplay
        || replay.payload != response.payload
        || quantities(client)? != saved
    {
        return Err(format!("refinement replay changed the result or custody: {replay:?}").into());
    }
    check.action = "relogin-refinement";
    rejoin(client, clients, None).await?;
    let observed = quantities(client)?;
    if observed != saved {
        return Err(format!("refinement before={saved:?} after={observed:?}").into());
    }
    Ok(())
}

fn equipped(client: &DevClientSession, active: NonZeroU32) -> Option<items::ItemHandle> {
    client
        .inventory()?
        .equipment
        .iter()
        .find(|entry| {
            entry.slot == items::EquipmentSlot::Ring && entry.item.item_definition_ref == active
        })
        .map(|entry| entry.item.handle)
}

async fn move_ring(
    client: &mut DevClientSession,
    source: items::ItemHandle,
    destination: items::ItemMoveDestination,
) -> TestResult<u64> {
    let result = client
        .move_item(&items::ItemMoveIntent {
            source,
            destination,
        })
        .await?;
    if result.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("ring MOVE: {result:?}").into());
    }
    Ok(result.command_id)
}

async fn inspect_timer(
    client: &mut DevClientSession,
    target: items::ItemHandle,
    revision: u64,
) -> TestResult<timed::TimedItemResult> {
    let payload = timed::encode_timed_item_intent(timed::TimedItemIntent {
        action: timed::TimedAction::Inspect,
        target,
        expected_revision: revision,
        npc: None,
    })
    .map_err(|error| format!("ring timer intent: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    // A busy server refuses the read: look at the ring again.
    let (response, result) = loop {
        let response = client
            .session_mut()
            .settled_reply(
                timed::CAPABILITY_TIMED_ITEM_V1,
                timed::COMMAND_TYPE_TIMED_ITEM_INTENT,
                &payload,
            )
            .await?;
        let result = timed::decode_timed_item_result(&response.payload)
            .map_err(|error| format!("ring timer result: {error:?}"))?;
        if result.disposition != timed::TimedDisposition::Rejected
            || tokio::time::Instant::now() >= deadline
        {
            break (response, result);
        }
        evidence(&format!(
            "E2EF3_TIMER refused look repeated revision={revision}"
        ));
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    if response.status != CommandStatus::Accepted
        || result.disposition != timed::TimedDisposition::Ok
    {
        return Err(format!(
            "ring timer revision {revision}: {:?}/{result:?}",
            response.status
        )
        .into());
    }
    Ok(result)
}

const DEMONA_RING_CHEST: TilePos = TilePos {
    x: 32515,
    y: 31596,
    floor: -14,
};
const DEMONA_RING_APPROACH: TilePos = TilePos {
    x: 32514,
    ..DEMONA_RING_CHEST
};
const ENERGY_FIELD_APPROACH: TilePos = TilePos {
    x: 32474,
    y: 32248,
    floor: -8,
};

async fn claim_demona_ring(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    ring: NonZeroU32,
) -> TestResult<()> {
    let mut expected = quantities(client)?;
    *expected.entry(ring.get()).or_default() += 1;
    character_prep::declare_seeded(
        I15,
        "released-position-at-ring-site",
        "the authored ring site has no walking route from Thais",
    );
    rejoin(client, clients, Some(DEMONA_RING_APPROACH)).await?;
    let claim: TestResult = async {
        let chest = full_e2ef3_e2ei_b::visible_item(client, DEMONA_RING_CHEST, 2472).await?;
        let MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        } = chest.origin
        else {
            return Err(format!("Demona ring chest has no base placement: {chest:?}").into());
        };
        let id = crate::map::view::placement_key(DEMONA_RING_CHEST, ordinal)
            .ok_or("Demona ring chest has no placement key")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&id.to_be_bytes());
        let payload = world_object::encode_use_intent(&world_object::WorldObjectTarget {
            placement,
            expected_revision: object_revision,
        })
        .map_err(|error| format!("Demona ring chest USE encoding: {error:?}"))?;
        let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
        // A granted chest reply also carries the reward occurrence.
        if reply.status != CommandStatus::Accepted
            || !matches!(
                world_object::decode_use_reward_result(&reply.payload),
                Ok((world_object::UseDisposition::Committed, None, _))
            )
        {
            return Err(format!("Demona ring chest USE refused: {reply:?}").into());
        }
        wait(client, Duration::from_secs(5), |client| {
            (quantities(client).ok()? == expected).then_some(())
        })
        .await?;
        Ok(())
    }
    .await;
    let returned = rejoin(client, clients, Some(TOWN)).await;
    claim.and(returned)?;
    if quantities(client)? != expected {
        return Err("Demona ring reward inventory changed after fresh admission".into());
    }
    Ok(())
}

/// The energy ring (3051/3088) is worn only by knights, monks and paladins, which the core
/// character is not: the dedicated Paladin of the I17 rows plays I15 in the core slot.
async fn paladin_energy_ring(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    check: &mut Check,
    world: &'static QualificationWorld,
    metadata: &oteryn_world_bundle::bundle::Visited,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<()> {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_I17_ACCOUNT")]).await?;
    let paladin = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    // The core session would miss liveness while the ring runs out.
    if client.session_mut().is_usable() {
        full_row_p05::logout_after_combat(client).await?;
    }
    let result: TestResult<()> = async {
        let mut wearer = connect_world(&paladin, 0x7b).await?;
        let result = energy_ring(&mut wearer, &paladin, check, world, metadata, index).await;
        let left = harness_support::asserted_logout(&mut wearer, clients.url).await;
        result.and(left.map(|_| ()))
    }
    .await;
    *client = connect_world(clients, 0x79).await?;
    result
}

async fn energy_ring(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    check: &mut Check,
    world: &'static QualificationWorld,
    metadata: &oteryn_world_bundle::bundle::Visited,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult<()> {
    let base = provisioning::item_reference(index, 3051)?;
    let active = provisioning::item_reference(index, 3088)?;
    if carried(client, base).is_none() && equipped(client, active).is_none() {
        if world
            .bundle
            .base()
            .tile(
                DEMONA_RING_CHEST.x,
                DEMONA_RING_CHEST.y,
                DEMONA_RING_CHEST.floor,
            )
            .is_some()
        {
            claim_demona_ring(client, clients, &world.bundle, base).await?;
        } else {
            hunt_for(client, world, &metadata.spawns, 3051, |client| {
                carried(client, base).is_some()
            })
            .await?;
        }
    }
    let here = tile(client.world_spatial().actor_position)?;
    let restore = if energy_field_route(&world.bundle, here).is_none()
        && energy_field_route(&world.bundle, ENERGY_FIELD_APPROACH).is_some()
    {
        // This authored field's room has no walking connection to Thais in the crop.
        character_prep::declare_seeded(
            I15,
            "released-position-at-ring-site",
            "the authored ring site has no walking route from Thais",
        );
        rejoin(client, clients, Some(ENERGY_FIELD_APPROACH)).await?;
        Some(here)
    } else {
        None
    };
    let lifecycle = ring_lifecycle(client, clients, check, &world.bundle, base, active).await;
    if let Some(at) = restore {
        let returned = rejoin(client, clients, Some(at)).await;
        return lifecycle.and(returned);
    }
    lifecycle
}

async fn ring_lifecycle(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    check: &mut Check,
    world: &BundleWorld,
    base: NonZeroU32,
    active: NonZeroU32,
) -> TestResult<()> {
    check.action = "equip";
    if let Some(source) = carried(client, base) {
        move_ring(
            client,
            source,
            items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        )
        .await?;
    }
    let handle = wait(client, Duration::from_secs(5), |client| {
        equipped(client, active)
    })
    .await?;
    let timer = inspect_timer(client, handle, 0).await?;
    if !timer
        .remaining_ms
        .is_some_and(|ms| (1..=600_000).contains(&ms))
    {
        return Err(format!("equipped timer: {timer:?}").into());
    }

    check.action = "damage-mana-at-two-to-one";
    observe_shield(client, check, world).await?;
    check.action = "unequip-pause";
    move_ring(client, handle, items::ItemMoveDestination::MainBackpack).await?;
    let paused_handle = wait(client, Duration::from_secs(5), |client| {
        equipped(client, active)
            .is_none()
            .then(|| carried(client, base))
            .flatten()
    })
    .await?;
    let paused = inspect_timer(client, paused_handle, 0).await?;
    client.service_liveness(Duration::from_secs(2)).await?;
    let still_paused = inspect_timer(client, paused_handle, paused.revision).await?;
    if paused.remaining_ms.is_none_or(|ms| ms == 0)
        || paused.remaining_ms >= timer.remaining_ms
        || still_paused != paused
    {
        return Err(format!("unequipped timer first={paused:?} later={still_paused:?}").into());
    }

    check.action = "relogin-timer";
    rejoin(client, clients, None).await?;
    let paused_handle =
        carried(client, base).ok_or("paused Energy Ring 3051 missing after login")?;
    let restored = inspect_timer(client, paused_handle, paused.revision).await?;
    if restored != paused {
        return Err(format!("paused timer before={paused:?} restored={restored:?}").into());
    }

    check.action = "expiry";
    let previous = quantities(client)?.get(&base.get()).copied().unwrap_or(0);
    let remaining = restored
        .remaining_ms
        .ok_or("restored timer missing remaining budget")?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let earliest_activation = server_time_ms(&mut database).await?;
    let activation_session = client.join_snapshot().game_session_id;
    let activation_command = move_ring(
        client,
        paused_handle,
        items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
    )
    .await?;
    wait(client, Duration::from_secs(5), |client| {
        equipped(client, active)
    })
    .await?;
    let deadline =
        tokio::time::Instant::now() + Duration::from_millis(remaining) + RING_EXPIRY_GRACE;
    let latest_activation = server_time_ms(&mut database).await?;
    let retired = |client: &DevClientSession| {
        let count = quantities(client)
            .ok()?
            .get(&base.get())
            .copied()
            .unwrap_or(0);
        let ring_slot_empty = client
            .inventory()?
            .equipment
            .iter()
            .all(|entry| entry.slot != items::EquipmentSlot::Ring);
        (ring_slot_empty && count + 1 == previous).then_some(())
    };
    let expired = wait(
        client,
        deadline.saturating_duration_since(tokio::time::Instant::now()),
        retired,
    )
    .await;
    if let Err(error) = expired {
        let worn = equipped(client, active);
        let timer = match worn {
            Some(handle) => format!("{:?}", inspect_timer(client, handle, 0).await),
            None => "not worn".into(),
        };
        return Err(
            format!("restored budget={remaining}ms; timer after it={timer}; {error}").into(),
        );
    }
    let retirement_sequence = client.last_server_sequence();
    let retired_at: Option<i64> = sqlx::query_scalar(
        "SELECT w.committed_at FROM game_character_equipment_receipts r
         JOIN game_item_timed_state_writes w USING (item_instance_id)
         JOIN game_item_instances i USING (item_instance_id)
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric
         AND r.to_slot IS NOT NULL AND w.holder_character_id=r.character_id AND w.cause=2
         AND w.definition_before_production_key='oteryn:item.tibia.i3051'
         AND i.lifecycle=2 AND i.last_transaction_id=w.transaction_id",
    )
    .bind(activation_session.as_bytes().as_slice())
    .bind(activation_command.to_string())
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    check.action = "relogin-timer";
    rejoin(client, clients, None).await?;
    if retired(client).is_none() {
        return Err(format!(
            "expired ring reappeared on fresh admission; inventory={:?}",
            client.inventory()
        )
        .into());
    }
    verify_ring_expiry_timing(
        &mut check.action,
        remaining,
        retirement_sequence,
        retired_at.map(|at| (earliest_activation, latest_activation, at)),
    )
}

const RING_EXPIRY_GRACE: Duration = Duration::from_secs(5);

async fn server_time_ms(database: &mut sqlx::PgConnection) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(database)
            .await?,
    )
}

fn verify_ring_expiry_timing(
    action: &mut &'static str,
    remaining_ms: u64,
    retirement_sequence: u64,
    timing: Option<(i64, i64, i64)>,
) -> TestResult {
    *action = "verify-server-ring-expiry-timing";
    let Some((earliest_activation, latest_activation, retired_at)) = timing else {
        return Err(format!("SERVER-GAP missing server timestamps for Energy Ring resumed activation and retirement; restored budget={remaining_ms}ms; retirement-observed-by-sequence={retirement_sequence}; owner clock at timed_item_clock.rs:375; timer reply at timed_item.rs:42").into());
    };
    let remaining = i64::try_from(remaining_ms)?;
    let grace = i64::try_from(RING_EXPIRY_GRACE.as_millis())?;
    if earliest_activation > latest_activation
        || earliest_activation
            .checked_add(remaining)
            .is_none_or(|earliest| retired_at < earliest)
        || latest_activation
            .checked_add(remaining)
            .and_then(|latest| latest.checked_add(grace))
            .is_none_or(|latest| retired_at > latest)
    {
        return Err(format!("Energy Ring retirement {retired_at} outside resumed activation window [{earliest_activation}, {latest_activation}] with {remaining_ms}ms remaining; retirement-observed-by-sequence={retirement_sequence}").into());
    }
    Ok(())
}

fn energy_field_route(world: &BundleWorld, from: TilePos) -> Option<Vec<StepDirection>> {
    let field = |at: TilePos| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|cell| {
            !cell.protection_zone()
                && (0..cell.depths().iter().filter(|depth| **depth == 0).count())
                    .filter_map(|ordinal| u8::try_from(ordinal).ok())
                    .any(|ordinal| cell.appearance(ordinal) == Some(2126))
        })
    };
    route_avoiding(world, from, field, |at| at != WOLF_BLOCKED_LANDING)
}

/// The most health and mana the server's own clock returns to this Paladin in `elapsed`: every
/// second it can have credited (one more for each cut-off second at the ends), with both clocks
/// and carries one tick before a credit. An unfed character regains no more than a fed one.
fn paladin_regeneration(
    elapsed: Duration,
    max: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> (u32, u32) {
    use oteryn_gameplay_progression::regeneration as regen;
    let paladin = crate::spell::Vocation::Paladin;
    let mut state = regen::RegenerationState {
        health: 1,
        mana: 0,
        regen_health_ms: regen::FED_HEALTH_PERIOD_MS - regen::FOOD_TICK_MS,
        regen_mana_ms: regen::FED_MANA_PERIOD_MS - regen::FOOD_TICK_MS,
        regen_health_carry: 9_999,
        regen_mana_carry: 9_999,
    };
    for _ in 0..elapsed.as_secs().saturating_add(2) {
        regen::credit_fed_second(
            &mut state,
            paladin,
            regen::rate(paladin),
            max.max_health,
            max.max_mana,
        );
    }
    (state.health - 1, state.mana)
}

/// The share of one 100-point hit that a shield with `mana` takes, two mana a point.
fn field_absorbed(mana: u32) -> u32 {
    100.min(mana / 2)
}

/// Whether `after` is the exact result of one shielded 100-point hit on `before`, given what the
/// clock can have returned. Mana regained before the hit also feeds the shield, so every split
/// of that gain around the hit is one candidate; each has its own exact pair.
fn shielded_hit(
    before: (u32, u32),
    after: (u32, u32),
    (health_gain, mana_gain): (u32, u32),
) -> (bool, bool) {
    let mut mana_seen = false;
    for early in 0..=mana_gain {
        let mana = before.1 + early;
        let absorbed = field_absorbed(mana);
        let floor = mana - 2 * absorbed;
        if !(floor..=floor + (mana_gain - early)).contains(&after.1) {
            continue;
        }
        mana_seen = true;
        let floor = before.0.saturating_sub(100 - absorbed);
        if (floor..=floor + health_gain).contains(&after.0) {
            return (true, true);
        }
    }
    (mana_seen, false)
}

#[test]
fn an_energy_field_hit_allows_only_regeneration() {
    // 100 mana absorb 50 points; 50 spill into the health.
    assert_eq!(shielded_hit((180, 100), (130, 0), (0, 0)), (true, true));
    assert_eq!(shielded_hit((180, 100), (131, 0), (0, 0)), (true, false));
    assert_eq!(shielded_hit((180, 100), (130, 1), (0, 0)), (false, false));
    // Two mana returned before the hit absorb one point more, returned after it they stay.
    assert_eq!(shielded_hit((180, 100), (131, 0), (0, 2)), (true, true));
    assert_eq!(shielded_hit((180, 100), (130, 2), (0, 2)), (true, true));
    assert_eq!(shielded_hit((180, 100), (131, 2), (0, 2)), (true, false));
    // No shield: the whole hit from the health, none from the mana.
    assert_eq!(shielded_hit((180, 100), (80, 100), (2, 4)), (false, false));
    assert!(!shielded_hit((180, 2), (80, 2), (2, 4)).1);
}

async fn observe_shield(
    client: &mut DevClientSession,
    check: &mut Check,
    world: &BundleWorld,
) -> TestResult<()> {
    // Native 2126 applies one 100-point energy hit per entry, with no residual tick.
    let here = tile(client.world_spatial().actor_position)?;
    let mut path = energy_field_route(world, here).ok_or_else(|| {
        format!("native Energy Field 2126 has no walk route from {here:?} avoiding {WOLF_BLOCKED_LANDING:?}")
    })?;
    let last = path.pop().ok_or("already standing on Energy Field 2126")?;
    let retreat = match last {
        StepDirection::North => StepDirection::South,
        StepDirection::South => StepDirection::North,
        StepDirection::East => StepDirection::West,
        StepDirection::West => StepDirection::East,
        _ => return Err("energy field route ended in a diagonal step".into()),
    };
    walk(client, world, &path).await?;
    for _ in 0..10 {
        let before = *client
            .actor_vitals()
            .ok_or("energy field approach did not project actor vitals")?;
        let started = std::time::Instant::now();
        let absorbed = field_absorbed(before.mana);
        let health = before.health.saturating_sub(100 - absorbed);
        if absorbed == 0 || health == 0 {
            return Err(format!(
                "Energy Field 2126 cannot safely observe shield: vitals={before:?}"
            )
            .into());
        }
        walk(client, world, &[last]).await?;
        let after = wait(client, Duration::from_secs(5), |client| {
            client
                .actor_vitals()
                .copied()
                .filter(|after| after.health < before.health || after.mana < before.mana)
        })
        .await?;
        let elapsed = started.elapsed();
        let gain = paladin_regeneration(elapsed, before);
        let (mana_exact, health_exact) = shielded_hit(
            (before.health, before.mana),
            (after.health, after.mana),
            gain,
        );
        let observed = || {
            format!(
                "Energy Field 2126 damage=100 absorbed={absorbed} regeneration<={gain:?} elapsed={elapsed:?} before={before:?} after={after:?}"
            )
        };
        if !mana_exact {
            return Err(format!("mana is not the shield's share: {}", observed()).into());
        }
        check.action = "health-spill";
        if !health_exact {
            return Err(format!("health is not the spill: {}", observed()).into());
        }
        walk(client, world, &[retreat]).await?;
        if health < before.health {
            return Ok(());
        }
    }
    Err(format!(
        "Energy Field 2126 did not spill into health; last vitals={:?}",
        client.actor_vitals()
    )
    .into())
}

#[test]
fn ring_expiry_requires_server_timestamps() {
    let mut action = "relogin-timer";
    let result = verify_ring_expiry_timing(&mut action, 600, 42, None);
    assert_eq!(action, "verify-server-ring-expiry-timing");
    assert!(result.is_err_and(|error| {
        let error = error.to_string();
        error.contains("missing server timestamps")
            && error.contains("restored budget=600ms")
            && error.contains("retirement-observed-by-sequence=42")
    }));
}

#[test]
fn ring_expiry_requires_the_restored_budget_within_the_activation_window() -> TestResult {
    let mut action = "relogin-timer";
    verify_ring_expiry_timing(&mut action, 600, 42, Some((800, 825, 1425)))?;
    for timing in [(800, 825, 1399), (800, 825, 6426), (825, 800, 1425)] {
        assert!(verify_ring_expiry_timing(&mut action, 600, 42, Some(timing)).is_err());
    }
    Ok(())
}

#[test]
fn lubo_funding_counts_only_carried_gold_coins() -> TestResult {
    let gold = NonZeroU32::new(3031).ok_or("gold definition")?;
    assert_eq!(carried_coin_count(&BTreeMap::new(), gold), 0);
    assert_eq!(carried_coin_count(&BTreeMap::from([(3035, 38)]), gold), 0);
    assert_eq!(carried_coin_count(&BTreeMap::from([(3031, 38)]), gold), 38);
    Ok(())
}
