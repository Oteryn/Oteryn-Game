//! G15 analyser item and party hunt queries (capability 10, commands 734 and 735).
//! Form a party through live invitation and membership commands, then check the
//! item catalogue against Tibia's currency denominations. Consume one supply and
//! earn one guaranteed loot item before comparing both viewers' accounts with
//! missing, explicit zero and distinct nonzero price overrides. Use both member
//! handles, disband, then check the logout and durable inventory on fresh admission.

use super::*;
use oteryn_dev_client::client_runtime::party::party::{PartyDisposition, PartyIntent};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
use oteryn_protocol_oteryn::{analyser_catalogue as items, analyser_party as hunt};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "analyser-item-and-party-queries-validated".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G15.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G15 refusal command={command} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    Ok(reply)
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let reply = send(client, capability, command, payload).await?;
    if reply.status != CommandStatus::Accepted || reply.payload.is_empty() {
        return Err(format!(
            "step=command-{command} expected=populated-accepted-reply observed={reply:?}"
        )
        .into());
    }
    Ok(reply.payload)
}

fn check_quiet_events(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::AnalyserFacts(_)
                | SessionEvent::AnalyserAttributedFacts(_)
                | SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!("unexpected accounting or inventory frame: {event:?}").into());
        }
    }
    Ok(())
}

async fn close(client: &mut DevClientSession, url: &str) -> TestResult {
    if client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.target.is_some())
    {
        let cleared = client.session_mut().attack_target(None).await?;
        if cleared.status != CommandStatus::Accepted
            || cleared.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        {
            return Err(format!("logout precondition clear-target refused: {cleared:?}").into());
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    verdict::Harness::global().bounded_wait(deadline, "G15 combat lock expiry");
    loop {
        check_quiet_events(client)?;
        let state = client
            .session_mut()
            .combat_state()
            .ok_or("logout requires an observed combat-state snapshot")?;
        if state.target.is_none() && !state.in_fight {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("logout combat lock did not clear: {state:?}").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    harness_support::asserted_logout(client, url).await?;
    check_quiet_events(client)
}

const ANALYSER: u32 = 10;
// TibiaWiki/Fandom: Gold Coin, Platinum Coin, Crystal Coin and Mana Potion.
const CATALOGUE: [(u32, &str, u64); 4] = [
    (3031, "gold coin", 1),
    (3035, "platinum coin", 100),
    (3043, "crystal coin", 10_000),
    (268, "mana potion", 0),
];

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=admit observed=no-entity-view")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "step=admit observed=own-entity-absent".into())
}

fn seen(client: &DevClientSession, target: EntityRef) -> bool {
    client
        .world_entities()
        .is_some_and(|entities| entities.iter().any(|entry| entry.entity == target))
}

async fn pump(a: &mut DevClientSession, b: &mut DevClientSession) -> TestResult {
    a.service_liveness(Duration::from_millis(25)).await?;
    b.service_liveness(Duration::from_millis(25)).await?;
    check_quiet_events(a)?;
    check_quiet_events(b)?;
    Ok(())
}

/// Stages the peers once and requires both live entity views to contain the other player.
async fn see_each_other(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<EntityRef> {
    let leader = own(a)?;
    let target = own(b)?;
    let from = tile(a.world_spatial().actor_position)?;
    let peer = tile(b.world_spatial().actor_position)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let path = route(world, from, |at| {
        at.floor == peer.floor
            && at != peer
            && at.x.abs_diff(peer.x).max(at.y.abs_diff(peer.y)) <= 1
    })
    .ok_or("step=admit observed=no-route-to-peer")?;
    let (done, mut walking) = tokio::sync::oneshot::channel::<()>();
    // Finish any peer frame in flight before giving the session back to the party journey.
    let (walked, serviced) = tokio::join!(
        async {
            // Dropping the sender also signals completion on the first failed step.
            let _done = done;
            for direction in path {
                harness_support::route_step(a, world, direction).await?;
                verdict::Harness::global().progress("walk");
                check_quiet_events(a)?;
            }
            TestResult::Ok(())
        },
        async {
            while matches!(
                walking.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                b.service_liveness(Duration::from_millis(25)).await?;
            }
            Ok::<(), oteryn_dev_client::DevClientError>(())
        },
    );
    walked?;
    serviced?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        if seen(a, target) && seen(b, leader) {
            return Ok(target);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "step=admit observed=other-player-not-in-view needed=two-players-in-view".into(),
            );
        }
        pump(a, b).await?;
    }
}

async fn name_of(clients: &SeamClients<'_>, index: usize) -> TestResult<String> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut connection)
    .await?)
}

async fn party(
    client: &mut DevClientSession,
    intent: Option<PartyIntent>,
) -> TestResult<(
    PartyDisposition,
    oteryn_dev_client::client_runtime::party::party::PartyResult,
)> {
    use oteryn_dev_client::client_runtime::party as runtime;
    let command = match intent {
        Some(intent) => {
            runtime::PartyCommand::intent(intent).map_err(|e| format!("step=party encode={e:?}"))?
        }
        None => runtime::PartyCommand::query(),
    };
    let reply = send(
        client,
        runtime::party::CAPABILITY_PARTY_V1,
        command.kind,
        &command.payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=party command={} observed={reply:?}", command.kind).into());
    }
    let result = runtime::party::decode_party_result(&reply.payload)
        .map_err(|e| format!("step=party command={} decode={e:?}", command.kind))?;
    if result.disposition != PartyDisposition::Ok {
        evidence(&format!(
            "G15 refusal command={} command_id={} server_sequence={} disposition={:?}",
            command.kind, reply.command_id, reply.server_sequence, result.disposition
        ));
    }
    Ok((result.disposition, result))
}

fn accounting_matches(
    members: &[hunt::Member],
    roster: &[(&str, u64); 2],
    elapsed: &BTreeMap<u64, u64>,
    supplier: &str,
    price: Option<u64>,
    potion: u32,
    loot: Option<(u32, Option<u64>)>,
) -> bool {
    let [first, second] = members else {
        return false;
    };
    first.handle != 0
        && second.handle != 0
        && first.handle != second.handle
        && roster.iter().all(|(name, handle)| {
            members
                .iter()
                .any(|member| member.name == *name && member.handle == *handle)
        })
        && members.iter().all(|member| {
            let supplied = member.name == supplier;
            let missing_price = supplied && price.is_none();
            let loot = loot.filter(|_| supplied);
            let mut needed = Vec::new();
            if missing_price {
                needed.push(hunt::NeededPrice {
                    item: potion,
                    loot: false,
                    supply: true,
                });
            }
            if let Some((item, None)) = loot {
                needed.push(hunt::NeededPrice {
                    item,
                    loot: true,
                    supply: false,
                });
            }
            elapsed.get(&member.handle) == Some(&member.elapsed_seconds)
                && member.available
                && !member.incomplete
                && member.needed_prices.len() == needed.len()
                && needed
                    .iter()
                    .all(|entry| member.needed_prices.contains(entry))
                && member.supplies == u64::from(supplied)
                && member.supply_cost
                    == if supplied {
                        price.unwrap_or_default()
                    } else {
                        0
                    }
                && member.unpriced_supplies == u64::from(missing_price)
                && member.kills == u64::from(loot.is_some())
                && member.loot_items == u64::from(loot.is_some())
                && member.loot_value == loot.and_then(|(_, value)| value).unwrap_or_default()
                && member.unpriced_loot == u64::from(matches!(loot, Some((_, None))))
                && member.damage == u64::from(loot.is_some())
                && [member.xp, member.raw_xp, member.healing] == [0; 3]
        })
}

fn invitation_handle(
    reply: PartyDisposition,
    view: &oteryn_protocol_oteryn::party::PartyResult,
    inviter: &str,
    now: u64,
    expires: u64,
    lifetime_micros: i64,
) -> Option<u64> {
    let [invite] = view.invitations.as_slice() else {
        return None;
    };
    (reply == PartyDisposition::Ok
        && view.disposition == PartyDisposition::Ok
        && view.members.is_empty()
        && invite.name == inviter
        && invite.expires_at > now
        && invite.expires_at == expires
        && invite.handle != 0
        && lifetime_micros == 300_000_000)
        .then_some(invite.handle)
}

fn catalogue_matches(rows: &[items::ItemInfo], expected: &[items::ItemInfo]) -> bool {
    rows == expected
}

async fn members(
    client: &mut DevClientSession,
    prices: &[hunt::Price],
) -> TestResult<(u64, Vec<hunt::Member>)> {
    let payload = hunt::encode_request(prices)?;
    let reply = send(
        client,
        ANALYSER,
        hunt::COMMAND_TYPE_ANALYSER_PARTY_QUERY,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=party-hunt observed={reply:?}").into());
    }
    Ok((reply.command_id, hunt::decode_reply(&reply.payload)?))
}

fn elapsed_by_member(client: &DevClientSession, command: u64) -> TestResult<BTreeMap<u64, u64>> {
    let path = required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let prefix = format!("QUALIFICATION_ANALYSER_CLOCK session={session} command_id={command} ");
    let mut elapsed = BTreeMap::new();
    for line in std::fs::read_to_string(path)?.lines() {
        let Some(fields) = line.strip_prefix(&prefix) else {
            continue;
        };
        let collected: Vec<_> = fields.split_ascii_whitespace().collect();
        let [handle, started, sampled] = collected.as_slice() else {
            return Err(format!("malformed analyser clock: {line}").into());
        };
        let handle = handle
            .strip_prefix("member_handle=")
            .ok_or("missing member handle")?
            .parse()?;
        let started: i128 = started
            .strip_prefix("started_ns=")
            .ok_or("missing start timestamp")?
            .parse()?;
        let sampled: i128 = sampled
            .strip_prefix("sampled_ns=")
            .ok_or("missing sample timestamp")?
            .parse()?;
        if sampled < started
            || elapsed
                .insert(handle, u64::try_from((sampled - started) / 1_000_000_000)?)
                .is_some()
        {
            return Err(format!("invalid or duplicate analyser clock: {line}").into());
        }
    }
    if elapsed.len() != 2 {
        return Err(
            format!("expected two analyser clocks for command {command}: {elapsed:?}").into(),
        );
    }
    Ok(elapsed)
}

fn compare_relog_inventory(
    actual: &CharacterInventory,
    expected: &CharacterInventory,
) -> TestResult {
    let projection = |entry: &ItemEntry| {
        (
            entry.item_definition_ref,
            entry.count,
            entry.sub_type,
            entry.appearance_id,
        )
    };
    let direct = actual.main_backpack.as_ref().map(projection)
        == expected.main_backpack.as_ref().map(projection)
        && actual
            .entries
            .iter()
            .map(projection)
            .eq(expected.entries.iter().map(projection));
    let equipment = |entry: &oteryn_protocol_oteryn::item_view::EquippedItem| {
        (entry.slot, projection(&entry.item))
    };
    if !direct
        || !actual
            .equipment
            .iter()
            .map(equipment)
            .eq(expected.equipment.iter().map(equipment))
    {
        return Err(
            format!("relog inventory mismatch expected={expected:?} observed={actual:?}").into(),
        );
    }
    Ok(())
}

struct SupplyOutcome {
    inventory: CharacterInventory,
    command: u64,
    published_through: u64,
}

async fn consume_supply(
    client: &mut DevClientSession,
    potion: std::num::NonZeroU32,
    flask: std::num::NonZeroU32,
) -> TestResult<SupplyOutcome> {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::analyser::AnalyserFact;
    let inventory = client.inventory().ok_or("supply inventory absent")?;
    let entry = inventory
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == potion)
        .ok_or("carried mana potion absent")?;
    let handle = entry.handle;
    let mut expected_inventory = inventory.clone();
    let position = expected_inventory
        .entries
        .iter()
        .position(|entry| entry.handle == handle)
        .ok_or("supply handle absent from inventory")?;
    if let Some(remainder) = std::num::NonZeroU32::new(entry.count.get() - 1) {
        expected_inventory.entries[position].count = remainder;
    } else {
        expected_inventory.entries.remove(position);
    }
    let prior_flask = inventory
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == flask)
        .cloned();
    check_quiet_events(client)?;
    let reply = client.use_item(handle).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("step=supply observed={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut supplied = false;
    let mut committed_inventory = None;
    loop {
        for event in client.take_events() {
            let (server_sequence, facts) = match event {
                SessionEvent::AnalyserFacts(delta) => (delta.server_sequence, delta.value),
                SessionEvent::AnalyserAttributedFacts(delta) => (
                    delta.server_sequence,
                    delta.value.into_iter().map(|entry| entry.fact).collect(),
                ),
                SessionEvent::Inventory(delta) => {
                    if committed_inventory.is_some()
                        || delta.server_sequence <= reply.result_server_sequence
                    {
                        return Err(format!(
                            "duplicate or early supply inventory frame: {delta:?}"
                        )
                        .into());
                    }
                    let mut observed = delta.value.clone();
                    if let Some(prior) = &prior_flask {
                        let actual = observed
                            .entries
                            .iter_mut()
                            .find(|item| item.handle == prior.handle)
                            .ok_or("existing flask stack disappeared")?;
                        let expected_count = prior.count.get() + 1;
                        if actual.item_definition_ref != flask
                            || actual.count.get() != expected_count
                        {
                            return Err(format!(
                                "expected one flask in existing stack: {actual:?}"
                            )
                            .into());
                        }
                        actual.count = prior.count;
                    } else {
                        let index = observed
                            .entries
                            .iter()
                            .position(|item| item.item_definition_ref == flask)
                            .ok_or("new flask stack missing")?;
                        let actual = observed.entries.remove(index);
                        if index != expected_inventory.entries.len()
                            || actual.count.get() != 1
                            || actual.sub_type != 0
                        {
                            return Err(format!("expected one new empty flask: {actual:?}").into());
                        }
                    }
                    if observed != expected_inventory {
                        return Err(
                            format!("collateral supply inventory change: {observed:?}").into()
                        );
                    }
                    committed_inventory = Some(delta.value);
                    continue;
                }
                SessionEvent::OpenContainer(_) | SessionEvent::ContainerViews(_) => {
                    return Err(format!("unexpected supply container frame: {event:?}").into());
                }
                _ => continue,
            };
            if supplied
                || server_sequence <= reply.result_server_sequence
                || !matches!(facts.as_slice(), [AnalyserFact::SupplyUsed(item)]
                    if item.item_type == potion && item.count.get() == 1)
            {
                return Err(format!(
                    "unexpected supply accounting frame at {server_sequence}: {facts:?}"
                )
                .into());
            }
            supplied = true;
        }
        if supplied && let Some(inventory) = committed_inventory.take() {
            return Ok(SupplyOutcome {
                inventory,
                command: reply.command_id,
                published_through: client.last_server_sequence(),
            });
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=supply inventory_changed={} notified={supplied}",
                committed_inventory.is_some()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn approach_hunt_tile(a: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let from = tile(a.world_spatial().actor_position)?;
    let own = own(a)?;
    let mut occupied = std::collections::BTreeSet::new();
    for entry in a
        .world_entities()
        .ok_or("hunt approach has no entity view")?
        .iter()
    {
        if entry.entity != own
            && matches!(
                entry.kind,
                EntityKind::Player | EntityKind::Creature | EntityKind::Npc
            )
        {
            occupied.insert(tile(entry.position)?);
        }
    }
    let legal = |at: TilePos| {
        !occupied.contains(&at)
            && world.enterable(at)
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|ground| ground.walkable() && !ground.protection_zone())
    };
    let eligible = |at: TilePos| {
        legal(at)
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .filter_map(|direction| destination(world, at, direction))
            .any(|candidate| {
                candidate.floor == at.floor
                    && u32::from(candidate.x.abs_diff(at.x)) + u32::from(candidate.y.abs_diff(at.y))
                        == 1
                    && legal(candidate)
            })
    };
    let path = route_avoiding(world, from, eligible, |at| !occupied.contains(&at))
        .ok_or("no planned route to a hunting tile with a free adjacent spawn cell")?;
    for direction in path {
        harness_support::route_step(a, world, direction).await?;
        check_quiet_events(a)?;
    }
    let at = tile(a.world_spatial().actor_position)?;
    if !eligible(at) {
        return Err(format!("hunt approach did not reach an eligible tile: {at:?}").into());
    }
    evidence(&format!("G15 hunt placement planned actor_tile={at:?}"));
    Ok(())
}

fn melee_adjacent(actor: TilePos, creature: TilePos) -> bool {
    actor.floor == creature.floor
        && actor
            .x
            .abs_diff(creature.x)
            .max(actor.y.abs_diff(creature.y))
            == 1
}

fn cockroach_tile(
    client: &DevClientSession,
    target: oteryn_dev_client::EntityRef,
) -> TestResult<TilePos> {
    let entities = client
        .world_entities()
        .ok_or("cockroach visibility missing")?;
    tile(harness_support::exact_visible_actor(entities.iter(), target, "Cockroach")?.position)
}

// Tibia Fandom Cockroach: 1 HP, 0 XP, always one Cockroach Leg.
async fn earn_loot(
    a: &mut DevClientSession,
    clients: &SeamClients<'_>,
    leg: std::num::NonZeroU32,
) -> TestResult {
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence};
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact};
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightModes};
    const CREATURE: &str = "oteryn:creature.cockroach";
    let session = uuid_text(a.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session.clone(), CREATURE.to_owned()).await?;
    let target = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=G15 creature={CREATURE} entity={target:?}"
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !seen(a, target) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("exact cockroach did not enter view: {target:?}").into());
        }
        a.service_liveness(Duration::from_millis(50)).await?;
        check_quiet_events(a)?;
    }
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let mode_result = a.session_mut().set_fight_modes(&modes).await?;
    if mode_result.status != CommandStatus::Accepted
        || mode_result.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("cockroach chase mode refused: {mode_result:?}").into());
    }
    check_quiet_events(a)?;
    let from = tile(a.world_spatial().actor_position)?;
    let planned_target = cockroach_tile(a, target)?;
    let world = full_e2ef7::qualification_world(clients)?;
    let path = route_avoiding(
        world,
        from,
        |at| {
            melee_adjacent(at, planned_target)
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|ground| !ground.protection_zone())
        },
        |at| at != planned_target,
    )
    .ok_or("no exact route into cockroach melee range")?;
    for direction in path {
        harness_support::route_step(a, world, direction).await?;
        check_quiet_events(a)?;
    }
    let actor = tile(a.world_spatial().actor_position)?;
    let creature = cockroach_tile(a, target)?;
    if !melee_adjacent(actor, creature) {
        return Err(
            format!("cockroach moved outside melee range: {actor:?} -> {creature:?}").into(),
        );
    }
    evidence(&format!(
        "G15_ATTACK command_id={} session={session} target={target:?} actor={actor:?} creature={creature:?} fixture_reply={answer}",
        a.next_command_id(),
    ));
    let outcome = a.session_mut().attack_target(Some(&target)).await?;
    evidence(&format!("G15_ATTACK_REPLY session={session} {outcome:?}"));
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != AttackIntentDisposition::Ok
    {
        return Err(
            format!("step=cockroach-attack expected=accepted-ok observed={outcome:?}").into(),
        );
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut kills = 0;
    let mut loot = 0;
    let mut damage = 0;
    let mut engaged = false;
    let mut engaged_in_range = false;
    let mut hit = None;
    while !engaged || hit.is_none() || kills == 0 || loot == 0 || damage == 0 || seen(a, target) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=cockroach target={target:?} kills={kills} loot={loot} damage={damage} engaged={engaged} engaged_in_range={engaged_in_range} hit={hit:?}"
            )
            .into());
        }
        for event in a.take_events() {
            let (sequence, facts) = match event {
                SessionEvent::ActorCombatState(delta) => {
                    if delta.server_sequence > outcome.result_server_sequence
                        && delta.value.target == Some(target)
                        && delta.value.modes == modes
                    {
                        if !engaged {
                            let actor = tile(a.world_spatial().actor_position)?;
                            if let Ok(creature) = cockroach_tile(a, target) {
                                engaged_in_range = melee_adjacent(actor, creature);
                                evidence(&format!(
                                    "G15_ATTACK_ENGAGED command_id={} server_sequence={} actor={actor:?} creature={creature:?} in_range={engaged_in_range}",
                                    outcome.command_id, delta.server_sequence,
                                ));
                            }
                        }
                        engaged = true;
                    }
                    continue;
                }
                SessionEvent::AnalyserFacts(delta) => (delta.server_sequence, delta.value),
                SessionEvent::AnalyserAttributedFacts(delta) => (
                    delta.server_sequence,
                    delta.value.into_iter().map(|item| item.fact).collect(),
                ),
                SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_) => {
                    return Err(format!("unexpected inventory during hunt: {event:?}").into());
                }
                _ => continue,
            };
            if sequence <= outcome.result_server_sequence {
                return Err(format!("pre-attack accounting publication: {sequence}").into());
            }
            for fact in facts {
                match fact {
                    AnalyserFact::Kill { .. } if kills == 0 => kills = 1,
                    AnalyserFact::KillLoot {
                        corpse_items,
                        gold: 0,
                        ..
                    } if loot == 0
                        && matches!(corpse_items.as_slice(), [item] if item.item_type == leg && item.count.get() == 1) =>
                    {
                        loot = 1;
                    }
                    AnalyserFact::Impact(AnalyserImpact::Damage { value, .. })
                        if engaged && hit.is_none() =>
                    {
                        damage = value.get();
                        hit = Some(ServerDamageEvidence {
                            key: DamageKey {
                                target,
                                command_id: outcome.command_id,
                                server_sequence: sequence,
                            },
                            value: DamageValue::Hit(u64::from(damage)),
                        });
                    }
                    other => {
                        return Err(format!(
                            "unexpected cockroach accounting fact at {sequence}: {other:?}"
                        )
                        .into());
                    }
                }
            }
        }
        a.service_liveness(Duration::from_millis(50)).await?;
    }
    let hit = hit.ok_or("missing cockroach analyser damage frame")?;
    // Global Cockroach has one HP. The live analyser impact supplies the hit.
    harness_support::server_damage_oracle(
        DamageKey {
            target,
            command_id: outcome.command_id,
            server_sequence: hit.key.server_sequence,
        },
        DamageValue::Hit(1),
        &[hit],
    )?;
    let death = committed_hunt_death(
        a,
        clients,
        Some(clients.characters[0]),
        CREATURE,
        target,
        deadline,
    )
    .await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mint: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity
           FROM game_item_mint_receipts r JOIN game_item_instances i USING (item_instance_id)
          WHERE r.death_world_id=encode($1,'hex')::uuid AND r.death_channel_id=encode($2,'hex')::uuid
            AND r.death_scope_ownership_generation=$3::text::numeric
            AND r.death_actor_local_id=$4 AND r.death_actor_local_generation=$5::text::numeric
          LIMIT 2"
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(clients.scope_generation.to_string())
    .bind(i64::from(death.actor.actor_local_id()))
    .bind(target.generation.to_string())
    .fetch_all(&mut db).await?;
    if mint != [(String::from("oteryn:item.tibia.i7882"), 1)] {
        return Err(format!("step=cockroach exact durable loot mismatch: {mint:?}").into());
    }
    check_quiet_events(a)
}

async fn transfer_leadership(
    client: &mut DevClientSession,
    current_leader: &str,
    successor: &str,
) -> TestResult {
    let (disposition, view) = party(client, None).await?;
    let [first, second] = view.members.as_slice() else {
        return Err(format!("step=transfer-roster observed={view:?}").into());
    };
    if disposition != PartyDisposition::Ok
        || !view.invitations.is_empty()
        || first.handle == 0
        || second.handle == 0
        || first.handle == second.handle
        || !view
            .members
            .iter()
            .any(|entry| entry.name == current_leader && entry.leader)
    {
        return Err(format!("step=transfer-roster observed={view:?}").into());
    }
    let target = view
        .members
        .iter()
        .find(|entry| entry.name == successor && !entry.leader)
        .ok_or_else(|| format!("step=transfer-member expected={successor} observed={view:?}"))?;
    let (disposition, after) =
        party(client, Some(PartyIntent::PassLeadership(target.handle))).await?;
    if disposition != PartyDisposition::Ok
        || !after.invitations.is_empty()
        || after.members.len() != 2
        || !view.members.iter().all(|before| {
            after.members.iter().any(|entry| {
                entry.name == before.name
                    && entry.handle == before.handle
                    && entry.leader != before.leader
            })
        })
    {
        return Err(format!("step=transfer expected={successor} observed={after:?}").into());
    }
    Ok(())
}

async fn body(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    clients: &SeamClients<'_>,
    capture: Option<&oteryn_dev_client::WireCapture>,
) -> TestResult<SupplyOutcome> {
    let a_name = name_of(clients, 0).await?;
    let b_name = name_of(clients, 1).await?;
    for client in [&mut *a, &mut *b] {
        assert_solo(client).await?;
    }
    let b_seen = see_each_other(a, b, clients).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (reply, _) = party(a, Some(PartyIntent::Invite(b_seen))).await?;
    if reply != PartyDisposition::Ok {
        return Err(format!("step=invite observed={reply:?}").into());
    }
    let (reply, invitation) = party(b, None).await?;
    let invites: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint,
                ceil(extract(epoch FROM i.expires_at))::bigint,
                (extract(epoch FROM i.expires_at - i.created_at) * 1000000)::bigint
         FROM game_party_invitations i JOIN game_parties p USING (party_id)
         WHERE p.leader_character_id = encode($1,'hex')::uuid
           AND i.invitee = encode($2,'hex')::uuid
           AND i.expires_at > clock_timestamp()
         LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?;
    let [(now, expires, lifetime_micros)] = invites.as_slice() else {
        return Err(format!("expected exactly one durable invitation: {invites:?}").into());
    };
    let handle = invitation_handle(
        reply,
        &invitation,
        &a_name,
        (*now).try_into()?,
        (*expires).try_into()?,
        *lifetime_micros,
    )
    .ok_or_else(|| {
        format!("step=invite observed={reply:?}/{invitation:?} now={now} expected-expiry={expires}")
    })?;
    let (reply, _) = party(b, Some(PartyIntent::Accept(handle))).await?;
    if reply != PartyDisposition::Ok {
        return Err(format!("step=accept observed={reply:?}").into());
    }
    let mut initial_rosters = Vec::with_capacity(2);
    for client in [&mut *a, &mut *b] {
        let (reply, view) = party(client, None).await?;
        let [first, second] = view.members.as_slice() else {
            return Err(format!("step=party expected exactly two members: {view:?}").into());
        };
        if reply != PartyDisposition::Ok
            || !view.invitations.is_empty()
            || first.handle == 0
            || second.handle == 0
            || first.handle == second.handle
            || !view
                .members
                .iter()
                .any(|entry| entry.name == a_name && entry.leader)
            || !view
                .members
                .iter()
                .any(|entry| entry.name == b_name && !entry.leader)
        {
            return Err(format!("step=party observed={reply:?}/{view:?}").into());
        }
        initial_rosters.push(view.members);
    }

    let index = provisioning::item_index()?;
    let expected = CATALOGUE
        .into_iter()
        .map(|(tibia_id, name, coin_worth)| {
            Ok(items::ItemInfo {
                item_type: provisioning::item_reference(&index, tibia_id)?.get(),
                name: name.to_owned(),
                coin_worth,
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    let ids: Vec<_> = expected.iter().map(|item| item.item_type).collect();
    let payload = items::encode_request(&ids)?;
    let reply = accepted(
        a,
        ANALYSER,
        items::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
        &payload,
    )
    .await?;
    let rows = items::decode_reply(&reply)?;
    if !catalogue_matches(&rows, &expected) {
        return Err(format!("step=items observed={rows:?} expected={expected:?}").into());
    }

    let potion = provisioning::item_reference(&index, 268)?;
    let flask = provisioning::item_reference(&index, 285)?;
    let remaining = consume_supply(a, potion, flask).await?;
    let leg = provisioning::item_reference(&index, 7882)?;
    let (hunt_done, mut hunt_running) = tokio::sync::oneshot::channel::<()>();
    let (hunt_result, peer_result) = tokio::join!(
        async {
            let _hunt_done = hunt_done;
            approach_hunt_tile(a, clients).await?;
            earn_loot(a, clients, leg).await
        },
        async {
            while matches!(
                hunt_running.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                b.service_liveness(Duration::from_millis(50)).await?;
                check_quiet_events(b)?;
            }
            TestResult::Ok(())
        },
    );
    hunt_result?;
    peer_result?;
    for ((who, client), initial) in [("leader", &mut *a), ("member", &mut *b)]
        .into_iter()
        .zip(initial_rosters)
    {
        let (disposition, view) = party(client, None).await?;
        let [first, second] = view.members.as_slice() else {
            return Err(format!("step=accounting-roster observed={view:?}").into());
        };
        if disposition != PartyDisposition::Ok
            || !view.invitations.is_empty()
            || !view.members.iter().all(|entry| {
                initial.iter().any(|joined| {
                    joined.name == entry.name
                        && joined.handle == entry.handle
                        && joined.leader == entry.leader
                })
            })
        {
            return Err(
                format!("step=accounting-roster initial={initial:?} observed={view:?}").into(),
            );
        }
        let roster = [
            (first.name.as_str(), first.handle),
            (second.name.as_str(), second.handle),
        ];
        if who == "leader"
            && let Some(capture) = capture
        {
            let catalogue = items::encode_request(&[leg.get(), potion.get()])?;
            accepted(
                client,
                ANALYSER,
                items::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
                &catalogue,
            )
            .await?;
            let (command_id, rows) = members(client, &[]).await?;
            let elapsed = elapsed_by_member(client, command_id)?;
            if !accounting_matches(
                &rows,
                &roster,
                &elapsed,
                &a_name,
                None,
                potion.get(),
                Some((leg.get(), None)),
            ) {
                return Err(format!(
                    "step=client-capture unexpected unpriced accounting: {rows:?}"
                )
                .into());
            }
            let loot_override = hunt::Price {
                item: leg.get(),
                loot: Some(23),
                supply: None,
            };
            let (command_id, rows) = members(client, std::slice::from_ref(&loot_override)).await?;
            let elapsed = elapsed_by_member(client, command_id)?;
            if !accounting_matches(
                &rows,
                &roster,
                &elapsed,
                &a_name,
                None,
                potion.get(),
                Some((leg.get(), Some(23))),
            ) {
                return Err(format!(
                    "step=client-capture unexpected loot-only accounting: {rows:?}"
                )
                .into());
            }
            let mut prices = [
                loot_override,
                hunt::Price {
                    item: potion.get(),
                    loot: None,
                    supply: Some(7),
                },
            ];
            prices.sort_by_key(|price| price.item);
            let (command_id, rows) = members(client, &prices).await?;
            let elapsed = elapsed_by_member(client, command_id)?;
            if !accounting_matches(
                &rows,
                &roster,
                &elapsed,
                &a_name,
                Some(7),
                potion.get(),
                Some((leg.get(), Some(23))),
            ) {
                return Err(
                    format!("step=client-capture unexpected priced accounting: {rows:?}").into(),
                );
            }
            publish_client_capture(client, clients.characters[0], command_id, capture)?;
        }
        for (price, loot_price) in [
            (None, None),
            (Some(7), Some(23)),
            (Some(0), Some(0)),
            (Some(19), Some(31)),
        ] {
            let prices = [
                hunt::Price {
                    item: potion.get(),
                    loot: Some(101),
                    supply: price,
                },
                hunt::Price {
                    item: leg.get(),
                    loot: loot_price,
                    supply: Some(103),
                },
            ];
            let (command_id, rows) = members(client, &prices).await?;
            let elapsed = elapsed_by_member(client, command_id)?;
            if !accounting_matches(
                &rows,
                &roster,
                &elapsed,
                &a_name,
                price,
                potion.get(),
                Some((leg.get(), loot_price)),
            ) {
                return Err(format!("step=party-analyser viewer={who} price={price:?} elapsed={elapsed:?} observed={rows:?}").into());
            }
        }
    }
    transfer_leadership(a, &a_name, &b_name).await?;
    transfer_leadership(b, &b_name, &a_name).await?;
    Ok(remaining)
}

fn publish_client_capture(
    client: &DevClientSession,
    character: [u8; 16],
    command: u64,
    capture: &oteryn_dev_client::WireCapture,
) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let path = required("OTERYN_G15_CAPTURE_PATH")?;
    let (sent, received, write_barriers) = capture.bytes();
    let session = client.join_snapshot().game_session_id.as_bytes();
    let sequence = client.last_server_sequence();
    let bytes = serde_json::to_vec(&serde_json::json!({
        "schema": "G15.native/v1",
        "character": character,
        "session": session,
        "command": command,
        "sequence": sequence,
        "sent": sent,
        "received": received,
        "write_barriers": write_barriers,
    }))?;
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    evidence(&format!(
        "G15_CAPTURE session={} command={command} sequence={sequence} sha256={digest}",
        uuid_text(session)
    ));
    Ok(())
}

async fn assert_solo(client: &mut DevClientSession) -> TestResult {
    let (reply, view) = party(client, None).await?;
    if reply != PartyDisposition::Ok || !view.members.is_empty() || !view.invitations.is_empty() {
        return Err(format!("step=solo observed={reply:?}/{view:?}").into());
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct DurableItem {
    id: String,
    definition: String,
    revision: String,
    quantity: i64,
    location: String,
}

async fn durable_inventory(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<DurableItem>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE custody(item_instance_id, location) AS (
           SELECT item_instance_id, 'backpack'::text FROM game_item_container_slots
            WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, 'equipped:' || slot FROM game_character_equipment_slots
            WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT e.item_instance_id,
                  c.location || '/' || c.item_instance_id || ':' || e.placement_ordinal
             FROM custody c JOIN (
               SELECT item_instance_id,parent_item_instance_id,placement_ordinal FROM game_item_container_entries
               UNION ALL
               SELECT item_instance_id,parent_item_instance_id,placement_ordinal FROM game_item_nested_entries
             ) e ON e.parent_item_instance_id=c.item_instance_id
         )
         SELECT i.item_instance_id::text AS id, i.definition_production_key AS definition,
                i.definition_revision_ref AS revision, i.quantity, c.location
           FROM custody c JOIN game_item_instances i USING (item_instance_id)
          ORDER BY i.item_instance_id",
    )
    .bind(character.as_slice())
    .fetch_all(db)
    .await?)
}

// TibiaWiki/Fandom item infobox weights, in centi-ounces. Scorcher is
// absent there; Crystal 201189f8, data/items/items.xml (21348), gives 1500.
// Only the pinned G15 sorcerer starter fixture and its empty flask are expected.
fn carried_weight(inventory: &[DurableItem]) -> TestResult<u64> {
    inventory.iter().try_fold(0_u64, |total, item| {
        let weight = match item.definition.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,
            Some("285") => 75,
            Some("2854" | "3003" | "3559") => 1800,
            Some("3031") => 1,
            Some("3355") => 2200,
            Some("3457") => 3500,
            Some("3552") => 900,
            Some("3561") => 2400,
            Some("3578") => 520,
            Some("21348") => 1500,
            Some("21351") => 210,
            Some("21400") => 1400,
            Some("34017") => 500,
            _ => return Err(format!("no G15 reference weight for {}", item.definition).into()),
        };
        Ok(total + weight * u64::try_from(item.quantity)?)
    })
}

async fn maximum_capacity(db: &mut sqlx::PgConnection, character: &[u8; 16]) -> TestResult<u64> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(db)
    .await?;
    if level <= 0 || !matches!(vocation.as_str(), "sorcerer" | "master_sorcerer") {
        return Err(
            format!("unexpected G15 capacity fixture: level={level}, vocation={vocation}").into(),
        );
    }
    // Global Formulae sorcerer curve (10 oz per level), with the reviewed
    // Newhaven 600 oz level-one baseline (ITEM-LOOP-1, D1199).
    Ok(59_000 + u64::try_from(level)? * 1_000)
}

fn check_capacity_trace(
    client: &DevClientSession,
    capture: &oteryn_dev_client::WireCapture,
    maximum: u64,
    carried: u64,
    initial_sequence: u64,
    supply: Option<&SupplyOutcome>,
) -> TestResult {
    use harness_support::{CapacityAssertions, CapacityChange};
    use oteryn_protocol_oteryn::{
        FrameLength, MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
        inventory_capacity::InventoryCapacity,
    };

    let capacity = InventoryCapacity::from_carried(maximum, carried)
        .ok_or("invalid G15 reference capacity")?;
    let mut audit = CapacityAssertions::new(
        client.selected_capabilities(),
        capacity,
        carried,
        initial_sequence,
    )?;
    let (_, received, _) = capture.bytes();
    let mut remaining = received.as_slice();
    let mut expected_change = None;
    let mut saw_supply = false;
    while !remaining.is_empty() {
        let prefix = remaining.get(..4).ok_or("truncated G15 frame prefix")?;
        let end = 4 + FrameLength::from_prefix(prefix)?.get() as usize;
        let frame = remaining.get(4..end).ok_or("truncated G15 frame")?;
        remaining = &remaining[end..];
        let envelope = decode_wire_envelope(frame)?;
        let sequence = envelope.server_sequence();
        if let Some(supply) = supply
            && sequence > supply.published_through
            && expected_change.is_some()
        {
            return Err(format!(
                "supply capacity arrived after its command effects: command={}",
                supply.command
            )
            .into());
        }
        match envelope.message_type() {
            MessageType::CommandResult
                if let Some(supply) = supply
                    && decode_command_result(envelope.payload())?.command_id == supply.command =>
            {
                if saw_supply {
                    return Err("duplicate G15 supply command result".into());
                }
                saw_supply = true;
                // One 2.70 oz mana potion is replaced by one 0.75 oz small flask.
                expected_change = Some(CapacityChange::from_command(frame, supply.command, -195)?);
            }
            MessageType::StateDelta => audit.observe_delta(
                decode_state_delta(envelope.payload())?,
                sequence,
                &mut expected_change,
            )?,
            _ => {}
        }
    }
    if saw_supply != supply.is_some() {
        return Err("missing captured supply result for capacity assertion".into());
    }
    audit.finish(&expected_change)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let capture = oteryn_dev_client::WireCapture::default();
    let peer_capture = oteryn_dev_client::WireCapture::default();
    let capabilities = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES;
    let mut a =
        connect_character_recorded(clients, 0x78, 0, capabilities, Some(capture.clone())).await?;
    let mut b = match connect_character_recorded(
        clients,
        0x79,
        1,
        capabilities,
        Some(peer_capture.clone()),
    )
    .await
    {
        Ok(b) => b,
        Err(error) => {
            verdict::record_error(error.as_ref());
            close(&mut a, clients.url).await.ok();
            return Err(error);
        }
    };
    let mut expected_inventory = [
        durable_inventory(&mut db, &clients.characters[0]).await?,
        durable_inventory(&mut db, &clients.characters[1]).await?,
    ];
    let capacity_sequence = [a.last_server_sequence() + 1, b.last_server_sequence() + 1];
    let maximum = [
        maximum_capacity(&mut db, &clients.characters[0]).await?,
        maximum_capacity(&mut db, &clients.characters[1]).await?,
    ];
    let carried = [
        carried_weight(&expected_inventory[0])?,
        carried_weight(&expected_inventory[1])?,
    ];
    let backpack = expected_inventory[0]
        .iter()
        .find(|item| item.location == "backpack")
        .ok_or("leader main backpack missing before supply use")?;
    let direct_entry = format!("backpack/{}:", backpack.id);
    let last_ordinal = expected_inventory[0]
        .iter()
        .filter_map(|item| item.location.strip_prefix(&direct_entry))
        .filter(|location| !location.contains('/'))
        .try_fold(0, |last: u64, location| {
            location.parse::<u64>().map(|ordinal| last.max(ordinal))
        })?;
    let next_ordinal = last_ordinal
        .checked_add(1)
        .ok_or("backpack ordinal exhausted")?;
    let expected_flask_location = format!("{direct_entry}{next_ordinal}");
    let potion_positions: Vec<_> = expected_inventory[0]
        .iter()
        .enumerate()
        .filter_map(|(position, item)| {
            (item.definition == "oteryn:item.tibia.i268").then_some(position)
        })
        .collect();
    let [potion_position] = potion_positions.as_slice() else {
        return Err(format!(
            "step=baseline expected one durable supply stack observed={potion_positions:?}"
        )
        .into());
    };
    expected_inventory[0][*potion_position].quantity -= 1;
    if expected_inventory[0][*potion_position].quantity == 0 {
        expected_inventory[0].remove(*potion_position);
    }
    drop(db);
    let before = a.world_spatial().actor_position;
    let supply_session = *a.join_snapshot().game_session_id.as_bytes();
    let peer_inventory = b
        .inventory()
        .ok_or("peer admission inventory missing")?
        .clone();
    let outcome = verdict::observe(async {
        let replay_capture = std::env::var_os("OTERYN_G15_CAPTURE_PATH").map(|_| &capture);
        let supply = body(&mut a, &mut b, clients, replay_capture).await?;
        let (reply, _) = party(&mut b, Some(PartyIntent::Leave)).await?;
        if reply != PartyDisposition::Ok {
            return Err(format!("step=leave observed={reply:?}").into());
        }
        assert_solo(&mut b).await?;
        assert_solo(&mut a).await?;
        let after = a.world_spatial().actor_position;
        if after == before {
            return Err("step=position observed=unchanged".into());
        }
        TestResult::Ok((after, supply))
    })
    .await;
    if let Err(error) = &outcome {
        evidence(&format!(
            "G15 body failure before logout: {}",
            compact(&error.to_string())
        ));
    }
    let member_position = b.world_spatial().actor_position;
    let closed_b = verdict::observe(close(&mut b, clients.url)).await;
    let closed_a = verdict::observe(close(&mut a, clients.url)).await;
    let (expected, remaining) = outcome?;
    closed_b?;
    closed_a?;
    check_capacity_trace(
        &a,
        &capture,
        maximum[0],
        carried[0],
        capacity_sequence[0],
        Some(&remaining),
    )?;
    check_capacity_trace(
        &b,
        &peer_capture,
        maximum[1],
        carried[1],
        capacity_sequence[1],
        None,
    )?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (flask_id, before_flasks, after_flasks): (String, Option<i64>, i64) = sqlx::query_as(
        "SELECT flask_item_instance_id::text, flask_quantity_before, flask_quantity_after
           FROM game_item_use_records WHERE game_session_id=encode($1,'hex')::uuid
            AND command_id=$2::text::numeric AND flask_definition_production_key='oteryn:item.tibia.i285'",
    )
    .bind(supply_session.as_slice())
    .bind(remaining.command.to_string())
    .fetch_one(&mut db)
    .await?;
    if after_flasks != before_flasks.unwrap_or_default() + 1 {
        return Err("supply receipt did not grant exactly one flask".into());
    }
    let leader_inventory = &mut expected_inventory[0];
    if let Some(item) = leader_inventory.iter_mut().find(|item| item.id == flask_id) {
        if item.definition != "oteryn:item.tibia.i285" || Some(item.quantity) != before_flasks {
            return Err(format!("flask receipt mismatched existing custody: {item:?}").into());
        }
        item.quantity += 1;
    } else {
        if before_flasks.is_some() {
            return Err("new flask receipt claims prior custody".into());
        }
        leader_inventory.push(DurableItem {
            id: flask_id,
            definition: "oteryn:item.tibia.i285".to_owned(),
            revision: "definition-r1".to_owned(),
            quantity: 1,
            location: expected_flask_location,
        });
        leader_inventory.sort_by(|a, b| a.id.cmp(&b.id));
    }
    for (index, tag, position) in [(0, 0x7a, expected), (1, 0x7b, member_position)] {
        let relog_capture = oteryn_dev_client::WireCapture::default();
        let mut relogged = connect_character_recorded(
            clients,
            tag,
            index,
            capabilities,
            Some(relog_capture.clone()),
        )
        .await?;
        let initial_sequence = relogged.last_server_sequence() + 1;
        let restored = verdict::observe(async {
            let actual = relogged.world_spatial().actor_position;
            if actual != position {
                return Err(format!(
                    "step=relog player={index} position={actual:?} expected={position:?}"
                )
                .into());
            }
            let persisted: (i32, i32, i16) = sqlx::query_as(
                "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
                  WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
            )
            .bind(clients.characters[index].as_slice())
            .bind(clients.world.as_slice())
            .fetch_one(&mut db)
            .await?;
            let expected_position = (i32::try_from(position.x)?, i32::try_from(position.y)?, i16::try_from(position.floor)?);
            if persisted != expected_position {
                return Err(format!("step=relog player={index} persisted position={persisted:?} expected={expected_position:?}").into());
            }
            assert_solo(&mut relogged).await?;
            let settled: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT 1 FROM game_party_members
                   WHERE character_id=encode($1,'hex')::uuid)
                 AND NOT EXISTS (SELECT 1 FROM game_party_invitations
                   WHERE invitee=encode($1,'hex')::uuid)
                 AND NOT EXISTS (SELECT 1 FROM game_parties
                   WHERE leader_character_id=encode($1,'hex')::uuid)",
            )
            .bind(clients.characters[index].as_slice())
            .fetch_one(&mut db)
            .await?;
            if !settled {
                return Err(format!("step=relog player={index} persisted party residue").into());
            }

            let durable = durable_inventory(&mut db, &clients.characters[index]).await?;
            if durable != expected_inventory[index] {
                return Err(format!("step=relog player={index} durable inventory mismatch expected={:?} observed={durable:?}", expected_inventory[index]).into());
            }
            let inventory = relogged.inventory().ok_or("relog inventory absent")?;
            let expected = if index == 0 { &remaining.inventory } else { &peer_inventory };
            compare_relog_inventory(inventory, expected)?;
            let (_, rows) = members(&mut relogged, &[]).await?;
            if !rows.is_empty() {
                return Err(format!("step=relog player={index} stale-accounting={rows:?}").into());
            }
            TestResult::Ok(())
        })
        .await;
        let closed = verdict::observe(close(&mut relogged, clients.url)).await;
        restored?;
        closed?;
        check_capacity_trace(
            &relogged,
            &relog_capture,
            maximum[index],
            carried_weight(&expected_inventory[index])?,
            initial_sequence,
            None,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn accounting_matches_rejects_false_positives() {
        let member = |name: &str| hunt::Member {
            handle: if name == "Alpha" { 1 } else { 2 },
            name: name.to_owned(),
            available: true,
            incomplete: false,
            elapsed_seconds: 0,
            kills: 0,
            xp: 0,
            raw_xp: 0,
            loot_items: 0,
            loot_value: 0,
            supplies: u64::from(name == "Alpha"),
            supply_cost: if name == "Alpha" { 7 } else { 0 },
            unpriced_loot: 0,
            unpriced_supplies: 0,
            damage: 0,
            healing: 0,
            needed_prices: Vec::new(),
        };
        let rows = [member("Alpha"), member("beta")];
        let names = [("Alpha", 1), ("beta", 2)];
        let elapsed = BTreeMap::from([(1, 0), (2, 0)]);
        assert!(accounting_matches(
            &rows,
            &names,
            &elapsed,
            "Alpha",
            Some(7),
            268,
            None
        ));
        assert!(!accounting_matches(
            &rows,
            &names,
            &elapsed,
            "Alpha",
            Some(19),
            268,
            None
        ));
        assert!(!accounting_matches(
            &[rows[0].clone(), rows[0].clone()],
            &names,
            &elapsed,
            "Alpha",
            Some(7),
            268,
            None
        ));
        assert!(!accounting_matches(
            &[rows[0].clone(), rows[1].clone(), member("extra")],
            &names,
            &elapsed,
            "Alpha",
            Some(7),
            268,
            None
        ));
        let mut swapped = rows.clone();
        swapped[0].handle = 2;
        swapped[1].handle = 1;
        assert!(!accounting_matches(
            &swapped,
            &names,
            &elapsed,
            "Alpha",
            Some(7),
            268,
            None
        ));
        for corrupt in [
            |m: &mut hunt::Member| m.available = false,
            |m: &mut hunt::Member| m.incomplete = true,
            |m: &mut hunt::Member| m.loot_value = 1,
            |m: &mut hunt::Member| m.supply_cost = 1,
            |m: &mut hunt::Member| {
                m.supplies = 0;
                m.supply_cost = 0;
            },
            |m: &mut hunt::Member| m.elapsed_seconds = 3,
        ] {
            let mut bad = rows.clone();
            corrupt(&mut bad[0]);
            assert!(!accounting_matches(
                &bad,
                &names,
                &elapsed,
                "Alpha",
                Some(7),
                268,
                None
            ));
        }
    }

    #[test]
    fn catalogue_rejects_wrong_names_order_and_missing_carried_items() {
        let expected = [
            items::ItemInfo {
                item_type: 1,
                name: "gold coin".into(),
                coin_worth: 1,
            },
            items::ItemInfo {
                item_type: 2,
                name: "rope".into(),
                coin_worth: 0,
            },
        ];
        assert!(catalogue_matches(&expected, &expected));
        assert!(!catalogue_matches(&expected[..1], &expected));
        let mut bad = expected.clone();
        bad.swap(0, 1);
        assert!(!catalogue_matches(&bad, &expected));
        bad.swap(0, 1);
        bad[1].name = "shovel".into();
        assert!(!catalogue_matches(&bad, &expected));
    }

    #[test]
    fn invitation_rejects_refused_queries_and_bogus_expiry() {
        use oteryn_protocol_oteryn::party::{PartyEntry, PartyResult};
        let mut view = PartyResult::refused(PartyDisposition::Ok);
        view.invitations.push(PartyEntry {
            list: vec![],
            handle: 1,
            name: "Leader".into(),
            leader: false,
            expires_at: 400,
            party_spell_remaining_ms: None,
            channel: None,
        });
        assert_eq!(
            invitation_handle(PartyDisposition::Ok, &view, "Leader", 100, 400, 300_000_000),
            Some(1)
        );
        assert_eq!(
            invitation_handle(
                PartyDisposition::Rejected,
                &view,
                "Leader",
                100,
                400,
                300_000_000
            ),
            None
        );
        assert_eq!(
            invitation_handle(PartyDisposition::Ok, &view, "Leader", 400, 400, 300_000_000),
            None
        );
        assert_eq!(
            invitation_handle(PartyDisposition::Ok, &view, "Leader", 100, 400, 600_000_000),
            None
        );
        assert_eq!(
            invitation_handle(PartyDisposition::Ok, &view, "Leader", 100, 401, 300_000_000),
            None
        );
    }
}
