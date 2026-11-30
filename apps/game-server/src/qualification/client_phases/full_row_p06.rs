//! P06 — Wheel allocation/save/reset and dedication/conviction/revelation.
//!
//! Concrete player scenario, derived from the P06 matrix/audit row and the live
//! `gameplay_transport/wheel_allocation.rs` owner:
//! 1. Prepare the dedicated level-300 Sorcerer, buy promotion and query the Wheel;
//!    expect an accepted, bounded revision/36-slot projection.
//! 2. Save a partial core-slot allocation with a fresh player occurrence; expect
//!    an accepted non-refused reply, revision increment, the exact slot delta,
//!    and the dedication max-mana delta in the actor-vitals frame.
//! 3. Save the full core slot; expect another revision, the exact allocation,
//!    and the full-slot conviction together with its additional dedication delta.
//! 4. Send a stale-revision save; expect an accepted semantic refusal carrying
//!    the unchanged current revision/allocation and no vitals delta.
//! 5. Logout and make a fresh admission; query and re-check the durable full-slot
//!    allocation, revision, and dedication vitals projection.
//! 6. Exercise revelation through the same player save route: the admitted
//!    character must expose at least the first 250-point domain threshold; the
//!    accepted allocation and live effect must survive a fresh admission. If the
//!    legitimately provisioned/player-earned level supplies fewer points, report
//!    the observed player level and required server/world prerequisite as FAIL.
//! 7. Send reset with a fresh occurrence/current revision; expect an accepted
//!    non-refused zero allocation, a revision increment, and removal of the
//!    dedication/conviction/revelation projection.
//! 8. Logout and freshly admit once more; query and assert the durable zero
//!    allocation/revision and restored baseline vitals.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::wheel_allocation::{self, WheelCommand, WheelResponse};
use oteryn_protocol_oteryn::wheel::{self, WheelAllocationReply, WheelAllocationRequest};
use std::collections::BTreeSet;

const ACTIONS: &[&str] = &[
    "query",
    "dedication-save",
    "conviction-save",
    "stale-refusal",
    "fresh-admission-save",
    "revelation-save",
    "fresh-admission-revelation",
    "reset",
    "fresh-admission-reset",
];
const PROFILE: &str = "p06-wheel";
const LEVEL: u32 = 300;
pub(super) const BASE_VITALS: (u32, u32, u32) = (1645, 8850, 100);
const CASTLE_GATE: TilePos = TilePos {
    x: 32314,
    y: 32180,
    floor: -7,
};
const CASTLE_OUTSIDE: TilePos = TilePos {
    x: 32314,
    y: 32181,
    floor: -7,
};
const CASTLE_INSIDE: TilePos = TilePos {
    x: 32314,
    y: 32179,
    floor: -7,
};
const CORE_SLOT: usize = 20; // protocol slot 21: an open max-mana core in every vocation.

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }

    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!(
                "P06_CHECK action={action} status=PASS observed={observed:?}"
            ));
        }
    }

    fn finish(self, result: TestResult) -> bool {
        let missing = ACTIONS.iter().find(|action| !self.passed.contains(*action));
        let complete = result.is_ok() && missing.is_none();
        match result {
            Err(error) => evidence(&format!(
                "P06_GAP status=FAIL observed={}",
                error.to_string().replace(char::is_whitespace, "_")
            )),
            Ok(()) => match missing {
                Some(action) => evidence(&format!(
                    "P06_GAP status=FAIL action={action} observed=unproven"
                )),
                None => evidence("P06_GAP status=PASS"),
            },
        }
        evidence(&format!(
            "{} scenario=P06.full status={} seconds={:.3}",
            if complete { "e2e_capture" } else { "e2e_all" },
            if complete { "SERVER_VERIFIED" } else { "FAIL" },
            self.started.elapsed().as_secs_f64()
        ));
        complete
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) -> bool {
    let mut row = Row::new();
    let dedicated = match verdict::observe(character_prep::dedicated_character(
        clients,
        "NODE_BOOT_Q_P06_ACCOUNT",
    ))
    .await
    {
        Ok(dedicated) => dedicated,
        Err(error) => {
            return row.finish(Err(error));
        }
    };
    let scope = dedicated.clients(clients);
    // The live castle route takes 119 paced steps each way, before the Wheel journey.
    let result = match verdict::indexed_timeout(Duration::from_secs(360), prepare(&scope)).await {
        Ok(Ok(client)) => match verdict::indexed_timeout(
            Duration::from_secs(180),
            journey(&mut row, &scope, client),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => Err("step deadline: Wheel journey exceeded 180 seconds".into()),
        },
        Ok(Err(error)) => Err(error),
        Err(_) => Err("step deadline: Wheel preparation exceeded 360 seconds".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("P06_FIRST_FAILURE observed={error}"));
    }
    let cleanup = release_row_characters(&scope).await;
    row.finish(result.and(cleanup))
}

pub(super) async fn check_durable_allocation(
    clients: &SeamClients<'_>,
    expected: &WheelAllocationReply,
) -> TestResult {
    use sqlx::Connection;

    let [character] = clients.characters else {
        return Err("Wheel readback requires exactly one dedicated character".into());
    };
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let (revision, total, slots, points): (String, i32, Vec<i16>, Vec<i16>) = sqlx::query_as(
        "SELECT w.wheel_revision::text, w.allocated_total,
                    ARRAY(SELECT s.slot FROM game_character_wheel_slots s
                          WHERE s.character_id = w.character_id ORDER BY s.slot),
                    ARRAY(SELECT s.points FROM game_character_wheel_slots s
                          WHERE s.character_id = w.character_id ORDER BY s.slot)
             FROM game_character_wheel_state w WHERE w.character_id = encode($1, 'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut connection)
    .await?;
    let expected_rows = expected
        .points
        .iter()
        .enumerate()
        .filter(|(_, points)| **points != 0)
        .map(|(index, points)| Ok((i16::try_from(index + 1)?, i16::try_from(*points)?)))
        .collect::<Result<Vec<_>, std::num::TryFromIntError>>()?;
    let expected_total: i32 = expected
        .points
        .iter()
        .map(|points| i32::from(*points))
        .sum();
    if revision.parse::<u64>()? != expected.revision
        || total != expected_total
        || slots.len() != points.len()
        || slots.into_iter().zip(points).ne(expected_rows)
    {
        return Err(format!(
            "durable Wheel allocation differs from revision {} and slots {:?}",
            expected.revision, expected.points
        )
        .into());
    }
    evidence(&format!(
        "P06_DURABLE character={} revision={revision} points={total}",
        uuid_text(character)
    ));
    Ok(())
}

fn command(request: &WheelAllocationRequest) -> TestResult<WheelCommand> {
    let payload = wheel::encode_wheel_request(request)
        .map_err(|error| format!("Wheel request encoder refused test input: {error:?}"))?;
    WheelCommand::new(wheel::COMMAND_TYPE_WHEEL_ALLOCATION, payload)
        .ok_or_else(|| "Wheel runtime rejected protocol-oteryn command".into())
}

async fn send(
    client: &mut DevClientSession,
    request: &WheelAllocationRequest,
) -> TestResult<(WheelResponse, WheelAllocationReply, u64)> {
    let requested = command(request)?;
    let (response, result_sequence) = if requested.mutation {
        client.take_events();
        let result = client
            .session_mut()
            .gated_command(
                wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
                requested.kind,
                &requested.payload,
            )
            .await?;
        let view = WheelResponse {
            kind: requested.kind,
            status: result.status,
            payload: result.payload,
            wheel: None,
            atelier: None,
            resources: None,
            gift_activation: None,
        };
        (view, result.server_sequence)
    } else {
        (
            wheel_allocation::send(client.session_mut(), &requested).await?,
            0,
        )
    };
    if response.status != CommandStatus::Accepted {
        return Err(format!(
            "mechanic command action={} observed status={:?} payload={:?}; need the server Wheel route to accept capability 148 command 161",
            request.action, response.status, response.payload
        )
        .into());
    }
    let reply = wheel::decode_wheel_reply(&response.payload).map_err(|error| {
        format!(
            "mechanic command action={} returned undecodable reply {:?}: {error:?}",
            request.action, response.payload
        )
    })?;
    Ok((response, reply, result_sequence))
}

async fn query_current(
    client: &mut DevClientSession,
    expected: &WheelAllocationReply,
) -> TestResult {
    let (current, _, _) = send(client, &query_request()).await?;
    validate_current(&current, expected)
}

async fn pace_mutation() {
    // WHEEL-ALLOCATION-V1 shares its 490 ms owner interval with Atelier mutations.
    tokio::time::sleep(Duration::from_millis(490)).await;
}

fn request(
    action: u8,
    occurrence: [u8; 16],
    revision: u64,
    points: [u16; 36],
) -> WheelAllocationRequest {
    WheelAllocationRequest {
        action,
        occurrence,
        expected_revision: revision,
        points,
        vessels: None,
    }
}

fn query_request() -> WheelAllocationRequest {
    request(0, [0; 16], 0, [0; 36])
}

fn validate_current(response: &WheelResponse, expected: &WheelAllocationReply) -> TestResult {
    let current = response
        .wheel
        .as_deref()
        .ok_or("accepted Wheel command omitted its current-state query frame")?;
    let current = wheel::decode_wheel_reply(current)
        .map_err(|error| format!("current Wheel projection is malformed: {error:?}"))?;
    // The receipt describes the attempted command. Its follow-up query must succeed.
    if current
        != (WheelAllocationReply {
            refused: false,
            ..expected.clone()
        })
    {
        return Err(format!(
            "current Wheel projection mismatch: receipt={expected:?} current={current:?}"
        )
        .into());
    }
    Ok(())
}

pub(super) fn check_wheel_collateral(
    step: &str,
    events: &[oteryn_dev_client::SessionEvent],
) -> TestResult {
    use oteryn_dev_client::SessionEvent;

    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::PlayerTrade(_)
        ) {
            return Err(format!("{step} unexpected collateral frame: {event:?}").into());
        }
    }
    Ok(())
}

pub(super) async fn next_vitals(
    client: &mut DevClientSession,
    step: &str,
    result_sequence: u64,
) -> TestResult<oteryn_protocol_oteryn::actor_spell::ActorVitals> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("step={step} first ActorVitals delta absent").into());
        }
        let events = client.wait_for_events(remaining).await.map_err(|error| {
            verdict::context(format!("step={step} first ActorVitals delta absent"), error)
        })?;
        check_wheel_collateral(step, &events)?;
        if let Some(value) = events.into_iter().find_map(|event| match event {
            oteryn_dev_client::SessionEvent::ActorVitals(delta)
                if delta.server_sequence > result_sequence =>
            {
                Some(delta)
            }
            _ => None,
        }) {
            evidence(&format!(
                "P06_VITALS step={step} result_sequence={result_sequence} delta_sequence={} max_mana={}",
                value.server_sequence, value.value.max_mana
            ));
            return Ok(value.value);
        }
    }
}

const REVELATION_PRESENTATION: &[&str] = &[
    "Maximum health: +50",
    "Maximum mana: +900",
    "Capacity: +100",
    "Life leech: +0.75 percentage points",
    "magic skill: +1",
    "Gem Vessel nodes: 1 (+1 damage and healing)",
    "gift of life: revelation stage 1",
    "gift of life · battle sign cooldown: 108000 seconds",
    "gift of life · exclusive overkill limit: 20 percent points",
    "gift of life · flat damage bonus: 4 flat",
    "gift of life · flat healing bonus: 4 flat",
    "gift of life · restored max health: 20 percent points",
    "gift of life · restored max mana: 20 percent points",
    "gift of life · spell cooldown reduction: 60 seconds",
];

fn check_revelation_presentation(active: &[String]) -> TestResult {
    if active
        .iter()
        .map(String::as_str)
        .ne(REVELATION_PRESENTATION.iter().copied())
    {
        return Err(format!("unexpected stage-one revelation presentation: {active:?}").into());
    }
    Ok(())
}

pub(super) fn check_wheel_maxima(
    observed: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    expected: (u32, u32, u32),
) -> TestResult {
    let maxima = (observed.max_health, observed.max_mana, observed.soul);
    if maxima != expected {
        return Err(
            format!("expected Wheel maxima/soul={expected:?}, observed={observed:?}").into(),
        );
    }
    Ok(())
}

async fn own_level(client: &mut DevClientSession) -> TestResult<u32> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || general_stats::validate(&reply.payload, general_stats::selected(client)).is_err()
        || reply.payload[0] != 1
    {
        return Err(format!("Wheel progression query observed reply={reply:?}").into());
    }
    let level = u32::from_le_bytes(reply.payload[9..13].try_into()?);
    (level != 0)
        .then_some(level)
        .ok_or_else(|| "Wheel progression query returned level zero".into())
}

async fn talk_once(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
) -> TestResult<Vec<String>> {
    use oteryn_protocol_oteryn::npc_service as wire;

    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("step=promotion encode {text}: {error:?}"))?;
    let session = client.session_mut();
    let reply = session
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = wire::decode_npc_intent_result(&reply.payload)
        .map_err(|error| format!("step=promotion decode {text}: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || disposition != wire::NpcIntentDisposition::Ok {
        evidence(&format!(
            "NPC_REFUSAL command_id={} server_sequence={} status={:?} disposition={disposition:?}",
            reply.command_id, reply.server_sequence, reply.status
        ));
        return Err(format!(
            "step=promotion {text} status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    loop {
        let delta = session
            .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await
            .map_err(|error| {
                verdict::context(format!("step=promotion {text} conversation frame"), error)
            })?;
        if delta.server_sequence > reply.server_sequence {
            let conversation = wire::decode_npc_conversation(&delta.payload)
                .map_err(|error| format!("step=promotion conversation {text}: {error:?}"))?;
            if conversation.open.map(|(actor, _)| actor) != Some(npc) {
                return Err("step=promotion conversation belongs to another NPC".into());
            }
            return Ok(conversation.lines);
        }
    }
}

async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
    description: &str,
) -> TestResult {
    let origin = tile(client.world_spatial().actor_position)?;
    let path = route(world, origin, goal)
        .ok_or_else(|| format!("step=promotion no route from {origin:?} to {description}"))?;
    for direction in path {
        let current = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, current, direction)
            .ok_or("step=promotion authored landing absent")?;
        harness_support::route_step_expected(client, direction, expected).await?;
    }
    Ok(())
}

fn castle_gate_target(world: &BundleWorld) -> TestResult<Vec<u8>> {
    let mut keys = world.facts().doors().keys().filter(|key| {
        crate::map::view::placement_of(*key).is_some_and(|(at, _)| at == CASTLE_GATE)
    });
    let key = keys
        .next()
        .ok_or("step=promotion authored castle gate absent")?;
    if keys.next().is_some() || !world.facts().doors().blocks(CASTLE_GATE) {
        return Err("step=promotion expected one authored closed castle gate".into());
    }
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(placement)
}

async fn use_castle_gate(
    client: &mut DevClientSession,
    placement: &[u8],
    revision: u64,
) -> TestResult {
    let outcome = client.use_object(placement, revision).await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(
            format!("step=promotion castle gate revision={revision} reply={outcome:?}").into(),
        );
    }
    Ok(())
}

pub(super) async fn prepare(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    prepare_promotion(clients, false).await
}

pub(super) async fn prepare_promotion(
    clients: &SeamClients<'_>,
    client_row: bool,
) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        if client_row { "P06.client" } else { "P06.full" },
        "q_p06,sorcerer-level-300,premium,20000-promotion-gold",
        "the first revelation requires 250 Wheel points",
    );
    let mut client = connect_character(clients, 0xd6, 0).await?;
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        PROFILE.to_owned(),
    )
    .await?;
    evidence("FIXTURE row=P06 precondition=level vocation=sorcerer level=300");
    character_prep::grant_item(&client, 3043, 2).await?;
    evidence("FIXTURE row=P06 precondition=promotion_gold item=3043 count=2");
    character_prep::grant_premium(&client).await?;
    evidence("FIXTURE row=P06 precondition=premium account=q_p06");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    let mut client = connect_character(clients, 0xd6, 0).await?;
    let world = full_e2ef7::qualification_world(clients)?;
    let bundle = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?;
    let origin = tile(client.world_spatial().actor_position)?;
    let gate = castle_gate_target(world)?;
    walk_to(
        &mut client,
        world,
        |at| at == CASTLE_OUTSIDE,
        "outer castle gate",
    )
    .await?;
    use_castle_gate(&mut client, &gate, 0).await?;
    harness_support::route_step_expected(&mut client, StepDirection::North, CASTLE_GATE).await?;
    harness_support::route_step_expected(&mut client, StepDirection::North, CASTLE_INSIDE).await?;
    evidence("P06_PREP castle_gate=entered");

    let placements = &metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.king_tibianus")
        .ok_or("step=promotion King Tibianus placement absent")?
        .placements;
    let [king] = placements.as_slice() else {
        return Err("step=promotion King Tibianus placement must be unique".into());
    };
    let target = TilePos {
        x: king.x,
        y: king.y,
        floor: king.floor,
    };
    walk_to(
        &mut client,
        world,
        |at| at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 3,
        "King Tibianus",
    )
    .await?;
    let npc = {
        let entities = client
            .world_entities()
            .ok_or("promotion visibility absent")?;
        let mut kings = entities.iter().filter(|entity| {
            entity.kind == oteryn_dev_client::EntityKind::Npc
                && entity
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    == Some("King Tibianus")
        });
        let king = kings
            .next()
            .ok_or("King Tibianus absent from live entity view")?;
        if kings.next().is_some() || tile(king.position)? != target {
            return Err("promotion NPC identity or authored position mismatch".into());
        }
        king.entity
    };
    evidence(&format!("P06_PREP king_tibianus={npc:?}"));
    if talk_once(&mut client, npc, "Hail King").await?.is_empty() {
        return Err("step=promotion greeting absent".into());
    }
    let quote = talk_once(&mut client, npc, "promotion").await?;
    if quote != ["Do you want to be promoted for 20000 gold coins?"] {
        return Err(format!("step=promotion quote={quote:?}").into());
    }
    evidence("P06_PREP promotion_quote=20000");
    let confirmation = talk_once(&mut client, npc, "yes").await?;
    if confirmation != ["You are now promoted."] {
        return Err(format!("step=promotion confirmation={confirmation:?}").into());
    }
    evidence("P06_PREP promotion_purchase=confirmed");
    walk_to(
        &mut client,
        world,
        |at| at == CASTLE_INSIDE,
        "inner castle gate",
    )
    .await?;
    harness_support::route_step_expected(&mut client, StepDirection::South, CASTLE_GATE).await?;
    harness_support::route_step_expected(&mut client, StepDirection::South, CASTLE_OUTSIDE).await?;
    use_castle_gate(&mut client, &gate, 1).await?;
    walk_to(
        &mut client,
        world,
        |at| at == origin,
        "original temple tile",
    )
    .await?;
    Ok(client)
}

async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    mut client: DevClientSession,
) -> TestResult {
    if !client
        .selected_capabilities()
        .contains(&wheel::CAPABILITY_WHEEL_ALLOCATION_V1)
    {
        return Err(
            "step 1 observed capability 148 absent; need server Wheel capability selection".into(),
        );
    }
    let (_, initial, _) = send(&mut client, &query_request()).await?;
    if initial.refused {
        return Err(format!("step 1 Wheel query observed semantic refusal: {initial:?}").into());
    }
    let baseline = *client
        .actor_vitals()
        .ok_or("step 1 actor-vitals frame absent")?;
    let level = own_level(&mut client).await?;
    if level != LEVEL || (baseline.max_health, baseline.max_mana, baseline.soul) != BASE_VITALS {
        return Err(format!("step=profile expected level={LEVEL} vitals={BASE_VITALS:?}, observed level={level} vitals={baseline:?}").into());
    }
    evidence(&format!(
        "P06_PREP account=q_p06 level={level} promotion=confirmed vitals={baseline:?}"
    ));
    row.pass("query", (&initial, level, baseline));

    // Use the presently admitted allocation as the starting point. Node boot normally
    // starts at zero, while this also makes a rerun diagnose retained state precisely.
    if initial.revision != 0 || initial.points != [0; 36] {
        return Err(format!(
            "step 2 needs the preceding packet's clean Wheel, observed query={initial:?}; reset it through the player UI before rerunning"
        )
        .into());
    }
    let mut partial = [0; 36];
    partial[CORE_SLOT] = 25;
    let (_, saved_partial, result_sequence) = send(
        &mut client,
        &request(1, v7(0xd6, 1), initial.revision, partial),
    )
    .await?;
    if saved_partial.refused
        || saved_partial.revision != initial.revision + 1
        || saved_partial.points != partial
    {
        return Err(format!(
            "step 2 partial dedication save observed reply={saved_partial:?}; need eligible promoted Premium level>50 provisioned character"
        )
        .into());
    }
    let partial_vitals = next_vitals(&mut client, "dedication-save", result_sequence).await?;
    query_current(&mut client, &saved_partial).await?;
    pace_mutation().await;
    check_wheel_maxima(
        partial_vitals,
        (
            baseline.max_health,
            baseline.max_mana + 25 * 6,
            baseline.soul,
        ),
    )?;
    let dedication = full_row_p07::live_wheel_effects(&mut client, &saved_partial, 7).await?;
    if dedication != ["Maximum mana: +150"] {
        return Err(
            format!("step 2 partial-slot dedication effects differ: {dedication:?}").into(),
        );
    }
    row.pass(
        "dedication-save",
        (&saved_partial, partial_vitals, dedication),
    );

    let mut full = [0; 36];
    full[CORE_SLOT] = 50;
    let (_, saved_full, result_sequence) = send(
        &mut client,
        &request(1, v7(0xd6, 2), saved_partial.revision, full),
    )
    .await?;
    if saved_full.refused
        || saved_full.revision != saved_partial.revision + 1
        || saved_full.points != full
    {
        return Err(
            format!("step 3 full-slot conviction save observed reply={saved_full:?}").into(),
        );
    }
    let full_vitals = next_vitals(&mut client, "conviction-save", result_sequence).await?;
    query_current(&mut client, &saved_full).await?;
    pace_mutation().await;
    check_wheel_maxima(
        full_vitals,
        (
            baseline.max_health,
            baseline.max_mana + 50 * 6,
            baseline.soul,
        ),
    )?;
    let conviction = full_row_p07::live_wheel_effects(&mut client, &saved_full, 1).await?;
    if conviction
        != [
            "Maximum mana: +300",
            "augmented focus spells: augment stage 1; Hell's Core, Rage of the Skies",
        ]
    {
        return Err(format!("step 3 full-slot conviction effect absent: {conviction:?}").into());
    }
    row.pass("conviction-save", (&saved_full, full_vitals, &conviction));

    let before_stale = *client
        .actor_vitals()
        .ok_or("step 4 pre-save vitals absent")?;
    let (_, stale, stale_sequence) = send(
        &mut client,
        &request(1, v7(0xd6, 3), initial.revision, partial),
    )
    .await?;
    if !stale.refused || stale.revision != saved_full.revision || stale.points != full {
        return Err(
            format!("step 4 stale save was not a state-preserving refusal: {stale:?}").into(),
        );
    }
    let after_stale = *client
        .actor_vitals()
        .ok_or("step 4 post-save vitals absent")?;
    evidence(&format!(
        "WHEEL_REFUSAL request=stale_revision expected_revision={} current_revision={} server_sequence={stale_sequence}",
        initial.revision, saved_full.revision
    ));
    query_current(&mut client, &stale).await?;
    pace_mutation().await;
    // Compare the snapshots taken around the refusal itself, before any readback.
    if after_stale != before_stale
        || full_row_p07::live_wheel_effects(&mut client, &saved_full, 5).await? != conviction
    {
        return Err(format!("step 4 refused stale save changed actor vitals or Wheel effects: before={before_stale:?} after={after_stale:?}").into());
    }
    row.pass("stale-refusal", (&stale, before_stale, after_stale));

    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, 0xd7, 0).await?;
    let reloaded_vitals = *client
        .actor_vitals()
        .ok_or("conviction admission vitals absent")?;
    let (_, reloaded, _) = send(&mut client, &query_request()).await?;
    if reloaded != saved_full
        || reloaded_vitals != after_stale
        || full_row_p07::live_wheel_effects(&mut client, &reloaded, 6).await? != conviction
    {
        return Err(format!(
            "step 5 fresh admission lost durable allocation/vitals: saved={saved_full:?} queried={reloaded:?} vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    check_durable_allocation(clients, &saved_full).await?;
    row.pass("fresh-admission-save", (&reloaded, reloaded_vitals));

    // The first revelation requires 250 points in one domain. The native server
    // publishes the player's real level, so this is runtime evidence rather than a
    // source-selected verdict. The node-boot level-100 profile currently has 50.
    let available = level.saturating_sub(50);
    let revelation_gap = if available < 250 {
        // Make the mechanic attempt even when the current player cannot legally own
        // the points. Keeping the already-full core and asking for a second core's
        // capacity demonstrates the server-side budget refusal without forging XP.
        let mut attempted = full;
        attempted[14] = 50;
        let (_, refused, _) = send(
            &mut client,
            &request(1, v7(0xd7, 1), reloaded.revision, attempted),
        )
        .await?;
        if !refused.refused || refused.revision != reloaded.revision || refused.points != full {
            return Err(format!(
                "step 6 over-budget revelation-path attempt did not preserve state: {refused:?}"
            )
            .into());
        }
        query_current(&mut client, &refused).await?;
        pace_mutation().await;
        Some(format!(
            "step 6 revelation attempt observed semantic refusal with player level={level}, available Wheel points={available}, reply={refused:?}; need a legitimate level>=300 for the 250-point domain allocation"
        ))
    } else {
        // Green domain: core slot 15 unlocks 9 and 14; either completed ring
        // slot unlocks 8. The exact capacities total the stage-one threshold.
        let mut revelation = [0; 36];
        revelation[14] = 50;
        revelation[8] = 75;
        revelation[13] = 75;
        revelation[7] = 50;
        let (_, revealed, result_sequence) = send(
            &mut client,
            &request(1, v7(0xd7, 1), reloaded.revision, revelation),
        )
        .await?;
        if revealed.refused
            || revealed.revision != reloaded.revision + 1
            || revealed.points != revelation
        {
            return Err(format!("step 6 revelation save observed reply={revealed:?}").into());
        }
        let vitals = next_vitals(&mut client, "revelation-save", result_sequence).await?;
        query_current(&mut client, &revealed).await?;
        pace_mutation().await;
        // Sorcerer slots 8, 9 and 14 contribute 50 HP and 900 mana to the maxima.
        let expected_maxima = (
            baseline.max_health + 50,
            baseline.max_mana + 900,
            baseline.soul,
        );
        check_wheel_maxima(vitals, expected_maxima)?;
        let active = full_row_p07::live_wheel_effects(&mut client, &revealed, 2).await?;
        check_revelation_presentation(&active)?;
        row.pass("revelation-save", (&revealed, vitals));
        harness_support::asserted_logout(&mut client, clients.url).await?;
        drop(client);
        client = connect_character(clients, 0xd9, 0).await?;
        let retained_vitals = *client
            .actor_vitals()
            .ok_or("revelation admission vitals absent")?;
        let (_, retained, _) = send(&mut client, &query_request()).await?;
        if retained != revealed || check_wheel_maxima(retained_vitals, expected_maxima).is_err() {
            return Err(format!(
                "step=revelation-relog lost durable state: saved={revealed:?} queried={retained:?} expected_maxima={expected_maxima:?} observed={retained_vitals:?}"
            )
            .into());
        }
        let retained_effects = full_row_p07::live_wheel_effects(&mut client, &retained, 3).await?;
        if retained_effects != active {
            return Err(format!("step=revelation-relog effects changed: saved={active:?} queried={retained_effects:?}").into());
        }
        check_durable_allocation(clients, &revealed).await?;
        row.pass(
            "fresh-admission-revelation",
            (&retained, retained_vitals, retained_effects),
        );
        None
    };

    let reset_revision = if revelation_gap.is_none() {
        reloaded.revision + 1
    } else {
        reloaded.revision
    };
    let (_, reset, result_sequence) = send(
        &mut client,
        &request(2, v7(0xd7, 2), reset_revision, [0; 36]),
    )
    .await?;
    if reset.refused || reset.revision != reset_revision + 1 || reset.points != [0; 36] {
        return Err(format!("step 7 reset observed reply={reset:?}").into());
    }
    let reset_vitals = next_vitals(&mut client, "reset", result_sequence).await?;
    query_current(&mut client, &reset).await?;
    pace_mutation().await;
    if reset_vitals != baseline {
        return Err(format!(
            "step 7 reset did not remove Wheel vitals: baseline={baseline:?} observed={reset_vitals:?}"
        )
        .into());
    }
    if revelation_gap.is_none() {
        let active = full_row_p07::live_wheel_effects(&mut client, &reset, 4).await?;
        if !active.is_empty() {
            return Err(
                format!("step=revelation-reset active Wheel effects remain: {active:?}").into(),
            );
        }
    }
    row.pass("reset", (&reset, reset_vitals));

    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut final_client = connect_character(clients, 0xd8, 0).await?;
    let final_vitals = final_client.actor_vitals().copied();
    let (_, final_state, _) = send(&mut final_client, &query_request()).await?;
    if final_state != reset
        || final_vitals != Some(baseline)
        || !full_row_p07::live_wheel_effects(&mut final_client, &final_state, 8)
            .await?
            .is_empty()
    {
        return Err(format!(
            "step 8 fresh admission lost durable reset: reset={reset:?} query={final_state:?} vitals={:?}",
            final_client.actor_vitals()
        )
        .into());
    }
    check_durable_allocation(clients, &reset).await?;
    row.pass(
        "fresh-admission-reset",
        (&final_state, final_client.actor_vitals()),
    );
    harness_support::asserted_logout(&mut final_client, clients.url).await?;
    if let Some(gap) = revelation_gap {
        return Err(gap.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p06_revelation_presentation_rejects_extra_effects() -> TestResult {
        let mut active = REVELATION_PRESENTATION
            .iter()
            .map(|entry| (*entry).to_owned())
            .collect::<Vec<_>>();
        check_revelation_presentation(&active)?;
        active.push("another revelation: revelation stage 1".into());
        assert!(check_revelation_presentation(&active).is_err());
        Ok(())
    }

    #[test]
    fn p06_maxima_rejects_correct_mana_with_wrong_health_or_soul() -> TestResult {
        use oteryn_protocol_oteryn::actor_spell::ActorVitals;
        let expected = (1645, 9000, 100);
        let correct = ActorVitals {
            health: 1645,
            max_health: 1645,
            mana: 8850,
            max_mana: 9000,
            soul: 100,
            harmony: 0,
            serene: false,
        };
        check_wheel_maxima(correct, expected)?;
        assert!(
            check_wheel_maxima(
                ActorVitals {
                    max_health: 1646,
                    ..correct
                },
                expected
            )
            .is_err()
        );
        assert!(
            check_wheel_maxima(
                ActorVitals {
                    soul: 99,
                    ..correct
                },
                expected
            )
            .is_err()
        );
        assert!(
            check_wheel_maxima(
                ActorVitals {
                    max_mana: 8999,
                    ..correct
                },
                expected
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn request_shapes_use_the_registered_protocol_codec() -> TestResult {
        let query = query_request();
        let round_trip = |value: &WheelAllocationRequest| -> TestResult<WheelAllocationRequest> {
            let bytes =
                wheel::encode_wheel_request(value).map_err(|error| format!("encode: {error:?}"))?;
            wheel::decode_wheel_request(&bytes).map_err(|error| format!("decode: {error:?}").into())
        };
        assert_eq!(round_trip(&query)?, query);
        let mut points = [0; 36];
        points[CORE_SLOT] = 50;
        let save = request(1, v7(1, 2), 7, points);
        assert_eq!(round_trip(&save)?, save);
        let reset = request(2, v7(1, 3), 8, [0; 36]);
        assert_eq!(round_trip(&reset)?, reset);
        Ok(())
    }

    #[test]
    fn current_query_matches_accepted_and_refused_receipt_state() -> TestResult {
        let mut points = [0; 36];
        points[CORE_SLOT] = 25;
        let current = WheelAllocationReply {
            refused: false,
            revision: 1,
            points,
            vessels: None,
        };
        let response = |reply: &WheelAllocationReply| -> TestResult<WheelResponse> {
            let bytes =
                wheel::encode_wheel_reply(reply).map_err(|error| format!("encode: {error:?}"))?;
            Ok(WheelResponse {
                kind: wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
                status: CommandStatus::Accepted,
                payload: Vec::new(),
                wheel: Some(bytes),
                atelier: None,
                resources: None,
                gift_activation: None,
            })
        };
        let refused = WheelAllocationReply {
            refused: true,
            ..current.clone()
        };
        validate_current(&response(&current)?, &current)?;
        validate_current(&response(&current)?, &refused)?;
        assert!(validate_current(&response(&refused)?, &refused).is_err());
        let wrong_revision = WheelAllocationReply {
            revision: 2,
            ..current.clone()
        };
        assert!(validate_current(&response(&wrong_revision)?, &refused).is_err());
        let wrong_points = WheelAllocationReply {
            points: [0; 36],
            ..current
        };
        assert!(validate_current(&response(&wrong_points)?, &refused).is_err());
        Ok(())
    }

    #[test]
    fn verdict_requires_every_unique_observed_action() {
        let mut row = Row::new();
        for action in ACTIONS {
            row.pass(action, "test");
        }
        assert_eq!(row.passed.len(), ACTIONS.len());
        row.pass(ACTIONS[0], "duplicate");
        assert_eq!(row.passed.len(), ACTIONS.len());
        assert!(row.finish(Ok(())));
        assert!(!Row::new().finish(Ok(())));
    }
}

#[cfg(test)]
#[test]
fn row_06_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p06.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P06_GAP status="))
    );
}

#[cfg(test)]
#[test]
fn review_2_p06() {
    assert!(
        include_str!("full_row_p06.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("live_wheel_effects"))
    );
}
