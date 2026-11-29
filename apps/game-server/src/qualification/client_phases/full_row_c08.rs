//! C08 full-row player scenario, derived from the matrix/audit and the native condition owners:
//! 1. Walk from the admitted town to a compiled poison-spider spawn and allow its ordinary combat
//!    AI to apply poison, then require a creature-sourced periodic Earth damage fact.
//! 2. Send the served, available `exana pox` spell command through the native spell protocol;
//!    expect `Cast`, a mana delta, removal of the poison icon and immediate tick cessation.
//! 3. Before dispelling, require the explicit `InFight` logout refusal during active combat.
//! 4. Eat one live Bread and verify the fed HP regeneration cadence.
//! 5. Return to the poison spider, acquire another delayed poison delta, retreat to
//!    protection, then make one logout request and a fresh admission; expect a new
//!    game-session id, the retained poison schedule, and resumed HP loss without an attacker.
use super::full_row_c01::admission_error;
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use std::num::NonZeroU32;

struct Row {
    started: std::time::Instant,
    step: usize,
    food_changes: Vec<C08FoodChange>,
}

impl Row {
    fn pass(&mut self, detail: impl std::fmt::Debug) {
        evidence(&format!(
            "C08_CHECK step={} PASS observed={detail:?}",
            self.step
        ));
        self.step += 1;
    }
    fn finish(self, result: &TestResult) {
        if let Err(error) = result {
            let detail = error.to_string();
            if detail.starts_with("step=") {
                evidence(&format!("C08_GAP {detail}"));
            } else {
                evidence(&format!("C08_GAP step={} observed={detail}", self.step));
            }
        }
        evidence(&format!(
            "e2e_{} scenario=C08.full status={} seconds={:.3}",
            if result.is_ok() && self.step == 6 { "capture" } else { "all" },
            if result.is_ok() && self.step == 6 {
                "CAPTURED"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded("C08.full", "level-10-sorcerer", "Cure Poison eligibility");
    let mut row = Row {
        started: std::time::Instant::now(),
        step: 1,
        food_changes: Vec::new(),
    };
    let (result, frames) = oteryn_dev_client::native_session::test_support::capture_inbound(verdict::indexed_timeout(
        Duration::from_secs(720),
        verdict::observe(journey(&mut row, clients)),
    ))
    .await;
    let result = match result {
        Ok(Ok(())) => audit_c08_frames_with_food(&frames, &row.food_changes).await,
        Ok(Err(error)) => Err(error),
        Err(_) => Err(format!(
            "timeout waiting for server reply/delta at step {}",
            row.step
        )
        .into()),
    };
    row.finish(&result);
}

const FRODO: TilePos = TilePos {
    x: 32358,
    y: 32209,
    floor: -7,
};
// TibiaWiki's Frodo and Bread entries give the price, weight, and nutrition.
const BREAD_PRICE: u32 = 4;
const BREAD_WEIGHT: i64 = 500;
// TibiaWiki Gold Coin weighs 0.10 oz per coin.
const STARTER_GOLD: u32 = 50;
const GOLD_AFTER_BREAD: u32 = STARTER_GOLD - BREAD_PRICE;
const GOLD_WEIGHT: i64 = 10;
const BREAD_DURATION_MS: i32 = 120_000;
// Global Newhaven announcement (news 8543), archived in tibia-source-archive.json.
const FED_PERIOD_MS: u64 = 3_000;

pub(super) struct C08FoodChange {
    pub(super) session: oteryn_protocol_oteryn::GameSessionId,
    pub(super) command_id: u64,
    pub(super) result_sequence: u64,
    pub(super) inventory_sequence: u64,
    pub(super) weight: i64,
}

async fn food_inventory(
    client: &mut DevClientSession,
    command_id: u64,
    result_sequence: u64,
    weight: i64,
) -> TestResult<C08FoodChange> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event {
                if delta.server_sequence <= result_sequence {
                    return Err("C08 inventory publication preceded the food command result".into());
                }
                return Ok(C08FoodChange {
                    session: client.join_snapshot().game_session_id,
                    command_id,
                    result_sequence,
                    inventory_sequence: delta.server_sequence,
                    weight,
                });
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C08 food command did not publish an inventory delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn check_bread_funds(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    expected: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::atelier::resources as money;
    let reply = client
        .session_mut()
        .gated_command(
            money::CAPABILITY_ATELIER_RESOURCES_V1,
            money::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            &money::encode_query(),
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("C08 food balance query refused: {reply:?}").into());
    }
    let view =
        money::decode_reply(&reply.payload).map_err(|e| format!("C08 food balance: {e:?}"))?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let durable: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT balance FROM game_account_bank_balances WHERE account_id = $1::uuid AND world_id = encode($2,'hex')::uuid), 0)",
    ).bind(&clients.accounts[0]).bind(clients.world).fetch_one(&mut db).await?;
    if view.carried_gold != u64::from(expected) || view.bank_gold != 0 || durable != 0
    {
        return Err(format!(
            "C08 expected bank=0, carried={expected}, got client={view:?} durable_bank={durable}"
        )
        .into());
    }
    evidence(&format!(
        "C08_BREAD_FUNDS command_id={} server_sequence={} bank={durable} carried={expected}",
        reply.command_id, reply.server_sequence
    ));
    Ok(())
}

async fn buy_bread(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    gold: NonZeroU32,
    row: &mut Row,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemEntry> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.frodo")
        .ok_or("C08 Frodo absent from the compiled town")?;
    if !npc
        .placements
        .iter()
        .any(|p| (p.x, p.y, p.floor) == (FRODO.x, FRODO.y, FRODO.floor))
    {
        return Err("C08 Frodo has an unexpected compiled placement".into());
    }
    const FRODO_WANDER: u32 = 2;
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = c08_visible_occupants(client);
    let path = ((wire::TALK_RANGE_TILES - FRODO_WANDER)
        ..=(wire::TALK_RANGE_TILES + FRODO_WANDER))
        .find_map(|radius| {
            route_avoiding(
                world,
                from,
                |at| {
                    at.floor == FRODO.floor
                        && u32::from(at.x.abs_diff(FRODO.x).max(at.y.abs_diff(FRODO.y))) <= radius
                },
                |at| at != FRODO && !occupied.contains(&at),
            )
        })
        .ok_or("C08 route to Frodo's observation site is absent")?;
    walk_c08(client, world, &path).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let (actor, target) = loop {
        let mut candidates = client
            .world_entities()
            .into_iter()
            .flat_map(|view| view.iter())
            .filter(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Npc
                    && entry.display_name.is_some_and(|name| name.as_str() == Ok("Frodo"))
                    && tile(entry.position).is_ok_and(|position| {
                        position.floor == FRODO.floor
                            && u32::from(position.x.abs_diff(FRODO.x).max(position.y.abs_diff(FRODO.y))) <= FRODO_WANDER
                    })
            });
        match (candidates.next(), candidates.next()) {
            (Some(npc), None) => break (npc.entity, tile(npc.position)?),
            (_, Some(_)) => return Err("C08 found more than one live Frodo".into()),
            (None, None) => {}
        }
        drop(candidates);
        if tokio::time::Instant::now() >= deadline {
            return Err("C08 Frodo's live entity was absent at the observation site".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = c08_visible_occupants(client);
    let in_range = |at: TilePos, npc: TilePos| {
        at.floor == npc.floor
            && u32::from(at.x.abs_diff(npc.x).max(at.y.abs_diff(npc.y))) <= wire::TALK_RANGE_TILES
    };
    let path = route_avoiding(
        world,
        from,
        |at| in_range(at, target),
        |at| !occupied.contains(&at),
    )
    .ok_or("C08 exact route into the observed Frodo's talk range is absent")?;
    evidence(&format!("C08_FRODO_APPROACH npc={actor:?} target={target:?} from={from:?} steps={path:?}"));
    walk_c08(client, world, &path).await?;
    let position = tile(client.world_spatial().actor_position)?;
    let frodo = client.world_entities().and_then(|view| view.get(&actor))
        .ok_or("C08 bound Frodo left visibility")?;
    if !in_range(position, tile(frodo.position)?) {
        return Err("C08 bound Frodo left talk range before the asserted command".into());
    }
    for text in ["hi", "trade"] {
        let reply = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_NPC_SERVICE_V1,
                wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
                    npc_actor: actor,
                    text: text.into(),
                })
                .map_err(|e| format!("C08 Frodo talk encoding: {e:?}"))?,
            )
            .await?;
        if reply.status != CommandStatus::Accepted
            || wire::decode_npc_intent_result(&reply.payload)
                .map_err(|e| format!("C08 Frodo reply decoding: {e:?}"))?
                != wire::NpcIntentDisposition::Ok
        {
            return Err(format!("C08 Frodo {actor:?} refused {text}: {reply:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let details = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = wire::decode_npc_trade_window_for(&delta.payload, details)
        .map_err(|e| format!("C08 Frodo window decoding: {e:?}"))?;
    let (window_actor, catalogue_revision) =
        window.open.ok_or("C08 Frodo trade window is closed")?;
    if actor != window_actor {
        return Err(
            format!("C08 unexpected trade actor {window_actor:?}, expected {actor:?}").into(),
        );
    }
    let reference = provisioning::item_reference(&provisioning::item_index()?, 3600)?;
    let offers = window
        .offers
        .iter()
        .enumerate()
        .filter(|(_, offer)| {
            offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
        })
        .collect::<Vec<_>>();
    let [(index, offer)] = offers.as_slice() else {
        return Err("C08 Frodo did not publish one Bread offer".into());
    };
    if offer.count != 1 || offer.unit_price != BREAD_PRICE {
        return Err(format!("C08 Frodo Bread offer differs from Global: {offer:?}").into());
    }
    let mut before = client
        .inventory()
        .ok_or("C08 inventory absent before Bread purchase")?
        .clone();
    if before
        .entries
        .iter()
        .any(|item| item.item_definition_ref == reference)
    {
        return Err("C08 already held Bread before purchase".into());
    }
    let coins: Vec<_> = before.entries.iter().enumerate()
        .filter(|(_, item)| item.item_definition_ref == gold)
        .collect();
    let [(coin_index, coin_stack)] = coins.as_slice() else {
        return Err("C08 expected exactly one issued gold stack for the Bread purchase".into());
    };
    if coin_stack.count.get() != STARTER_GOLD {
        return Err("C08 issued gold stack did not equal the starter quantity".into());
    }
    let coin_index = *coin_index;
    before.entries[coin_index].count = NonZeroU32::new(GOLD_AFTER_BREAD).ok_or("C08 expected a positive balance after purchase")?;
    client.take_events();
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TRADE_INTENT,
            &wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
                npc_actor: actor,
                catalogue_revision,
                offer_index: u32::try_from(*index)?,
                side: offer.side,
                quantity: 1,
                expected_unit_price: BREAD_PRICE,
            })
            .map_err(|e| format!("C08 Bread purchase encoding: {e:?}"))?,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || wire::decode_npc_intent_result(&reply.payload)
            .map_err(|e| format!("C08 Frodo reply decoding: {e:?}"))?
            != wire::NpcIntentDisposition::Ok
    {
        return Err(format!("C08 Frodo {actor:?} Bread purchase refused: {reply:?}").into());
    }
    row.food_changes.push(
        food_inventory(
            client,
            reply.command_id,
            reply.server_sequence,
            BREAD_WEIGHT - GOLD_WEIGHT * i64::from(BREAD_PRICE),
        )
        .await?,
    );
    let mut after = client
        .inventory()
        .ok_or("C08 inventory absent after Bread purchase")?
        .clone();
    let index = after
        .entries
        .iter()
        .position(|entry| entry.item_definition_ref == reference)
        .ok_or("C08 Bread purchase did not issue a carried handle")?;
    let bread = after.entries.remove(index);
    if bread.count.get() != 1 || after != before {
        return Err("C08 Bread purchase did not exchange exactly the issued gold stack for one Bread".into());
    }
    evidence(&format!(
        "C08_BREAD_PURCHASE npc={actor:?} carried={bread:?} command_id={} server_sequence={} price={BREAD_PRICE}",
        reply.command_id, reply.server_sequence
    ));
    Ok(bread)
}

async fn bread_status(client: &mut DevClientSession, after: u64) -> TestResult<(i32, u64)> {
    use oteryn_protocol_oteryn::rest_status as wire;
    let reply = client.session_mut().gated_command(
        wire::CAPABILITY_REST_STATUS_V1, wire::COMMAND_TYPE_REST_STATUS_QUERY, &[],
    ).await?;
    if reply.status != CommandStatus::Accepted || reply.server_sequence <= after {
        return Err(format!("C08 expected a fresh typed food status: {reply:?}").into());
    }
    let status = wire::RestStatus::decode(&reply.payload).ok_or("C08 missing food status payload")?;
    if status.inside_resting_area {
        return Err("C08 fed observation entered a resting area".into());
    }
    evidence(&format!("C08_FOOD_STATUS command_id={} server_sequence={} remaining_ms={}", reply.command_id, reply.server_sequence, status.food_remaining_ms));
    let command = format!("command_id={}", reply.command_id);
    let receipts: Vec<_> = c08_timing_receipts(client, "qualification_food_sample")?
        .into_iter()
        .filter(|line| line.split_whitespace().any(|field| field == command))
        .collect();
    let [receipt] = receipts.as_slice() else {
        return Err("C08 expected exactly one owner sample for the food status reply".into());
    };
    evidence(&format!("C08_FOOD_SAMPLE {receipt}"));
    Ok((status.food_remaining_ms, timing_field(receipt, "sampled_us")?))
}

async fn eat_bread(
    client: &mut DevClientSession,
    bread: oteryn_protocol_oteryn::item_view::ItemEntry,
    row: &mut Row,
) -> TestResult<()> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    if bread_status(client, client.last_server_sequence()).await?.0 != 0 {
        return Err("C08 expected to be hungry before the asserted Bread use".into());
    }
    let mut expected = client.inventory().ok_or("C08 inventory absent before eating")?.clone();
    let index = expected.entries.iter().position(|item| *item == bread)
        .ok_or("C08 carried Bread instance changed before consuming it")?;
    expected.entries.remove(index);
    client.take_events();
    let used = client.use_item(bread.handle).await?;
    if used.status != CommandStatus::Accepted || used.disposition != UseDisposition::Committed {
        return Err(format!("C08 Bread use refused: {used:?}").into());
    }
    row.food_changes.push(food_inventory(client, used.command_id, used.result_server_sequence, -BREAD_WEIGHT).await?);
    if client.inventory() != Some(&expected) {
        return Err("C08 consuming Bread changed more than the one issued stack".into());
    }
    let receipts = c08_timing_receipts(client, "qualification_food_commit")?;
    let [receipt] = receipts.as_slice() else {
        return Err("C08 expected one committed food condition receipt".into());
    };
    if timing_field(receipt, "command_id")? != used.command_id
        || timing_field(receipt, "remaining_ms")? != u64::try_from(BREAD_DURATION_MS)?
    {
        return Err(format!("C08 Bread committed an unexpected food duration: {receipt}").into());
    }
    evidence(&format!("C08_FOOD_COMMIT {receipt}"));
    let (food, sampled_us) = bread_status(client, used.result_server_sequence).await?;
    let committed_us = timing_field(receipt, "owner_ms")?
        .checked_mul(1_000)
        .ok_or("C08 food commit timestamp overflow")?;
    let elapsed = sampled_us
        .checked_sub(committed_us)
        .ok_or("C08 food status preceded the Bread commit")?;
    let remaining_us = u64::try_from(BREAD_DURATION_MS)?
        .checked_mul(1_000)
        .and_then(|duration| duration.checked_sub(elapsed))
        .filter(|remaining| *remaining > 0)
        .ok_or("C08 Bread expired before its first food status")?;
    let expected = i32::try_from((remaining_us / 1_000).max(1))?;
    if food != expected {
        return Err(format!("C08 first Bread status disagreed with its Global duration: expected {expected}ms, got {food}ms").into());
    }
    Ok(())
}

async fn fed_regeneration(client: &mut DevClientSession) -> TestResult<[u32; 3]> {
    client.take_events();
    let prior = c08_timing_receipts(client, "qualification_health_regeneration")?.len();
    let mut hp = vec![client.actor_vitals().ok_or("C08 fed HP baseline missing")?.health];
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    loop {
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event
                && hp.last().copied() != Some(delta.value.health)
            {
                hp.push(delta.value.health);
                if hp.len() == 2 {
                    deadline = tokio::time::Instant::now() + Duration::from_secs(4);
                }
            }
        }
        let receipts = c08_timing_receipts(client, "qualification_health_regeneration")?;
        if hp.len() >= 3 || tokio::time::Instant::now() >= deadline {
            let records = receipts.get(prior..).ok_or("C08 regeneration evidence rolled back")?;
            for record in records {
                evidence(&format!("C08_FED_CREDIT {record}"));
            }
            let hp: [u32; 3] = hp.try_into().map_err(|seen: Vec<u32>| {
                format!("C08 fed regeneration window observed HP {seen:?}, owner receipts {records:?}")
            })?;
            verify_fed_regeneration(records, hp)?;
            return Ok(hp);
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn verify_fed_regeneration(receipts: &[String], hp: [u32; 3]) -> TestResult {
    let [first, second] = receipts else {
        return Err("C08 requires two exact owner regeneration receipts".into());
    };
    for (line, health) in [(first, &hp[..2]), (second, &hp[1..])] {
        if health[0].checked_add(1) != Some(health[1])
            || timing_field(line, "before")? != u64::from(health[0])
            || timing_field(line, "after")? != u64::from(health[1])
            || timing_field(line, "period_ms")? != FED_PERIOD_MS
            || !line.split_whitespace().any(|field| field == "fed=true")
            || !line.split_whitespace().any(|field| field == "resting=false")
        {
            return Err(format!("C08 health credit did not match fed regeneration: {line}").into());
        }
    }
    if timing_field(second, "owner_us")?.checked_sub(timing_field(first, "owner_us")?)
        != Some(FED_PERIOD_MS * 1000)
    {
        return Err(format!("C08 fed cadence was not exactly three seconds: {first}; {second}").into());
    }
    Ok(())
}

pub(super) async fn poison_status(client: &mut DevClientSession) -> TestResult<bool> {
    Ok(poison_remaining(client).await?.is_some())
}

async fn poison_remaining(client: &mut DevClientSession) -> TestResult<Option<i64>> {
    Ok(poison_observation(client).await?.1)
}

pub(super) async fn poison_observation(client: &mut DevClientSession) -> TestResult<(u64, Option<i64>)> {
    use oteryn_protocol_oteryn::condition_status as wire;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CONDITION_STATUS_V1,
            wire::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=poison-status observed={reply:?} need=ConditionStatus").into());
    }
    let status = wire::ConditionStatus::decode(&reply.payload)
        .ok_or("step=poison-status observed=invalid-condition-frame")?;
    Ok((reply.server_sequence, poison_duration(&status)))
}

pub(super) fn report_condition_receipt(client: &DevClientSession, sequence: u64) -> TestResult<u64> {
    c08_server_timestamp(client, sequence, "qualification_poison_condition")
}

pub(super) fn c08_server_timestamp(client: &DevClientSession, sequence: u64, event: &str) -> TestResult<u64> {
    use std::io::BufRead;

    let event = format!("event={event}");
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let session = format!("session={}", uuid_text(client.join_snapshot().game_session_id.as_bytes()));
    let sequence = format!("server_sequence={sequence}");
    for line in std::io::BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        let fields = line.split_whitespace();
        if line.starts_with("oteryn-game-server ")
            && fields.clone().any(|field| field == event)
            && fields.clone().any(|field| field == session)
            && fields.clone().any(|field| field == sequence)
            && fields.clone().any(|field| field.starts_with("ts="))
            && fields.clone().any(|field| field.starts_with("trace="))
        {
            println!("{line}");
            let timestamp = fields.clone().find_map(|field| field.strip_prefix("ts="))
                .ok_or("C08 Server condition timestamp absent")?;
            return Ok(timestamp.parse()?);
        }
    }
    Err(format!("C08 Server trace absent for {event} {session} {sequence}").into())
}

fn poison_duration(
    status: &oteryn_protocol_oteryn::condition_status::ConditionStatus,
) -> Option<i64> {
    status
        .conditions
        .iter()
        .find(|condition| condition.icon == 1 && condition.sub_id == 0)
        .map(|condition| condition.remaining_ms)
}

async fn poison(
    client: &mut DevClientSession,
    spider: oteryn_dev_client::EntityRef,
    stage: &str,
    before_exposure: (usize, usize),
) -> TestResult<(u64, u64)> {
    require_poison_attribution(client)?;
    let session = client.join_snapshot().game_session_id;
    let hp = client.actor_vitals().map(|vitals| vitals.health);
    let position = client.world_spatial().actor_position;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut first = true;
    let mut direct_damage_sequence = None;
    loop {
        let (sequence, remaining) = poison_observation(client).await?;
        for event in client.take_events() {
            if let SessionEvent::AnalyserAttributedFacts(delta) = event
                && delta.value.iter().any(|fact| authored_spider_melee(fact, spider))
            {
                direct_damage_sequence.get_or_insert(delta.server_sequence);
            }
        }
        let expired = tokio::time::Instant::now() >= deadline;
        if first || remaining.is_some() || expired {
            report_condition_receipt(client, sequence)?;
            let current_hp = client.actor_vitals().map(|vitals| vitals.health);
            evidence(&format!(
                "C08_POISON_EXPOSURE stage={stage} session={session:?} spider={spider:?} position={position:?} server_sequence={sequence} remaining_ms={remaining:?} direct_damage_sequence={direct_damage_sequence:?} hp={hp:?}->{current_hp:?}"
            ));
            first = false;
        }
        if remaining.is_some() && direct_damage_sequence.is_some() {
            return wait_poison_tick(client, stage, spider, before_exposure).await;
        }
        if expired {
            return Err(format!("step={stage} observed=no-creature-poison-condition server_sequence={sequence} direct_damage_sequence={direct_damage_sequence:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn require_poison_attribution(client: &DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::analyser::{
        CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1, CAPABILITY_ANALYSER_V1,
    };
    let caps = client.selected_capabilities();
    if !caps.contains(&CAPABILITY_ANALYSER_V1)
        || !caps.contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err(
            "step=poison observed=no-attributed-analyser need=creature-condition-damage-evidence"
                .into(),
        );
    }
    Ok(())
}

#[cfg(test)]
fn poison_tick_sequence(events: Vec<SessionEvent>, after: u64) -> Option<u64> {
    events.into_iter().find_map(|event| match event {
        SessionEvent::AnalyserAttributedFacts(delta)
            if delta.server_sequence > after && delta.value.iter().any(poison_tick_fact) =>
        {
            Some(delta.server_sequence)
        }
        _ => None,
    })
}

pub(super) fn damage_after(events: Vec<SessionEvent>, after: u64) -> bool {
    events.into_iter().any(|event| matches!(event,
        SessionEvent::AnalyserAttributedFacts(delta)
            if delta.server_sequence > after && delta.value.iter().any(|fact|
                matches!(fact.fact, oteryn_protocol_oteryn::analyser::AnalyserFact::DamageInput { .. }))))
}

// Crystal 201189f8 data-global/monster/vermins/poison_spider.lua:81.
const SPIDER_PERIOD_US: u64 = 4_000_000;

fn authored_spider_melee(
    fact: &oteryn_protocol_oteryn::analyser::AttributedFact,
    spider: oteryn_dev_client::EntityRef,
) -> bool {
    use oteryn_protocol_oteryn::{
        analyser::{AnalyserDamageSource, AnalyserFact},
        damage_element::DamageElement,
    };
    fact.attacker == Some(spider)
        && matches!(fact.fact, AnalyserFact::DamageInput {
            value, element: DamageElement::Physical, source: AnalyserDamageSource::Creature(_),
        } if value.get() <= 20)
}

pub(super) fn spider_poison_application(
    client: &DevClientSession,
    spider: oteryn_dev_client::EntityRef,
    source: &str,
    prior_applications: usize,
) -> TestResult<u64> {
    let applications = c08_timing_receipts(client, "qualification_poison_applied")?;
    let Some([application]) = applications.get(prior_applications..) else {
        return Err(
            format!("C08 requires one authoritative poison application: {applications:?}").into(),
        );
    };
    if !application.split_whitespace().any(|field| field == source)
        || timing_field(application, "generation")? != spider.generation
    {
        return Err(format!(
            "C08 melee and poison application have different owners: {application}"
        )
        .into());
    }
    evidence(&format!("C08_POISON_APPLICATION {application}"));
    timing_field(application, "applied_us")
}

fn reconcile_poison_batch(
    session: oteryn_protocol_oteryn::GameSessionId,
    source: &str,
    applied_us: u64,
    receipts: &[String],
    wire: &[(u64, u32)],
) -> TestResult<bool> {
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence};

    if wire.len() > receipts.len() {
        return Err("C08 observed a poison fact without an owner receipt".into());
    }
    let mut records = Vec::with_capacity(receipts.len());
    let mut prior_amount = 2;
    for (index, receipt) in receipts.iter().enumerate() {
        if !receipt.split_whitespace().any(|field| field == source) {
            return Err(format!("C08 poison came from a different creature: {receipt}").into());
        }
        let due_us = timing_field(receipt, "due_us")?;
        let deadline = u64::try_from(index)?.checked_add(1)
            .and_then(|tick| tick.checked_mul(SPIDER_PERIOD_US))
            .and_then(|offset| applied_us.checked_add(offset));
        if deadline != Some(due_us) || timing_field(receipt, "processed_us")? != due_us {
            return Err(format!("C08 poison tick disagreed with the exact cadence: {receipt}").into());
        }
        let amount = timing_field(receipt, "amount")?;
        if !(1..=prior_amount).contains(&amount) {
            return Err(format!("C08 poison damage exceeded its preceding tick or the Spider limit: {receipt}").into());
        }
        prior_amount = amount;
        records.push(ServerDamageEvidence {
            key: DamageKey::ConditionTick { session, due_us },
            value: DamageValue::Hit(amount),
        });
    }
    for ((_, amount), recorded) in wire.iter().zip(&records) {
        harness_support::server_damage_oracle(
            recorded.key, DamageValue::Hit(u64::from(*amount)), &records,
        )?;
    }
    Ok(wire.len() >= 2 && wire.len() == records.len())
}

async fn wait_poison_tick(
    client: &mut DevClientSession,
    stage: &str,
    spider: oteryn_dev_client::EntityRef,
    (prior_applications, prior_ticks): (usize, usize),
) -> TestResult<(u64, u64)> {
    use oteryn_protocol_oteryn::analyser::AnalyserFact;

    let after = client.last_server_sequence();
    let before_hp = client.actor_vitals().ok_or("C08 poison baseline vitals absent")?.health;
    let started = tokio::time::Instant::now();
    let until = started + Duration::from_secs(15);
    let mut sampled_expected_tick = false;
    let mut wire = Vec::new();
    let mut damage = 0_u64;
    let spider_id = spider.identity.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let source = format!("source=creature:{spider_id}");
    let applied_us = spider_poison_application(client, spider, &source, prior_applications)?;
    let prior_heals = c08_timing_receipts(client, "qualification_health_regeneration")?.len();
    let session = client.join_snapshot().game_session_id;
    loop {
        for event in client.take_events() {
            let SessionEvent::AnalyserAttributedFacts(delta) = event else {
                continue;
            };
            if delta.server_sequence <= after {
                continue;
            }
            for fact in &delta.value {
                let AnalyserFact::DamageInput { value, .. } = fact.fact else {
                    continue;
                };
                let amount = value.get();
                if poison_tick_fact(fact) {
                    wire.push((delta.server_sequence, amount));
                } else if !authored_spider_melee(fact, spider) {
                    return Err(format!("C08 unexpected damage at {stage}: {fact:?}").into());
                }
                damage = damage.checked_add(u64::from(amount)).ok_or("C08 damage overflow")?;
            }
        }
        if let Some(&(sequence, _)) = wire.last() {
            let receipts = c08_timing_receipts(client, "qualification_poison_tick")?;
            let receipts = receipts.get(prior_ticks..).ok_or("C08 poison tick receipts disappeared")?;
            if reconcile_poison_batch(session, &source, applied_us, receipts, &wire)? {
                let heals = c08_timing_receipts(client, "qualification_health_regeneration")?;
                let recovered = heals[prior_heals..].iter()
                    .try_fold(0_u64, |total, line| -> TestResult<u64> {
                        let before = timing_field(line, "before")?;
                        let after = timing_field(line, "after")?;
                        total.checked_add(after.checked_sub(before).ok_or("C08 reversed regeneration receipt")?)
                            .ok_or_else(|| "C08 regeneration overflow".into())
                    })?;
                let after_hp = client.actor_vitals().ok_or("C08 poison vitals absent")?.health;
                if u64::from(before_hp).checked_add(recovered).and_then(|health| health.checked_sub(damage))
                    == Some(u64::from(after_hp))
                {
                    for receipt in receipts {
                        evidence(&format!("C08_POISON_TICK stage={stage} condition_server_sequence={after} wire={wire:?} hp={before_hp}->{after_hp} {receipt}"));
                    }
                    return Ok((after, sequence));
                }
            }
        }
        if tokio::time::Instant::now() >= until {
            let after_hp = client.actor_vitals().map(|vitals| vitals.health);
            let position = client.world_spatial().actor_position;
            let (sequence, remaining) = poison_observation(client).await?;
            report_condition_receipt(client, sequence)?;
            return Err(format!(
                "step={stage} observed=unreconciled-poison position={position:?} condition_server_sequence={after} final_condition_server_sequence={sequence} hp={before_hp}->{after_hp:?} remaining_ms={remaining:?} damage={damage} poison_wire={wire:?}"
            ).into());
        }
        if !sampled_expected_tick && started.elapsed() >= Duration::from_secs(4) {
            let (sequence, remaining) = poison_observation(client).await?;
            report_condition_receipt(client, sequence)?;
            evidence(&format!(
                "C08_EXPECTED_TICK_SAMPLE stage={stage} session={session:?} server_sequence={sequence} poison_remaining_ms={remaining:?}"
            ));
            sampled_expected_tick = true;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn antidote(client: &mut DevClientSession) -> TestResult<(NonZeroU32, u32)> {
    use oteryn_protocol_oteryn::actor_spell_catalog as wire;
    let snapshot = client
        .session_mut()
        .gated_snapshot(wire::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("step dispel: served spell catalogue snapshot absent")?;
    let entries = wire::decode_catalog(&snapshot.payload)
        .map_err(|error| format!("step dispel: catalogue decode: {error:?}"))?;
    let entry = entries
        .iter()
        .find(|entry| entry.words == "exana pox")
        .ok_or("step dispel: exana pox absent from served catalogue")?;
    if !entry.available {
        return Err(format!("step=dispel-eligibility observed=exana-pox-unavailable required-level={} learned={} need=player-earned-antidote-eligibility", entry.level, entry.learned).into());
    }
    Ok((
        NonZeroU32::new(entry.cast_index).ok_or("step dispel: zero cast index")?,
        entry.mana,
    ))
}

pub(super) fn c08_timing_receipts(client: &DevClientSession, event: &str) -> TestResult<Vec<String>> {
    use std::io::BufRead;

    let session = format!("session={}", uuid_text(client.join_snapshot().game_session_id.as_bytes()));
    let event = format!("event={event}");
    let mut receipts = Vec::new();
    for line in std::io::BufReader::new(std::fs::File::open(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?).lines() {
        let line = line?;
        let fields = line.split_whitespace();
        if fields.clone().any(|field| field == event) && fields.clone().any(|field| field == session) {
            receipts.push(line);
        }
    }
    Ok(receipts)
}

pub(super) fn timing_field(line: &str, name: &str) -> TestResult<u64> {
    let prefix = format!("{name}=");
    Ok(line.split_whitespace()
        .find_map(|field| field.strip_prefix(&prefix))
        .ok_or_else(|| format!("C08 timestamp {name} absent in {line}"))?
        .parse()?)
}

fn verify_combat_lock(client: &DevClientSession, retry_after_ms: u32) -> TestResult {
    // Donor 4432603b, ATTACK0 decision §2, line 102.
    const PVE_LOCK_US: u64 = 60_000_000;
    let samples = c08_timing_receipts(client, "qualification_combat_logout")?;
    let [sample] = samples.as_slice() else {
        return Err(format!("C08 expected one live logout sample, got {samples:?}").into());
    };
    let sampled = timing_field(sample, "sampled_us")?;
    let until = timing_field(sample, "lock_until_us")?;
    let mut latest_hit = None;
    for hit in c08_timing_receipts(client, "qualification_combat_hit")? {
        let at = timing_field(&hit, "hit_us")?;
        if at <= sampled && latest_hit.as_ref().is_none_or(|(latest, _)| at >= *latest) {
            latest_hit = Some((at, hit));
        }
    }
    let (hit_us, hit) = latest_hit.ok_or("C08 missing hit before combat-logout sample")?;
    if hit_us.checked_add(PVE_LOCK_US) != Some(until)
        || timing_field(&hit, "lock_until_us")? != until
        || until.checked_sub(sampled).filter(|left| *left > 0).map(|left| left.div_ceil(1_000)) != Some(u64::from(retry_after_ms))
    {
        return Err(format!("C08 combat lock disagreed with server timestamps: {hit}; {sample}; retry_after_ms={retry_after_ms}").into());
    }
    evidence(&format!("C08_COMBAT_LOCK {hit}; {sample}; retry_after_ms={retry_after_ms}"));
    Ok(())
}

pub(super) async fn cast_c08_cure(
    client: &mut DevClientSession,
    spell: NonZeroU32,
) -> TestResult<oteryn_dev_client::native_session::CastOutcome> {
    use oteryn_dev_client::client_runtime::spell::{SpellFeedback, cast_selected};

    let mut feedback = SpellFeedback::default();
    let cast = cast_selected(client.session_mut(), &mut feedback, spell, false).await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != SpellCastDisposition::Cast
        || feedback.text() != Some("Spell cast")
    {
        return Err(format!("C08 Cure Poison cast refused: {cast:?}, feedback={:?}", feedback.text()).into());
    }
    // Donor 0697a2ce, instant-cure_poison/spell.json:33 and :37.
    const CURE_COOLDOWN_US: u64 = 6_000_000;
    const HEALING_COOLDOWN_US: u64 = 1_000_000;
    let receipts = c08_timing_receipts(client, "qualification_cure_cooldown")?;
    let [receipt] = receipts.as_slice() else {
        return Err(format!("C08 expected one live cure cooldown receipt, got {receipts:?}").into());
    };
    let cast_at = timing_field(receipt, "cast_us")?;
    if timing_field(receipt, "command_id")? != cast.command_id
        || timing_field(receipt, "spell_ready_us")?.checked_sub(cast_at) != Some(CURE_COOLDOWN_US)
        || timing_field(receipt, "healing_ready_us")?.checked_sub(cast_at) != Some(HEALING_COOLDOWN_US)
    {
        return Err(format!("C08 unexpected cooldown for cast {cast:?}: {receipt}").into());
    }
    evidence(&format!("C08_COOLDOWN {receipt}"));
    Ok(cast)
}

fn remove_c08_durable_stack(items: &mut Vec<String>, key: &str, quantity: u64) -> TestResult<serde_json::Value> {
    let mut matches = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let fields: serde_json::Value = serde_json::from_str(item)?;
        if fields[4].as_str() == Some(key) {
            if fields[2].as_str() != Some("backpack-entry") || fields[6].as_u64() != Some(quantity) {
                return Err(format!("C08 durable stack has incorrect placement or quantity: {fields}").into());
            }
            matches.push((index, fields));
        }
    }
    let [(index, fields)] = matches.as_slice() else {
        return Err(format!("C08 expected one durable stack for {key}, got {matches:?}").into());
    };
    items.remove(*index);
    Ok(fields.clone())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let (account, mut client) = character_prep::connect_c08(clients, 0xc8, "Poison Cure Caster")
        .await
        .map_err(|error| admission_error("initial-admission", error))?;
    c08_wait_first_capacity(&mut client).await?;
    let dedicated = account.clients(clients);
    let gold = provisioning::item_reference(&provisioning::item_index()?, 3031)?;
    let mut before = c08_durable_items(&dedicated).await?;
    let mut starter = remove_c08_durable_stack(&mut before, "oteryn:item.tibia.i3031", u64::from(STARTER_GOLD))?;
    check_bread_funds(&mut client, &dedicated, STARTER_GOLD).await?;
    let bread = buy_bread(&mut client, world, &metadata.npcs, gold, row).await?;
    check_bread_funds(&mut client, &dedicated, GOLD_AFTER_BREAD).await?;
    let original_items = c08_item_observation(&mut client, Some(bread.item_definition_ref))?;
    let mut durable_items = c08_durable_items(&dedicated).await?;
    remove_c08_durable_stack(&mut durable_items, "oteryn:item.tibia.i3600", 1)?;
    let mut collateral = durable_items.clone();
    let remaining = remove_c08_durable_stack(&mut collateral, "oteryn:item.tibia.i3031", u64::from(GOLD_AFTER_BREAD))?;
    starter[6] = serde_json::Value::from(GOLD_AFTER_BREAD);
    if collateral != before || remaining != starter {
        return Err("C08 Bread purchase changed unrelated durable inventory or gold identity".into());
    }
    if poison_status(&mut client).await? {
        return Err("C08 first exposure started with pre-existing poison".into());
    }
    let before_exposure = (
        c08_timing_receipts(&client, "qualification_poison_applied")?.len(),
        c08_timing_receipts(&client, "qualification_poison_tick")?.len(),
    );
    let spider = travel_to_poison_spider(&mut client, world, &metadata.spawns, None).await?;
    let damage = poison(&mut client, spider, "first-exposure", before_exposure).await?;
    row.pass(damage);

    let before_refusal = client
        .actor_vitals()
        .copied()
        .ok_or("step=logout-refusal observed=no-vitals")?;
    let position_before_refusal = client.world_spatial().actor_position;
    let session_before_refusal = client.join_snapshot().game_session_id;
    let initial_refusal = client.session_mut().logout().await?;
    evidence(&format!("C08_COMBAT_LOGOUT_REPLY {initial_refusal:?}"));
    let Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { retry_after_ms }) = initial_refusal.result else {
        return Err(format!("C08 combat logout did not return InFight: {initial_refusal:?}").into());
    };
    if initial_refusal.status != CommandStatus::Rejected
        || client.actor_vitals() != Some(&before_refusal)
        || client.world_spatial().actor_position != position_before_refusal
        || client.join_snapshot().game_session_id != session_before_refusal
        || !poison_status(&mut client).await?
    {
        return Err(format!(
            "step=logout-refusal observed={initial_refusal:?} need=InFight-during-poison-combat"
        )
        .into());
    }
    verify_combat_lock(&client, retry_after_ms)?;

    let (spell, mana_cost) = antidote(&mut client)?;
    let dispel_site = walk_to_c08_isolated_site(&mut client, world, &metadata.spawns, "dispel").await?;
    let (active_sequence, remaining) = poison_observation(&mut client).await?;
    let active_ts = report_condition_receipt(&client, active_sequence)?;
    let remaining = remaining.ok_or(
        "step=dispel observed=poison-expired-before-cast need=live-poison-at-isolated-site",
    )?;
    if remaining <= 0 {
        return Err("step=dispel observed=poison-near-natural-expiry-before-cast".into());
    }
    let before = *client.actor_vitals().ok_or("step dispel: vitals absent")?;
    let before_sequence = client.last_server_sequence();
    client.take_events();
    let cast = cast_c08_cure(&mut client, spell).await?;
    let clean_until = tokio::time::Instant::now() + Duration::from_secs(15);
    let Some(committed) = cast.actor_vitals_delta.as_ref().filter(|delta| {
        cast.status == CommandStatus::Accepted
            && cast.disposition == SpellCastDisposition::Cast
            && delta.server_sequence > cast.result_server_sequence
            && client.actor_vitals() == Some(&delta.value)
    }) else {
        return Err(format!("step=dispel observed=no-correlated-cast-receipt reply={cast:?}").into());
    };
    let cast_events = client.take_events();
    let (_, before) = super::client_row_c08::precast_vitals(
        (before_sequence, before), cast.result_server_sequence, &cast_events,
    )?;
    if damage_after(cast_events, cast.result_server_sequence) {
        return Err("C08 took damage between the accepted cure and its vitals publication".into());
    }
    super::client_row_c08::verify_cure_vitals(before, committed.value, mana_cost)?;
    let mana = before.mana;
    let mana_after = committed.value.mana;
    let (cleared_sequence, poison_after_cast) = poison_observation(&mut client).await?;
    let clear_ts = report_condition_receipt(&client, cleared_sequence)?;
    let elapsed = Duration::from_millis(clear_ts.checked_sub(active_ts).ok_or("C08 reversed cure timestamps")?);
    if cleared_sequence <= committed.server_sequence || poison_after_cast.is_some() || !poison_survived_window(remaining, elapsed) {
        return Err(format!("step=dispel observed=poison-active-or-natural-expiry-possible remaining_ms={remaining} elapsed={:?}", elapsed).into());
    }
    loop {
        require_isolated_poison_site(&mut client, dispel_site, "dispel")?;
        if damage_after(client.take_events(), cast.result_server_sequence) {
            return Err(
                "step=dispel observed=post-cast-poison-tick need=immediate-tick-cessation".into(),
            );
        }
        if tokio::time::Instant::now() >= clean_until {
            break;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    if poison_status(&mut client).await?
        || damage_after(client.take_events(), cast.result_server_sequence)
    {
        return Err("step=dispel observed=poison-or-tick-returned-during-observation".into());
    }
    row.pass((cast.disposition, mana, mana_after));
    row.pass(initial_refusal.result);
    evidence(&format!(
        "C08_RETREAT_PRESTEP session={:?} cast_server_sequence={} vitals_server_sequence={} cleared_server_sequence={cleared_sequence} last_server_sequence={}",
        client.join_snapshot().game_session_id,
        cast.result_server_sequence,
        committed.server_sequence,
        client.last_server_sequence()
    ));

    require_isolated_poison_site(&mut client, dispel_site, "regeneration")?;
    eat_bread(&mut client, bread, row).await?;
    if c08_item_observation(&mut client, None)? != original_items || c08_durable_items(&dedicated).await? != durable_items {
        return Err("C08 Bread did not restore the original carried inventory".into());
    }
    let health = fed_regeneration(&mut client).await?;
    require_isolated_poison_site(&mut client, dispel_site, "regeneration")?;
    row.pass(health);

    if poison_status(&mut client).await? {
        return Err("C08 second exposure started with pre-existing poison".into());
    }
    let before_exposure = (
        c08_timing_receipts(&client, "qualification_poison_applied")?.len(),
        c08_timing_receipts(&client, "qualification_poison_tick")?.len(),
    );
    let aggressor = travel_to_poison_spider(&mut client, world, &metadata.spawns, None).await?;
    let second = poison(&mut client, aggressor, "second-exposure", before_exposure).await?;
    // Keep the real condition live through the combat timer and logout by
    // taking a short outdoor retreat, where the logout route is still legal.
    let persistence_site = walk_to_c08_isolated_site(
        &mut client, world, &metadata.spawns, "persistence-retreat",
    ).await?;
    let old_session = client.join_snapshot().game_session_id;
    let saved_position = client.world_spatial().actor_position;
    if tile(saved_position)? == TOWN {
        return Err("C08 persistence logout position equals the default town entry".into());
    }
    wait_for_c08_logout(&mut client, Some(aggressor)).await?;
    require_isolated_poison_site(&mut client, persistence_site, "persistence-retreat")?;
    let in_fight = client
        .session_mut()
        .combat_state()
        .ok_or("C08 combat state absent")?
        .in_fight;
    let (saved_sequence, saved_remaining) = poison_observation(&mut client).await?;
    let saved_ts = report_condition_receipt(&client, saved_sequence)?;
    let saved_remaining = saved_remaining
        .filter(|remaining| *remaining > 0)
        .ok_or("step=poison-persistence observed=no-finite-live-poison-at-save")?;
    evidence(&format!(
        "C08_PERSISTENCE_PRELOGOUT position={saved_position:?} remaining_ms={saved_remaining} in_fight={in_fight}"
    ));
    harness_support::asserted_logout(&mut client).await?;
    drop(client);
    let snapshot = c08_saved_conditions(&dedicated).await?;
    let saved_schedule = c08_saved_poison(&snapshot)?.ok_or("C08 durable poison schedule absent")?;
    let mut client = connect_character(&dedicated, 0xc9, 0)
        .await
        .map_err(|error| admission_error("fresh-admission", error))?;
    if client.join_snapshot().game_session_id == old_session {
        return Err("step persistence: fresh admission reused game session".into());
    }
    if client.world_spatial().actor_position != saved_position {
        return Err("step=poison-persistence observed=fresh-admission-position-mismatch".into());
    }
    let restored_health = client.actor_vitals().ok_or("C08 restored vitals absent")?.health;
    verify_saved_actor(&dedicated, &client, saved_position).await?;
    if c08_saved_conditions(&dedicated).await? != snapshot {
        return Err("C08 fresh admission changed the committed condition snapshot".into());
    }
    let admission_sequence = client.last_server_sequence();
    c08_wait_first_capacity(&mut client).await?;
    let receipts = c08_timing_receipts(&client, "qualification_poison_restore")?;
    let [receipt] = receipts.as_slice() else {
        return Err("C08 missing unique owner receipt of restored poison schedule".into());
    };
    verify_restored_schedule(saved_schedule, receipt)?;
    let (restored_sequence, restored) = poison_observation(&mut client).await?;
    let restored_ts = report_condition_receipt(&client, restored_sequence)?;
    let restored = restored
        .ok_or("step=poison-persistence observed=missing-poison-icon-on-fresh-admission need=saved-live-condition")?;
    let epoch = timing_field(receipt, "epoch_us")?;
    let (first_due, last_due, amount) = restored_deadlines(saved_schedule, epoch)?;
    let samples = c08_timing_receipts(&client, "qualification_poison_sample")?;
    let [sample] = samples.as_slice() else {
        return Err("C08 expected one owner timestamp for the first restored poison read".into());
    };
    let sampled = timing_field(sample, "sampled_us")?;
    if sampled >= first_due
        || u64::try_from(restored)? != last_due.checked_sub(sampled)
            .ok_or("C08 restored schedule expired before observation")?.div_ceil(1000)
        || restored_ts < saved_ts
    {
        return Err(format!("C08 restored duration did not match the durable schedule: {receipt}; {sample}").into());
    }
    let tick = resumed_poison_tick(
        &mut client, saved_position, admission_sequence, restored_health, first_due, amount,
    ).await?;
    if c08_item_observation(&mut client, None)? != original_items || c08_durable_items(&dedicated).await? != durable_items {
        return Err("C08 fresh admission changed durable inventory".into());
    }
    check_bread_funds(&mut client, &dedicated, GOLD_AFTER_BREAD).await?;
    wait_for_c08_logout(&mut client, None).await?;
    harness_support::asserted_logout(&mut client).await?;
    row.pass((second, tick, saved_position, saved_remaining, restored));
    Ok(())
}

pub(super) async fn verify_saved_actor(
    clients: &SeamClients<'_>,
    fresh: &DevClientSession,
    expected_position: ActorPosition,
) -> TestResult {
    use sqlx::Connection;

    let position = fresh.world_spatial().actor_position;
    let vitals = fresh
        .actor_vitals()
        .ok_or("C08 fresh admission is missing vitals")?;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let saved: (i32, i32, i16, i64, i64) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor, health::bigint, mana::bigint
           FROM game_character_last_positions
          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut connection)
    .await?;
    let observed = (
        position.x,
        position.y,
        position.floor,
        i64::from(vitals.health),
        i64::from(vitals.mana),
    );
    if expected_position != position || observed != saved {
        return Err(format!("C08 fresh admission disagreed with durable position or vitals: expected={expected_position:?} client={observed:?} durable={saved:?}").into());
    }
    evidence(&format!(
        "C08_DURABLE_ACTOR position={position:?} health={} mana={}",
        vitals.health, vitals.mana
    ));
    Ok(())
}

pub(super) async fn c08_saved_conditions(clients: &SeamClients<'_>) -> TestResult<serde_json::Value> {
    use sqlx::Connection;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT snapshot FROM game_character_condition_snapshots WHERE character_id=encode($1,'hex')::uuid",
    ).bind(clients.characters[0].as_slice()).fetch_one(&mut connection).await?)
}

pub(super) fn c08_saved_poison(snapshot: &serde_json::Value) -> TestResult<Option<&serde_json::Value>> {
    let entries = snapshot["conditions"].as_array().ok_or("C08 durable conditions list missing")?;
    let mut poison = entries.iter().filter(|entry|
        entry["definition"]["values"]["DamageSchedule"]["element"].as_str() == Some("Poison"));
    let first = poison.next();
    if poison.next().is_some() {
        return Err("C08 durable condition store contains duplicate poison schedules".into());
    }
    Ok(first)
}

fn verify_restored_schedule(saved: &serde_json::Value, receipt: &str) -> TestResult {
    let (_, encoded) = receipt.split_once(" condition=")
        .ok_or("C08 restored schedule missing from receipt")?;
    let actual: serde_json::Value = serde_json::from_str(encoded)?;
    if actual != *saved || saved["provenance"]["source_kind"] != "Restored"
        || !saved["provenance"]["source"].is_null()
        || !saved["provenance"]["historical_source"].is_null()
    {
        return Err(format!("C08 restored poison did not preserve the committed schedule and clear attribution: {receipt}").into());
    }
    evidence(&format!("C08_RESTORE_SCHEDULE {receipt}"));
    Ok(())
}

fn restored_deadlines(saved: &serde_json::Value, epoch: u64) -> TestResult<(u64, u64, u32)> {
    let next = saved["next_tick_at"].as_u64().ok_or("C08 saved next tick missing")?;
    let debt = saved["tick_debt_us"].as_u64().ok_or("C08 saved tick debt absent")?;
    let first = epoch.checked_add(next).and_then(|due| due.checked_sub(debt))
        .ok_or("C08 restored first deadline out of range")?;
    let cursor = &saved["scheduled_damage"];
    let at = usize::try_from(cursor["at"].as_u64().ok_or("C08 absent segment index")?)?;
    let left = cursor["left"].as_u64().filter(|count| *count != 0).ok_or("C08 absent remaining tick count")?;
    let segments = cursor["segments"].as_array()
        .and_then(|segments| segments.get(at..)).ok_or("C08 absent remaining damage schedule")?;
    let (current, following) = segments.split_first().ok_or("C08 empty remaining damage schedule")?;
    let amount = u32::try_from(current["amount"].as_u64().ok_or("C08 absent tick amount")?)?;
    const GLOBAL_FALLBACK_SPIDER_INTERVAL_MS: u64 = 4_000;
    if segments.iter().any(|segment| segment["interval_ms"].as_u64() != Some(GLOBAL_FALLBACK_SPIDER_INTERVAL_MS)) {
        return Err("C08 saved poison has an incorrect tick interval".into());
    }
    let count = following.iter().try_fold(left - 1, |total, segment| {
        total.checked_add(segment["count"].as_u64()?)
    }).ok_or("C08 invalid remaining poison tick count")?;
    let last = count.checked_mul(GLOBAL_FALLBACK_SPIDER_INTERVAL_MS * 1000)
        .and_then(|span| first.checked_add(span)).ok_or("C08 restored final deadline out of range")?;
    Ok((first, last, amount))
}

pub(super) async fn wait_for_c08_logout(
    client: &mut DevClientSession,
    aggressor: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let combat = client
            .session_mut()
            .combat_state()
            .ok_or("C08 combat state absent")?;
        let clear = !combat.in_fight && combat.target.is_none();
        let position = client.world_spatial().actor_position;
        let entities = client
            .world_entities()
            .ok_or("C08 logout visibility absent")?;
        let aggressor_near = aggressor
            .and_then(|id| entities.get(&id))
            .is_some_and(|actor| {
                actor.position.floor == position.floor
                    && actor
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(actor.position.y.abs_diff(position.y))
                        <= 8
            });
        if clear && !aggressor_near && !creature_can_interfere(client, position) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C08 combat state did not clear before first logout".into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
}

pub(super) const C08_PRIMARY_SPAWN: TilePos = TilePos { x: 32463, y: 32226, floor: -7 };

pub(super) async fn travel_to_poison_spider(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    observed_spider: Option<(oteryn_dev_client::EntityRef, &mut std::collections::VecDeque<SessionEvent>)>,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let approach = if observed_spider.is_some() {
        // Close to melee range from the northwest without crossing between
        // the south and northeast members of the pack.
        TilePos { x: 32462, y: 32225, floor: -7 }
    } else {
        TilePos { x: 32464, y: 32225, floor: -7 }
    };
    if !world
        .base()
        .tile(approach.x, approach.y, approach.floor)
        .is_some_and(|tile| !tile.protection_zone())
    {
        return Err("C08 authored encounter approach missing or protected".into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = c08_visible_occupants(client);
    let path = route_avoiding(
        world,
        from,
        |at| at == approach,
        |at| !occupied.contains(&at),
    )
    .ok_or("C08 authored Poison Spider approach is unreachable within town route budget")?;
    let (observed_spider, events) = match observed_spider {
        Some((spider, events)) => (Some(spider), Some(events)),
        None => (None, None),
    };
    walk_c08_route(client, world, &path, events).await?;

    let here = client.world_spatial().actor_position;
    let spider = match observed_spider {
        Some(spider) => spider,
        None => c08_spider_at(client, spawns, C08_PRIMARY_SPAWN).await?,
    };
    let visible = client.world_entities().ok_or("C08 visibility absent")?;
    let actor = harness_support::exact_visible_actor(visible.others(), spider, "Poison Spider")?;
    if actor.kind != oteryn_dev_client::EntityKind::Creature {
        return Err("C08 authored actor is not a creature".into());
    }
    if observed_spider.is_some() {
        evidence(&format!("C08_CLIENT_MELEE_SITE player={here:?} primary={spider:?} primary_position={:?}", actor.position));
        if actor.position.floor != here.floor
            || actor.position.x.abs_diff(here.x).max(actor.position.y.abs_diff(here.y)) != 1
        {
            return Err("C08 client approach did not reach the primary spider's melee range".into());
        }
        return Ok(spider);
    }
    // Let this exact aggressive creature close the distance over the wire.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let target = client
            .world_entities()
            .and_then(|entities| entities.get(&spider))
            .ok_or("C08 lost the selected Poison Spider")?
            .position;
        if client.world_spatial().actor_position != here {
            return Err("C08 actor moved while waiting for the Poison Spider".into());
        }
        if target.floor == here.floor
            && target.x.abs_diff(here.x).max(target.y.abs_diff(here.y)) == 1
        {
            return Ok(spider);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C08 selected Poison Spider did not approach: player={here:?} spider={target:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

/// Read the current runtime identity for a source-authored Poison Spider position.
pub(super) async fn c08_spider_at(
    client: &mut DevClientSession,
    spawns: &oteryn_world_bundle::spawn::Table,
    source: TilePos,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let authored = spawns.sources.iter().any(|spawn| {
        spawn.floor == source.floor
            && spawn.points.iter().any(|point| {
                point.x == source.x
                    && point.y == source.y
                    && spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|creature| creature.key == "oteryn:creature.poison_spider")
            })
    });
    if !authored {
        return Err("C08 authored Poison Spider spawn missing".into());
    }
    let origin = spatial_basis::current(client)?.position(source);
    let answer = request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--inspect-spawn",
        format!("{} {} {}", origin.x, origin.y, origin.floor),
    )
    .await?;
    let fields: Vec<_> = answer.split_ascii_whitespace().collect();
    let ["spawn_origin", identity, generation] = fields.as_slice() else {
        return Err("C08 invalid spawn-origin receipt".into());
    };
    Ok(oteryn_dev_client::EntityRef {
        identity: crate::node::operator_files::hex_bytes(identity)
            .map_err(|_| "C08 invalid authored-spawn identity")?,
        generation: generation.parse()?,
    })
}

fn c08_visible_occupants(client: &DevClientSession) -> std::collections::BTreeSet<TilePos> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
        .filter(|actor| {
            matches!(
                actor.kind,
                oteryn_dev_client::EntityKind::Creature
                    | oteryn_dev_client::EntityKind::Npc
                    | oteryn_dev_client::EntityKind::Player
            )
        })
        .filter_map(|actor| tile(actor.position).ok())
        .collect()
}

pub(super) async fn walk_c08(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    walk_c08_route(client, world, path, None).await
}

async fn walk_c08_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    mut combat_events: Option<&mut std::collections::VecDeque<SessionEvent>>,
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("C08 route landing absent")?;
        let outcome = client.step(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if outcome.disposition != oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
            || outcome.status != CommandStatus::Accepted
        {
            evidence(&format!("C08_STEP_REFUSAL {outcome:?} planned={expected:?} actual={actual:?}"));
        }
        if outcome.disposition == oteryn_protocol_oteryn::world_spatial::StepDisposition::Blocked {
            let occupants = client.world_entities().into_iter().flat_map(|snapshot| snapshot.iter())
                .filter(|entry| tile(entry.position).ok() == Some(expected))
                .map(|entry| entry.entity);
            let occupant = harness_support::route_occupant(actual == from, occupants)?;
            return Err(format!("C08 exact route blocked by {occupant:?}: {outcome:?}").into());
        }
        harness_support::route_step(&outcome, expected, actual)?;
        verdict::Harness::global().progress("walk");
        let events = client.take_events();
        if let Some(combat_events) = combat_events.as_deref_mut() {
            combat_events.extend(events.into_iter().filter(|event| {
                matches!(event, SessionEvent::ActorVitals(_) | SessionEvent::AnalyserAttributedFacts(_))
            }));
        }
    }
    Ok(())
}

fn creature_can_interfere(client: &DevClientSession, at: ActorPosition) -> bool {
    client.world_entities().is_none_or(|entities| {
        entities.iter().any(|entry| {
            entry.entity.identity != *entities.own_identity()
                && matches!(
                    entry.kind,
                    oteryn_dev_client::EntityKind::Creature | oteryn_dev_client::EntityKind::Player
                )
                && entry.position.floor == at.floor
                && entry
                    .position
                    .x
                    .abs_diff(at.x)
                    .max(entry.position.y.abs_diff(at.y))
                    <= 8
        })
    })
}

pub(super) fn require_isolated_poison_site(
    client: &mut DevClientSession,
    site: ActorPosition,
    stage: &str,
) -> TestResult {
    let unsafe_actors = creature_can_interfere(client, site);
    let actual = client.world_spatial().actor_position;
    let map = client.session_mut().world_map_snapshot();
    let stack = map
        .as_ref()
        .and_then(|map| map.tiles.iter().find(|tile| tile.position == site))
        .map(|tile| (tile.items.len(), tile.more));
    if unsafe_actors || actual != site || stack != Some((1, false)) {
        return Err(format!(
            "step={stage} observed=unisolated-site site={site:?} actual={actual:?} unsafe_actors={unsafe_actors} stack={stack:?} need=stationary-bare-ground-without-nearby-actors"
        ).into());
    }
    Ok(())
}

pub(super) async fn walk_to_c08_isolated_site(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    stage: &str,
) -> TestResult<ActorPosition> {
    let basis = spatial_basis::current(client)?;
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = c08_visible_occupants(client);
    // Preselect one retreat before walking. The twelve-tile planning clearance
    // gives moving actors room without reducing the live eight-tile isolation check.
    let path = route_avoiding(
        world,
        from,
        |at| {
            at.floor == from.floor && at.x < from.x
                && world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| {
                    !tile.protection_zone() && !tile.no_logout() && tile.ground().is_some() && tile.ids().len() == 1
                })
                && !occupied.iter().any(|actor| {
                    actor.floor == at.floor && actor.x.abs_diff(at.x).max(actor.y.abs_diff(at.y)) <= 12
                })
                && !spawns.sources.iter().any(|source| {
                    source.floor == at.floor && source.points.iter().any(|point| {
                        point.x.abs_diff(at.x).max(point.y.abs_diff(at.y)) <= 12
                    })
                })
        },
        |at| !occupied.contains(&at),
    )
    .ok_or("C08 could not preselect bare retreat ground outside the authored spawn routes")?;
    let planned = path
        .iter()
        .try_fold(from, |at, &direction| destination(world, at, direction))
        .ok_or("C08 planned dispel site missing")?;
    let site = basis.position(planned);
    evidence(&format!(
        "C08_SITE stage={stage} site={site:?} steps={}",
        path.len()
    ));
    walk_c08(client, world, &path).await?;
    require_isolated_poison_site(client, site, stage)?;
    Ok(site)
}

async fn resumed_poison_tick(
    client: &mut DevClientSession,
    site: ActorPosition,
    after: u64,
    before: u32,
    expected_due: u64,
    expected_damage: u32,
) -> TestResult<(u64, u32, u32)> {
    require_poison_attribution(client)?;
    require_isolated_poison_site(client, site, "poison-persistence")?;
    let mut health = before;
    let started = tokio::time::Instant::now();
    let deadline = started + Duration::from_secs(15);
    let mut sampled_expected_tick = false;
    let mut damage = 0_u32;
    let mut damage_sequence = None;
    loop {
        require_isolated_poison_site(client, site, "poison-persistence")?;
        for event in client.take_events() {
            match event {
                SessionEvent::ActorVitals(delta) if delta.server_sequence > after => {
                    if delta.value.health > health {
                        return Err("C08 health recovered during restored poison verification".into());
                    }
                    health = delta.value.health;
                }
                SessionEvent::AnalyserAttributedFacts(delta) if delta.server_sequence > after => {
                    for fact in &delta.value {
                        if matches!(fact.fact, oteryn_protocol_oteryn::analyser::AnalyserFact::DamageInput { .. }) {
                            let amount = restored_poison_amount(fact).ok_or_else(|| {
                                format!("C08 unexpected damage during restored poison verification: {fact:?}")
                            })?;
                            damage = damage.checked_add(amount).ok_or("C08 restored poison damage overflow")?;
                            damage_sequence = Some(delta.server_sequence);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(sequence) = damage_sequence
            && before.checked_sub(damage) == Some(health)
        {
            let receipts = c08_timing_receipts(client, "qualification_poison_tick")?;
            let [receipt] = receipts.as_slice() else {
                return Err("C08 expected exactly one restored poison tick receipt".into());
            };
            let session = client.join_snapshot().game_session_id;
            use harness_support::{DamageKey, DamageValue, ServerDamageEvidence};
            harness_support::server_damage_oracle(
                DamageKey::ConditionTick { session, due_us: expected_due },
                DamageValue::Hit(u64::from(damage)),
                &[ServerDamageEvidence {
                    key: DamageKey::ConditionTick { session, due_us: timing_field(receipt, "due_us")? },
                    value: DamageValue::Hit(timing_field(receipt, "amount")?),
                }],
            )?;
            if damage != expected_damage
                || !receipt.split_whitespace().any(|field| field == "source=none")
            {
                return Err(format!("C08 restored tick disagreed with saved amount or deadline: {receipt}").into());
            }
            return Ok((sequence, before, health));
        }
        if tokio::time::Instant::now() >= deadline {
            let (sequence, _) = poison_observation(client).await?;
            report_condition_receipt(client, sequence)?;
            return Err(format!("C08 restored poison did not yield matching unowned Earth damage and HP change: damage={damage} health={before}->{health}").into());
        }
        if !sampled_expected_tick && started.elapsed() >= Duration::from_secs(4) {
            let (sequence, _) = poison_observation(client).await?;
            report_condition_receipt(client, sequence)?;
            sampled_expected_tick = true;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn restored_poison_amount(fact: &oteryn_protocol_oteryn::analyser::AttributedFact) -> Option<u32> {
    use oteryn_protocol_oteryn::{
        analyser::{AnalyserDamageSource, AnalyserFact},
        damage_element::DamageElement,
    };
    // Crystal serializes the damage list and leaves out ConditionDamage::owner.
    let AnalyserFact::DamageInput {
        value,
        element: DamageElement::Earth,
        source: AnalyserDamageSource::None,
    } = fact.fact
    else {
        return None;
    };
    fact.attacker.is_none().then_some(value.get())
}

pub(super) fn poison_tick_fact(fact: &oteryn_protocol_oteryn::analyser::AttributedFact) -> bool {
    use oteryn_protocol_oteryn::{
        analyser::{AnalyserDamageSource, AnalyserFact},
        damage_element::DamageElement,
    };
    fact.attacker.is_none()
        && matches!(
            fact.fact,
            AnalyserFact::DamageInput {
                element: DamageElement::Earth,
                source: AnalyserDamageSource::Creature(None),
                ..
            }
        )
}

fn poison_survived_window(remaining: i64, elapsed: Duration) -> bool {
    remaining == -1
        || u64::try_from(remaining)
            .is_ok_and(|ms| elapsed + Duration::from_millis(1) < Duration::from_millis(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c08_reconciles_batched_poison_without_allowing_extra_or_substituted_damage() -> TestResult {
        let session = oteryn_protocol_oteryn::GameSessionId::decode(&[
            1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])?;
        let receipts = [
            "source=creature:one due_us=5000000 processed_us=5000000 amount=2".to_owned(),
            "source=creature:one due_us=9000000 processed_us=9000000 amount=1".to_owned(),
        ];
        assert!(!reconcile_poison_batch(session, "source=creature:one", 1_000_000, &receipts, &[(12, 2)])?);
        assert!(reconcile_poison_batch(session, "source=creature:one", 1_000_000, &receipts, &[(12, 2), (12, 1)])?);
        assert!(reconcile_poison_batch(session, "source=creature:one", 999_999, &receipts, &[(12, 2), (12, 1)]).is_err());
        assert!(reconcile_poison_batch(session, "source=creature:one", 1_000_000, &receipts, &[(12, 2), (12, 2)]).is_err());
        assert!(reconcile_poison_batch(session, "source=creature:two", 1_000_000, &receipts, &[(12, 2), (12, 1)]).is_err());
        assert!(reconcile_poison_batch(session, "source=creature:one", 1_000_000, &receipts, &[(12, 2), (12, 1), (13, 1)]).is_err());
        Ok(())
    }

    #[test]
    fn rejects_unattributed_or_off_cadence_regeneration() -> TestResult {
        let first = "event=qualification_health_regeneration owner_us=1000000 before=100 after=101 period_ms=3000 fed=true resting=false".to_owned();
        let second = "event=qualification_health_regeneration owner_us=4000000 before=101 after=102 period_ms=3000 fed=true resting=false".to_owned();
        verify_fed_regeneration(&[first.clone(), second.clone()], [100, 101, 102])?;
        assert!(verify_fed_regeneration(&[first.clone(), second.replace("4000000", "4000001")], [100, 101, 102]).is_err());
        assert!(verify_fed_regeneration(&[first, second.replace("fed=true", "fed=false")], [100, 101, 102]).is_err());
        Ok(())
    }

    #[test]
    fn rejects_altered_restored_poison_cursor() -> TestResult {
        let saved = serde_json::json!({
            "provenance": {"source_kind": "Restored", "source": null, "historical_source": null},
            "next_tick_at": 2000,
            "scheduled_damage": {"remaining": 7}
        });
        verify_restored_schedule(&saved, &format!("event=restore condition={saved}"))?;
        let mut altered = saved.clone();
        altered["next_tick_at"] = 2001.into();
        assert!(verify_restored_schedule(&saved, &format!("event=restore condition={altered}")).is_err());
        let mut altered = saved.clone();
        altered["scheduled_damage"]["remaining"] = 6.into();
        assert!(verify_restored_schedule(&saved, &format!("event=restore condition={altered}")).is_err());
        Ok(())
    }

    #[test]
    fn restored_poison_requires_earth_and_no_live_source() {
        use oteryn_protocol_oteryn::{
            analyser::{AnalyserDamageSource, AnalyserFact, AttributedFact},
            damage_element::DamageElement,
        };
        let fact = |element, source, attacker| AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: NonZeroU32::MIN,
                element,
                source,
            },
            attacker,
        };
        assert_eq!(
            restored_poison_amount(&fact(
                DamageElement::Earth,
                AnalyserDamageSource::None,
                None
            )),
            Some(1)
        );
        assert_eq!(
            restored_poison_amount(&fact(
                DamageElement::Earth,
                AnalyserDamageSource::Creature(None),
                None
            )),
            None
        );
        assert_eq!(
            restored_poison_amount(&fact(
                DamageElement::Physical,
                AnalyserDamageSource::None,
                None
            )),
            None
        );
        let source = oteryn_dev_client::EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        assert_eq!(
            restored_poison_amount(&fact(
                DamageElement::Earth,
                AnalyserDamageSource::None,
                Some(source)
            )),
            None
        );
    }

    #[test]
    fn restored_deadline_requires_exact_poison_cadence() -> TestResult {
        let mut saved = serde_json::json!({
            "next_tick_at": 500_000,
            "tick_debt_us": 0,
            "scheduled_damage": {"at": 0, "left": 2, "segments": [
                {"count": 2, "amount": 2, "interval_ms": 4000},
                {"count": 1, "amount": 1, "interval_ms": 4000}
            ]}
        });
        assert_eq!(restored_deadlines(&saved, 1_000_000)?, (1_500_000, 9_500_000, 2));
        saved["scheduled_damage"]["segments"][1]["interval_ms"] = 4001.into();
        assert!(restored_deadlines(&saved, 1_000_000).is_err());
        Ok(())
    }

    #[test]
    fn second_review_c08_rejects_false_evidence() {
        assert!(poison_survived_window(300, Duration::from_millis(100)));
        assert!(!poison_survived_window(100, Duration::from_millis(100)));
        assert!(!poison_survived_window(1, Duration::from_millis(20)));
    }

    #[test]
    fn dispel_window_detects_residual_tick_in_first_post_cast_batch() {
        use oteryn_dev_client::AppliedDelta;
        use oteryn_protocol_oteryn::{
            analyser::{AnalyserDamageSource, AnalyserFact, AttributedFact},
            damage_element::DamageElement,
        };
        let tick = |server_sequence| {
            SessionEvent::AnalyserAttributedFacts(AppliedDelta {
                server_sequence,
                base_revision: 0,
                new_revision: 1,
                value: vec![AttributedFact {
                    fact: AnalyserFact::DamageInput {
                        value: NonZeroU32::MIN,
                        element: DamageElement::Earth,
                        source: AnalyserDamageSource::Creature(None),
                    },
                    attacker: None,
                }],
            })
        };
        assert_eq!(poison_tick_sequence(vec![tick(9), tick(11)], 10), Some(11));
        assert_eq!(poison_tick_sequence(vec![tick(9), tick(10)], 10), None);
        assert!(damage_after(vec![tick(9), tick(11)], 10));
        assert!(!damage_after(vec![tick(9), tick(10)], 10));
    }

    #[test]
    fn independent_review_c08_rejects_unproven_evidence() {
        use oteryn_protocol_oteryn::{
            analyser::{AnalyserDamageSource, AnalyserFact, AttributedFact},
            damage_element::DamageElement,
        };
        let value = std::num::NonZeroU32::MIN;
        let hit = |element, source| AttributedFact {
            fact: AnalyserFact::DamageInput {
                value,
                element,
                source,
            },
            attacker: None,
        };
        assert!(!poison_tick_fact(&hit(
            DamageElement::Physical,
            AnalyserDamageSource::Creature(None)
        )));
        assert!(!poison_tick_fact(&hit(
            DamageElement::Earth,
            AnalyserDamageSource::None
        )));
        assert!(poison_tick_fact(&hit(
            DamageElement::Earth,
            AnalyserDamageSource::Creature(None)
        )));
    }

    use oteryn_protocol_oteryn::condition_status::{ActiveCondition, ConditionStatus};

    #[test]
    fn burning_does_not_prove_poison() {
        let mut status = ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 2,
                sub_id: 0,
                remaining_ms: 1000,
            }],
        };
        assert!(poison_duration(&status).is_none());
        status.conditions[0].icon = 1;
        assert!(poison_duration(&status).is_some());
    }
}
