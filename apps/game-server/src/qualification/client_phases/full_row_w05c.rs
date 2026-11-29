//! W05c: timed NPC spawns (weekday / day-night).
//!
//! Concrete player scenario derived from the W05c matrix/re-audit row and the
//! server-owned Rashid UTC schedule:
//! 1. Admit the provisioned node-boot character, compute today's UTC Rashid
//!    destination, and walk there with native STEP commands; every reply must
//!    say `Moved` and carry the matching world-spatial delta.
//! 2. Observe exactly one NPC actor at today's destination, send native NPC
//!    `hi` and `trade` commands, and require accepted command replies plus an
//!    open conversation delta and a non-empty trade-window delta for that actor.
//! 3. Walk out of interaction range and send `trade` to the formerly visible
//!    actor; require the server's refusal and no newly opened trade window.
//! 4. Log out, perform a fresh admission, walk to the same server-clock-owned
//!    destination, and repeat `hi`/`trade`; the NPC placement and availability
//!    must survive the player session boundary (there is no player-owned state
//!    to persist for this world schedule).
//!
//! 5. Walk to Fitzmaurice's placement and observe his presence change with
//!    a native day/night clock transition.

use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::npc_service as npc;
use std::collections::BTreeMap;

// Crystal 201189f8, data-global/scripts/world_changes/spawns_npc_by_time.lua:101-106.
// The served clock-driven placement owner is bundle_npcs.rs:238.
const FITZMAURICE: TilePos = TilePos {
    x: 32_411,
    y: 32_486,
    floor: -7,
};
const FITZMAURICE_NIGHT_START: u32 = 1080;
const DAY_NIGHT_ACTION: &str = "day-night-spawn-transition";
const DAY_NIGHT_OWNER: &str = "apps/game-server/src/node/serve/bundle_npcs.rs:238";
const W05C_BUDGET_SECONDS: u64 = 3_600;
const W05C_PREPARATION_SECONDS: u64 = 180;

const ACTIONS: &[&str] = &[
    "walk-weekday-destination",
    "unrecognized-trader-refusal",
    "weekday-dialogue-trade",
    "out-of-range-refusal",
    "fresh-admission-weekday-trade",
    DAY_NIGHT_ACTION,
];

struct Row {
    passed: std::collections::BTreeSet<&'static str>,
    started: std::time::Instant,
    failure: Option<String>,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: Default::default(),
            started: std::time::Instant::now(),
            failure: None,
        }
    }

    fn pass(&mut self, action: &'static str) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!("W05c_CHECK {action} PASS server-frames-validated"));
        } else {
            self.failure = Some(format!("invalid-or-duplicate-step:{action}"));
        }
    }

    fn is_complete(&self) -> bool {
        self.failure.is_none() && ACTIONS.iter().all(|action| self.passed.contains(action))
    }

    fn finish(mut self, result: TestResult) {
        if let Err(error) = result {
            self.failure = Some(error.to_string());
        }
        if self.is_complete() {
            return;
        }
        if let Some(failure) = &self.failure {
            evidence(&format!("W05c_GAP {failure}"));
        }
        let evidence_suffix = self
            .failure
            .as_deref()
            .map(|failure| format!(" evidence={}", compact(failure)))
            .unwrap_or_default();
        evidence(&format!(
            "e2e_all scenario=W05c.full status=FAIL seconds={:.3}{evidence_suffix}",
            self.started.elapsed().as_secs_f64(),
        ));
    }
}

fn compact(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                '-'
            } else {
                character
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(W05C_BUDGET_SECONDS + W05C_PREPARATION_SECONDS),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("step=journey observed=preparation-plus-clock-timeout".into()),
    });
}

fn qualification_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

// Global weekday order and locations. Coordinates come from the authored map.
const GLOBAL_WEEKDAY_TILES: [(u16, u16, i8); 7] = [
    (32_207, 31_155, -7),
    (32_300, 32_837, -7),
    (32_577, 32_753, -7),
    (33_066, 32_879, -6),
    (33_235, 32_483, -7),
    (33_166, 31_810, -6),
    (32_328, 31_782, -6),
];

pub(super) async fn weekday_tile(clients: &SeamClients<'_>) -> TestResult<TilePos> {
    use sqlx::Connection as _;

    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let weekday: i32 = sqlx::query_scalar(
        "SELECT extract(isodow FROM ((clock_timestamp() AT TIME ZONE 'Europe/Berlin')
                  - interval '10 hours'))::int",
    )
    .fetch_one(&mut db)
    .await?;
    let &(x, y, floor) = GLOBAL_WEEKDAY_TILES
        .get(usize::try_from(weekday - 1)?)
        .ok_or("W05c server time has no weekday")?;
    Ok(TilePos { x, y, floor })
}

fn rashid_wander_area(at: TilePos, target: TilePos) -> bool {
    at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 3
}

fn named_rashid(entity: &WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Npc
        && entity
            .display_name
            .is_some_and(|name| name.as_str() == Ok("Rashid"))
}

fn exact_rashid<'a>(
    entities: impl Iterator<Item = &'a WorldSpatialEntity>,
    id: EntityRef,
    target: TilePos,
) -> TestResult<WorldSpatialEntity> {
    let mut matches = entities.filter(|entry| entry.entity == id);
    let actor = matches
        .next()
        .copied()
        .ok_or("exact Rashid actor missing")?;
    if matches.next().is_some()
        || !named_rashid(&actor)
        || !rashid_wander_area(tile(actor.position)?, target)
    {
        return Err(format!("invalid Rashid actor {id:?} for weekday anchor {target:?}").into());
    }
    Ok(actor)
}

/// Select the staging tile from the authored graph before any live movement.
fn staging_tile(world: &BundleWorld, target: TilePos) -> TestResult<TilePos> {
    let path = route(world, target, |at| {
        at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) == 4
    })
    .ok_or_else(|| {
        format!("step=fixture-placement observed=no-connected-staging-tile target={target:?}")
    })?;
    let staged = path.into_iter().try_fold(target, |at, direction| {
        destination(world, at, direction).ok_or("fixture staging route lost its landing")
    })?;
    if route(world, staged, |at| rashid_wander_area(at, target)).is_none() {
        return Err(format!("fixture tile {staged:?} cannot reach {target:?}").into());
    }
    Ok(staged)
}

async fn admit_staged(
    clients: &SeamClients<'_>,
    staged: TilePos,
    target: TilePos,
    tag: u8,
) -> TestResult<DevClientSession> {
    use sqlx::Connection as _;

    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(staged.x))
    .bind(i32::from(staged.y))
    .bind(i16::from(staged.floor).abs())
    .execute(&mut db)
    .await?;
    if result.rows_affected() != 1 {
        return Err("W05c placement requires one saved offline position".into());
    }
    db.close().await?;
    evidence(&format!(
        "W05c_FIXTURE_PLACEMENT account={} tile={staged:?} target={target:?}",
        clients.accounts[0]
    ));
    let client = connect_character(clients, tag, 0).await?;
    let observed = tile(client.world_spatial().actor_position)?;
    if observed != staged {
        return Err(format!("step=fixture-admission observed={observed:?} need={staged:?}").into());
    }
    Ok(client)
}

pub(super) async fn admit_weekday(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    target: TilePos,
    tag: u8,
) -> TestResult<DevClientSession> {
    let mut initial = connect_character(clients, tag, 0).await?;
    logout(&mut initial, clients.url).await?;
    drop(initial);
    let client = admit_staged(clients, staging_tile(world, target)?, target, tag).await?;
    character_prep::grant_premium(&client).await?;
    evidence(&format!("W05c_FIXTURE profile=premium session={:?}", client.join_snapshot().game_session_id));
    Ok(client)
}

fn accepted_move(status: CommandStatus, disposition: StepDisposition) -> bool {
    status == CommandStatus::Accepted && disposition == StepDisposition::Moved
}

async fn walk_step(
    client: &mut DevClientSession,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let to = destination(world, from, direction).ok_or("W05c step has no compiled landing")?;
    let outcome = client.step(direction).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    if outcome.disposition == StepDisposition::Blocked {
        let occupants = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entity| tile(entity.position).ok() == Some(to))
            .map(|entity| entity.entity);
        let occupant = super::harness_support::route_occupant(from == actual, occupants);
        evidence(&format!(
            "W05c_BLOCKED command_id={} server_sequence={} occupant={occupant:?}",
            outcome.command_id, outcome.result_server_sequence
        ));
    }
    if from == to
        || !accepted_move(outcome.status, outcome.disposition)
        || outcome.world_spatial_delta.as_ref().is_none_or(|delta| {
            delta.server_sequence <= outcome.result_server_sequence
                || tile(delta.value.actor_position).ok() != Some(to)
        })
        || actual != to
    {
        return Err(format!(
            "step=walk direction={direction:?} from={from:?} to={to:?} actual={actual:?} first-outcome={outcome:?}"
        ).into());
    }
    verdict::Harness::global().progress("W05c walk");
    client.service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms))).await?;
    Ok(())
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        walk_step(client, world, direction).await?;
        check_events(client, None)?;
    }
    Ok(())
}

fn live_occupied(client: &DevClientSession) -> TestResult<std::collections::BTreeSet<TilePos>> {
    Ok(client
        .world_entities()
        .ok_or("W05c route has no live entities")?
        .others()
        .filter_map(|entry| tile(entry.position).ok())
        .collect())
}

fn reject_detour(
    world: &BundleWorld,
    step: &str,
    from: TilePos,
    occupied: &std::collections::BTreeSet<TilePos>,
    unrestricted: &[StepDirection],
    chosen: StepDirection,
) -> TestResult {
    if unrestricted.first().is_some_and(|&direct| direct == chosen) {
        return Ok(());
    }
    let blocked = unrestricted
        .iter()
        .scan(from, |at, &direction| {
            *at = destination(world, *at, direction)?;
            Some(*at)
        })
        .find(|landing| occupied.contains(landing));
    Err(format!(
        "W05c_DETOUR step={step} from={from:?} occupied={blocked:?} alternate={:?}",
        destination(world, from, chosen)
    ).into())
}

async fn walk_to_anchor(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: TilePos,
) -> TestResult {
    let mut visited = std::collections::BTreeSet::new();
    loop {
        let here = tile(client.world_spatial().actor_position)?;
        if rashid_wander_area(here, target) {
            return Ok(());
        }
        if visited.len() >= 64 || !visited.insert(here) {
            return Err(format!("W05c approach exhausted the route to {target:?}").into());
        }
        let occupied = live_occupied(client)?;
        let goal = |at| rashid_wander_area(at, target);
        let direct = route_avoiding(world, here, goal, |at| !visited.contains(&at));
        let direction = route_avoiding(world, here, goal, |at| {
            !visited.contains(&at) && !occupied.contains(&at)
        })
        .and_then(|path| path.first().copied())
        .ok_or_else(|| format!("W05c no unoccupied route from {here:?} to {target:?}"))?;
        if let Some(direct) = direct {
            reject_detour(world, "weekday-anchor", here, &occupied, &direct, direction)?;
        }
        walk_once(client, world, &[direction]).await?;
    }
}

pub(super) async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: TilePos,
) -> TestResult<EntityRef> {
    if world
        .base()
        .tile(target.x, target.y, target.floor)
        .is_none()
    {
        return Err(format!(
            "step=walk-weekday-destination observed=Rashid-placement-outside-served-map to={target:?} source=tools/qualification/node_boot/run.sh:139"
        ).into());
    }
    walk_to_anchor(client, world, target).await.map_err(|error| { verdict::record_error(verdict::IndexedError::as_error(&error)); verdict::context(format!(
            "step=walk-weekday-destination observed={error} need=accepted-STEP-and-spatial-delta"
        ), error) })?;
    let id = {
        let entities = client
            .world_entities()
            .ok_or("step=observe-weekday-spawn observed=missing-world-entities")?;
        let mut named = entities.iter().filter(|entry| named_rashid(entry));
        let id = named
            .next()
            .ok_or("step=observe-weekday-spawn observed=Rashid-not-visible")?
            .entity;
        if named.next().is_some() {
            return Err("step=observe-weekday-spawn observed=duplicate-Rashid-actors".into());
        }
        id
    };
    for _ in 0..8 {
        let entities = client
            .world_entities()
            .ok_or("step=approach-Rashid observed=missing-world-entities")?;
        let actor = exact_rashid(entities.iter(), id, target)?;
        let here = tile(client.world_spatial().actor_position)?;
        let at = tile(actor.position)?;
        if rashid_wander_area(here, at) {
            return Ok(actor.entity);
        }
        let occupied = live_occupied(client)?;
        let path = route_avoiding(
            world, here, |cell| rashid_wander_area(cell, at), |cell| !occupied.contains(&cell),
        )
        .ok_or("step=approach-Rashid observed=no-route-to-visible-actor")?;
        let direction = path
            .first()
            .ok_or("step=approach-Rashid observed=no-approach-step")?;
        if let Some(direct) = route(world, here, |cell| rashid_wander_area(cell, at)) {
            reject_detour(world, "approach-Rashid", here, &occupied, &direct, *direction)?;
        }
        walk_once(client, world, &[*direction]).await?;
    }
    Err("step=approach-Rashid observed=actor-remained-out-of-talk-range".into())
}

fn accepted_talk(status: CommandStatus, disposition: npc::NpcIntentDisposition) -> bool {
    status == CommandStatus::Accepted && disposition == npc::NpcIntentDisposition::Ok
}

pub(super) async fn talk(client: &mut DevClientSession, actor: EntityRef, text: &str) -> TestResult<u64> {
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: actor,
        text: text.into(),
    })
    .map_err(|error| format!("NPC intent encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            npc::CAPABILITY_NPC_SERVICE_V1,
            npc::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = npc::decode_npc_intent_result(&reply.payload);
    if !matches!(&disposition, Ok(value) if accepted_talk(reply.status, *value)) {
        evidence(&format!(
            "W05c_TALK_FAILURE keyword={text:?} command_id={} server_sequence={} status={:?} disposition={disposition:?}",
            reply.command_id, reply.server_sequence, reply.status
        ));
    }
    let disposition = disposition.map_err(|error| format!("NPC intent reply: {error:?}"))?;
    if !accepted_talk(reply.status, disposition) {
        return Err(format!(
            "step=talk-{text} observed=status:{:?},reply:{disposition:?} need=Accepted/Ok",
            reply.status
        )
        .into());
    }
    Ok(reply.server_sequence)
}

pub(super) async fn open_trade(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    actor: EntityRef,
) -> TestResult<npc::NpcTradeWindow> {
    let greeting = talk(client, actor, "hi").await?;
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = npc::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("conversation delta: {error:?}"))?;
    if delta.server_sequence <= greeting {
        return Err("step=Rashid-greeting observed=stale-publication".into());
    }
    assert_global_greeting(clients, actor, &conversation).await?;
    check_events(client, None)?;
    trade_window(client, actor).await
}

async fn trade_window(client: &mut DevClientSession, actor: EntityRef) -> TestResult<npc::NpcTradeWindow> {
    let trade = talk(client, actor, "trade").await?;
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let trade_details = client
        .session_mut()
        .is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = npc::decode_npc_trade_window_for(&delta.payload, trade_details)
        .map_err(|error| format!("trade window delta: {error:?}"))?;
    if delta.server_sequence <= trade
        || window.open.map(|open| open.0) != Some(actor)
        || window.offers.is_empty()
    {
        return Err(format!(
            "step=talk-trade observed=window:{window:?} need=new-nonempty-Rashid-trade-window"
        )
        .into());
    }
    check_events(client, Some(delta.server_sequence))?;
    Ok(window)
}

fn outside_rashid_range(at: TilePos, anchor: TilePos) -> bool {
    at.floor == anchor.floor
        && u32::from(at.x.abs_diff(anchor.x).max(at.y.abs_diff(anchor.y)))
            > npc::TALK_RANGE_TILES + 3
}

fn range_refused(status: CommandStatus, disposition: npc::NpcIntentDisposition) -> bool {
    // NPC command envelopes acknowledge a well-formed intent; its disposition carries the refusal.
    status == CommandStatus::Accepted && disposition == npc::NpcIntentDisposition::NotInRange
}

async fn refusal(
    client: &mut DevClientSession,
    world: &BundleWorld,
    actor: EntityRef,
    npc_position: TilePos,
    admitted_tile: TilePos,
) -> TestResult {
    let mut farewell_seen = false;
    let mut window_closed = false;
    let mut visited = std::collections::BTreeSet::new();
    let mut refused_at = tile(client.world_spatial().actor_position)?;
    while refused_at == admitted_tile || !outside_rashid_range(refused_at, npc_position) {
        if visited.len() >= 64 || !visited.insert(refused_at) {
            return Err("step=leave-range observed=route-budget-exhausted".into());
        }
        let occupied = live_occupied(client)?;
        let path = route_avoiding(
            world,
            refused_at,
            |at| at != admitted_tile && outside_rashid_range(at, npc_position),
            |at| !visited.contains(&at) && !occupied.contains(&at),
        )
        .ok_or("step=leave-range observed=no-unoccupied-route need=walkable-tile-beyond-NPC-range")?;
        let direction = path.first().ok_or("step=leave-range observed=empty-route")?;
        walk_step(client, world, *direction).await?;
        // Leaving the live focus can publish one farewell and one empty window.
        // Check those publications during movement, before the asserted refusal.
        check_publications(client, |event| match event {
            SessionEvent::NpcConversation(delta)
                if delta.value.open.is_none()
                    && delta.value.lines.as_slice() == ["Farewell."] =>
            {
                !std::mem::replace(&mut farewell_seen, true)
            }
            SessionEvent::NpcTradeWindow(delta) if delta.value == npc::NpcTradeWindow::default() => {
                !std::mem::replace(&mut window_closed, true)
            }
            _ => false,
        })?;
        refused_at = tile(client.world_spatial().actor_position)?;
    }
    check_events(client, None)?;
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: actor,
        text: "trade".into(),
    })
    .map_err(|error| format!("refusal intent encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            npc::CAPABILITY_NPC_SERVICE_V1,
            npc::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = npc::decode_npc_intent_result(&reply.payload);
    evidence(&format!(
        "W05c_REFUSAL rule=range actor={actor:?} command_id={} server_sequence={} status={:?} reply={disposition:?}",
        reply.command_id, reply.server_sequence, reply.status
    ));
    let disposition = disposition.map_err(|error| format!("refusal reply: {error:?}"))?;
    if !range_refused(reply.status, disposition) {
        return Err(format!("step=out-of-range-refusal observed=status:{:?},reply:{disposition:?} need=Accepted/NotInRange", reply.status).into());
    }
    client.service_liveness(Duration::from_millis(250)).await?;
    check_events(client, None)?;
    if tile(client.world_spatial().actor_position)? != refused_at {
        return Err("step=out-of-range-refusal observed=position-changed".into());
    }
    Ok(())
}

/// The native session queues pushed state while waiting for its correlated command result.
pub(super) fn check_events(client: &mut DevClientSession, after: Option<u64>) -> TestResult {
    checked_events(client, after).map(|_| ())
}

fn checked_events(client: &mut DevClientSession, after: Option<u64>) -> TestResult<Vec<SessionEvent>> {
    let mut conversation_seen = false;
    check_publications(client, |event| match event {
        SessionEvent::NpcConversation(delta) => {
            !std::mem::replace(&mut conversation_seen, true)
                && after.is_some_and(|sequence| delta.server_sequence <= sequence)
        }
        _ => false,
    })
}

fn check_publications(
    client: &mut DevClientSession,
    mut allow_publication: impl FnMut(&SessionEvent) -> bool,
) -> TestResult<Vec<SessionEvent>> {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("W05c unexpected duplicate outcomes {duplicates:?}").into());
    }
    let events = client.take_events();
    for event in &events {
        let unexpected = match event {
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::QuestLog(_) => true,
            SessionEvent::AchievementEarned(_)
            | SessionEvent::NpcConversation(_)
            | SessionEvent::NpcTradeWindow(_) => !allow_publication(event),
            _ => false,
        };
        if unexpected {
            return Err(format!("W05c unexpected pushed state {event:?}").into());
        }
    }
    Ok(events)
}

pub(super) async fn logout(client: &mut DevClientSession, database_url: &str) -> TestResult {
    super::harness_support::asserted_logout(client, database_url).await?;
    check_events(client, None)
}

/// Preserve slot, display order, type, count and appearance across new session handles.
pub(super) fn inventory_contents(
    client: &DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    let mut inventory = client.inventory().ok_or("W05c missing inventory snapshot")?.clone();
    for entry in inventory
        .main_backpack
        .iter_mut()
        .chain(inventory.entries.iter_mut())
        .chain(inventory.equipment.iter_mut().map(|equipped| &mut equipped.item))
    {
        entry.handle = std::num::NonZeroU64::MIN;
    }
    Ok(inventory)
}

/// Compare durable placement and item facts, including descendants of closed bags.
pub(super) async fn durable_items(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    use sqlx::Connection as _;

    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let items = sqlx::query_scalar(
        "WITH RECURSIVE items(id, placement) AS (
             SELECT item_instance_id, to_jsonb(slot)
             FROM game_character_equipment_slots AS slot
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(slot)
             FROM game_item_container_slots AS slot
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(entry)
             FROM game_item_container_entries AS entry
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
             UNION
             SELECT child.item_instance_id, to_jsonb(child)
             FROM items JOIN game_item_nested_entries AS child ON child.parent_item_instance_id=items.id
             WHERE child.world_id=encode($2,'hex')::uuid
         )
         SELECT jsonb_build_array(items.placement, to_jsonb(instance))::text AS facts
         FROM items JOIN game_item_instances AS instance ON instance.item_instance_id=items.id
         ORDER BY facts",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?;
    Ok(items)
}

pub(super) async fn recognized_trader(clients: &SeamClients<'_>) -> TestResult<bool> {
    use oteryn_gameplay_content::content::npc_catalogue::quest_access;
    use sqlx::Connection as _;

    let rule = quest_access::rule(oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY)?
        .ok_or("W05c Rashid has no native service access rule")?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let recognized = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_character_quest_states AS quest
            JOIN game_character_quest_tracks AS track USING (character_id, quest_key)
            WHERE quest.character_id=encode($1,'hex')::uuid
              AND quest.quest_key=$2
              AND quest.completed_character_revision IS NOT NULL
              AND track.track_key=$3
              AND track.value BETWEEN $4 AND $5
        )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(&rule.quest)
    .bind(&rule.track)
    .bind(rule.minimum)
    .bind(rule.maximum)
    .fetch_one(&mut db)
    .await?;
    Ok(recognized)
}

pub(super) async fn assert_unrecognized_refusal(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    actor: EntityRef,
) -> TestResult {
    if recognized_trader(clients).await?
        || recognition_receipts(clients).await? != 0
        || recognition_achievements(clients).await? != 0
    {
        return Err("step=Rashid-quest-access observed=recognized-before-mission".into());
    }
    const GLOBAL_REFUSAL: &str = "Sorry, but you do not belong to my exclusive customers. I have to make sure that I can trust in the quality of your wares.";
    let command_id = client.session_mut().next_command_id();
    let result = talk(client, actor, "trade").await?;
    client.service_liveness(Duration::from_secs(1)).await?;
    let mut refused = false;
    for event in checked_events(client, Some(u64::MAX))? {
        if let SessionEvent::NpcConversation(delta) = event {
            if delta.server_sequence <= result
                || delta.value.open != Some((actor, npc::NpcConversationState::Open))
                || delta.value.lines.as_slice() != [GLOBAL_REFUSAL]
            {
                return Err(format!("step=Rashid-quest-access unexpected refusal {delta:?}").into());
            }
            refused = true;
        }
    }
    if !refused {
        return Err("step=Rashid-quest-access missing Global refusal".into());
    }
    evidence(&format!("W05c_REFUSAL rule=recognition actor={actor:?} command_id={command_id} server_sequence={result}"));
    Ok(())
}

pub(super) async fn assert_global_greeting(
    clients: &SeamClients<'_>,
    actor: EntityRef,
    conversation: &npc::NpcConversation,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    if conversation.open != Some((actor, npc::NpcConversationState::Open))
        || conversation.lines.as_slice() != [format!("Ah, a customer! Be greeted, {name}!")]
    {
        return Err(format!("step=Rashid-greeting observed={conversation:?}").into());
    }
    Ok(())
}

pub(super) async fn recognition_receipts(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND completes
           AND quest_key='oteryn:quest.the_travelling_trader_quest'
           AND transition_key='oteryn:quest-reward/chosen/trader/recognised'
           AND values_before=ARRAY[12::bigint] AND values_after=ARRAY[13::bigint]",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?)
}

pub(super) async fn recognition_achievements(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements AS a
         JOIN game_character_roots AS c ON a.account_id=c.account_id
         WHERE c.character_id=encode($1,'hex')::uuid
           AND a.achievement_key='oteryn:achievement/recognised_trader'",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?)
}

pub(super) async fn recognize_trader(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    actor: EntityRef,
) -> TestResult {
    let stage = trader_stage(clients).await?;
    if stage != 12 {
        return Err(format!("step=Travelling-Trader-final stage={stage} expected=12 from live prior missions").into());
    }
    const GLOBAL_RECOGNITION: &str = "Ah, right. <ahem> I hereby declare you - one of my recognised traders! Feel free to offer me your wares, just ask me for a trade!";
    tokio::time::sleep(Duration::from_millis(260)).await;
    let result = talk(client, actor, "mission").await?;
    let delta = client.session_mut().read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1).await?;
    let conversation = npc::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("Rashid mission delta: {error:?}"))?;
    if delta.server_sequence <= result
        || conversation.open != Some((actor, npc::NpcConversationState::Open))
        || conversation.lines.as_slice() != [GLOBAL_RECOGNITION]
        || !recognized_trader(clients).await?
        || recognition_receipts(clients).await? != 1
        || recognition_achievements(clients).await? != 1
    {
        return Err(format!("step=Rashid-mission result_sequence={result} observed={conversation:?} need=Global-recognition-and-one-native-12-to-13-completion").into());
    }
    use oteryn_protocol_oteryn::achievement_notices::{
        STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, decode_achievement_earned,
    };
    let achievement = client.session_mut()
        .read_gated_delta(STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, 1)
        .await?;
    let earned = decode_achievement_earned(&achievement.payload)
        .map_err(|error| format!("Rashid achievement delta: {error:?}"))?;
    if achievement.server_sequence <= delta.server_sequence
        || (achievement.base_revision, achievement.new_revision) != (0, 1)
        || earned.key != "oteryn:achievement/recognised_trader"
        || earned.name != "Recognised Trader"
        || (earned.watermark.fact_count, earned.watermark.total_points) != (1, 3)
    {
        return Err(format!("step=Rashid-mission-achievement observed={earned:?}").into());
    }
    check_events(client, None)?;
    evidence(&format!(
        "W05c_RECOGNITION actor={actor:?} result_sequence={result} publication_sequence={} achievement_sequence={}",
        delta.server_sequence, achievement.server_sequence
    ));
    Ok(())
}

async fn trader_stage(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid
           AND track_key='oteryn:quest-progress/chosen/travelling-trader/stage'",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_optional(&mut db)
    .await?
    .unwrap_or(-1))
}

pub(super) async fn earn_deer_trophy(client: &mut DevClientSession) -> TestResult {
    let item = provisioning::item_reference(
        &provisioning::item_index()?, 7397,
    )?;
    if client.inventory().ok_or("W05c missing inventory")?.entries.iter()
        .any(|entry| entry.item_definition_ref == item)
    {
        return Err("W05c trophy already present before hunt".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session.clone(), "oteryn:qualification.w05c.hunter".into()).await
        .map_err(|reason| format!("W05c Hunter spawn refused: {reason}"))?;
    let (spawn, corpse) = answer.rsplit_once(' ').ok_or("W05c missing expected corpse identity")?;
    let corpse = crate::node::operator_files::hex_bytes::<16>(corpse)
        .map_err(|_| "W05c malformed expected corpse identity")?;
    let target = parse_spawned_entity(spawn)?;
    evidence(&format!("W05c_FIXTURE session={session} spawn=Hunter actor={target:?}"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let hunter = loop {
        if let Some(entities) = client.world_entities()
            && entities.get(&target).is_some()
        {
            break *super::harness_support::exact_visible_actor(entities.iter(), target, "Hunter")?;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("W05c no Hunter visibility for exact actor {target:?}").into());
        }
        client.service_liveness(remaining.min(Duration::from_millis(100))).await?;
        check_events(client, None)?;
    };
    if hunter.kind != EntityKind::Creature {
        return Err(format!("W05c Hunter has wrong kind: {:?}", hunter.kind).into());
    }
    super::full_row_s06::loot_hunter(client, hunter, Some(corpse)).await?;
    let loot = client.open_container().ok_or("W05c missing Hunter corpse view")?;
    let mut trophies = loot.entries.iter().filter(|entry| entry.item_definition_ref == item);
    let trophy = trophies.next().ok_or("W05c Hunter corpse roll yielded no deer trophy")?;
    if trophy.count.get() != 1 || trophies.next().is_some() {
        return Err("W05c Hunter corpse must contain exactly one trophy".into());
    }
    let source = trophy.handle;
    let moved = client.move_item(&oteryn_dev_client::ItemMoveIntent {
        source,
        destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
    }).await?;
    if moved.status != CommandStatus::Accepted
        || moved.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
    {
        return Err(format!("W05c trophy move refused: {moved:?}").into());
    }
    evidence(&format!("W05c_TROPHY_LOOT hunter={target:?} trophy_handle={source:?} move={moved:?}"));
    Ok(())
}

pub(super) async fn start_trader_missions(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    actor: EntityRef,
) -> TestResult {
    if trader_stage(clients).await? != -1 {
        return Err("step=Travelling-Trader-start expected no prior quest progress".into());
    }
    for keyword in ["mission", "yes"] {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let mut expected_items = None;
        if keyword == "yes" {
            let mut items = durable_items(clients).await?;
            let before = items.len();
            items.retain(|item| !item.contains(r#""oteryn:item.tibia.i7397""#));
            if before.checked_sub(items.len()) != Some(1) {
                return Err("W05c requires exactly one carried trophy before hand-in".into());
            }
            expected_items = Some(items);
        }
        let sequence = talk(client, actor, keyword).await?;
        let delta = client.session_mut()
            .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1).await?;
        let conversation = npc::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("Travelling Trader {keyword} dialogue: {error:?}"))?;
        if delta.server_sequence <= sequence
            || conversation.open != Some((actor, npc::NpcConversationState::Open))
            || (keyword == "mission"
                && conversation.lines.as_slice() != ["Bring me a rare deer trophy. May I take it?"])
        {
            return Err(format!("step=Travelling-Trader-{keyword} result_sequence={sequence} observed={conversation:?}").into());
        }
        let stage = trader_stage(clients).await?;
        let expected = if keyword == "yes" { 1 } else { -1 };
        if stage != expected
            || (keyword == "yes" && conversation.lines.as_slice() != ["Your trading mission is recorded."])
        {
            return Err(format!(
                "step=Travelling-Trader-{keyword} result_sequence={sequence} stage={stage} expected={expected} dialogue={:?}",
                conversation.lines,
            ).into());
        }
        if let Some(items) = expected_items {
            if durable_items(clients).await? != items {
                return Err("W05c hand-in changed durable items other than the trophy".into());
            }
            evidence(&format!("W05c_TROPHY_HAND_IN actor={actor:?} result_sequence={sequence} stage=1"));
        }
    }
    Ok(())
}

struct NightTransitions {
    previous: Option<bool>,
    sunrise: bool,
    sunset: bool,
}

impl NightTransitions {
    fn observe(&mut self, minute: u32, position: Option<TilePos>) -> TestResult<bool> {
        use oteryn_gameplay_world::world_clock::{
            MIN_DELTA_INTERVAL_MS, SUNRISE_START, TIBIAN_MINUTE_MS, in_world_time,
        };

        let day = in_world_time(minute, SUNRISE_START, FITZMAURICE_NIGHT_START);
        if day == position.is_some() {
            return Err(format!(
                "step={DAY_NIGHT_ACTION} observed=phase-presence-mismatch minute={minute} position={position:?} source={DAY_NIGHT_OWNER}"
            ).into());
        }
        if self.previous.replace(day).is_some_and(|before| before != day) {
            let boundary = if day { SUNRISE_START } else { FITZMAURICE_NIGHT_START };
            let wire_bound = u32::try_from(MIN_DELTA_INTERVAL_MS / TIBIAN_MINUTE_MS)?;
            if !(boundary..=boundary + wire_bound).contains(&minute)
                || (!day && position != Some(FITZMAURICE))
            {
                return Err(format!(
                    "step={DAY_NIGHT_ACTION} observed=late-or-displaced-transition minute={minute} boundary={boundary} position={position:?} source={DAY_NIGHT_OWNER}"
                ).into());
            }
            self.sunrise |= day;
            self.sunset |= !day;
        }
        Ok(self.sunrise && self.sunset)
    }
}

fn named_fitzmaurice(entity: &WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Npc
        && entity.display_name.is_some_and(|name| name.as_str() == Ok("Fitzmaurice"))
}

fn fitzmaurice_at(
    entities: impl Iterator<Item = WorldSpatialEntity>,
) -> TestResult<Option<TilePos>> {
    let mut matching = entities.filter(named_fitzmaurice);
    let Some(resident) = matching.next() else {
        return Ok(None);
    };
    let at = tile(resident.position)?;
    if matching.next().is_some()
        || at.floor != FITZMAURICE.floor
        || at
            .x
            .abs_diff(FITZMAURICE.x)
            .max(at.y.abs_diff(FITZMAURICE.y))
            > 2
    {
        return Err(format!("step={DAY_NIGHT_ACTION} observed=duplicate-or-misplaced-Fitzmaurice at={at:?} source={DAY_NIGHT_OWNER}").into());
    }
    Ok(Some(at))
}

fn fitzmaurice_step(
    world: &BundleWorld,
    from: TilePos,
    occupied: &std::collections::BTreeSet<TilePos>,
) -> Option<StepDirection> {
    [StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West]
        .into_iter()
        .find(|&direction| destination(world, from, direction).is_some_and(|at| {
            at != FITZMAURICE && rashid_wander_area(at, FITZMAURICE) && !occupied.contains(&at)
        }))
}

fn fitzmaurice_staging_tile(world: &BundleWorld) -> TestResult<TilePos> {
    (-3..=3)
        .flat_map(|dy| (-3..=3).map(move |dx| (dx, dy)))
        .find_map(|(dx, dy)| {
            let at = TilePos {
                x: FITZMAURICE.x.checked_add_signed(dx)?,
                y: FITZMAURICE.y.checked_add_signed(dy)?,
                ..FITZMAURICE
            };
            (at != FITZMAURICE
                && world.base().tile(at.x, at.y, at.floor).is_some_and(|ground| ground.walkable())
                && world.enterable(at)
                && fitzmaurice_step(world, at, &Default::default()).is_some())
            .then_some(at)
        })
        .ok_or_else(|| "step=Fitzmaurice-placement observed=no-connected-observer-tile".into())
}

async fn observe_day_night_transition(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2, world_clock::CAPABILITY_WORLD_LIGHT_V1,
    };

    verdict::Harness::global().progress(DAY_NIGHT_ACTION);
    walk_to_anchor(client, world, FITZMAURICE).await?;
    let here = tile(client.world_spatial().actor_position)?;
    let direction = fitzmaurice_step(world, here, &live_occupied(client)?)
        .ok_or("step=Fitzmaurice-approach observed=no-unoccupied-observer-step")?;
    walk_once(client, world, &[direction]).await?;
    if ![
        CAPABILITY_WORLD_LIGHT_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    ]
    .iter()
    .all(|capability| client.selected_capabilities().contains(capability))
    {
        return Err(format!("step={DAY_NIGHT_ACTION} observed=missing-world-clock-or-entity-name-capability source={DAY_NIGHT_OWNER}").into());
    }

    check_events(client, None)?;
    let mut residents: BTreeMap<_, _> = client
        .world_entities()
        .ok_or("day-night observation has no spatial entities")?
        .iter()
        .filter(|entity| named_fitzmaurice(entity))
        .map(|entity| (entity.entity, *entity))
        .collect();
    use oteryn_gameplay_world::world_clock::{
        MIN_DELTA_INTERVAL_MS, SUNRISE_START, TIBIAN_MINUTE_MS, in_world_time,
    };
    use oteryn_protocol_oteryn::world_clock::{STATE_DOMAIN_WORLD_CLOCK, decode_world_clock};

    let snapshot = client.session_mut().gated_snapshot(STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("step=Fitzmaurice-approach observed=missing-admission-clock")?;
    let baseline = decode_world_clock(&snapshot.payload)
        .map_err(|error| format!("step=Fitzmaurice-approach invalid-admission-clock {error:?}"))?;
    let minute = u32::from(baseline.tibian_minute);
    let day = in_world_time(minute, SUNRISE_START, FITZMAURICE_NIGHT_START);
    let observed = fitzmaurice_at(residents.values().copied())?;
    let mut transitions = NightTransitions {
        previous: (day != observed.is_some()).then_some(day),
        sunrise: false,
        sunset: false,
    };

    // The clock and timed NPC updates may arrive in either order. Correlate
    // them within the unused portion of the existing clock observation window.
    let mut pending_edge = None::<(u32, tokio::time::Instant)>;
    let now = tokio::time::Instant::now();
    let deadline = now + Duration::from_secs(W05C_BUDGET_SECONDS);
    let activity_interval = Duration::from_secs(600);
    let mut next_activity = now + activity_interval;
    verdict::Harness::global().bounded_wait(deadline, DAY_NIGHT_ACTION);
    while tokio::time::Instant::now() < deadline {
        if pending_edge.is_none() && tokio::time::Instant::now() >= next_activity {
            // A night can outlast the gameplay idle limit even while transport pings succeed.
            let cleared = client.session_mut().attack_target(None).await?;
            if cleared.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
                return Err(format!("step={DAY_NIGHT_ACTION} observed=attack-clear-refused reply={cleared:?} source={DAY_NIGHT_OWNER}").into());
            }
            next_activity = tokio::time::Instant::now() + activity_interval;
        }
        let wait = pending_edge.map_or(Duration::from_secs(1), |(_, until)| {
            until.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_secs(1))
        });
        client.service_liveness(wait).await?;
        let mut complete = false;
        for event in checked_events(client, None)? {
            let minute = match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    for entity in delta.value.leave {
                        residents.remove(&entity);
                    }
                    for entity in delta.value.enter.into_iter().chain(delta.value.update) {
                        if named_fitzmaurice(&entity) {
                            residents.insert(entity.entity, entity);
                        }
                    }
                    let Some((minute, _)) = pending_edge else { continue };
                    let observed = fitzmaurice_at(residents.values().copied())?;
                    if in_world_time(minute, SUNRISE_START, FITZMAURICE_NIGHT_START) == observed.is_some() {
                        continue;
                    }
                    pending_edge = None;
                    minute
                }
                SessionEvent::WorldClock(delta) => {
                    if let Some((minute, _)) = pending_edge {
                        return Err(format!("step={DAY_NIGHT_ACTION} observed=missing-visibility-edge minute={minute} source={DAY_NIGHT_OWNER}").into());
                    }
                    let minute = u32::from(delta.value.tibian_minute);
                    let observed = fitzmaurice_at(residents.values().copied())?;
                    let day = in_world_time(minute, SUNRISE_START, FITZMAURICE_NIGHT_START);
                    let boundary = if day { SUNRISE_START } else { FITZMAURICE_NIGHT_START };
                    let remaining = minute.checked_sub(boundary).and_then(|elapsed| {
                        MIN_DELTA_INTERVAL_MS.checked_sub(u64::from(elapsed) * TIBIAN_MINUTE_MS)
                    });
                    if day == observed.is_some()
                        && let Some(remaining) = remaining.filter(|&ms| ms > 0)
                    {
                        pending_edge = Some((minute, tokio::time::Instant::now()
                            + Duration::from_millis(remaining)));
                        continue;
                    }
                    minute
                }
                _ => continue,
            };
            let observed = fitzmaurice_at(residents.values().copied())?;
            let prior = transitions.previous;
            complete |= transitions.observe(minute, observed)?;
            if prior.is_some() && prior != transitions.previous {
                evidence(&format!("W05c_CLOCK minute={minute} Fitzmaurice={observed:?}"));
            }
        }
        if let Some((minute, until)) = pending_edge
            && tokio::time::Instant::now() >= until
        {
            return Err(format!("step={DAY_NIGHT_ACTION} observed=missing-visibility-edge minute={minute} source={DAY_NIGHT_OWNER}").into());
        }
        if complete {
            return Ok(());
        }
    }
    Err(format!(
        "step={DAY_NIGHT_ACTION} observed=sunrise:{},sunset:{} need=both-Fitzmaurice-transitions source={DAY_NIGHT_OWNER}", transitions.sunrise, transitions.sunset
    ).into())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let world = qualification_world(clients)?;
    let capture_root = client_row_w05c::fresh_capture_directory(true)?;
    let capture_root = capture_root.as_path();
    let observer = character_prep::dedicated_character(clients, "NODE_BOOT_W05C_OBSERVER_ACCOUNT").await?;
    let observer_clients = observer.clients(clients);
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W05C_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    if observer_clients.characters[0] == clients.characters[0] {
        return Err("step=Fitzmaurice-placement observed=observer-reuses-trader".into());
    }
    let target = weekday_tile(clients).await?;
    let mut client = admit_weekday(clients, world, target, 0xe5).await?;
    let admitted_tile = tile(client.world_spatial().actor_position)?;
    earn_deer_trophy(&mut client).await?;
    let actor = approach(&mut client, world, target).await?;
    row.pass("walk-weekday-destination");
    let (greeting_sequence, greeting) = client_row_w05c::talk(
        &mut client, actor, "hi", npc::STATE_DOMAIN_NPC_CONVERSATION, capture_root, "w05c-conversation.bin",
    ).await?;
    let conversation = npc::decode_npc_conversation(&greeting)
        .map_err(|error| format!("Rashid greeting delta: {error:?}"))?;
    assert_global_greeting(clients, actor, &conversation).await?;
    check_events(&mut client, None)?;
    assert_unrecognized_refusal(clients, &mut client, actor).await?;
    row.pass("unrecognized-trader-refusal");
    start_trader_missions(clients, &mut client, actor).await?;
    recognize_trader(clients, &mut client, actor).await?;
    let items = durable_items(clients).await?;
    let inventory = inventory_contents(&client)?;
    let first_session = client.join_snapshot().game_session_id;
    let (window_sequence, bytes) = client_row_w05c::talk(
        &mut client, actor, "trade", npc::STATE_DOMAIN_NPC_TRADE_WINDOW, capture_root, "w05c-window.bin",
    ).await?;
    let window = client_row_w05c::captured_window(&mut client, capture_root, &bytes)?;
    if window_sequence <= greeting_sequence
        || window.open.map(|open| open.0) != Some(actor)
    {
        return Err("step=Rashid-window observed=stale-or-wrong-NPC".into());
    }
    check_events(&mut client, Some(window_sequence))?;
    row.pass("weekday-dialogue-trade");
    refusal(&mut client, world, actor, target, admitted_tile).await?;
    row.pass("out-of-range-refusal");
    let saved_tile = tile(client.world_spatial().actor_position)?;
    if saved_tile == admitted_tile {
        return Err("step=logout-position observed=unchanged-from-admission".into());
    }
    logout(&mut client, clients.url).await?;
    drop(client);

    let mut fresh = connect_character(clients, 0xe6, 0).await?;
    if fresh.join_snapshot().game_session_id == first_session {
        return Err("step=fresh-admission observed=reused-game-session need=new-session".into());
    }
    let resumed_tile = tile(fresh.world_spatial().actor_position)?;
    if resumed_tile != saved_tile {
        return Err(format!(
            "step=fresh-admission-position observed={resumed_tile:?} need={saved_tile:?}"
        )
        .into());
    }
    if durable_items(clients).await? != items || inventory_contents(&fresh)? != inventory {
        return Err("step=fresh-admission observed=item-or-placement-change".into());
    }
    let fresh_target = weekday_tile(clients).await?;
    let actor = approach(&mut fresh, world, fresh_target).await?;
    if !recognized_trader(clients).await? {
        return Err("step=Rashid-quest-access observed=recognition-missing-after-relog".into());
    }
    let reopened = open_trade(clients, &mut fresh, actor).await?;
    client_row_w05c::assert_global_offers(&reopened)?;
    row.pass("fresh-admission-weekday-trade");
    logout(&mut fresh, clients.url).await?;
    if durable_items(clients).await? != items
        || recognition_receipts(clients).await? != 1
        || recognition_achievements(clients).await? != 1
    {
        return Err("step=final-logout observed=durable-item-or-recognition-change".into());
    }

    let mut initial = connect_character(&observer_clients, 0xe8, 0).await?;
    logout(&mut initial, clients.url).await?;
    drop(initial);
    let observer_items = durable_items(&observer_clients).await?;
    let mut observer = admit_staged(
        &observer_clients, fitzmaurice_staging_tile(world)?, FITZMAURICE, 0xe9,
    ).await?;
    let timed = observe_day_night_transition(&mut observer, world).await;
    let cleanup = logout(&mut observer, observer_clients.url).await;
    timed?;
    cleanup?;
    if durable_items(&observer_clients).await? != observer_items {
        return Err("step=Fitzmaurice-logout observed=durable-item-change".into());
    }
    row.pass(DAY_NIGHT_ACTION);
    if !row.is_complete() {
        return Err("W05c cannot publish an incomplete journey capture".into());
    }
    client_row_w05c::completed_capture(capture_root, "W05c.full")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_attempt_acceptance_rejects_movement_refusals_and_talk_replays() {
        for refused in [StepDisposition::Rejected, StepDisposition::TooEarly, StepDisposition::Blocked] {
            assert!(!accepted_move(CommandStatus::Accepted, refused));
        }
        assert!(accepted_move(CommandStatus::Accepted, StepDisposition::Moved));
        assert!(!accepted_talk(CommandStatus::DuplicateReplay, npc::NpcIntentDisposition::Ok));
        assert!(accepted_talk(CommandStatus::Accepted, npc::NpcIntentDisposition::Ok));
    }

    #[test]
    fn fitzmaurice_requires_both_boundaries_and_the_spawn_anchor() -> TestResult {
        let start = || NightTransitions { previous: None, sunrise: false, sunset: false };
        let mut valid = start();
        assert!(!valid.observe(349, Some(FITZMAURICE))?);
        assert!(!valid.observe(360, None)?);
        assert!(!valid.observe(1050, None)?);
        assert!(!valid.observe(1079, None)?);
        assert!(valid.observe(1080, Some(FITZMAURICE))?);

        let mut delayed = start();
        delayed.observe(1070, None)?;
        assert!(delayed.observe(1085, Some(FITZMAURICE)).is_err());

        let mut displaced = start();
        displaced.observe(1070, None)?;
        let wrong = TilePos { x: FITZMAURICE.x + 1, ..FITZMAURICE };
        assert!(displaced.observe(1080, Some(wrong)).is_err());

        let mut early = start();
        early.observe(1040, None)?;
        assert!(early.observe(1050, Some(FITZMAURICE)).is_err());
        assert!(early.observe(1079, Some(FITZMAURICE)).is_err());
        Ok(())
    }

    #[test]
    fn review_rashid_refusal_covers_the_whole_wander_area() {
        let anchor = TilePos {
            x: 100,
            y: 100,
            floor: -7,
        };
        assert!(!outside_rashid_range(TilePos { x: 107, ..anchor }, anchor));
        assert!(outside_rashid_range(TilePos { x: 108, ..anchor }, anchor));
        assert!(range_refused(
            CommandStatus::Accepted,
            npc::NpcIntentDisposition::NotInRange
        ));
        assert!(!range_refused(
            CommandStatus::Accepted,
            npc::NpcIntentDisposition::RateLimited
        ));
    }

    #[test]
    fn rashid_can_wander_three_tiles_on_the_scheduled_floor() {
        let target = TilePos {
            x: 32328,
            y: 31782,
            floor: -6,
        };
        assert!(rashid_wander_area(
            TilePos {
                x: 32331,
                y: 31779,
                ..target
            },
            target
        ));
        assert!(!rashid_wander_area(TilePos { x: 32332, ..target }, target));
        assert!(!rashid_wander_area(
            TilePos {
                floor: -7,
                ..target
            },
            target
        ));
    }

    #[test]
    fn rashid_route_uses_the_authored_signed_floor() {
        assert_eq!(GLOBAL_WEEKDAY_TILES[3], (33_066, 32_879, -6));
    }

    #[test]
    fn weekday_trade_alone_does_not_qualify_day_night_spawns() {
        let mut row = Row::new();
        for action in ACTIONS
            .iter()
            .copied()
            .filter(|action| *action != DAY_NIGHT_ACTION)
        {
            row.pass(action);
        }
        assert!(!row.is_complete());
        row.pass(DAY_NIGHT_ACTION);
        assert!(row.is_complete());
    }

    #[test]
    fn verdict_requires_each_lifecycle_action() {
        let mut row = Row::new();
        for action in ACTIONS {
            row.pass(action);
        }
        assert!(row.failure.is_none());
        assert!(ACTIONS.iter().all(|action| row.passed.contains(action)));
        row.pass(ACTIONS[0]);
        assert!(row.failure.is_some());
    }

    #[test]
    fn evidence_is_one_token() {
        assert_eq!(
            compact("step=x observed=timed out"),
            "step=x-observed=timed-out"
        );
    }
}
