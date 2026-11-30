//! S02 full-row player scenario, derived from the matrix, crystal re-audit, and
//! `gameplay_transport::{party_command,party_skull}` owners:
//!
//! 1. Admit two distinct provisioned characters, walk both from town to adjacent
//!    unprotected tiles, and query their native party/icon state; both start outside a party.
//! 2. The first player sends PARTY Invite for the visible second player.  Assert an accepted
//!    party reply/current-view delta and the observer-relative yellow/blue invitation shields.
//! 3. Through ordinary combat controls, the first player selects Open-PvP Red Fist with secure
//!    mode off and sends ATTACK for the second player.  Assert accepted mode and attack replies,
//!    a victim-health delta, and the victim's observer-relative white skull for the aggressor.
//! 4. While that live aggression exists, the invited player sends PARTY Accept.  Assert the
//!    `Rejected`/`AGGRESSION_CONFLICT` refusal, an unchanged non-member party view, and the
//!    still-present invitation (the aggression join guard must not consume durable state).
//! 5. After the player-visible combat/skull lock naturally expires, send PARTY Accept again.
//!    Assert exact membership and icons, then send a protected attack and check for HP loss.
//! 6. Log both players out normally, freshly admit both characters, walk them back into
//!    visibility, and re-query. Assert new game-session ids, no retained membership or invitations,
//!    and neutral shields and skulls in both directions.
//! 7. Form a new party and verify the explicit PARTY Leave result and both players’ cleanup.

use super::harness_support::{self, DamageKey, DamageValue, ServerDamageEvidence};
use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, SessionEvent, StepOutcome};
use oteryn_protocol_oteryn::{CommandStatus, party_skull};
use std::collections::BTreeSet;

const STEPS: &[&str] = &[
    "admit-walk-neutral",
    "invite-shields",
    "aggression-white-skull",
    "join-guard-refusal",
    "join-party-exemption",
    "fresh-admission-durable",
    "explicit-leave",
];

struct Row {
    started: std::time::Instant,
    passed: BTreeSet<&'static str>,
}

impl Row {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            passed: BTreeSet::new(),
        }
    }
    fn pass(&mut self, step: &'static str, observed: impl std::fmt::Debug) {
        if STEPS.contains(&step) && self.passed.insert(step) {
            evidence(&format!(
                "S02_CHECK step={step} status=PASS observed={observed:?}"
            ));
        }
    }
    fn finish(self, result: &TestResult) {
        let complete = result.is_ok() && STEPS.iter().all(|step| self.passed.contains(step));
        if let Err(error) = result {
            evidence(&format!("S02_GAP observed={error}"));
        }
        evidence(&format!(
            "e2e_all scenario=S02.full status={} seconds={:.3} evidence={}",
            if complete { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
            if complete {
                "party-shields-skulls-guard-relogin"
            } else {
                "step-observation-in-S02_GAP"
            },
        ));
    }
}

type PartyResult = oteryn_dev_client::client_runtime::party::party::PartyResult;
use oteryn_dev_client::client_runtime::party::party::{PartyDisposition, PartyIntent};

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("S02 own entity view absent")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "S02 own entity absent".into())
}

async fn party(
    client: &mut DevClientSession,
    intent: Option<PartyIntent>,
) -> TestResult<(PartyDisposition, PartyResult)> {
    let (_, disposition, view) = party_with_receipt(client, intent).await?;
    Ok((disposition, view))
}

async fn party_with_receipt(
    client: &mut DevClientSession,
    intent: Option<PartyIntent>,
) -> TestResult<(u64, PartyDisposition, PartyResult)> {
    use oteryn_dev_client::client_runtime::party as runtime;
    let query_only = intent.is_none();
    let command = match intent {
        Some(intent) => {
            runtime::PartyCommand::intent(intent).map_err(|e| format!("S02 party encode: {e:?}"))?
        }
        None => runtime::PartyCommand::query(),
    };
    let reply = client
        .session_mut()
        .gated_command(
            runtime::party::CAPABILITY_PARTY_V1,
            command.kind,
            &command.payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("S02 party command refused: {reply:?}").into());
    }
    let operation = runtime::party::decode_party_result(&reply.payload)
        .map_err(|e| format!("S02 party operation: {e:?}"))?;
    if operation.disposition != PartyDisposition::Ok {
        evidence(&format!(
            "S02_PARTY_REFUSAL {reply:?} disposition={:?}",
            operation.disposition
        ));
    }
    let view = if query_only {
        operation.clone()
    } else {
        let query = client
            .session_mut()
            .gated_command(
                runtime::party::CAPABILITY_PARTY_V1,
                runtime::party::COMMAND_TYPE_PARTY_QUERY,
                &[],
            )
            .await?;
        if query.status != CommandStatus::Accepted {
            return Err(format!("S02 party readback refused: {query:?}").into());
        }
        let view = runtime::party::decode_party_result(&query.payload)
            .map_err(|e| format!("S02 party view: {e:?}"))?;
        if view.disposition != PartyDisposition::Ok {
            return Err(format!(
                "S02 party readback refused: {query:?} disposition={:?}",
                view.disposition
            )
            .into());
        }
        view
    };
    Ok((reply.command_id, operation.disposition, view))
}

async fn icons(client: &mut DevClientSession) -> TestResult<Vec<party_skull::PartyIcon>> {
    let reply = client
        .session_mut()
        .gated_command(
            party_skull::CAPABILITY_PARTY_SKULL_V1,
            party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step icon-query observed reply={reply:?}").into());
    }
    party_skull::decode_party_icons(&reply.payload)
        .map_err(|e| format!("S02 icon reply: {e:?}").into())
}

fn require_icons(
    actual: &[party_skull::PartyIcon],
    expected: [(EntityRef, u8, u8); 2],
) -> TestResult {
    if actual.len() != expected.len()
        || !expected.into_iter().all(|(entity, shield, skull)| {
            actual.contains(&party_skull::PartyIcon {
                entity,
                shield,
                skull,
            })
        })
    {
        return Err(format!("S02 icons expected {expected:?}, observed {actual:?}").into());
    }
    Ok(())
}

pub(super) fn invitation_handle(view: &PartyResult, inviter: &str) -> TestResult<u64> {
    if let [invite] = view.invitations.as_slice()
        && view.disposition == PartyDisposition::Ok
        && view.members.is_empty()
        && !view.shared_xp_enabled
        && invite.name == inviter
        && invite.handle != 0
        && invite.expires_at != 0
        && !invite.leader
        && invite.list.is_empty()
        && invite.channel.is_none()
        && invite.party_spell_remaining_ms.is_none()
    {
        return Ok(invite.handle);
    }
    Err(format!("S02 expected one invitation from {inviter}: {view:?}").into())
}

// CipSoft's archived combat manual gives a normal 60-second battle lock.
fn require_combat_lock(duration_us: i64) -> TestResult {
    if duration_us != 60_000_000 {
        return Err(format!("S02 combat lock differs from 60 seconds: {duration_us}µs").into());
    }
    Ok(())
}

use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};

pub(super) fn check_pending_events(client: &mut DevClientSession) -> TestResult {
    inspect_pending_events(
        client,
        |_, _| Err("S02 unexpected capacity publication".into()),
        |_, _, _, _| {},
        |_| Ok(()),
    )
}

fn inspect_pending_events(
    client: &mut DevClientSession,
    mut capacity: impl FnMut(u64, InventoryCapacity) -> TestResult,
    mut health: impl FnMut(u64, u64, u64, u32),
    mut icons: impl FnMut(&[party_skull::PartyIcon]) -> TestResult,
) -> TestResult {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("S02 duplicate command outcomes={duplicates:?}").into());
    }
    for event in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &event {
            capacity(delta.server_sequence, delta.value).map_err(|error| format!("{error}: {delta:?}"))?;
        } else if let SessionEvent::ActorVitals(delta) = &event {
            health(delta.server_sequence, delta.base_revision, delta.new_revision, delta.value.health);
        } else if let SessionEvent::PartyIcons(delta) = &event {
            icons(&delta.value)?;
        } else if matches!(
            event.domain_id(),
            oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                | oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS
                | oteryn_protocol_oteryn::item_view::STATE_DOMAIN_OPEN_CONTAINER
                | oteryn_protocol_oteryn::achievement_notices::STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES
        ) {
            return Err(format!("S02 unexpected collateral event={event:?}").into());
        }
    }
    Ok(())
}

/// Consume exactly one capacity publication at a known fixture or admission boundary.
async fn observe_capacity(
    client: &mut DevClientSession,
    player: usize,
    boundary: &str,
    expected_admission: Option<InventoryCapacity>,
) -> TestResult<InventoryCapacity> {
    let admission_sequence = client.last_server_sequence();
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    if !client
        .session_mut()
        .is_selected(CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err(format!(
            "S02 capacity capability {CAPABILITY_INVENTORY_CAPACITY_V1} not selected player={player} boundary={boundary} session={session}"
        ).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut observed = None;
    loop {
        inspect_pending_events(
            client,
            |sequence, value| {
                if observed.replace((sequence, value)).is_some() {
                    return Err("S02 duplicate capacity baseline".into());
                }
                Ok(())
            },
            |_, _, _, _| {},
            |_| Ok(()),
        )?;
        if let Some((sequence, value)) = observed {
            if let Some(expected) = expected_admission {
                harness_support::capacity_baseline(
                    client,
                    expected,
                    value,
                    admission_sequence,
                    sequence,
                )
                .map_err(|error| {
                    format!("S02 player={player} boundary={boundary} session={session}: {error}")
                })?;
            }
            evidence(&format!(
                "S02_CAPACITY player={player} boundary={boundary} session={session} capacity={} free={} server_sequence={}",
                value.capacity, value.free, sequence,
            ));
            return Ok(value);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "S02 capacity publication absent player={player} boundary={boundary} session={session} server_sequence={}",
                client.last_server_sequence()
            ).into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

// Starter loadouts have fixed carried weights in hundredths of an ounce.
pub(super) fn starter_capacity(knight: bool) -> InventoryCapacity {
    InventoryCapacity {
        capacity: 60_000,
        free: if knight { 35_340 } else { 37_730 },
    }
}

pub(super) async fn admission_capacity(
    client: &mut DevClientSession,
    player: usize,
    boundary: &str,
    expected: InventoryCapacity,
) -> TestResult<InventoryCapacity> {
    observe_capacity(client, player, boundary, Some(expected)).await
}

pub(super) fn require_capacity(
    actual: InventoryCapacity,
    expected: InventoryCapacity,
) -> TestResult {
    if actual != expected {
        return Err(format!("S02 capacity expected {expected:?}, observed {actual:?}").into());
    }
    Ok(())
}

async fn pump(a: &mut DevClientSession, b: &mut DevClientSession) -> TestResult {
    a.service_liveness(Duration::from_millis(25)).await?;
    b.service_liveness(Duration::from_millis(25)).await?;
    check_pending_events(a)?;
    check_pending_events(b)?;
    Ok(())
}

pub(super) async fn service_peer_during<T>(
    peer: &mut DevClientSession,
    operation: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let (finished, mut completion) = tokio::sync::oneshot::channel();
    let operation = async {
        let result = operation.await;
        let _ = finished.send(());
        result
    };
    let keep_alive = async {
        // Finish each transport read before checking completion. Cancelling a read mid-frame
        // could leave the peer session desynchronized.
        while completion.try_recv() == Err(tokio::sync::oneshot::error::TryRecvError::Empty) {
            peer.service_liveness(Duration::from_millis(25)).await?;
            check_pending_events(peer)?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (result, liveness) = tokio::join!(operation, keep_alive);
    liveness?;
    result
}

fn distance(a: TilePos, b: TilePos) -> u16 {
    if a.floor == b.floor {
        a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
    } else {
        u16::MAX
    }
}

async fn wait_for_actor_to_clear(
    client: &mut DevClientSession,
    actor: EntityRef,
    landing: TilePos,
) -> TestResult {
    let budget = Duration::from_secs(5);
    evidence(&format!(
        "S02_MOVE wait actor={actor:?} landing={landing:?} budget_ms=5000"
    ));

    tokio::time::timeout(budget, async {
        loop {
            client.service_liveness(Duration::from_millis(100)).await?;
            check_pending_events(client)?;
            let Some(view) = client.world_entities() else {
                return Err("S02 visibility lost while observing blocked landing".into());
            };
            let Some(observed) = view.iter().find(|entry| entry.entity == actor) else {
                return Err(
                    format!("S02 lost exact blocker {actor:?} before observing movement").into(),
                );
            };
            let position = tile(observed.position)?;
            if position != landing
                && !view.others().any(|entry| {
                    occupies_movement_tile(entry.kind) && tile(entry.position).ok() == Some(landing)
                })
            {
                evidence(&format!(
                    "S02_MOVE clear actor={actor:?} landing={landing:?} now={position:?}"
                ));
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| format!("S02 blocker {actor:?} did not clear {landing:?} within {budget:?}"))?
}

fn occupies_movement_tile(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Creature | EntityKind::Npc | EntityKind::Player
    )
}

fn visible_actor_at(client: &DevClientSession, landing: TilePos) -> Option<EntityRef> {
    client.world_entities()?.others().find_map(|entry| {
        (occupies_movement_tile(entry.kind) && tile(entry.position).ok() == Some(landing))
            .then_some(entry.entity)
    })
}

fn require_blocking_actor(actor: Option<EntityRef>, landing: TilePos) -> TestResult<EntityRef> {
    harness_support::route_occupant(true, actor)
        .map_err(|error| format!("S02 landing {landing:?}: {error}").into())
}

pub(super) async fn walk_s02(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult<Vec<StepOutcome>> {
    const MAX_MOVEMENT_RECOVERIES: usize = 3;

    let mut remaining = std::collections::VecDeque::from_iter(path.iter().copied());
    let mut recoveries = 0;
    let mut attempts = Vec::new();
    while let Some(direction) = remaining.pop_front() {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("S02 step has no landing")?;
        client.service_liveness(Duration::from_millis(25)).await?;
        check_pending_events(client)?;
        let blocker = if let Some(actor) = visible_actor_at(client, expected) {
            actor
        } else {
            let reply = client.step(direction).await?;
            let actual = tile(client.world_spatial().actor_position)?;
            attempts.push(reply.clone());
            let movement =
                harness_support::route_step_outcome(&reply, actual == from, actual == expected);
            if !matches!(movement, Ok(true)) {
                evidence(&format!(
                    "S02_MOVE refusal direction={direction:?} from={from:?} landing={expected:?} reply={reply:?}"
                ));
            }
            check_pending_events(client)?;
            if movement? {
                verdict::Harness::global().progress("walk");
                tokio::time::sleep(Duration::from_millis(u64::from(reply.step_wait_ms))).await;
                continue;
            }
            client.service_liveness(Duration::from_millis(100)).await?;
            check_pending_events(client)?;
            let actor = require_blocking_actor(visible_actor_at(client, expected), expected)?;
            return Err(format!(
                "S02 first asserted step was blocked by {actor:?} at {expected:?}"
            )
            .into());
        };

        recoveries += 1;
        if recoveries > MAX_MOVEMENT_RECOVERIES {
            return Err(format!(
                "S02 movement recovery budget exhausted at {expected:?} actor={blocker:?}"
            )
            .into());
        }
        wait_for_actor_to_clear(client, blocker, expected).await?;
        if tile(client.world_spatial().actor_position)? != from {
            return Err("S02 player moved while waiting for the blocker".into());
        }
        remaining.push_front(direction);
    }
    Ok(attempts)
}

pub(super) fn plan_s02_route(
    client: &DevClientSession,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult<Vec<StepDirection>> {
    let occupied: BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.others())
        .filter(|entry| occupies_movement_tile(entry.kind))
        .filter_map(|entry| tile(entry.position).ok())
        .collect();
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(world, from, goal, |at| !occupied.contains(&at))
        .ok_or("S02 exact route unavailable")?;
    evidence(&format!("S02_MOVEMENT_PLAN start={from:?} path={path:?}"));
    Ok(path)
}

async fn place_pair(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    pump(a, b).await?;
    let path = plan_s02_route(a, world, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|t| !t.protection_zone())
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .any(|d| {
                destination(world, at, d).is_some_and(|p| {
                    world
                        .base()
                        .tile(p.x, p.y, p.floor)
                        .is_some_and(|t| !t.protection_zone())
                })
            })
    })?;
    service_peer_during(b, walk_s02(a, world, &path)).await?;
    let target = tile(a.world_spatial().actor_position)?;
    pump(a, b).await?;
    let path = plan_s02_route(b, world, |at| {
        at != target
            && distance(at, target) <= 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|t| !t.protection_zone())
    })?;
    service_peer_during(a, walk_s02(b, world, &path)).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while tokio::time::Instant::now() < deadline {
        pump(a, b).await?;
    }
    Ok(())
}

async fn set_open_attack(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::client_runtime::pvp_expert as pvp;
    let expected = pvp::ExpertFightModes {
        modes: pvp::attack::FightModes {
            secure: false,
            ..pvp::attack::FightModes::DEFAULT
        },
        expert: pvp::ExpertMode::RedFist,
    };
    let reply = client
        .session_mut()
        .gated_command(
            pvp::CAPABILITY_PVP_EXPERT_V1,
            pvp::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
            &pvp::encode_expert_fight_modes(&expected),
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step aggression expert-mode reply={reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(pvp::STATE_DOMAIN_EXPERT_FIGHT_MODES, 1)
        .await?;
    let observed = pvp::decode_expert_fight_modes(&delta.payload)
        .map_err(|e| format!("S02 expert delta: {e:?}"))?;
    if observed != expected {
        return Err(format!("step aggression expert delta={observed:?}").into());
    }
    Ok(())
}

pub(super) async fn logout(client: &mut DevClientSession, database_url: &str) -> TestResult {
    check_pending_events(client)?;
    harness_support::asserted_logout(client, database_url).await?;
    check_pending_events(client)
}

fn log_field<'a>(line: &'a str, field: &str) -> Option<&'a str> {
    line.split_whitespace().find_map(|word| {
        let (key, value) = word.split_once('=')?;
        (key == field).then_some(value)
    })
}

fn one_record<'a>(mut lines: impl Iterator<Item = &'a str>, label: &str) -> TestResult<&'a str> {
    match (lines.next(), lines.next()) {
        (Some(line), None) => Ok(line),
        (first, second) => Err(format!("S02 expected one {label}: {first:?}/{second:?}").into()),
    }
}

fn logged_number<T: std::str::FromStr>(line: &str, field: &str) -> TestResult<T> {
    log_field(line, field)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| format!("S02 invalid {field} in {line}").into())
}

fn pvp_samples<'a>(log: &'a str, session: &'a str) -> impl Iterator<Item = &'a str> {
    log.lines().filter(move |line| {
        log_field(line, "event") == Some("pvp_status_sample")
            && log_field(line, "game_session_id") == Some(session)
    })
}

async fn pvp_status(client: &mut DevClientSession) -> TestResult<(party_skull::PvpStatus, i64)> {
    let path = required("NODE_BOOT_PVP_LOG")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let before = tokio::fs::read_to_string(&path).await?;
    let previous_samples = pvp_samples(&before, &session).count();
    let reply = client
        .session_mut()
        .gated_command(
            party_skull::CAPABILITY_PARTY_SKULL_V1,
            party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY,
            &[8, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("S02 PvP status refused: {reply:?}").into());
    }
    let status = party_skull::PvpStatus::decode(&reply.payload)
        .map_err(|error| format!("S02 PvP status malformed: {error:?}"))?;
    let after = tokio::fs::read_to_string(&path).await?;
    let sample = one_record(
        pvp_samples(&after, &session).skip(previous_samples),
        "PvP status transaction sample",
    )?;
    Ok((status, logged_number(sample, "sampled_us")?))
}

fn require_pvp_clock(
    status: &party_skull::PvpStatus,
    situation: Option<u64>,
    expires_us: i64,
    sampled_us: i64,
) -> TestResult<bool> {
    let remaining_us = expires_us
        .checked_sub(sampled_us)
        .ok_or("S02 PvP timestamp overflow")?;
    let remaining_ms = u64::try_from(remaining_us.max(0))?.div_ceil(1000);
    let valid_situation = matches!(status.situations.as_slice(), [entry]
        if !entry.incoming && entry.situation_id == situation && entry.remaining_ms == remaining_ms);
    let valid = status.remaining_ms == remaining_ms
        && if remaining_ms == 0 {
            status.skull == 0 && status.situations.is_empty()
        } else {
            status.skull == 3 && valid_situation
        };
    if !valid {
        return Err(format!("S02 PvP status at server_us={sampled_us} expiry_us={expires_us} expected remaining_ms={remaining_ms}: {status:?}").into());
    }
    Ok(remaining_ms == 0)
}

pub(super) type InventorySlotContents = (u8, u32, u16, u32, u32);

pub(super) fn inventory_contents(
    client: &DevClientSession,
) -> TestResult<Vec<InventorySlotContents>> {
    use oteryn_protocol_oteryn::item_view::ItemEntry;

    let inventory = client.inventory().ok_or("S02 inventory snapshot absent")?;
    // Handles are scoped to one session. Compare the served slots and item contents.
    let item = |slot, entry: &ItemEntry| {
        (
            slot,
            entry.item_definition_ref.get(),
            entry.appearance_id,
            entry.count.get(),
            entry.sub_type,
        )
    };
    Ok(inventory
        .main_backpack
        .iter()
        .map(|entry| item(0, entry))
        .chain(inventory.entries.iter().map(|entry| item(255, entry)))
        .chain(
            inventory
                .equipment
                .iter()
                .map(|entry| item(entry.slot as u8, &entry.item)),
        )
        .collect())
}

/// Compare the durable identities, placements, and item contents at every carried depth.
pub(super) async fn carried_tree(clients: &SeamClients<'_>) -> TestResult<Vec<serde_json::Value>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE roots(item_id, location) AS (
           SELECT item_instance_id, jsonb_build_array(character_id, 'backpack')
             FROM game_item_container_slots
            WHERE character_id IN (encode($1,'hex')::uuid, encode($2,'hex')::uuid)
            UNION ALL
           SELECT item_instance_id, jsonb_build_array(character_id, slot)
             FROM game_character_equipment_slots
            WHERE character_id IN (encode($1,'hex')::uuid, encode($2,'hex')::uuid)
         ), carried(item_id, location) AS (
           SELECT item_id, location FROM roots
            UNION ALL
           SELECT e.item_id, jsonb_build_array(e.parent_id, e.ordinal)
             FROM carried c JOIN (
                SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                  FROM game_item_container_entries
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id, placement_ordinal
                  FROM game_item_nested_entries
             ) e(item_id, parent_id, ordinal) ON e.parent_id = c.item_id
         ) CYCLE item_id SET cycle USING path
         SELECT jsonb_build_array(c.location, c.cycle, to_jsonb(i))
           FROM carried c JOIN game_item_instances i ON c.item_id = i.item_instance_id
          ORDER BY c.item_id, c.location",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?)
}

pub(super) async fn require_durable_unpartied(clients: &SeamClients<'_>) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let state: Vec<(bool, bool)> = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM game_party_members WHERE character_id=actor),
                EXISTS (SELECT 1 FROM game_party_invitations WHERE invitee=actor)
           FROM (VALUES (encode($1,'hex')::uuid), (encode($2,'hex')::uuid)) exact(actor)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?;
    if state.as_slice() != [(false, false), (false, false)] {
        return Err(format!("S02 committed party state after relog: {state:?}").into());
    }
    Ok(())
}

fn require_unpartied(view: &PartyResult) -> TestResult {
    if view.disposition != PartyDisposition::Ok
        || view.shared_xp_enabled
        || !view.members.is_empty()
        || !view.invitations.is_empty()
    {
        return Err(format!("S02 expected no active party or invitation: {view:?}").into());
    }
    Ok(())
}

fn require_explicit_leave(
    disposition: PartyDisposition,
    departed: &PartyResult,
    leader: &PartyResult,
) -> TestResult {
    if disposition != PartyDisposition::Ok {
        return Err(format!("S02 leave disposition={disposition:?}").into());
    }
    require_unpartied(departed)?;
    require_unpartied(leader)
}

fn invitation_retained(view: &PartyResult, handle: u64) -> bool {
    view.invitations.iter().any(|entry| entry.handle == handle)
}

struct PvpWorld {
    address: std::net::SocketAddr,
    url: String,
    accounts: [String; 2],
    characters: Vec<[u8; 16]>,
    world: [u8; 16],
    channel: [u8; 16],
    scope_generation: u64,
}

async fn pvp_world() -> TestResult<PvpWorld> {
    let url = required("NODE_BOOT_PVP_DATABASE_URL")?;
    let accounts = [
        required("NODE_BOOT_S02_KNIGHT_ACCOUNT")?,
        required("NODE_BOOT_S02_SORCERER_ACCOUNT")?,
    ];
    let world = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_WORLD_ID")?)
        .ok_or("invalid NODE_BOOT_PVP_WORLD_ID")?;
    let channel = crate::node::uuid_bytes(&required("NODE_BOOT_PVP_CHANNEL_ID")?)
        .ok_or("invalid NODE_BOOT_PVP_CHANNEL_ID")?;
    // Same bounded, read-only PgConnection pattern as the node-boot fixture read.
    let mut database = sqlx::PgConnection::connect(&url).await?;
    let world_type: i16 = sqlx::query_scalar("SELECT world_type FROM game_spell_field_world_policies WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-s3b-1'")
        .bind(world.as_slice()).fetch_one(&mut database).await?;
    if world_type != 2 {
        return Err(format!("PvP World policy world_type={world_type};expected=2 (Open PvP);source:tools/qualification/node_boot/run.sh:1531").into());
    }
    let mut characters = Vec::new();
    for account in &accounts {
        let found: Vec<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_character_roots WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid LIMIT 2")
            .bind(account).bind(world.as_slice()).fetch_all(&mut database).await?;
        let [character] = found.as_slice() else {
            return Err(format!(
                "PvP World Account must own exactly one Character: account={account} count={}",
                found.len()
            )
            .into());
        };
        characters.push(<[u8; 16]>::try_from(character.as_slice())?);
    }
    let scope_generation: String = sqlx::query_scalar("SELECT ownership_generation::text FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND state=1")
        .bind(world.as_slice()).bind(channel.as_slice()).fetch_one(&mut database).await?;
    database.close().await?;
    Ok(PvpWorld {
        address: required("NODE_BOOT_PVP_ADDRESS")?.parse()?,
        url,
        accounts,
        characters,
        world,
        channel,
        scope_generation: scope_generation.parse()?,
    })
}

async fn prepare_fighter(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    profile: &'static str,
) -> TestResult<(DevClientSession, InventoryCapacity)> {
    use oteryn_protocol_oteryn::cyclopedia_character as stats;

    let mut initial = connect_character(clients, tag, index).await?;
    let session = initial.join_snapshot().game_session_id;
    let before = admission_capacity(
        &mut initial,
        index,
        "before-seed",
        starter_capacity(index == 0),
    )
    .await?;
    let inventory_before = inventory_contents(&initial)?;
    let carried = before
        .capacity
        .checked_sub(before.free)
        .ok_or("S02 invalid initial capacity")?;
    // Both supported level-eight Global vocations have 670 oz maximum capacity.
    let capacity = 67_000;
    require_capacity(
        before,
        InventoryCapacity {
            capacity: 60_000,
            free: 60_000_u32
                .checked_sub(carried)
                .ok_or("S02 initial inventory exceeds 600 oz")?,
        },
    )?;
    let expected = InventoryCapacity {
        capacity,
        free: capacity
            .checked_sub(carried)
            .ok_or("S02 fixture overloads inventory")?,
    };
    request_fixture_control_at(
        "NODE_BOOT_PVP_CONTROL_SOCKET",
        uuid_text(session.as_bytes()),
        "--profile",
        Some(profile.to_owned()),
    )
    .await
    .map_err(|error| format!("S02 preparation {profile} refused: {error}"))?;
    evidence(&format!(
        "FIXTURE row=S02 player={index} profile={profile} session={}",
        uuid_text(session.as_bytes())
    ));
    require_capacity(
        observe_capacity(&mut initial, index, "after-seed", None).await?,
        expected,
    )?;
    if inventory_contents(&initial)? != inventory_before {
        return Err("S02 level fixture changed inventory contents".into());
    }
    logout(&mut initial, clients.url).await?;
    drop(initial);
    let mut fighter = connect_character(clients, tag, index).await?;
    admission_capacity(&mut fighter, index, "seeded-admission", expected).await?;
    if fighter.join_snapshot().game_session_id == session {
        return Err("S02 preparation reused its original session".into());
    }
    let reply = fighter
        .session_mut()
        .gated_command(
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[stats::CharacterTab::GeneralStats as u8, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "S02 player {index} GeneralStats refused: {:?}",
            reply.status
        )
        .into());
    }
    general_stats::validate(&reply.payload, general_stats::selected(&fighter))?;
    let level = u32::from_le_bytes(reply.payload[9..13].try_into()?);
    if level != 8 {
        return Err(format!("S02 player {index} served level {level}, expected 8").into());
    }
    let vitals = fighter.actor_vitals().ok_or("S02 seeded vitals absent")?;
    if (vitals.max_health, vitals.max_mana) != (185, 90) {
        return Err(format!(
            "S02 player {index} level-eight maxima expected 185/90, observed={vitals:?}"
        )
        .into());
    }
    evidence(&format!(
        "S02_CHECK step=seeded-level status=PASS player={index} level={level} vitals={vitals:?}"
    ));
    Ok((fighter, expected))
}

async fn active_logout_lease(
    database: &mut sqlx::PgConnection,
    session: &[u8; 16],
) -> TestResult<(Vec<u8>, String)> {
    // The admission journal encodes ACTIVE as state 2.
    Ok(sqlx::query_as(
        "SELECT current_transport_ref, current_generation::text
           FROM game_durability_reconnect_sessions
          WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2
            AND current_transport_ref IS NOT NULL",
    )
    .bind(session.as_slice())
    .fetch_one(database)
    .await?)
}

fn validate_party_refusal(
    log: &str,
    session: &str,
    command_id: u64,
    target: EntityRef,
) -> TestResult<String> {
    let command_id = command_id.to_string();
    let target_id = uuid_text(&target.identity);
    let generation = target.generation.to_string();
    let relevant = |line: &str| {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let has = |name, value| {
            fields
                .iter()
                .any(|field| field.split_once('=') == Some((name, value)))
        };
        has("event", "pvp_target_refused")
            && has("game_session_id", session)
            && has("command_id", command_id.as_str())
            && has("target", target_id.as_str())
            && has("target_generation", generation.as_str())
    };
    let mut matches = log.lines().filter(|line| relevant(line));
    match (matches.next(), matches.next()) {
        (Some(line), None) if line.split_ascii_whitespace().any(|word| word == "reason=PartyMember") => Ok(line.to_owned()),
        (first, second) => Err(format!("S02 expected exactly one PartyMember refusal session={session} command={command_id} target={target:?}, observed {first:?}/{second:?}").into()),
    }
}

async fn assert_party_protection(
    attacker: &mut DevClientSession,
    victim: &mut DevClientSession,
    target: EntityRef,
    expected_icons: [(EntityRef, u8, u8); 2],
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::attack::{self, AttackIntentDisposition};

    pump(attacker, victim).await?;
    let initial_hp = victim
        .actor_vitals()
        .ok_or("S02 protected victim vitals absent")?
        .health;
    let mut hp_changes = Vec::new();
    let payload = attack::encode_attack_target_intent(Some(&target))
        .map_err(|error| format!("S02 protected attack encoding: {error:?}"))?;
    let attack = attacker
        .session_mut()
        .gated_command(
            attack::CAPABILITY_ATTACK_V1,
            attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
            &payload,
        )
        .await?;
    // The wire has only a generic refusal for the party gate. Require its actual
    // attack-result payload, then independently check for victim HP loss.
    let expected = attack::encode_attack_intent_result(AttackIntentDisposition::Rejected);
    if attack.status != CommandStatus::Rejected || attack.payload.as_slice() != expected {
        return Err(format!("S02 protected attack intent: {attack:?}").into());
    }
    let session = uuid_text(attacker.join_snapshot().game_session_id.as_bytes());
    let log = tokio::fs::read_to_string(required("NODE_BOOT_PVP_LOG")?).await?;
    let protection = validate_party_refusal(&log, &session, attack.command_id, target)?;
    evidence(&format!("S02_PARTY_REFUSAL {protection}"));
    // The 2-second melee cadence gives the live owner multiple opportunities to swing.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        attacker.service_liveness(Duration::from_millis(25)).await?;
        victim.service_liveness(Duration::from_millis(25)).await?;
        inspect_pending_events(
            attacker,
            |_, _| Err("S02 unexpected capacity publication during protected attack".into()),
            |_, _, _, _| {},
            |icons| require_icons(icons, expected_icons),
        )?;
        inspect_pending_events(
            victim,
            |_, _| Err("S02 unexpected capacity publication during protected attack".into()),
            |sequence, _, _, hp| {
                if hp != initial_hp {
                    hp_changes.push((sequence, hp));
                }
            },
            |icons| require_icons(icons, expected_icons),
        )?;
        if tokio::time::Instant::now() >= deadline {
            break;
        }
    }
    let stopped = attacker.session_mut().attack_target(None).await?;
    if stopped.status != CommandStatus::Accepted
        || stopped.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("S02 protected attack stop: {stopped:?}").into());
    }
    let damage: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(damage),0) FROM game_character_pvp_harm
          WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
            AND attacker=encode($3,'hex')::uuid AND victim=encode($4,'hex')::uuid",
    )
    .bind(
        attacker
            .join_snapshot()
            .game_session_id
            .as_bytes()
            .as_slice(),
    )
    .bind(attack.command_id.to_string())
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_one(database)
    .await?;
    victim.service_liveness(Duration::from_millis(25)).await?;
    inspect_pending_events(
        victim,
        |_, _| Err("S02 unexpected capacity publication during protected attack".into()),
        |sequence, _, _, hp| {
            if hp != initial_hp {
                hp_changes.push((sequence, hp));
            }
        },
        |icons| require_icons(icons, expected_icons),
    )?;
    require_icons(&icons(attacker).await?, expected_icons)?;
    require_icons(&icons(victim).await?, expected_icons)?;
    inspect_pending_events(
        attacker,
        |_, _| Err("S02 unexpected capacity publication during protected attack".into()),
        |_, _, _, _| {},
        |icons| require_icons(icons, expected_icons),
    )?;
    inspect_pending_events(
        victim,
        |_, _| Err("S02 unexpected capacity publication during protected attack".into()),
        |sequence, _, _, hp| {
            if hp != initial_hp {
                hp_changes.push((sequence, hp));
            }
        },
        |icons| require_icons(icons, expected_icons),
    )?;
    require_no_party_damage(damage, &hp_changes)
        .map_err(|error| format!("S02 attack={attack:?} exact_target={target:?}: {error}"))?;
    evidence(&format!(
        "S02_PARTY_PROTECTED target={target:?} command_id={} command_server_sequence={} stop_command_id={} committed_loss={damage} hp={initial_hp}",
        attack.command_id, attack.server_sequence, stopped.command_id,
    ));
    Ok(attack.command_id)
}

fn require_no_party_damage(damage: i64, hp_changes: &[(u64, u32)]) -> TestResult {
    if damage != 0 || !hp_changes.is_empty() {
        return Err(format!(
            "party member took damage: committed={damage}, HP events={hp_changes:?}"
        )
        .into());
    }
    Ok(())
}

// (wire sequence, base revision, new revision, HP before, HP after)
type HitPublication = (u64, u64, u64, u32, u32);

fn require_observed_hit(
    expected: HitPublication,
    observed: &[HitPublication],
    past_sequence: u64,
) -> TestResult {
    if expected.0 <= past_sequence || !observed.contains(&expected) {
        return Err(format!(
            "S02 missing exact committed hit publication {expected:?}: {observed:?}"
        )
        .into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let loaded = boot_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &loaded.bundle;
    character_prep::declare_seeded(
        "S02",
        "two-dedicated-open-pvp-characters-at-level-8",
        "Open PvP requires level 8 before exercising the party aggression guard",
    );
    let (mut a, capacity_a) = prepare_fighter(clients, 0xb0, 0, "s02-knight").await?;
    let (mut b, capacity_b) =
        service_peer_during(&mut a, prepare_fighter(clients, 0xb1, 1, "s02-sorcerer")).await?;
    place_pair(&mut a, &mut b, world).await?;
    let (ar, av) = party(&mut a, None).await?;
    let (br, bv) = party(&mut b, None).await?;
    if ar != PartyDisposition::Ok || br != PartyDisposition::Ok {
        return Err(format!("step 1 neutral party replies={ar:?}/{br:?}").into());
    }
    require_unpartied(&av)?;
    require_unpartied(&bv)?;
    let a_ref = own(&a)?;
    let b_ref = own(&b)?;
    let neutral = [(a_ref, 0, 0), (b_ref, 0, 0)];
    require_icons(&icons(&mut a).await?, neutral)?;
    require_icons(&icons(&mut b).await?, neutral)?;
    let leader_name = super::client_row_s02::live_player_name(&a, a_ref)?;
    let peer_name = super::client_row_s02::live_player_name(&a, b_ref)?;
    let inventory_a = inventory_contents(&a)?;
    let inventory_b = inventory_contents(&b)?;
    let durable_inventory = carried_tree(clients).await?;
    row.pass(
        "admit-walk-neutral",
        (
            a.world_spatial().actor_position,
            b.world_spatial().actor_position,
        ),
    );

    let (reply, _) = party(&mut a, Some(PartyIntent::Invite(b_ref))).await?;
    if reply != PartyDisposition::Ok {
        return Err(format!("step 2 invite reply={reply:?}").into());
    }
    let (_, invitation) = party(&mut b, None).await?;
    let handle = invitation_handle(&invitation, &leader_name)?;
    let ai = icons(&mut a).await?;
    let bi = icons(&mut b).await?;
    require_icons(&ai, [(a_ref, 4, 0), (b_ref, 2, 0)])?;
    require_icons(&bi, [(a_ref, 1, 0), (b_ref, 0, 0)])?;
    row.pass("invite-shields", (reply, ai, bi));

    let immune_until = tokio::time::Instant::now() + Duration::from_secs(11);
    while tokio::time::Instant::now() < immune_until {
        pump(&mut a, &mut b).await?;
    }
    set_open_attack(&mut a).await?;
    // Keep victim wire sequences separate from the attacker's command result sequence.
    check_pending_events(&mut b)?;
    let before = b
        .actor_vitals()
        .ok_or("step 3 victim vitals absent")?
        .health;
    let victim_sequence = b.last_server_sequence();
    let mut victim_health = before;
    let mut observed_hits = Vec::new();
    let mut observe_victim = |client: &mut DevClientSession| {
        inspect_pending_events(
            client,
            |_, _| Err("S02 unexpected capacity publication during combat".into()),
            |sequence, base, revision, health| {
                if health != victim_health {
                    observed_hits.push((sequence, base, revision, victim_health, health));
                    victim_health = health;
                }
            },
            |_| Ok(()),
        )?;
        Ok::<_, Box<dyn std::error::Error>>(observed_hits.len())
    };
    let attack = a.session_mut().attack_target(Some(&b_ref)).await?;
    if attack.status != CommandStatus::Accepted
        || attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Err(format!("step 3 exact victim attack refused: {attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    while observe_victim(&mut b)? == 0 {
        if tokio::time::Instant::now() >= deadline {
            return Err("step 3 accepted attack missing victim HP loss".into());
        }
        a.service_liveness(Duration::from_millis(25)).await?;
        b.service_liveness(Duration::from_millis(25)).await?;
        check_pending_events(&mut a)?;
    }
    let stopped = a.session_mut().attack_target(None).await?;
    if stopped.status != CommandStatus::Accepted
        || stopped.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Err(format!("step 3 stop attack refused: {stopped:?}").into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    // Each durable harm row is the committed player batch's HP loss, keyed by
    // the originating attack intent and exact characters. Swing ordinals can
    // have gaps when the server rolls no damage.
    let receipts: Vec<(i32, i32, bool, String)> = sqlx::query_as(
        "SELECT ordinal, damage, unjustified, created_at::text FROM game_character_pvp_harm
          WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
            AND attacker=encode($3,'hex')::uuid AND victim=encode($4,'hex')::uuid
          ORDER BY ordinal",
    )
    .bind(a.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(attack.command_id.to_string())
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?;
    if receipts.iter().any(|(_, _, unjustified, _)| !unjustified) {
        return Err(format!("step 3 attack was not unjustified: {receipts:?}").into());
    }
    let hits: Vec<_> = receipts
        .iter()
        .filter(|(_, damage, _, _)| *damage > 0)
        .collect();
    if hits.is_empty() {
        return Err(format!("step 3 missing committed HP loss for attack {attack:?}").into());
    }
    while observe_victim(&mut b)? < hits.len() {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step 3 victim HP events did not reach committed count: {receipts:?}"
            )
            .into());
        }
        a.service_liveness(Duration::from_millis(25)).await?;
        b.service_liveness(Duration::from_millis(25)).await?;
        check_pending_events(&mut a)?;
    }
    let observed = icons(&mut b).await?;
    require_icons(&observed, [(a_ref, 1, 3), (b_ref, 0, 0)])?;
    if observe_victim(&mut b)? != hits.len() {
        return Err(format!(
            "step 3 extra victim HP events for attack {attack:?}: {observed_hits:?}"
        )
        .into());
    }
    let pvp_log = tokio::fs::read_to_string(required("NODE_BOOT_PVP_LOG")?).await?;
    let source_session = uuid_text(a.join_snapshot().game_session_id.as_bytes());
    let victim_session = uuid_text(b.join_snapshot().game_session_id.as_bytes());
    let target = uuid_text(&b_ref.identity);
    let target_generation = b_ref.generation.to_string();
    let command = attack.command_id.to_string();
    let mut installed = Vec::new();
    for (ordinal, damage, _, created_at) in hits {
        let ordinal_id = ordinal.to_string();
        let proof = one_record(
            pvp_log.lines().filter(|line| {
                log_field(line, "event") == Some("pvp_hit_installed")
                    && log_field(line, "source_session") == Some(source_session.as_str())
                    && log_field(line, "victim_session") == Some(victim_session.as_str())
                    && log_field(line, "target") == Some(target.as_str())
                    && log_field(line, "target_generation") == Some(target_generation.as_str())
                    && log_field(line, "command_id") == Some(command.as_str())
                    && log_field(line, "ordinal") == Some(ordinal_id.as_str())
            }),
            "committed PvP installation",
        )?;
        let revision = logged_number::<u64>(proof, "revision")?;
        let revision_id = revision.to_string();
        let published = one_record(
            pvp_log.lines().filter(|line| {
                log_field(line, "event") == Some("actor_vitals_published")
                    && log_field(line, "victim_session") == Some(victim_session.as_str())
                    && log_field(line, "revision") == Some(revision_id.as_str())
            }),
            "victim vitals publication",
        )?;
        let sequence = logged_number(published, "sequence")?;
        let hp_before = logged_number::<u32>(proof, "hp_before")?;
        let hp_after = logged_number::<u32>(proof, "hp_after")?;
        if hp_before.checked_sub(hp_after) != u32::try_from(*damage).ok()
            || logged_number::<u32>(published, "hp")? != hp_after
        {
            return Err(
                format!("S02 receipt {ordinal} disagrees with {proof} / {published}").into(),
            );
        }
        let expected = (
            sequence,
            logged_number(proof, "before_revision")?,
            revision,
            hp_before,
            hp_after,
        );
        require_observed_hit(expected, &observed_hits, victim_sequence)?;
        installed.push(ServerDamageEvidence {
            key: DamageKey {
                target: b_ref,
                command_id: Some(
                    std::num::NonZeroU64::new(attack.command_id)
                        .ok_or("S02 attack command id was zero")?,
                ),
                server_sequence: sequence,
            },
            value: DamageValue::Hit(u64::try_from(*damage)?),
        });
        evidence(&format!(
            "S02_DAMAGE {proof} publication_sequence={sequence} committed_at={created_at:?} committed_loss={damage}"
        ));
    }
    for (sequence, _, _, before, after) in &observed_hits {
        harness_support::server_damage_oracle(
            DamageKey {
                target: b_ref,
                command_id: Some(
                    std::num::NonZeroU64::new(attack.command_id)
                        .ok_or("S02 attack command id was zero")?,
                ),
                server_sequence: *sequence,
            },
            DamageValue::Hit(u64::from(
                before
                    .checked_sub(*after)
                    .ok_or("S02 unexpected victim heal during attack")?,
            )),
            &installed,
        )?;
    }
    row.pass(
        "aggression-white-skull",
        (
            attack,
            stopped,
            observed_hits,
            before,
            victim_health,
            observed,
        ),
    );

    let (command_id, refused, refused_view) =
        party_with_receipt(&mut b, Some(PartyIntent::Accept(handle))).await?;
    let (_, retained) = party(&mut b, None).await?;
    if refused != PartyDisposition::Rejected
        || refused_view != invitation
        || retained != invitation
        || !invitation_retained(&retained, handle)
    {
        return Err(format!(
            "step 4 join guard reply={refused:?} view={refused_view:?} retained={retained:?}"
        )
        .into());
    }
    // The current wire disposition is shared by several refusals. Bind the exact
    // server result to this command and character before treating it as the join guard.
    let guard: Option<String> = sqlx::query_scalar(
        "SELECT result->>'disposition' FROM game_world_party_receipts
          WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
            AND character_id=encode($3,'hex')::uuid",
    )
    .bind(b.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(command_id.to_string())
    .bind(clients.characters[1].as_slice())
    .fetch_optional(&mut database)
    .await?;
    if guard.as_deref() != Some("AGGRESSION_CONFLICT") {
        return Err(format!(
            "step 4 expected AGGRESSION_CONFLICT command={command_id} receipt={guard:?}"
        )
        .into());
    }
    row.pass(
        "join-guard-refusal",
        (command_id, guard, retained.invitations.len()),
    );

    // Observe the served aggression and skull expiry before sending another Accept.
    let (situation, duration_us, last_hit, expires, expires_us): (i64, i64, String, String, i64) = sqlx::query_as(
        "SELECT situation_id, (EXTRACT(EPOCH FROM (until_at - hit.created_at)) * 1000000)::bigint,
                hit.created_at::text, until_at::text, (extract(epoch FROM until_at)*1000000)::bigint
           FROM game_character_pvp_aggression
           CROSS JOIN LATERAL (
                SELECT max(created_at) AS created_at FROM game_character_pvp_harm
                 WHERE game_session_id=encode($6,'hex')::uuid AND command_id=$7::text::numeric
                   AND attacker=encode($1,'hex')::uuid AND victim=encode($2,'hex')::uuid
           ) hit
          WHERE attacker=encode($1,'hex')::uuid AND target=encode($2,'hex')::uuid
            AND attacker_placement=$3 AND target_placement=$4
            AND scope_generation=$5::text::numeric",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .bind(a_ref.identity.as_slice())
    .bind(b_ref.identity.as_slice())
    .bind(clients.scope_generation.to_string())
    .bind(a.join_snapshot().game_session_id.as_bytes().as_slice())
    .bind(attack.command_id.to_string())
    .fetch_one(&mut database)
    .await?;
    require_combat_lock(duration_us)?;
    evidence(&format!(
        "S02_COMBAT_LOCK situation={situation} attack={} last_hit={last_hit:?} expires={expires:?} duration_us={duration_us}",
        attack.command_id
    ));
    let expected_situation = if a
        .session_mut()
        .is_selected(party_skull::CAPABILITY_PVP_SITUATION_ID_V1)
    {
        Some(u64::try_from(situation)?)
    } else {
        None
    };
    let (active, sampled_us) = pvp_status(&mut a).await?;
    if require_pvp_clock(&active, expected_situation, expires_us, sampled_us)? {
        return Err("S02 expected active combat lock before attempting logout".into());
    }
    let locked_session = a.join_snapshot().game_session_id;
    let before_refusal = active_logout_lease(&mut database, locked_session.as_bytes()).await?;
    let in_fight = a.session_mut().logout().await?;
    if in_fight.status != CommandStatus::Rejected
        || !matches!(
            in_fight.result,
            Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { .. })
        )
    {
        return Err(format!("S02 locked logout expected InFight, observed {in_fight:?}").into());
    }
    let after_refusal = active_logout_lease(&mut database, locked_session.as_bytes()).await?;
    if after_refusal != before_refusal {
        return Err(format!("S02 locked logout changed the live lease: {in_fight:?}").into());
    }
    evidence(&format!("S02_LOGOUT_LOCK refusal={in_fight:?} live=true"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "PvP aggression expiry");
    loop {
        pump(&mut a, &mut b).await?;
        let (status, sampled_us) = pvp_status(&mut a).await?;
        if require_pvp_clock(&status, expected_situation, expires_us, sampled_us)? {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step 5 PvP aggression did not expire: {status:?}").into());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let (reply, joined) = party(&mut b, Some(PartyIntent::Accept(handle))).await?;
    if reply != PartyDisposition::Ok {
        return Err(format!(
            "step 5 accept after expiry observed reply={reply:?} state={joined:?}"
        )
        .into());
    }
    use super::client_row_s02::require_joined_roster;
    require_joined_roster(&joined, (a_ref, &leader_name), (b_ref, &peer_name))?;
    let ai = icons(&mut a).await?;
    let bi = icons(&mut b).await?;
    let member_icons = [(a_ref, 4, 0), (b_ref, 3, 0)];
    require_icons(&ai, member_icons)?;
    require_icons(&bi, member_icons)?;
    let protected_attack =
        assert_party_protection(&mut a, &mut b, b_ref, member_icons, clients, &mut database)
            .await?;
    row.pass("join-party-exemption", (ai, bi, protected_attack));

    let sessions = (
        a.join_snapshot().game_session_id,
        b.join_snapshot().game_session_id,
    );
    logout(&mut a, clients.url).await?;
    logout(&mut b, clients.url).await?;
    drop((a, b));
    let mut a = connect_character(clients, 0xb2, 0).await?;
    admission_capacity(&mut a, 0, "gameplay-relog", capacity_a).await?;
    let mut b = service_peer_during(&mut a, async {
        let mut peer = connect_character(clients, 0xb3, 1).await?;
        admission_capacity(&mut peer, 1, "gameplay-relog", capacity_b).await?;
        Ok(peer)
    })
    .await?;
    if sessions.0 == a.join_snapshot().game_session_id
        || sessions.1 == b.join_snapshot().game_session_id
    {
        return Err("step 6 fresh admission reused a session".into());
    }
    place_pair(&mut a, &mut b, world).await?;
    let (_, durable_a) = party(&mut a, None).await?;
    let (_, durable_b) = party(&mut b, None).await?;
    require_unpartied(&durable_a)?;
    require_unpartied(&durable_b)?;
    require_durable_unpartied(clients).await?;
    let a_ref = own(&a)?;
    let b_ref = own(&b)?;
    let ai = icons(&mut a).await?;
    let bi = icons(&mut b).await?;
    let neutral = [(a_ref, 0, 0), (b_ref, 0, 0)];
    require_icons(&ai, neutral)?;
    require_icons(&bi, neutral)?;
    if inventory_contents(&a)? != inventory_a
        || inventory_contents(&b)? != inventory_b
        || carried_tree(clients).await? != durable_inventory
    {
        return Err("S02 inventory changed across the party scenario and relog".into());
    }
    row.pass("fresh-admission-durable", (durable_a, durable_b, ai, bi));
    let (invited, _) = party(&mut a, Some(PartyIntent::Invite(b_ref))).await?;
    if invited != PartyDisposition::Ok {
        return Err(format!("S02 explicit leave setup invite={invited:?}").into());
    }
    let (_, pending) = party(&mut b, None).await?;
    let handle = invitation_handle(&pending, &leader_name)?;
    let (accepted, joined) = party(&mut b, Some(PartyIntent::Accept(handle))).await?;
    if accepted != PartyDisposition::Ok {
        return Err(format!("S02 explicit leave setup accept={accepted:?}").into());
    }
    require_joined_roster(&joined, (a_ref, &leader_name), (b_ref, &peer_name))?;
    let (command, left, departed) = party_with_receipt(&mut b, Some(PartyIntent::Leave)).await?;
    let (_, leader_after_leave) = party(&mut a, None).await?;
    require_explicit_leave(left, &departed, &leader_after_leave)
        .map_err(|error| format!("S02 explicit leave command={command}: {error}"))?;
    require_icons(&icons(&mut a).await?, neutral)?;
    require_icons(&icons(&mut b).await?, neutral)?;
    row.pass("explicit-leave", (command, departed, leader_after_leave));
    logout(&mut a, clients.url).await?;
    logout(&mut b, clients.url).await?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(2_100), async {
        let fixture = pvp_world()
            .await
            .map_err(|error| format!("step=open-pvp-fixture observed={error}"))?;
        let pvp = SeamClients {
            address: fixture.address,
            accounts: &fixture.accounts,
            characters: &fixture.characters,
            world: fixture.world,
            channel: fixture.channel,
            scope_generation: fixture.scope_generation,
            url: &fixture.url,
            runtime: None,
            ..*clients
        };
        let outcome = journey(&mut row, &pvp).await;
        let released = release_row_characters(&pvp).await;
        outcome.and(released)
    })
    .await
    .unwrap_or_else(|_| Err("step lifecycle timeout observed=no-reply-or-delta".into()));
    row.finish(&result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_amount_unrelated_damage_cannot_supply_the_committed_vitals_frame() {
        let publication = (16, 5, 6, 100, 99);
        assert!(require_observed_hit(publication, &[publication], 15).is_ok());
        assert!(require_observed_hit(publication, &[(17, 6, 7, 100, 99)], 15).is_err());
        assert!(require_observed_hit(publication, &[publication], 16).is_err());
    }

    #[test]
    fn served_timer_rejects_one_ms_or_neutral_before_its_server_deadline() {
        use party_skull::{PvpSituation, PvpStatus};
        let mut status = PvpStatus {
            points_milli: [0; 3],
            red_limits_milli: [0; 3],
            black_limits_milli: [0; 3],
            skull: 3,
            remaining_ms: 1,
            situations: vec![PvpSituation {
                situation_id: Some(8),
                attacker_placement: None,
                incoming: false,
                remaining_ms: 1,
            }],
        };
        assert!(require_pvp_clock(&status, Some(8), 60_000_000, 30_000_000).is_err());
        status.remaining_ms = 30_000;
        status.situations[0].remaining_ms = 30_000;
        assert!(matches!(
            require_pvp_clock(&status, Some(8), 60_000_000, 30_000_000),
            Ok(false)
        ));
        status.remaining_ms = 0;
        status.skull = 0;
        status.situations.clear();
        assert!(require_pvp_clock(&status, Some(8), 60_000_000, 59_999_999).is_err());
        assert!(matches!(
            require_pvp_clock(&status, Some(8), 60_000_000, 60_000_000),
            Ok(true)
        ));
    }

    #[test]
    fn post_protection_skull_check_rejects_white_skull_on_the_exact_leader() {
        let leader = EntityRef {
            identity: [1; 16],
            generation: 2,
        };
        let peer = EntityRef {
            identity: [2; 16],
            generation: 2,
        };
        let expected = [(leader, 4, 0), (peer, 3, 0)];
        let mut icons = [
            party_skull::PartyIcon {
                entity: leader,
                shield: 4,
                skull: 0,
            },
            party_skull::PartyIcon {
                entity: peer,
                shield: 3,
                skull: 0,
            },
        ];
        assert!(require_icons(&icons, expected).is_ok());
        icons[0].skull = 3;
        assert!(require_icons(&icons, expected).is_err());
    }

    #[test]
    fn blocked_empty_landing_cannot_be_recovered() {
        let landing = TilePos {
            x: 10,
            y: 20,
            floor: -7,
        };
        let actor = EntityRef {
            identity: [42; 16],
            generation: 2,
        };
        assert!(require_blocking_actor(None, landing).is_err());
        assert_eq!(require_blocking_actor(Some(actor), landing).unwrap(), actor);
    }

    #[test]
    fn invitation_rejects_extra_entries_and_unexpected_skulls() {
        let mut view = PartyResult::refused(PartyDisposition::Ok);
        view.invitations
            .push(oteryn_protocol_oteryn::party::PartyEntry {
                handle: 1,
                name: "Leader".into(),
                leader: false,
                list: Vec::new(),
                expires_at: 2,
                party_spell_remaining_ms: None,
                channel: None,
            });
        assert_eq!(invitation_handle(&view, "Leader").unwrap(), 1);
        assert!(invitation_handle(&view, "Wrong leader").is_err());
        view.invitations.push(view.invitations[0].clone());
        assert!(invitation_handle(&view, "Leader").is_err());

        let leader = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let peer = EntityRef {
            identity: [2; 16],
            generation: 2,
        };
        let expected = [(leader, 1, 0), (peer, 0, 0)];
        let mut actual = vec![
            party_skull::PartyIcon {
                entity: leader,
                shield: 1,
                skull: 0,
            },
            party_skull::PartyIcon {
                entity: peer,
                shield: 0,
                skull: 0,
            },
        ];
        assert!(require_icons(&actual, expected).is_ok());
        actual[0].skull = 3;
        assert!(require_icons(&actual, expected).is_err());
        actual[0].skull = 0;
        actual.push(actual[0].clone());
        assert!(require_icons(&actual, expected).is_err());
    }

    #[test]
    fn combat_lock_and_party_exemption_require_independent_evidence() {
        assert!(require_combat_lock(60_000_000).is_ok());
        assert!(require_combat_lock(59_999_999).is_err());
        assert!(require_combat_lock(60_000_001).is_err());
        assert!(require_no_party_damage(0, &[]).is_ok());
        assert!(require_no_party_damage(1, &[]).is_err());
        assert!(require_no_party_damage(0, &[(12, 99)]).is_err());
    }

    #[test]
    fn guard_must_retain_the_invitation_that_was_refused() {
        let mut view = PartyResult::refused(PartyDisposition::Ok);
        view.invitations
            .push(oteryn_protocol_oteryn::party::PartyEntry {
                handle: 17,
                name: "Peer".into(),
                leader: false,
                list: Vec::new(),
                expires_at: 1,
                party_spell_remaining_ms: None,
                channel: None,
            });
        assert!(invitation_retained(&view, 17));
        assert!(!invitation_retained(&view, 18));
    }

    #[test]
    fn capacity_baseline_requires_exact_maximum_and_free_weight() {
        let expected = InventoryCapacity {
            capacity: 67_000,
            free: 40_000,
        };
        assert!(require_capacity(expected, expected).is_ok());
        assert!(
            require_capacity(
                InventoryCapacity {
                    capacity: 67_001,
                    ..expected
                },
                expected
            )
            .is_err()
        );
        assert!(
            require_capacity(
                InventoryCapacity {
                    free: 39_999,
                    ..expected
                },
                expected
            )
            .is_err()
        );
    }

    #[test]
    fn logout_cleanup_rejects_retained_party_state() {
        let mut view = PartyResult::refused(PartyDisposition::Ok);
        assert!(require_unpartied(&view).is_ok());
        view.shared_xp_enabled = true;
        assert!(require_unpartied(&view).is_err());
        view.shared_xp_enabled = false;
        view.members
            .push(oteryn_protocol_oteryn::party::PartyEntry {
                handle: 17,
                name: "Peer".into(),
                leader: true,
                list: Vec::new(),
                expires_at: 0,
                party_spell_remaining_ms: None,
                channel: None,
            });
        assert!(require_unpartied(&view).is_err());
        view.invitations = std::mem::take(&mut view.members);
        assert!(require_unpartied(&view).is_err());
    }

    #[test]
    fn wrong_reason_or_unrelated_party_refusal_fails() {
        let target = EntityRef {
            identity: [1; 16],
            generation: 2,
        };
        let record = format!(
            "event=pvp_target_refused reason=PartyMember game_session_id=exact command_id=17 target={} target_generation=2",
            uuid_text(&target.identity),
        );
        assert!(validate_party_refusal(&record, "exact", 17, target).is_ok());
        assert!(validate_party_refusal(&record, "exact", 18, target).is_err());
        assert!(
            validate_party_refusal(
                &record.replace("PartyMember", "SecureMode"),
                "exact",
                17,
                target
            )
            .is_err()
        );
        assert!(
            validate_party_refusal(&format!("{record}\n{record}"), "exact", 17, target).is_err()
        );
    }

    #[test]
    fn explicit_leave_rejects_refusal_or_retained_membership() {
        let empty = PartyResult::refused(PartyDisposition::Ok);
        let mut retained = empty.clone();
        retained.shared_xp_enabled = true;
        assert!(require_explicit_leave(PartyDisposition::Ok, &empty, &empty).is_ok());
        assert!(require_explicit_leave(PartyDisposition::Rejected, &empty, &empty).is_err());
        assert!(require_explicit_leave(PartyDisposition::Ok, &empty, &retained).is_err());
    }

    #[test]
    fn row_requires_every_numbered_step() {
        assert_eq!(STEPS.len(), 7);
        assert_eq!(
            STEPS.iter().copied().collect::<BTreeSet<_>>().len(),
            STEPS.len()
        );
    }
}
