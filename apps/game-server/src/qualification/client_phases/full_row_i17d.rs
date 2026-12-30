//! I17d: hotkey equip, jewelry delay and the feared gate.
//! Buys a scarf (3572) from Rudolph, equips it (Moved, Necklace) and immediately repeats
//! the hotkey. The server must refuse `Rejected` during the jewelry delay and keep it worn; once the delay has
//! passed the toggle must succeed.
//! Then the feared gate: a strong Knight (declared fixture) fights the Soulpit until the last wave
//! stands. A boss that drew the Oppressor ability roots and frightens the player; while feared the
//! hotkey must refuse the scarf, and after the fear it must equip it.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use std::collections::{BTreeMap, BTreeSet};

const SELLER: &str = "oteryn:npc.rudolph";

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    let started = std::time::Instant::now();
    let result = async {
        let delay = character_prep::from_npc_fixture(
            clients,
            fixture,
            SELLER,
            Duration::from_secs(300),
            async |client| journey(clients, client).await,
        )
        .await?;
        let feared = verdict::indexed_timeout(Duration::from_secs(1_500), feared_gate(clients))
            .await
            .map_err(|_| "step=feared-gate observed=timeout")??;
        TestResult::Ok(format!("{delay};{feared}"))
    }
    .await;
    let (status, detail) = match result {
        Ok(detail) => ("PASS", token(&detail)),
        Err(error) => ("FAIL", token(&error.to_string())),
    };
    evidence(&format!(
        "e2e_all scenario=I17d.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut values = BTreeMap::new();
    for item in &client
        .inventory()
        .ok_or("inventory snapshot absent")?
        .entries
    {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(values)
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(*quantities(client)?.get(&reference.get()).unwrap_or(&0))
}

async fn wait_quantity(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    expected: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event
                && quantity(client, reference)? == expected
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "inventory delta timeout definition={reference} expected={expected} observed={}",
                quantity(client, reference)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn acquire(
    client: &mut DevClientSession,
    world: &BundleWorld,
    id: u32,
    amount: u32,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as wire;
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, id)?;
    let trades: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
    let key = format!("oteryn:item.tibia.i{id}");
    let sellers: BTreeSet<_> = trades["records"]
        .as_array()
        .ok_or("trade records absent")?
        .iter()
        .filter_map(|record| {
            let declaration = &record["declaration"];
            declaration["offers"]
                .as_array()?
                .iter()
                .any(|offer| offer["direction"] == "SellToPlayer" && offer["item"]["key"] == key)
                .then(|| declaration["identity"]["key"].as_str())
                .flatten()?
                .strip_prefix("oteryn:service.trade.")
                .map(|name| format!("oteryn:npc.{name}"))
        })
        .collect();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let here = tile(client.world_spatial().actor_position)?;
    let (npc, path) = metadata
        .npcs
        .npcs
        .iter()
        .filter(|npc| sellers.contains(&npc.key))
        .filter_map(|npc| {
            route(world, here, |at| {
                npc.placements
                    .iter()
                    .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
            })
            .map(|path| (npc, path))
        })
        .min_by_key(|(_, path)| path.len())
        .ok_or_else(|| format!("no walk route to seller for item {id}; sellers={sellers:?}"))?;
    walk(client, world, &path).await?;
    let actor = npc_lookup::live_npc(client, world, npc).await?;
    for text in ["hi", "trade"] {
        let reply = runtime::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("NPC {text} reply={reply:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("trade window decode: {error:?}"))?;
    let (offer_index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
        })
        .ok_or("live seller omitted requested offer")?;
    let before = quantity(client, reference)?;
    client.take_events();
    let reply = runtime::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: window.open.ok_or("trade window closed")?.1,
            offer_index: u32::try_from(offer_index)?,
            side: offer.side,
            quantity: amount,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if reply != wire::NpcIntentDisposition::Ok {
        return Err(format!(
            "buy item={id} reply={reply:?} price={} quantity={amount}",
            offer.unit_price
        )
        .into());
    }
    let expected = before + u64::from(offer.count) * u64::from(amount);
    wait_quantity(client, reference, expected).await
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("logout refused".into());
    }
    Ok(())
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

async fn settle(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    want_worn: bool,
) -> TestResult<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        client.take_events();
        if worn(client, definition).is_some() == want_worn {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=settle observed=worn:{:?};wanted={want_worn}",
                worn(client, definition)
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn hotkey(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<oteryn_dev_client::ItemMoveOutcome> {
    client.take_events();
    Ok(
        oteryn_dev_client::client_runtime::hotkey_equip::equip_definition(
            client.session_mut(),
            definition,
        )
        .await?,
    )
}

async fn expect(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    step: &str,
    want: oteryn_dev_client::ItemMoveOutcome,
) -> TestResult<()> {
    let outcome = hotkey(client, definition).await?;
    if outcome != want {
        return Err(format!("step={step} observed={outcome:?};needed={want:?}").into());
    }
    Ok(())
}

async fn buy(
    client: &mut DevClientSession,
    world: &BundleWorld,
    id: u32,
    amount: u32,
) -> TestResult<()> {
    acquire(client, world, id, amount)
        .await
        .map(|_| ())
        .map_err(|error| {
            format!("step=buy-{id} observed={error};needed:player-gold-and-reachable-seller").into()
        })
}

async fn wait_for(client: &mut DevClientSession, window: Duration) -> TestResult<()> {
    let deadline = tokio::time::Instant::now() + window;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, mut client: DevClientSession) -> TestResult<String> {
    let world = open_world(clients).await?;
    use oteryn_dev_client::ItemMoveOutcome as Out;
    let amulet = reference(3572)?;
    buy(&mut client, world, 3572, 1).await?;
    expect(&mut client, amulet, "equip-amulet", Out::Moved).await?;
    // The repeat follows the first answer at once: the server's delay runs from its commit.
    // A slow answer can outlast the delay; then the amulet came off and the player tries again.
    let mut refused = hotkey(&mut client, amulet).await?;
    for _ in 0..5 {
        if refused != Out::Moved {
            break;
        }
        settle(&mut client, amulet, false).await?;
        wait_for(&mut client, Duration::from_secs(3)).await?;
        expect(&mut client, amulet, "equip-amulet-again", Out::Moved).await?;
        refused = hotkey(&mut client, amulet).await?;
    }
    if refused != Out::Rejected {
        return Err(format!(
            "step=immediate-repeat observed={refused:?};needed=Rejected-and-still-worn"
        )
        .into());
    }
    settle(&mut client, amulet, true).await?;
    let slot = worn(&client, amulet).ok_or("step=equip observed=not-worn")?;
    if slot != "Necklace" {
        return Err(format!("step=equip observed=slot:{slot};needed=Necklace").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        wait_for(&mut client, Duration::from_millis(500)).await?;
        match hotkey(&mut client, amulet).await? {
            Out::Moved => break,
            Out::Rejected if tokio::time::Instant::now() < deadline => {}
            other => return Err(format!("step=after-delay observed={other:?};needed=Moved").into()),
        }
    }
    settle(&mut client, amulet, false).await?;
    logout(&mut client).await?;
    Ok("jewelry-delay-refusal-and-recovery-proven".into())
}

const SCARF: u32 = 3572;
/// One boss in three draws the Oppressor ability; ten fights miss it once in sixty runs.
const FIGHTS: u32 = 10;
const FEARED: u8 = 12;

/// The condition the server reports, asked through the player's own condition query.
async fn feared(client: &mut DevClientSession) -> TestResult<bool> {
    use oteryn_protocol_oteryn::condition_status as status;
    let reply = client
        .session_mut()
        .settled_reply(
            status::CAPABILITY_CONDITION_STATUS_V1,
            status::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    status::ConditionStatus::decode(&reply.payload)
        .filter(|_| reply.status == CommandStatus::Accepted)
        .map(|status| status.conditions.iter().any(|entry| entry.icon == FEARED))
        .ok_or_else(|| format!("step=condition-status observed={:?}", reply.status).into())
}

async fn feared_gate(clients: &SeamClients<'_>) -> TestResult<String> {
    use full_row_w07::{
        FIGHTER, RAT_CORE, arena, enter, entry_tile, fight, fight_until, fighter_slots,
        prepare_fighter, walk_to,
    };
    use oteryn_gameplay_domain::domain::soulpit::{MONSTERS_PER_WAVE, WAVE_COUNT};
    let (accounts, characters) = fighter_slots(clients).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prepare_fighter(clients, "I17d.full").await?;
    let arena = arena(clients)?;
    let mut seed = connect_character(clients, 0xe5, FIGHTER).await?;
    character_prep::grant_items(&seed, &[(SCARF, 1), (RAT_CORE, FIGHTS)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    character_prep::place_released_character(
        clients,
        FIGHTER,
        "I17d.full",
        entry_tile(),
        "soulpit-entry",
    )
    .await?;
    let mut client = connect_character(clients, 0xe5, FIGHTER).await?;
    let scarf = reference(SCARF)?;
    if worn(&client, scarf).is_some() {
        return Err("step=feared-start observed=scarf-already-worn".into());
    }
    let last_wave = MONSTERS_PER_WAVE * (usize::from(WAVE_COUNT) - 1);
    for round in 1..=FIGHTS {
        if round > 1 {
            walk_to(&mut client, arena.world, "next-fight", entry_tile()).await?;
        }
        let instance = enter(&mut client, &arena, RAT_CORE).await?;
        fight_until(&mut client, instance, last_wave).await?;
        // The boss tries to frighten the player every two seconds.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
        verdict::Harness::global().bounded_wait(deadline, "oppressor-fear");
        while tokio::time::Instant::now() < deadline {
            if !feared(&mut client).await? {
                wait_for(&mut client, Duration::from_millis(300)).await?;
                continue;
            }
            let refused = hotkey(&mut client, scarf).await?;
            if refused != oteryn_dev_client::ItemMoveOutcome::Rejected {
                let still = feared(&mut client).await?;
                return Err(
                    format!("step=feared-equip observed={refused:?};feared-after={still}").into(),
                );
            }
            if worn(&client, scarf).is_some() {
                return Err("step=feared-equip observed=worn-after-refusal".into());
            }
            equip_after_fear(&mut client, scarf).await?;
            fight(&mut client, instance).await?;
            full_row_p05::logout_after_combat(&mut client).await?;
            return Ok(format!("feared-hotkey-refused-in-fight-{round}"));
        }
        evidence(&format!("I17D fight={round} observed=no-fear-in-40s"));
        fight(&mut client, instance).await?;
    }
    Err(format!("step=feared-gate observed=no-oppressor-boss-in-{FIGHTS}-fights").into())
}

/// The boss may frighten again, so ask until one hotkey falls between two fears.
async fn equip_after_fear(
    client: &mut DevClientSession,
    scarf: std::num::NonZeroU32,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(deadline, "fear-over");
    loop {
        wait_for(client, Duration::from_millis(300)).await?;
        if !feared(client).await?
            && hotkey(client, scarf).await? == oteryn_dev_client::ItemMoveOutcome::Moved
        {
            return settle(client, scarf, true).await;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=equip-after-fear observed=still-refused".into());
        }
    }
}
