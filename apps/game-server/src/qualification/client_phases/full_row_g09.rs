//! G09: pocket watch USE shows the world time (server package SRVPKG1, `novelty_item_use.rs`,
//! Crystal `watch.lua`).
//! 1. Admit the dedicated character, walk to Lubo and buy one watch (item 2906).
//! 2. USE it by handle: expect an accepted `Committed` reply and a private "Game" chat line
//!    `The time is H:MM.` published by the server matching the World clock during the command.
//! 3. The watch is not consumed: the carried count is unchanged.
//! 4. Log out, freshly admit and use again: require a new line with the advanced World time.
//!
//! The fixture adds 19 gold toward Lubo's 20-gold price (Tibia Fandom, Watch). The purchase
//! leaves one fewer coin than the character's observed starter balance.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    chat::ChatLine,
    item_view::CharacterInventory,
    npc_service as npc,
    world_object::{self, UseDisposition},
    world_spatial_entities::{EntityKind, EntityRef, WorldSpatialEntity},
};
const GOLD: u32 = 3031;
const WATCH: u32 = 2906;
const PRICE: u32 = 20;
const PURCHASE_FUNDING: u32 = PRICE - 1;
// Tibia Global Cyclopedia capture, items 2906 and 3031, in centi-ounces.
const WATCH_WEIGHT: i64 = 50;
const GOLD_WEIGHT: i64 = 1;
// Pinned Lubo behavior in content/behaviors/behaviors-02500-02999.json.
const LUBO_WANDER_RADIUS: u16 = 2;
// Walkable southeast approach in the pinned Thais/Lubo bundle.
const LUBO_APPROACH: TilePos = TilePos {
    x: 32492,
    y: 32122,
    floor: -7,
};

pub(super) struct WatchCapture {
    wire: Vec<u8>,
    before_command: usize,
    character: [u8; 16],
    session: [u8; 16],
    command: u64,
    utc_ms: u64,
    watch_definition: u32,
    handle: u64,
    sent: Vec<u8>,
}

pub(super) fn publish_capture(capture: Option<WatchCapture>) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let capture = capture.ok_or("G09.full did not produce live watch evidence")?;
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing G09 capture directory")?;
    let directory = std::path::Path::new(&directory);
    let run = directory.file_name().and_then(std::ffi::OsStr::to_str)
        .filter(|name| name.starts_with("captures."))
        .ok_or("G09 capture directory lacks a fresh runner identity")?;
    let mut wire = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("g09-wire.bin"))?;
    wire.write_all(&capture.wire)?;
    let mut command = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("g09-command.bin"))?;
    command.write_all(&capture.sent)?;
    let mut metadata = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("g09-watch.json"))?;
    let wire_sha256: [u8; 32] = Sha256::digest(&capture.wire).into();
    let command_sha256: [u8; 32] = Sha256::digest(&capture.sent).into();
    serde_json::to_writer(
        &mut metadata,
        &serde_json::json!({
            "run": run,
            "before_command": capture.before_command,
            "character": capture.character,
            "session": capture.session,
            "command": capture.command,
            "utc_ms": capture.utc_ms,
            "watch_definition": capture.watch_definition,
            "handle": capture.handle,
            "wire_sha256": wire_sha256,
            "command_sha256": command_sha256,
        }),
    )?;
    evidence(
        "e2e_capture scenario=G09.client status=CAPTURED files=g09-wire.bin,g09-command.bin,g09-watch.json",
    );
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, capture: bool) -> Option<WatchCapture> {
    let started = std::time::Instant::now();
    // The cardinal walk from Thais to Lubo may take several minutes at the
    // server's ordinary step pace. Each step still has to commit on the first send.
    let result = verdict::indexed_timeout(
        Duration::from_secs(950),
        verdict::observe(journey(clients, capture)),
    )
    .await;
    let (status, detail, capture) = match result {
        Ok(Ok(capture)) => (
            "PASS",
            "lubo-purchase-watch-time-line-and-not-consumed".to_owned(),
            capture,
        ),
        Ok(Err(error)) => ("FAIL", token(&error.to_string()), None),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned(), None),
    };
    evidence(&format!(
        "e2e_all scenario=G09.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
    capture
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Minute of day from a `The time is H:MM.` line, or `None` for any other text.
fn time_line_minute(text: &str) -> Option<u32> {
    let clock = text.strip_prefix("The time is ")?.strip_suffix('.')?;
    let (hours, minutes) = clock.split_once(':')?;
    if minutes.len() != 2
        || !minutes.bytes().all(|byte| byte.is_ascii_digit())
        || !hours.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60 && clock == format!("{hours}:{minutes:02}"))
        .then_some(hours * 60 + minutes)
}

// https://tibia.fandom.com/wiki/Time gives 2.5 real seconds per minute. The wire clock
// uses the Unix epoch as its origin.
const GLOBAL_MINUTE_MS: u64 = 2_500;
const GLOBAL_DAY_MINUTES: u64 = 1_440;

fn exact_minute(utc_ms: u64) -> u32 {
    ((utc_ms / GLOBAL_MINUTE_MS) % GLOBAL_DAY_MINUTES) as u32
}

fn server_evidence(
    client: &DevClientSession,
    event: &str,
    correlation: Option<(&str, u64)>,
) -> TestResult<String> {
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let event = format!("event={event}");
    let session = format!("session={session}");
    let correlation = correlation.map(|(key, value)| format!("{key}={value}"));
    let mut candidates = log.lines().filter(|line| {
        let has = |value: &str| line.split_whitespace().any(|field| field == value);
        has(&event) && has(&session) && correlation.as_deref().is_none_or(has)
    });
    let line = candidates
        .next()
        .ok_or_else(|| format!("missing server evidence {event} {session} {correlation:?}"))?;
    if candidates.next().is_some() {
        return Err(format!("ambiguous server evidence {event} {session} {correlation:?}").into());
    }
    evidence(line);
    Ok(line.to_owned())
}

fn server_utc_ms(line: &str) -> TestResult<u64> {
    let mut timestamps = line
        .split_whitespace()
        .filter_map(|field| field.strip_prefix("utc_ms="));
    let timestamp = timestamps
        .next()
        .ok_or("missing utc_ms in clock evidence")?;
    if timestamps.next().is_some() {
        return Err("ambiguous utc_ms in clock evidence".into());
    }
    Ok(timestamp.parse()?)
}

fn check_world_clock(
    client: &DevClientSession,
    delta: &oteryn_dev_client::AppliedDelta<oteryn_protocol_oteryn::world_clock::WorldClock>,
) -> TestResult<u64> {
    let line = server_evidence(
        client,
        "qualification_clock_delta",
        Some(("server_sequence", delta.server_sequence)),
    )?;
    let utc_ms = server_utc_ms(&line)?;
    if u32::from(delta.value.tibian_minute) != exact_minute(utc_ms) {
        return Err(format!("step=clock observed=incorrect-delta {delta:?} {line}").into());
    }
    Ok(utc_ms)
}

fn carried(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
) -> Vec<(oteryn_dev_client::ItemHandle, u32)> {
    client
        .inventory()
        .map_or_else(Vec::new, |inventory| carried_in(inventory, definition))
}

fn carried_in(
    inventory: &CharacterInventory,
    definition: std::num::NonZeroU32,
) -> Vec<(oteryn_dev_client::ItemHandle, u32)> {
    inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .filter(|entry| entry.item_definition_ref == definition)
        .map(|entry| (entry.handle, entry.count.get()))
        .collect()
}

async fn use_target(
    client: &mut DevClientSession,
    handle: oteryn_dev_client::ItemHandle,
) -> TestResult<(CommandStatus, UseDisposition, u64)> {
    let payload = world_object::encode_use_item_intent(handle);
    let reply = client.session_mut().world_context_use(&payload).await?;
    let disposition = world_object::decode_use_result(&reply.payload).map_err(|error| {
        format!(
            "step=use command_id={} server_sequence={} status={:?} payload={:?} decode={error:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
    })?;
    Ok((reply.status, disposition, reply.server_sequence))
}

#[derive(Default)]
struct NpcEvidence {
    greeting: Option<npc::NpcConversation>,
    window: Option<npc::NpcTradeWindow>,
}

impl NpcEvidence {
    fn check(&self, event: &SessionEvent) -> TestResult {
        let consistent = match event {
            SessionEvent::NpcConversation(delta) => self.greeting.as_ref() == Some(&delta.value),
            SessionEvent::NpcTradeWindow(delta) => self.window.as_ref() == Some(&delta.value),
            SessionEvent::GatedSnapshotReplaced(delta) => !matches!(
                delta.value.domain_id,
                npc::STATE_DOMAIN_NPC_CONVERSATION | npc::STATE_DOMAIN_NPC_TRADE_WINDOW
            ),
            _ => true,
        };
        if !consistent {
            return Err(format!(
                "step=npc observed=conflicting-update domain={}",
                event.domain_id()
            )
            .into());
        }
        Ok(())
    }
}

fn fixed_position(position: ActorPosition) -> TestResult {
    if tile(position)? != LUBO_APPROACH {
        return Err(
            format!("step=position observed={position:?} expected={LUBO_APPROACH:?}").into(),
        );
    }
    Ok(())
}

fn check_position_event(event: &SessionEvent) -> TestResult {
    match event {
        SessionEvent::WorldSpatial(delta) => fixed_position(delta.value.actor_position),
        SessionEvent::WorldSpatialEntities(delta) => fixed_position(delta.value.actor_position),
        _ => Ok(()),
    }
}

async fn read_time(
    client: &mut DevClientSession,
    handle: oteryn_dev_client::ItemHandle,
    before: &CharacterInventory,
    npc: &NpcEvidence,
    url: &str,
    capture: Option<&oteryn_dev_client::WireCapture>,
) -> TestResult<(u64, Option<(Vec<u8>, Vec<u8>)>)> {
    let mut minute = None;
    let mut published_utc_ms = None;
    observe_use(
        client,
        before,
        npc,
        &mut minute,
        &mut published_utc_ms,
        None,
    )?;
    let command = client.next_command_id();
    if let Some(capture) = capture {
        capture.arm_command();
    }
    let (status, disposition, reply) = use_target(client, handle).await?;
    let sent = capture
        .map(oteryn_dev_client::WireCapture::stop_command)
        .transpose()?;
    if status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!("step=use command_id={command} server_sequence={reply} status={status:?} disposition={disposition:?}").into());
    }
    let line = server_evidence(
        client,
        "qualification_watch_clock",
        Some(("command_id", command)),
    )?;
    let utc_ms = server_utc_ms(&line)?;
    let expected = exact_minute(utc_ms);
    let committed = Some((reply, expected));
    // Require a live publication even during steady light. One Tibian hour is
    // 150 real seconds. Add the protocol's 10-second publication pacing bound.
    let deadline =
        tokio::time::Instant::now() + Duration::from_millis(60 * GLOBAL_MINUTE_MS + 10_000);
    verdict::Harness::global().bounded_wait(deadline, "watch-clock-publication");
    loop {
        observe_use(
            client,
            before,
            npc,
            &mut minute,
            &mut published_utc_ms,
            committed,
        )?;
        if minute.is_some()
            && published_utc_ms
                .is_some_and(|published| published / GLOBAL_MINUTE_MS > utc_ms / GLOBAL_MINUTE_MS)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=clock missing evidence command_id={command} minute={minute:?} published_utc_ms={published_utc_ms:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let wire = capture
        .map(oteryn_dev_client::WireCapture::snapshot)
        .transpose()?;
    verdict::Harness::global().progress("watch-clock-publication");
    harness_support::asserted_logout(client, url).await?;
    observe_use(
        client,
        before,
        npc,
        &mut minute,
        &mut published_utc_ms,
        committed,
    )?;
    evidence(&format!(
        "G09_CHECK step=clock status=PASS minute={expected} utc_ms={utc_ms} reply_sequence={reply}"
    ));
    Ok((utc_ms, wire.zip(sent)))
}

fn observe_use(
    client: &mut DevClientSession,
    before: &CharacterInventory,
    npc: &NpcEvidence,
    minute: &mut Option<u32>,
    published_utc_ms: &mut Option<u64>,
    committed: Option<(u64, u32)>,
) -> TestResult {
    fixed_position(client.world_spatial().actor_position)?;
    for event in client.take_events() {
        npc.check(&event)?;
        check_position_event(&event)?;
        match event {
            SessionEvent::WorldClock(delta) => {
                let utc_ms = check_world_clock(client, &delta)?;
                if published_utc_ms.is_some_and(|previous| previous >= utc_ms) {
                    return Err("step=clock observed=nonmonotonic-publication".into());
                }
                *published_utc_ms = Some(utc_ms);
            }
            SessionEvent::ChatLine(delta) => {
                if let Some(text) = private_clock_text(&delta.value)? {
                    let (reply, expected) =
                        committed.ok_or("step=chat observed=pre-command-clock-line")?;
                    check_clock_line(minute, text, delta.server_sequence, reply, expected)?;
                }
            }
            event @ SessionEvent::ChatSnapshot(_) => {
                reject_unsolicited_clock(&event)?;
            }
            SessionEvent::Inventory(delta) => require_unchanged_inventory(before, &delta.value)?,
            SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_) => {
                return Err("step=use observed=unexpected-container-update".into());
            }
            _ => {}
        }
    }
    if client.inventory() != Some(before) {
        return Err("step=use observed=inventory-changed-after-exchange".into());
    }
    Ok(())
}

fn reject_unsolicited_clock(event: &SessionEvent) -> TestResult {
    let found = match event {
        SessionEvent::ChatLine(delta) => private_clock_text(&delta.value)?.is_some(),
        SessionEvent::ChatSnapshot(delta) => {
            for line in delta.value.lines() {
                if private_clock_text(line)?.is_some() {
                    return Err("step=chat observed=clock-in-replacement-snapshot".into());
                }
            }
            false
        }
        _ => false,
    };
    if found {
        return Err("step=chat observed=pre-command-clock-line".into());
    }
    Ok(())
}

fn private_clock_text(line: &ChatLine) -> TestResult<Option<&str>> {
    let (text, private_game) = match line {
        ChatLine::Private { speaker_name, text } => (text, speaker_name == "Game"),
        ChatLine::Local { text, .. }
        | ChatLine::Room { text, .. }
        | ChatLine::Party { text, .. }
        | ChatLine::System { text } => (text, false),
        ChatLine::Guild(line) => (&line.text, false),
        ChatLine::PrivateChannel(line) => (&line.text, false),
        ChatLine::Dropped => return Err("step=chat observed=dropped-lines".into()),
    };
    if !text.starts_with("The time is") {
        return Ok(None);
    }
    if !private_game {
        return Err("step=chat observed=clock-outside-private-game-line".into());
    }
    Ok(Some(text))
}

fn require_unchanged_inventory(
    before: &CharacterInventory,
    observed: &CharacterInventory,
) -> TestResult {
    if before != observed {
        return Err("step=inventory observed=unexpected-intermediate-state".into());
    }
    Ok(())
}

fn durable_inventory_matches(before: &CharacterInventory, after: &CharacterInventory) -> bool {
    fn without_session_handles(inventory: &CharacterInventory) -> CharacterInventory {
        let mut inventory = inventory.clone();
        for entry in inventory
            .main_backpack
            .iter_mut()
            .chain(&mut inventory.entries)
            .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
        {
            entry.handle = std::num::NonZeroU64::MIN;
        }
        inventory
    }
    without_session_handles(before) == without_session_handles(after)
}

fn check_clock_line(
    observed: &mut Option<u32>,
    text: &str,
    sequence: u64,
    reply: u64,
    expected: u32,
) -> TestResult {
    let minute = time_line_minute(text).ok_or("step=chat observed=invalid-clock-format")?;
    if observed.is_some() || sequence <= reply || minute != expected {
        return Err(format!("step=chat observed=minute:{minute},sequence:{sequence},duplicate:{} expected=minute:{expected},sequence-after:{reply}", observed.is_some()).into());
    }
    *observed = Some(minute);
    Ok(())
}

fn within(a: TilePos, b: TilePos, range: u32) -> bool {
    a.floor == b.floor && u32::from(a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))) <= range
}

fn gold_balance(client: &DevClientSession, gold: std::num::NonZeroU32) -> u64 {
    carried(client, gold)
        .into_iter()
        .map(|(_, count)| u64::from(count))
        .sum()
}

fn require_departure(position: TilePos) -> TestResult {
    if position != TOWN {
        return Err(format!("step=walk observed=start:{position:?} expected={TOWN:?}").into());
    }
    Ok(())
}

fn is_approach(position: TilePos) -> bool {
    position == LUBO_APPROACH
}

fn lubo_identity(
    table: &oteryn_world_bundle::npc::Table,
    clients: &SeamClients<'_>,
) -> TestResult<EntityRef> {
    use crate::foundation::{
        ActorLocalGeneration, ActorLocalId, ActorRef, ExactActorRef, ScopeOwnershipGeneration,
    };

    // NPC-LOAD-1 allocates the canonical admitted placements from the empty
    // carrier before creature actors. Rashid's rotation sorts after Lubo.
    let ordinal = table
        .npcs
        .iter()
        .take_while(|npc| npc.key.as_str() < "oteryn:npc.lubo")
        .map(|npc| npc.placements.len())
        .sum::<usize>()
        + 1;
    let scope = ScopeOwnershipGeneration::new(clients.scope_generation)
        .map_err(|_| "step=seller observed=invalid-scope-generation")?;
    let actor = ExactActorRef(ActorRef::from_owner_parts(
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
        scope,
        ActorLocalId(u32::try_from(ordinal)?),
        ActorLocalGeneration(1),
    ));
    Ok(EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    })
}

fn validate_seller_placement(
    entry: &WorldSpatialEntity,
    expected: EntityRef,
    home: TilePos,
) -> TestResult {
    if entry.entity == expected
        && (entry.kind != EntityKind::Npc
            || !entry
                .display_name
                .is_some_and(|name| name.as_str() == Ok("Lubo"))
            || !tile(entry.position)
                .is_ok_and(|at| within(at, home, u32::from(LUBO_WANDER_RADIUS))))
    {
        return Err(format!(
            "step=seller observed=invalid-lubo-placement:{:?} home={home:?}",
            entry.position
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
fn is_lubo(
    entry: &WorldSpatialEntity,
    expected: EntityRef,
    home: TilePos,
    player: TilePos,
) -> bool {
    entry.entity == expected
        && validate_seller_placement(entry, expected, home).is_ok()
        && tile(entry.position).is_ok_and(|at| within(at, player, npc::TALK_RANGE_TILES))
}

fn inspect_approach_events(
    client: &mut DevClientSession,
    inventory: &CharacterInventory,
    seller: EntityRef,
    home: TilePos,
    npc: &NpcEvidence,
    at_shop: bool,
) -> TestResult {
    if at_shop {
        fixed_position(client.world_spatial().actor_position)?;
    }
    for event in client.take_events() {
        npc.check(&event)?;
        reject_unsolicited_clock(&event)?;
        if at_shop {
            check_position_event(&event)?;
        }
        match event {
            SessionEvent::Inventory(delta) => require_unchanged_inventory(inventory, &delta.value)?,
            SessionEvent::WorldClock(delta) => {
                check_world_clock(client, &delta)?;
            }
            SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_) => {
                return Err("step=approach observed=unexpected-container-update".into());
            }
            SessionEvent::WorldSpatialEntities(delta) => {
                for entry in delta.value.enter.iter().chain(&delta.value.update) {
                    validate_seller_placement(entry, seller, home)?;
                }
            }
            _ => {}
        }
    }
    for entry in client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
    {
        validate_seller_placement(entry, seller, home)?;
    }
    require_unchanged_inventory(
        inventory,
        client
            .inventory()
            .ok_or("step=approach missing inventory")?,
    )
}

fn actors_on_tile(client: &DevClientSession, expected: TilePos) -> Vec<EntityRef> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
        .filter(|entry| {
            matches!(entry.kind, EntityKind::Player | EntityKind::Npc | EntityKind::Creature)
                && tile(entry.position).is_ok_and(|at| at == expected)
        })
        .map(|entry| entry.entity)
        .collect()
}

fn watch_offer(offers: &[npc::NpcOffer], watch: u32) -> TestResult<(usize, &npc::NpcOffer)> {
    let mut matches = offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == npc::NpcTradeSide::Buy && offer.item_definition_ref == watch
    });
    let (index, offer) = matches
        .next()
        .ok_or("step=buy observed=lubo-omitted-watch-offer")?;
    if matches.next().is_some() || offer.unit_price != PRICE || offer.count != 1 {
        return Err(format!(
            "step=buy observed=ambiguous-or-incorrect-watch-offer price={} quantity={}",
            offer.unit_price, offer.count
        )
        .into());
    }
    Ok((index, offer))
}

fn purchase_inventory_matches(
    before: &CharacterInventory,
    inventory: &CharacterInventory,
    watch: std::num::NonZeroU32,
    gold: std::num::NonZeroU32,
    remaining_gold: u64,
) -> bool {
    let unrelated = |state: &CharacterInventory| {
        let mut state = state.clone();
        state.entries.retain(|entry| {
            entry.item_definition_ref != watch && entry.item_definition_ref != gold
        });
        state
    };
    unrelated(before) == unrelated(inventory)
        && matches!(carried_in(inventory, watch).as_slice(), [(_, 1)])
        && carried_in(inventory, gold)
            .iter()
            .map(|(_, count)| u64::from(*count))
            .sum::<u64>()
            == remaining_gold
}

async fn npc_command(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
) -> TestResult<u64> {
    let reply = client
        .session_mut()
        .gated_command(npc::CAPABILITY_NPC_SERVICE_V1, command, payload)
        .await?;
    let disposition = npc::decode_npc_intent_result(&reply.payload)
        .map_err(|error| format!(
            "step=npc command_type={command} command_id={} server_sequence={} status={:?} payload={:?} decode={error:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ))?;
    if reply.status != CommandStatus::Accepted || disposition != npc::NpcIntentDisposition::Ok {
        return Err(format!(
            "step=npc command_type={command} command_id={} server_sequence={} status={:?} disposition={disposition:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
        .into());
    }
    Ok(reply.server_sequence)
}

async fn talk(
    client: &mut DevClientSession,
    actor: oteryn_dev_client::EntityRef,
    text: &str,
) -> TestResult<u64> {
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: actor,
        text: text.into(),
    })
    .map_err(|error| format!("step=talk-{text} encode={error:?}"))?;
    npc_command(client, npc::COMMAND_TYPE_NPC_TALK_INTENT, &payload).await
}

fn lubo_greeting_matches(lines: &[String]) -> bool {
    lines == ["Welcome to my adventurer shop, Pocket Watch Player! What do you need?"]
}

async fn buy_watch(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    watch: std::num::NonZeroU32,
    gold: std::num::NonZeroU32,
    funded_gold: u64,
    remaining_gold: u64,
) -> TestResult<(CharacterInventory, NpcEvidence, u64)> {
    let mut npc_state = NpcEvidence::default();
    let before = client
        .inventory()
        .cloned()
        .ok_or("step=walk missing inventory")?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let bundle = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let seller = bundle
        .npcs
        .npcs
        .iter()
        .find(|seller| seller.key == "oteryn:npc.lubo")
        .ok_or("step=seller observed=lubo-missing-from-bundle")?;
    let [placement] = seller.placements.as_slice() else {
        return Err("step=seller observed=expected-one-lubo-placement".into());
    };
    let expected_seller = lubo_identity(&bundle.npcs, clients)?;
    let home = TilePos {
        x: placement.x,
        y: placement.y,
        floor: placement.floor,
    };
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let here = tile(client.world_spatial().actor_position)?;
    require_departure(here)?;
    let path = route_with_landings(
        here,
        is_approach,
        |_| true,
        |at, direction| destination_with_teleports(world, at, direction, false),
    )
    .ok_or("step=seller observed=no-route-to-lubo-approach")?;
    if path.is_empty() {
        return Err("step=walk observed=empty-route".into());
    }
    evidence(&format!(
        "G09_ROUTE from={here:?} approach={LUBO_APPROACH:?} seller_home={home:?} steps={}",
        path.len()
    ));
    inspect_approach_events(client, &before, expected_seller, home, &npc_state, false)?;
    let mut from = here;
    for direction in path {
        let observed = tile(client.world_spatial().actor_position)?;
        if observed != from {
            return Err(format!("step=walk departed planned route from {from:?} to {observed:?}").into());
        }
        let expected = destination_with_teleports(world, from, direction, false)
            .ok_or("step=walk observed=missing-planned-landing")?;
        // A live actor may cross this route. Wait for its publication before sending
        // the one asserted STEP. An actual Blocked reply always fails.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut observed = std::collections::BTreeSet::new();
        loop {
            inspect_approach_events(client, &before, expected_seller, home, &npc_state, false)?;
            let occupants = actors_on_tile(client, expected);
            let stationary = tile(client.world_spatial().actor_position)? == from;
            if !stationary {
                return Err(format!("step=walk left planned origin {from:?} before STEP").into());
            }
            if occupants.is_empty() {
                break;
            }
            for entity in occupants {
                let occupant = harness_support::route_occupant(stationary, [entity])?;
                if observed.insert(occupant) {
                    evidence(&format!(
                        "G09_ROUTE_OCCUPIED tile={expected:?} occupant={occupant:?} server_sequence={}",
                        client.last_server_sequence()
                    ));
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("step=walk planned tile {expected:?} stayed occupied by {observed:?}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        let step_wait_ms = harness_support::route_step(client, direction, expected).await.map_err(|error| {
            verdict::context(format!("step=walk observed_occupants={:?}", actors_on_tile(client, expected)), error)
        })?;
        from = expected;
        verdict::Harness::global().progress("walk");
        inspect_approach_events(client, &before, expected_seller, home, &npc_state, false)?;
        if step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(step_wait_ms)))
                .await?;
        }
    }
    let here = tile(client.world_spatial().actor_position)?;
    if !is_approach(here) {
        return Err(
            format!("step=walk observed=arrival:{here:?} expected={LUBO_APPROACH:?}").into(),
        );
    }
    inspect_approach_events(client, &before, expected_seller, home, &npc_state, false)?;
    let entry = {
        let mut visible = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entry| entry.entity == expected_seller);
        let entry = visible
            .next()
            .copied()
            .ok_or("step=seller observed=lubo-not-visible-on-arrival")?;
        validate_seller_placement(&entry, expected_seller, home)?;
        if visible.next().is_some() || !within(tile(entry.position)?, here, npc::TALK_RANGE_TILES) {
            return Err(format!(
                "step=seller observed=ambiguous-or-out-of-talk-range at={:?}",
                entry.position
            )
            .into());
        }
        entry
    };
    let actor = entry.entity;
    evidence(&format!(
        "G09_CHECK step=seller status=PASS position={:?}",
        entry.position
    ));

    let conversation = client
        .session_mut()
        .gated_snapshot(npc::STATE_DOMAIN_NPC_CONVERSATION)
        .ok_or("step=seller observed=missing-conversation-snapshot")?;
    let initial = npc::decode_npc_conversation(&conversation.payload)
        .map_err(|error| format!("step=seller observed=conversation-snapshot-decode:{error:?}"))?;
    let details = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = client
        .session_mut()
        .gated_snapshot(npc::STATE_DOMAIN_NPC_TRADE_WINDOW)
        .ok_or("step=seller observed=missing-trade-snapshot")?;
    let initial_window = npc::decode_npc_trade_window_for(&window.payload, details)
        .map_err(|error| format!("step=seller observed=trade-snapshot-decode:{error:?}"))?;
    if initial.open.is_some() || initial_window.open.is_some() {
        return Err("step=seller observed=conversation-or-trade-already-open".into());
    }
    let greeting = talk(client, actor, "hi").await?;
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = npc::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("step=seller observed=conversation-delta-decode:{error:?}"))?;
    if delta.server_sequence <= greeting
        || conversation.open.map(|open| open.0) != Some(actor)
        || !lubo_greeting_matches(&conversation.lines)
    {
        return Err(format!(
            "step=seller expected=authored-lubo-greeting reply_sequence={greeting} delta_sequence={} open={:?} lines={:?}",
            delta.server_sequence, conversation.open, conversation.lines
        ).into());
    }
    inspect_approach_events(client, &before, expected_seller, home, &npc_state, true)?;
    npc_state.greeting = Some(conversation);
    let trade = talk(client, actor, "trade").await?;
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = npc::decode_npc_trade_window_for(&delta.payload, details)
        .map_err(|error| format!("step=buy observed=window-decode:{error:?}"))?;
    let (seller, revision) = window.open.ok_or("step=buy observed=trade-window-closed")?;
    if delta.server_sequence <= trade || seller != actor {
        return Err("step=buy observed=trade-window-for-other-seller".into());
    }
    let (offer_index, offer) = watch_offer(&window.offers, watch.get())?;
    npc_state.window = Some(window.clone());
    inspect_approach_events(client, &before, expected_seller, home, &npc_state, true)?;
    if !carried(client, watch).is_empty() || gold_balance(client, gold) != funded_gold {
        return Err("step=buy observed=inventory-changed-before-purchase".into());
    }
    let payload = npc::encode_npc_trade_intent(&npc::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision: revision,
        offer_index: u32::try_from(offer_index)?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    })
    .map_err(|error| format!("step=buy encode={error:?}"))?;
    if !client
        .selected_capabilities()
        .contains(&npc::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1)
    {
        return Err("step=buy observed=purchase-attribution-not-negotiated".into());
    }
    let purchase_command_id = client.next_command_id();
    let purchase = npc_command(client, npc::COMMAND_TYPE_NPC_TRADE_INTENT, &payload).await?;
    server_evidence(
        client,
        "qualification_npc_purchase_inline",
        Some(("command_id", purchase_command_id)),
    )?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut purchased = None;
        fixed_position(client.world_spatial().actor_position)?;
        for event in client.take_events() {
            npc_state.check(&event)?;
            check_position_event(&event)?;
            reject_unsolicited_clock(&event)?;
            if matches!(
                &event,
                SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_)
            ) {
                return Err("step=buy observed=unexpected-container-update".into());
            }
            if let SessionEvent::WorldClock(delta) = &event {
                check_world_clock(client, delta)?;
            }
            if let SessionEvent::Inventory(delta) = event {
                if purchased.is_some() {
                    // The session exposes attribution for its latest inventory revision.
                    return Err("step=buy observed=ambiguous-purchase-inventory-batch".into());
                } else {
                    if purchase.checked_add(1) != Some(delta.server_sequence)
                        || !purchase_inventory_matches(
                            &before,
                            &delta.value,
                            watch,
                            gold,
                            remaining_gold,
                        )
                    {
                        return Err("step=buy observed=incorrect-first-inventory-delta".into());
                    }
                    purchased = Some(delta.value);
                }
            }
        }
        if let Some(purchased) = purchased {
            if client.session_mut().inventory_npc_purchase_command_ids() != [purchase_command_id] {
                return Err("step=buy observed=missing-purchase-command-attribution".into());
            }
            require_unchanged_inventory(
                &purchased,
                client.inventory().ok_or("step=buy missing inventory")?,
            )?;
            evidence(&format!(
                "G09_CHECK step=buy status=PASS watch={WATCH} price={PRICE} gold_before={funded_gold} gold_after={remaining_gold}"
            ));
            return Ok((purchased, npc_state, purchase_command_id));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=buy observed=missing-exact-watch-credit-and-gold-debit".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct DurableItem {
    id: String,
    definition: String,
    count: i64,
    location: String,
}

async fn durable_items(clients: &SeamClients<'_>) -> TestResult<Vec<DurableItem>> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as(
        "WITH RECURSIVE roots(id, location) AS (
             SELECT item_instance_id, 'backpack'::text FROM game_item_container_slots
                WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, 'equipment/' || slot::text FROM game_character_equipment_slots
                WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
         ), carried(id, location, depth) AS (
             SELECT id, location, 0 FROM roots
             UNION ALL
             SELECT edges.item_instance_id,
                    edges.parent_item_instance_id::text || '/' || edges.placement_ordinal::text,
                    carried.depth + 1
             FROM carried JOIN (
                SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                    FROM game_item_container_entries
                    WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                    FROM game_item_nested_entries WHERE world_id = encode($2,'hex')::uuid
             ) edges ON edges.parent_item_instance_id = carried.id
             WHERE carried.depth < 8
         )
         SELECT i.item_instance_id::text AS id, i.definition_production_key AS definition,
                i.quantity::bigint AS count, carried.location
         FROM carried JOIN game_item_instances i ON i.item_instance_id = carried.id
         WHERE i.lifecycle = 1 ORDER BY id LIMIT 502",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?;
    if rows.is_empty() || rows.len() == 502 {
        return Err("step=sql observed=empty-or-truncated-inventory".into());
    }
    Ok(rows)
}

async fn committed_capacity(clients: &SeamClients<'_>, items: &[DurableItem]) -> TestResult<(u64, u64)> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation, 'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id = encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    // Global Newhaven capacity and TibiaWiki Formulae for the default Sorcerer.
    let capacity = match vocation.as_str() {
        "none" => 56_000 + 2_000 * level,
        "sorcerer" => 59_000 + 1_000 * level,
        _ => return Err(format!("step=capacity unexpected G09 vocation {vocation}").into()),
    };
    let mut carried = 0;
    // docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl, by item ID.
    for item in items {
        let weight = match character_prep::item_id(&item.definition)? {
            GOLD => GOLD_WEIGHT,
            WATCH => WATCH_WEIGHT,
            266 | 268 => 270,
            2854 | 3003 | 3559 => 1_800,
            3276 | 3457 => 3_500,
            3355 => 2_200,
            3552 => 900,
            3561 => 2_400,
            3578 => 520,
            21348 => 1_500,
            21351 => 210,
            21400 => 1_400,
            34017 => 500,
            id => return Err(format!("step=capacity missing Global weight for carried item {id}").into()),
        };
        carried += weight * item.count;
    }
    Ok((u64::try_from(capacity)?, u64::try_from(carried)?))
}

fn assert_durable_purchase(
    before: &[DurableItem],
    after: &[DurableItem],
    remaining_gold: u64,
) -> TestResult {
    const WATCH_KEY: &str = "oteryn:item.tibia.i2906";
    const GOLD_KEY: &str = "oteryn:item.tibia.i3031";
    let watch = after
        .iter()
        .filter(|row| row.definition == WATCH_KEY)
        .collect::<Vec<_>>();
    let gold = after
        .iter()
        .filter(|row| row.definition == GOLD_KEY)
        .collect::<Vec<_>>();
    let unrelated = |rows: &[DurableItem]| {
        rows.iter()
            .filter(|row| !matches!(row.definition.as_str(), WATCH_KEY | GOLD_KEY))
            .map(|row| {
                (
                    row.id.clone(),
                    row.definition.clone(),
                    row.count,
                    row.location.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    if before.iter().any(|row| row.definition == WATCH_KEY)
        || !matches!(watch.as_slice(), [row] if row.count == 1)
        || gold.iter().map(|row| row.count).sum::<i64>() != i64::try_from(remaining_gold)?
        || unrelated(before) != unrelated(after)
    {
        return Err(format!(
            "step=sql observed=incorrect-durable-delta before={before:?} after={after:?}"
        )
        .into());
    }
    Ok(())
}

async fn assert_relogged_purchase(
    clients: &SeamClients<'_>,
    original_session: &[u8; 16],
    original_command: u64,
    items: &[DurableItem],
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (x, y, floor): (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?;
    fixed_position(ActorPosition { x, y, floor })
        .map_err(|error| verdict::context("step=fresh stored position".into(), error))?;
    let receipts: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT item_instance_id::text, backpack_item_instance_id::text,
                game_session_id = encode($2,'hex')::uuid AND command_id = $3::text::numeric
                AND world_id = encode($4,'hex')::uuid AND channel_id = encode($5,'hex')::uuid
                AND npc_key = 'oteryn:npc.lubo' AND side = 1 AND quantity = 1 AND item_units = 1
                AND item_definition_production_key = 'oteryn:item.tibia.i2906'
                AND unit_price = $6 AND total_gold_units = $6
                AND burned_gold_units - minted_gold_units = $6
         FROM game_npc_trades WHERE character_id = encode($1,'hex')::uuid LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(original_session.as_slice())
    .bind(original_command.to_string())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(i64::from(PRICE))
    .fetch_all(&mut db)
    .await?;
    let [(watch, backpack, true)] = receipts.as_slice() else {
        return Err("step=fresh expected one receipt for the exact Lubo watch purchase".into());
    };
    if !items.iter().any(|item| &item.id == watch && item.location.starts_with(&format!("{backpack}/"))) {
        return Err("step=fresh receipt watch is absent from its original backpack".into());
    }
    Ok(())
}

fn assert_clock_snapshot(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::world_clock::{STATE_DOMAIN_WORLD_CLOCK, decode_world_clock};
    let snapshot = client
        .session_mut()
        .gated_snapshot(STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("step=clock observed=missing-world-clock-snapshot")?;
    let published = decode_world_clock(&snapshot.payload)
        .map_err(|error| format!("step=clock observed=snapshot-decode:{error:?}"))?;
    let line = server_evidence(client, "qualification_clock_snapshot", None)?;
    if u32::from(published.tibian_minute) != exact_minute(server_utc_ms(&line)?) {
        return Err(
            format!("step=clock observed=incorrect-clock-snapshot {published:?} {line}").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, capture: bool) -> TestResult<Option<WatchCapture>> {
    character_prep::declare_seeded(
        "G09",
        &format!("{PURCHASE_FUNDING} gold"),
        "Lubo's authored watch price",
    );
    evidence(&format!(
        "FIXTURE row=G09 item={GOLD} quantity={PURCHASE_FUNDING}"
    ));

    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_G09_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let index = provisioning::item_index()?;
    let definition = provisioning::item_reference(&index, WATCH)?;
    let gold = provisioning::item_reference(&index, GOLD)?;
    let funding_wire = oteryn_dev_client::WireCapture::new();
    let mut client = connect_character_with_capture(clients, 0xcd, 0, Some(funding_wire.clone())).await?;
    if !carried(&client, definition).is_empty() {
        return Err("step=fixture observed=watch-already-present".into());
    }
    let starter_gold = gold_balance(&client, gold);
    let funded_gold = starter_gold + u64::from(PURCHASE_FUNDING);
    let remaining_gold = funded_gold
        .checked_sub(u64::from(PRICE))
        .ok_or("step=fixture observed=no-starter-coin-for-purchase")?;
    let (capacity, carried_weight) = committed_capacity(clients, &durable_items(clients).await?).await?;
    let funding = harness_support::CapacityChange::from_fixture(
        "G09 purchase funding", client.last_server_sequence(), i64::from(PURCHASE_FUNDING) * GOLD_WEIGHT,
    )?;
    character_prep::grant_item(&client, GOLD, PURCHASE_FUNDING).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    harness_support::capacity_baseline(
        &funding_wire.snapshot()?, client.selected_capabilities(), capacity, carried_weight, Some(funding), None,
    ).await?;
    drop(client);

    let purchase_wire = oteryn_dev_client::WireCapture::new();
    let mut client = connect_character_with_capture(clients, 0xce, 0, Some(purchase_wire.clone())).await?;
    let funded_watch = carried(&client, definition);
    let observed_gold = gold_balance(&client, gold);
    if !funded_watch.is_empty() || observed_gold != funded_gold {
        return Err(format!(
            "step=fixture gold_before={starter_gold} gold_expected={funded_gold} gold_after={observed_gold} watches={}",
            funded_watch.len()
        ).into());
    }
    evidence(&format!(
        "G09_FIXTURE_READBACK gold_before={starter_gold} gold_after={observed_gold} watches=0"
    ));
    assert_clock_snapshot(&mut client)?;
    let durable_before = durable_items(clients).await?;
    let (capacity, carried_weight) = committed_capacity(clients, &durable_before).await?;
    let (purchased_inventory, npc_state, purchase) = buy_watch(
        &mut client,
        clients,
        definition,
        gold,
        funded_gold,
        remaining_gold,
    )
    .await?;
    let durable_purchase = durable_items(clients).await?;
    assert_durable_purchase(&durable_before, &durable_purchase, remaining_gold)?;
    let inventory = carried(&client, definition);
    let [(handle, 1)] = inventory.as_slice() else {
        return Err("step=fixture observed=expected-exactly-one-served-watch".into());
    };
    let handle = *handle;
    let (first_utc_ms, _) = read_time(
        &mut client,
        handle,
        &purchased_inventory,
        &npc_state,
        clients.url,
        None,
    )
    .await?;
    harness_support::capacity_baseline(
        &purchase_wire.snapshot()?, client.selected_capabilities(), capacity, carried_weight, None,
        Some((purchase, WATCH_WEIGHT - i64::from(PRICE) * GOLD_WEIGHT)),
    ).await?;
    if carried(&client, definition) != inventory {
        return Err("step=consume observed=watch-consumed;needed=clock-read-keeps-item".into());
    }
    let previous_session = client.join_snapshot().game_session_id;
    drop(client);
    let fresh_wire = oteryn_dev_client::WireCapture::new();
    let recording = capture.then_some(&fresh_wire);
    let mut fresh = connect_character_with_capture(clients, 0xcf, 0, Some(fresh_wire.clone())).await?;
    if fresh.join_snapshot().game_session_id == previous_session
        || gold_balance(&fresh, gold) != remaining_gold
    {
        return Err("step=fresh observed=stale-session-or-position-or-gold-debit-lost".into());
    }
    fixed_position(fresh.world_spatial().actor_position)?;
    if durable_items(clients).await? != durable_purchase {
        return Err("step=fresh observed=postgres-inventory-changed-since-purchase".into());
    }
    assert_relogged_purchase(clients, previous_session.as_bytes(), purchase, &durable_purchase).await?;
    assert_clock_snapshot(&mut fresh)?;
    let fresh_inventory = fresh
        .inventory()
        .cloned()
        .ok_or("step=fresh missing inventory")?;
    if !durable_inventory_matches(&purchased_inventory, &fresh_inventory) {
        return Err("step=fresh observed=full-durable-inventory-mismatch".into());
    }
    let durable_inventory = carried(&fresh, definition);
    let [(again, 1)] = durable_inventory.as_slice() else {
        return Err("step=fresh observed=expected-exactly-one-durable-watch".into());
    };
    let before_command = recording
        .as_ref()
        .map(|capture| capture.snapshot().map(|wire| wire.len()))
        .transpose()?;
    let command = fresh.next_command_id();
    let (second_utc_ms, wire) = read_time(
        &mut fresh,
        *again,
        &fresh_inventory,
        &NpcEvidence::default(),
        clients.url,
        recording,
    )
    .await
    .map_err(|error| verdict::context("step=fresh-clock".into(), error))?;
    let (capacity, carried_weight) = committed_capacity(clients, &durable_purchase).await?;
    harness_support::capacity_baseline(
        &fresh_wire.snapshot()?, fresh.selected_capabilities(), capacity, carried_weight, None, None,
    ).await?;
    let after = carried(&fresh, definition);
    if second_utc_ms / GLOBAL_MINUTE_MS <= first_utc_ms / GLOBAL_MINUTE_MS {
        return Err("step=fresh observed=clock-did-not-advance".into());
    }
    if durable_items(clients).await? != durable_purchase || after != durable_inventory {
        return Err("step=fresh observed=watch-consumed-on-second-read".into());
    }
    match (before_command, wire) {
        (Some(before_command), Some((wire, sent)))
            if before_command > 0 && before_command < wire.len() =>
        {
            Ok(Some(WatchCapture {
                wire,
                before_command,
                character: clients.characters[0],
                session: *fresh.join_snapshot().game_session_id.as_bytes(),
                command,
                utc_ms: second_utc_ms,
                watch_definition: definition.get(),
                handle: again.get(),
                sent,
            }))
        }
        (None, None) => Ok(None),
        _ => Err("G09 missing post-command wire data".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_seller_after_valid_window() -> TestResult {
        let seller = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let window = npc::NpcTradeWindow {
            open: Some((seller, 1)),
            ..Default::default()
        };
        let state = NpcEvidence {
            window: Some(window.clone()),
            ..Default::default()
        };
        let event = |value| {
            SessionEvent::NpcTradeWindow(oteryn_dev_client::AppliedDelta {
                server_sequence: 5,
                base_revision: 1,
                new_revision: 2,
                value,
            })
        };
        state.check(&event(window.clone()))?;
        assert!(
            state
                .check(&event(npc::NpcTradeWindow {
                    open: Some((
                        EntityRef {
                            identity: [2; 16],
                            ..seller
                        },
                        1
                    )),
                    ..window
                }))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn rejects_transient_move_and_wrong_published_minute() -> TestResult {
        let approach = ActorPosition {
            x: i32::from(LUBO_APPROACH.x),
            y: i32::from(LUBO_APPROACH.y),
            floor: -i16::from(LUBO_APPROACH.floor),
        };
        fixed_position(approach)?;
        assert!(
            fixed_position(ActorPosition {
                x: approach.x + 1,
                ..approach
            })
            .is_err()
        );
        let start = 5 * GLOBAL_MINUTE_MS;
        assert_eq!(exact_minute(start), 5);
        assert_eq!(exact_minute(start + 2_000), 5);
        Ok(())
    }

    #[test]
    fn conflicting_watch_quote_cannot_hide_behind_correct_quote() {
        let offer = npc::NpcOffer {
            item_definition_ref: WATCH,
            side: npc::NpcTradeSide::Buy,
            count: 1,
            unit_price: PRICE,
        };
        assert!(watch_offer(&[offer], WATCH).is_ok());
        let wrong = npc::NpcOffer {
            unit_price: PRICE + 1,
            ..offer
        };
        assert!(watch_offer(&[offer, wrong], WATCH).is_err());
        assert!(watch_offer(&[wrong, offer], WATCH).is_err());
    }

    #[test]
    fn transient_inventory_mutation_and_relog_item_loss_are_rejected() {
        use oteryn_protocol_oteryn::item_view::ItemEntry;
        use std::num::{NonZeroU32, NonZeroU64};
        let item = ItemEntry {
            appearance_id: 1,
            handle: NonZeroU64::MIN,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        let expected = CharacterInventory {
            entries: vec![item],
            ..Default::default()
        };
        let missing = CharacterInventory::default();
        assert!(
            [&expected, &missing, &expected]
                .into_iter()
                .try_for_each(|inventory| require_unchanged_inventory(&expected, inventory))
                .is_err()
        );
        let mut fresh = expected.clone();
        fresh.entries[0].handle = NonZeroU64::MAX;
        assert!(durable_inventory_matches(&expected, &fresh));
        assert!(!durable_inventory_matches(&expected, &missing));
    }

    #[test]
    fn extra_clock_line_in_another_channel_is_rejected() {
        let text = "The time is 0:06.".to_owned();
        let correct = ChatLine::Private {
            speaker_name: "Game".to_owned(),
            text: text.clone(),
        };
        let wrong = ChatLine::System { text };
        assert!(private_clock_text(&correct).is_ok_and(|line| line.is_some()));
        assert!(
            [correct, wrong]
                .iter()
                .try_for_each(|line| private_clock_text(line).map(|_| ()))
                .is_err()
        );
    }

    #[test]
    fn route_requires_town_departure_and_exact_lubo_approach() {
        assert!(require_departure(TOWN).is_ok());
        assert!(require_departure(LUBO_APPROACH).is_err());
        assert!(is_approach(LUBO_APPROACH));
        assert!(!is_approach(TilePos {
            x: LUBO_APPROACH.x - 1,
            ..LUBO_APPROACH
        }));
    }

    #[test]
    fn same_name_and_position_do_not_substitute_for_lubos_identity() -> TestResult {
        use oteryn_protocol_oteryn::{
            entity_names::EntityDisplayName, world_spatial_entities::EntityDetail,
        };
        let expected = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let home = TilePos {
            x: 10,
            y: 10,
            floor: -7,
        };
        let player = TilePos { x: 8, ..home };
        let mut entry = WorldSpatialEntity {
            entity: expected,
            kind: EntityKind::Npc,
            position: ActorPosition {
                x: 11,
                y: 10,
                floor: 7,
            },
            display_name: Some(
                EntityDisplayName::new("Lubo").map_err(|error| format!("{error:?}"))?,
            ),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            motion: None,
        };
        let mut outside = entry;
        outside.position.x = i32::from(home.x + LUBO_WANDER_RADIUS + 1);
        assert!(
            [&outside, &entry]
                .into_iter()
                .try_for_each(|observed| validate_seller_placement(observed, expected, home))
                .is_err()
        );

        assert!(is_lubo(&entry, expected, home, player));
        entry.entity.identity = [2; 16];
        assert!(!is_lubo(&entry, expected, home, player));
        entry.entity = EntityRef {
            generation: 2,
            ..expected
        };
        assert!(!is_lubo(&entry, expected, home, player));
        Ok(())
    }

    #[test]
    fn purchase_delta_must_itself_show_watch_credit_and_gold_debit() -> TestResult {
        use oteryn_protocol_oteryn::item_view::ItemEntry;
        use std::num::{NonZeroU32, NonZeroU64};
        let watch = NonZeroU32::new(WATCH).ok_or("watch")?;
        let gold = NonZeroU32::new(GOLD).ok_or("gold")?;
        let mut event_value = CharacterInventory {
            entries: vec![ItemEntry {
                appearance_id: 0,
                handle: NonZeroU64::MIN,
                item_definition_ref: gold,
                count: NonZeroU32::new(69).ok_or("funded gold")?,
                sub_type: 0,
            }],
            ..Default::default()
        };
        let before = event_value.clone();
        assert!(!purchase_inventory_matches(
            &before,
            &event_value,
            watch,
            gold,
            49
        ));
        event_value.entries.push(ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::new(2).ok_or("watch handle")?,
            item_definition_ref: watch,
            count: NonZeroU32::MIN,
            sub_type: 0,
        });
        assert!(!purchase_inventory_matches(
            &before,
            &event_value,
            watch,
            gold,
            49
        ));
        event_value.entries[0].count = NonZeroU32::new(49).ok_or("remaining gold")?;
        assert!(purchase_inventory_matches(
            &before,
            &event_value,
            watch,
            gold,
            49
        ));
        let mut unexpected = event_value.clone();
        unexpected.entries.push(ItemEntry {
            item_definition_ref: NonZeroU32::MIN,
            ..event_value.entries[1]
        });
        assert!(!purchase_inventory_matches(
            &before,
            &unexpected,
            watch,
            gold,
            49
        ));
        event_value.entries.pop();
        assert!(!purchase_inventory_matches(
            &before,
            &event_value,
            watch,
            gold,
            49
        ));
        Ok(())
    }

    #[test]
    fn lubo_wander_and_talk_range_are_independent() {
        let home = TilePos {
            x: 10,
            y: 10,
            floor: -7,
        };
        let player = TilePos {
            x: home.x - 3,
            ..home
        };
        let moved = TilePos {
            x: home.x + 1,
            ..home
        };
        let furthest = TilePos {
            x: home.x + LUBO_WANDER_RADIUS,
            ..home
        };
        let wander = u32::from(LUBO_WANDER_RADIUS);
        assert!(within(moved, home, wander));
        assert!(within(moved, player, npc::TALK_RANGE_TILES));
        assert!(within(furthest, home, wander));
        assert!(!within(furthest, player, npc::TALK_RANGE_TILES));
        assert!(!within(
            TilePos {
                floor: home.floor - 1,
                ..moved
            },
            home,
            wander
        ));
    }

    #[test]
    fn clock_evidence_requires_one_unambiguous_timestamp() -> TestResult {
        assert_eq!(server_utc_ms("event=clock utc_ms=12500")?, 12500);
        assert!(server_utc_ms("event=clock").is_err());
        assert!(server_utc_ms("event=clock utc_ms=12500 utc_ms=15000").is_err());
        assert!(server_utc_ms("event=clock utc_ms=12500 utc_ms=12500").is_err());
        Ok(())
    }

    #[test]
    fn exact_clock_rolls_over_only_on_reference_tick() {
        let midnight = GLOBAL_DAY_MINUTES * GLOBAL_MINUTE_MS;
        assert_eq!(exact_minute(midnight - 1), 1439);
        assert_eq!(exact_minute(midnight), 0);
        assert_eq!(exact_minute(midnight + GLOBAL_MINUTE_MS - 1), 0);
        assert_eq!(exact_minute(midnight + GLOBAL_MINUTE_MS), 1);
    }

    #[test]
    fn clock_rejects_pre_reply_wrong_and_duplicate_lines() -> TestResult {
        let mut seen = None;
        assert!(check_clock_line(&mut seen, "The time is 0:05.", 10, 10, 5).is_err());
        assert!(check_clock_line(&mut seen, "The time is 0:06.", 11, 10, 5).is_err());
        check_clock_line(&mut seen, "The time is 0:05.", 11, 10, 5)?;
        assert!(check_clock_line(&mut seen, "The time is 0:06.", 12, 10, 5).is_err());
        assert!(check_clock_line(&mut seen, "The time is 0:05.", 12, 10, 5).is_err());
        Ok(())
    }

    #[test]
    fn greeting_requires_exact_global_text() {
        assert!(lubo_greeting_matches(&[
            "Welcome to my adventurer shop, Pocket Watch Player! What do you need?".into()
        ]));
        assert!(!lubo_greeting_matches(&[
            "Welcome to my adventurer shop, Pocket Watch Player! What do you need? Ask me for a {trade} to look at my wares.".into()
        ]));
        assert!(!lubo_greeting_matches(&[
            "Welcome, Pocket Watch Player!".into()
        ]));
    }

    #[test]
    fn time_line_is_parsed_only_for_the_server_format() {
        assert_eq!(time_line_minute("The time is 7:05."), Some(425));
        assert_eq!(time_line_minute("The time is 23:59."), Some(1439));
        assert_eq!(time_line_minute("The time is 24:00."), None);
        assert_eq!(time_line_minute("The time is 7:5."), None);
        assert_eq!(time_line_minute("The time is 07:05."), None);
        assert_eq!(time_line_minute("It is noon."), None);
        assert_eq!(token("a  b"), "a-b");
    }
}
