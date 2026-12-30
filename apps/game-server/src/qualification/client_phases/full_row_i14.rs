//! I14 player scenario, derived from the matrix, the 2026-10-28 Crystal re-audit, and the
//! production item-use owner (`durability/item_use.rs`):
//! 1. Walk to an authored NPC seller, say `hi` and `trade`, buy two health potions (266) and
//!    two meats (3577), and assert the accepted talk/buy replies plus exact inventory deltas.
//! 2. USE one server-issued meat handle; assert `Committed` and an exact one-unit inventory
//!    debit (the server-owned 180-second food condition is not exposed as a client state frame).
//! 3. USE one server-issued health-potion handle; assert `Committed`, one potion debit, one
//!    empty-flask (285) credit, and a health increase after taking damage.
//! 4. Immediately USE the remaining potion as the refusal path; assert `Exhausted` and no
//!    inventory or vitals mutation.
//! 5. Logout, obtain a fresh admission, and assert a new game-session id plus the durable
//!    potion/meat/flask quantities and vitals observed after the committed uses.
//! 6. Through the native hotkey encoder, attempt an uncarried consumable variant (orange 3586); assert
//!    `NothingToUse` and no state delta. This exercises the audited missing-profile path rather
//!    than turning a source inspection into a verdict.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::{BTreeMap, BTreeSet};

const REQUIRED: &[&str] = &[
    "npc-purchase",
    "food-consume",
    "potion-consume-flask",
    "potion-exhaust-refusal",
    "fresh-admission",
    "missing-variant-refusal",
    "cask-keg-refill",
    "special-food",
];

// Tibia Fandom, Health Potion: npcprice = 50. The row buys two from a regular seller.
const HEALTH_POTION_PRICE: u64 = 50;
const POTION_PURCHASE_QUANTITY: u32 = 2;

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
    invalid: bool,
    failed: bool,
}

impl Row {
    fn new() -> Self {
        Self { passed: BTreeSet::new(), started: std::time::Instant::now(), invalid: false, failed: false }
    }
    fn pass(&mut self, step: &'static str, observation: impl std::fmt::Display) {
        if !REQUIRED.contains(&step) || !self.passed.insert(step) { self.invalid = true; }
        evidence(&format!("I14_CHECK {step} PASS {observation}"));
    }
    fn finish(self, result: TestResult) {
        if let Err(error) = &result { evidence(&format!("I14_GAP step={} observed={error}", next_step(&self.passed))); }
        for step in REQUIRED { if !self.passed.contains(step) { evidence(&format!("I14_CHECK {step} FAIL not-observed")); } }
        evidence(&format!(
            "e2e_all scenario=I14.full status={} seconds={:.3} evidence={}",
            if result.is_ok() && !self.invalid && !self.failed && self.passed.len() == REQUIRED.len() { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
            if result.is_ok() && !self.failed { "native-lifecycle-observed" } else { "runtime-step-failed-see-I14_GAP" },
        ));
    }
}

fn next_step(passed: &BTreeSet<&str>) -> &'static str {
    REQUIRED.iter().copied().find(|step| !passed.contains(step)).unwrap_or("completion")
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(900), verdict::observe(journey(&mut row, clients))).await;
    row.finish(match result { Ok(result) => result, Err(_) => Err("timeout waiting for server reply/delta".into()) });
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut values = BTreeMap::new();
    for item in &client.inventory().ok_or("inventory snapshot absent")?.entries {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(values)
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(*quantities(client)?.get(&reference.get()).unwrap_or(&0))
}

async fn wait_quantity(client: &mut DevClientSession, reference: std::num::NonZeroU32, expected: u64) -> TestResult<u64> {
    wait_quantities(client, &[(reference, expected)]).await
}

async fn wait_quantities(client: &mut DevClientSession, expected: &[(std::num::NonZeroU32, u64)]) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event
                && quantities_match(expected, |id| delta.value.entries.iter()
                    .filter(|item| item.item_definition_ref == id)
                    .map(|item| u64::from(item.count.get()))
                    .sum())
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("inventory delta timeout expected={expected:?} observed={:?}", quantities(client)?).into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

pub(super) async fn acquire(client: &mut DevClientSession, world: &BundleWorld, id: u32, amount: u32) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop as runtime;
    use oteryn_protocol_oteryn::npc_service as wire;
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, id)?;
    let trades: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
    let key = format!("oteryn:item.tibia.i{id}");
    let sellers: BTreeSet<_> = trades["records"].as_array().ok_or("trade records absent")?.iter().filter_map(|record| {
        let declaration = &record["declaration"];
        declaration["offers"].as_array()?.iter().any(|offer| offer["direction"] == "SellToPlayer" && offer["item"]["key"] == key)
            .then(|| declaration["identity"]["key"].as_str()).flatten()?.strip_prefix("oteryn:service.trade.").map(|name| format!("oteryn:npc.{name}"))
    }).collect();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let here = tile(client.world_spatial().actor_position)?;
    // One search for the nearest of all sellers. A search per seller can outlast server liveness.
    let near = |at: TilePos| metadata.npcs.npcs.iter().filter(|npc| sellers.contains(&npc.key))
        .find(|npc| npc.placements.iter().any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3));
    let path = route(world, here, |at| near(at).is_some()).ok_or_else(|| format!("no walk route to seller for item {id}; sellers={sellers:?}"))?;
    walk(client, world, &path).await?;
    // The NPC wanders around its placement, so look for it by name in its wander area.
    let npc = near(tile(client.world_spatial().actor_position)?).ok_or("walk ended away from the seller")?;
    let actor = npc_lookup::live_npc(client, world, npc).await?;
    for text in ["hi", "trade"] {
        let reply = runtime::talk(client.session_mut(), &wire::NpcTalkIntent { npc_actor: actor, text: text.into() }).await?;
        if reply != wire::NpcIntentDisposition::Ok { return Err(format!("NPC {text} reply={reply:?}").into()); }
    }
    let delta = client.session_mut().read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1).await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("trade window decode: {error:?}"))?;
    let (offer_index, offer) = window.offers.iter().enumerate().find(|(_, offer)| offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()).ok_or("live seller omitted requested offer")?;
    let before = quantity(client, reference)?;
    client.take_events();
    let reply = runtime::buy(client.session_mut(), &wire::NpcTradeIntent { npc_actor: actor, catalogue_revision: window.open.ok_or("trade window closed")?.1, offer_index: u32::try_from(offer_index)?, side: offer.side, quantity: amount, expected_unit_price: offer.unit_price }).await?;
    if reply != wire::NpcIntentDisposition::Ok { return Err(format!("buy item={id} reply={reply:?} price={} quantity={amount}", offer.unit_price).into()); }
    let expected = before + u64::from(offer.count) * u64::from(amount);
    wait_quantity(client, reference, expected).await
}

async fn use_one(client: &mut DevClientSession, reference: std::num::NonZeroU32) -> TestResult<(UseDisposition, u64)> {
    let before = quantity(client, reference)?;
    let handle = client.inventory().and_then(|inventory| inventory.entries.iter().find(|item| item.item_definition_ref == reference)).map(|item| item.handle).ok_or("purchased item handle absent")?;
    client.take_events();
    let (_, disposition, _) = character_prep::use_item_unless_busy(client, handle, Duration::from_secs(15)).await?;
    if disposition == UseDisposition::Committed { wait_quantity(client, reference, before - 1).await?; }
    Ok((disposition, before))
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) { return Err("logout refused".into()); }
    Ok(())
}

/// The item references the parts share.
struct Items {
    potion: std::num::NonZeroU32,
    meat: std::num::NonZeroU32,
    flask: std::num::NonZeroU32,
    missing: std::num::NonZeroU32,
}

/// Each part runs even when an earlier one failed, unless it needs what that part leaves behind.
async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    use character_prep::part;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    let index = provisioning::item_index()?;
    let items = Items {
        potion: provisioning::item_reference(&index, 266)?,
        meat: provisioning::item_reference(&index, 3577)?,
        flask: provisioning::item_reference(&index, 285)?,
        missing: provisioning::item_reference(&index, 3586)?,
    };
    character_prep::declare_seeded(
        "I14.full",
        "two pots of blackjack",
        "no NPC sells this special food; the row proves its effect and its shared rest",
    );
    character_prep::declare_seeded(
        "I14.full",
        "1,000 bank gold for the shop",
        "the loot of a rat hunt is random and this row checks food and potions",
    );
    full_row_e06::deposit_bank_gold(clients, 1, "I14", 1_000).await?;
    let mut client =
        character_prep::connect_world_with_items(clients, 0xb4, &[(SPECIAL_FOOD, 2)]).await?;
    let bought_meat = part("I14", "buy-meat", 120, acquire(&mut client, world, 3577, 2)).await;
    let bought_potion =
        part("I14", "buy-potion", 240, buy_potions(&mut client, world, items.potion)).await;
    if let (Some(meat), Some(potion)) = (bought_meat, bought_potion) {
        row.pass("npc-purchase", format!("meat_sequence={meat} potion_sequence={potion}"));
    }
    if bought_meat.is_some() {
        let eaten = part("I14", "food-consume", 30, eat(row, &mut client, items.meat)).await;
        row.failed |= eaten.is_none();
    }
    if bought_potion.is_some() {
        let drunk = part("I14", "potion", 300, drink(row, &mut client, world, &items)).await;
        row.failed |= drunk.is_none();
    }
    let durable = part("I14", "logout-with-consumables", 90, leave(&mut client)).await;
    drop(client);
    wait_character_released(clients, 1).await?;
    if durable.is_none() {
        // A part that failed in the den leaves the character there; the food needs the town.
        character_prep::place_released_character(clients, 1, "I14.full", TOWN, "special-food-start")
            .await?;
    }
    let mut client = connect_world(clients, 0xb4).await?;
    if let Some((session, held, vitals)) = durable {
        if client.join_snapshot().game_session_id == session
            || quantities(&client)? != held
            || client.actor_vitals().copied() != vitals
        {
            row.failed = true;
            evidence(&format!(
                "I14_GAP step=fresh-admission observed=changed durable state: held={held:?} now={:?} vitals={vitals:?} now={:?}",
                quantities(&client)?, client.actor_vitals()
            ));
        } else {
            row.pass("fresh-admission", "new-session exact-inventory-and-vitals");
        }
    }
    let special = part("I14", "special-food", 180, async {
        // The potion can heal a level 1 character in full; the food needs a wound of its own.
        if client.actor_vitals().is_some_and(|vitals| vitals.health >= vitals.max_health) {
            full_row_c09::damage_and_spend_mana(&mut client, world, full_row_c09::POISON_SPIDER)
                .await?;
            full_row_s15b::retreat_to_protection_zone(&mut client, world).await?;
        }
        special_food(row, &mut client).await
    })
    .await;
    row.failed |= special.is_none();
    let missing =
        part("I14", "missing-variant", 30, missing_variant(row, &mut client, items.missing)).await;
    row.failed |= missing.is_none();
    // No seller of the keg stands in this world, so the keg itself is prepared.
    character_prep::declare_seeded(
        "I14.full",
        "ordinary-health-potion-keg",
        "its seller is not in the qualification world; the refill is played",
    );
    character_prep::grant_item(&client, HEALTH_KEG, 1).await?;
    leave(&mut client).await?;
    drop(client);
    wait_character_released(clients, 1).await?;
    client = connect_world(clients, 0xb5).await?;
    let refill = part(
        "I14",
        "keg-refill",
        60,
        refill_keg(&mut client, world, items.flask, items.potion),
    )
    .await;
    if refill.is_some() {
        row.pass("cask-keg-refill", "accepted-flask-debit-and-potion-credit");
    }
    logout(&mut client).await
}

async fn buy_potions(
    client: &mut DevClientSession,
    world: &BundleWorld,
    potion: std::num::NonZeroU32,
) -> TestResult<u64> {
    full_e2ef7::earn_gold(client, world, HEALTH_POTION_PRICE * u64::from(POTION_PURCHASE_QUANTITY))
        .await?;
    let before = quantity(client, potion)?;
    let sequence = acquire(client, world, 266, POTION_PURCHASE_QUANTITY).await?;
    if quantity(client, potion)? != before + u64::from(POTION_PURCHASE_QUANTITY) {
        return Err("buy item=266 did not credit exactly two health potions".into());
    }
    Ok(sequence)
}

async fn eat(row: &mut Row, client: &mut DevClientSession, meat: std::num::NonZeroU32) -> TestResult {
    let (food_reply, _) = use_one(client, meat).await?;
    if food_reply != UseDisposition::Committed { return Err(format!("food USE reply={food_reply:?}").into()); }
    row.pass("food-consume", format!("reply={food_reply:?} remaining={}", quantity(client, meat)?));
    Ok(())
}

async fn drink(
    row: &mut Row,
    client: &mut DevClientSession,
    world: &BundleWorld,
    items: &Items,
) -> TestResult {
    let &Items { potion, flask, .. } = items;
    full_row_c09::damage_and_spend_mana(client, world, full_row_c09::POISON_SPIDER).await?;
    // The protection zone stops food regeneration and prevents a monster hit from
    // obscuring the potion effect. The character must still be injured on arrival.
    full_row_s15b::retreat_to_protection_zone(client, world).await?;
    let flask_before = quantity(client, flask)?;
    let vitals = *client.actor_vitals().ok_or("pre-potion vitals absent")?;
    let health_before = vitals.health;
    if health_before == 0 || health_before >= vitals.max_health {
        return Err(format!("potion healing needs missing HP: {vitals:?}").into());
    }
    let (potion_reply, _) = use_one(client, potion).await?;
    if potion_reply != UseDisposition::Committed || quantity(client, flask)? != flask_before + 1 || client.actor_vitals().is_none_or(|v| v.health < health_before) { return Err(format!("potion USE reply={potion_reply:?} flask_before={flask_before} flask_after={}", quantity(client, flask)?).into()); }
    // USE publishes inventory before vitals. Wait for the health effect itself,
    // then immediately send the existing exhaustion probe.
    character_prep::await_state(client, "potion health gain", |client, _| {
        client.actor_vitals().filter(|vitals| vitals.health > health_before).map(|_| ())
    }).await?;
    row.pass("potion-consume-flask", format!("reply={potion_reply:?} flask_delta=1"));
    let before_refusal = quantities(client)?;
    let vitals_before_refusal = client.actor_vitals().copied();
    let (refusal, _) = use_one(client, potion).await?;
    if refusal != UseDisposition::Exhausted || quantities(client)? != before_refusal || client.actor_vitals().copied() != vitals_before_refusal { return Err(format!("immediate potion refusal reply={refusal:?} state_changed={}", quantities(client)? != before_refusal).into()); }
    row.pass("potion-exhaust-refusal", format!("reply={refusal:?} no-delta"));
    Ok(())
}

type Durable = (
    oteryn_protocol_oteryn::GameSessionId,
    BTreeMap<u32, u64>,
    Option<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
);

/// Log out, also from a fight that a failed part left open, and tell what must survive it.
async fn leave(client: &mut DevClientSession) -> TestResult<Durable> {
    let durable = (
        client.join_snapshot().game_session_id,
        quantities(client)?,
        client.actor_vitals().copied(),
    );
    full_row_p05::logout_after_combat(client).await?;
    Ok(durable)
}

async fn missing_variant(
    row: &mut Row,
    client: &mut DevClientSession,
    missing: std::num::NonZeroU32,
) -> TestResult {
    // `use_item` requires a server-issued handle. The absence itself is established by the
    // inventory frame; encode the hotkey command directly, as required for an uncarried variant.
    let intent = oteryn_protocol_oteryn::world_object::UseIntent { target: oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(missing), use_with: None, use_with_map_item: None, use_with_position: None };
    let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(&intent).map_err(|error| format!("variant encoder: {error:?}"))?;
    if client.inventory().is_none_or(|v| v.entries.iter().any(|entry| entry.item_definition_ref == missing)) {
        return Err("the uncarried variant is in the inventory".into());
    }
    let before_missing = quantities(client)?;
    let until = tokio::time::Instant::now() + Duration::from_secs(15);
    let reply = loop {
        let reply = client.session_mut().world_context_use(&payload).await?;
        // A busy reply has no body or the busy word; nothing was settled, so ask again.
        let busy = reply.payload.is_empty()
            || reply.payload.as_slice() == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL;
        if !busy || tokio::time::Instant::now() >= until {
            break reply;
        }
        client.service_liveness(Duration::from_millis(500)).await?;
    };
    let disposition = crate::qualification::decode_use_reply(&reply.payload).map_err(|error| format!("variant reply decode status={:?} payload={:?}: {error:?}", reply.status, reply.payload))?;
    if disposition != UseDisposition::NothingToUse || quantities(client)? != before_missing { return Err(format!("missing variant USE status={:?} reply={disposition:?}", reply.status).into()); }
    row.pass("missing-variant-refusal", format!("status={:?} reply={disposition:?} no-delta", reply.status));
    Ok(())
}

/// Pot of blackjack: heals 5,000 hit points, then all special foods rest for ten minutes.
/// Crystal 201189f8 data/scripts/actions/items/pot_of_blackjack.lua:3-34.
const SPECIAL_FOOD: u32 = 11586;
const SPECIAL_FOOD_HEALTH: u32 = 5_000;

async fn special_food(row: &mut Row, client: &mut DevClientSession) -> TestResult {
    let food = provisioning::item_reference(&provisioning::item_index()?, SPECIAL_FOOD)?;
    let before = *client.actor_vitals().ok_or("special-food vitals absent")?;
    if before.health == 0 || before.health >= before.max_health {
        return Err(format!("special food needs missing HP: {before:?}").into());
    }
    let healed = before
        .health
        .saturating_add(SPECIAL_FOOD_HEALTH)
        .min(before.max_health);
    let (reply, held) = use_one(client, food).await?;
    if reply != UseDisposition::Committed || quantity(client, food)? != held - 1 {
        return Err(format!("special food USE reply={reply:?} held={held}").into());
    }
    character_prep::await_state(client, "special food health gain", |client, _| {
        client
            .actor_vitals()
            .filter(|vitals| vitals.health == healed)
            .map(|_| ())
    })
    .await?;
    let settled = quantities(client)?;
    let (again, _) = use_one(client, food).await?;
    if again == UseDisposition::Committed || quantities(client)? != settled {
        return Err(format!("special food ignored its ten-minute rest: reply={again:?}").into());
    }
    row.pass(
        "special-food",
        format!("health={}->{healed} repeat={again:?}", before.health),
    );
    Ok(())
}

const HEALTH_KEG: u32 = 25903;

/// The full keg weighs 675 oz, more than this character can carry: the refilled potion would fall
/// at its feet. The player puts the keg down first and refills beside it.
async fn put_down(
    client: &mut DevClientSession,
    world: &BundleWorld,
    keg: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition,
    };
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let source = full_row_e09::item(client, keg)?.handle;
    let here = client.world_spatial().actor_position;
    let at = town_actions::CARDINAL_STEPS
        .into_iter()
        .find_map(|step| destination(world, tile(here).ok()?, step))
        .ok_or("no free tile beside the character for the keg")?;
    let ground = ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: here.floor,
    };
    let intent = ItemMoveIntent {
        source,
        destination: ItemMoveDestination::Ground(WorldTilePosition {
            x: ground.x,
            y: ground.y,
            floor: ground.floor,
        }),
    };
    let (moved, _, _) = character_prep::move_item_unless_busy(client, &intent).await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("putting the keg down was refused: {moved:?}").into());
    }
    character_prep::await_state(client, "keg on the ground", |client, _| {
        full_row_a10::furniture_at(client, ground, MapDefinition::Item(keg))
    })
    .await
}

async fn refill_keg(
    client: &mut DevClientSession,
    world: &BundleWorld,
    flask: std::num::NonZeroU32,
    potion: std::num::NonZeroU32,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };

    let keg = provisioning::item_reference(&provisioning::item_index()?, HEALTH_KEG)?;
    let keg_handle = put_down(client, world, keg).await?;
    let inventory = client.inventory().ok_or("keg-use inventory missing")?;
    let handle = |definition| inventory.entries.iter()
        .find(|item| item.item_definition_ref == definition).map(|item| item.handle);
    let intent = UseIntent {
        target: UseTarget::Item(handle(flask).ok_or("keg-use flask handle missing")?),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Item(keg_handle)),
    };
    let flask_before = quantity(client, flask)?;
    let potion_before = quantity(client, potion)?;
    let payload = encode_item_use_intent(&intent).map_err(|error| format!("keg-use encode: {error:?}"))?;
    client.take_events();
    let reply = client.session_mut().world_context_use(&payload).await?;
    let disposition = crate::qualification::decode_use_reply(&reply.payload)
        .map_err(|error| format!("keg-use decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!("keg-use status={:?} disposition={disposition:?}", reply.status).into());
    }
    wait_quantities(client, &[(flask, flask_before - 1), (potion, potion_before + 1)]).await?;
    Ok(())
}


fn quantities_match(expected: &[(std::num::NonZeroU32, u64)], count: impl Fn(std::num::NonZeroU32) -> u64) -> bool {
    expected.iter().all(|&(id, units)| count(id) == units)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_second_refill_requires_both_legs_in_one_observation() -> TestResult {
        let flask = std::num::NonZeroU32::new(285).ok_or("flask id")?;
        let potion = std::num::NonZeroU32::new(266).ok_or("potion id")?;
        let expected = [(flask, 1), (potion, 3)];
        assert!(!quantities_match(&expected, |id| if id == flask { 1 } else { 2 }));
        assert!(quantities_match(&expected, |id| if id == flask { 1 } else { 3 }));
        Ok(())
    }

    #[test]
    fn ordinary_consumables_do_not_complete_cask_and_special_food_coverage() {
        let passed = BTreeSet::from([
            "npc-purchase",
            "food-consume",
            "potion-consume-flask",
            "potion-exhaust-refusal",
            "fresh-admission",
            "missing-variant-refusal",
        ]);
        assert_eq!(next_step(&passed), "cask-keg-refill");
    }

    #[test]
    fn next_step_is_first_unobserved_action() {
        let mut passed = BTreeSet::new();
        assert_eq!(next_step(&passed), "npc-purchase");
        passed.insert("npc-purchase");
        assert_eq!(next_step(&passed), "food-consume");
    }
}
