//! A06: close the Fury Gates seal after ten real Fury kills and read the completed journal
//! after fresh admission. Positions, appearances, level gate and goal come from the
//! Fury Gates entry in content/quests/world-change-journals.json.

use super::*;
use crate::map::view::MapFacts;
use crate::node::serve::{W11_BOSS_LEVEL, W11_BOSS_PROFILE};
use oteryn_dev_client::{DevClientSession, client_runtime::quest_log as journal};
use oteryn_gameplay_quests::quest::{loader, log};
use oteryn_protocol_oteryn::world_object::{self, UseDisposition, WorldObjectTarget};

const QUEST: &str = "oteryn:quest.fury_gates_mini_world_change";
const FURY: &str = "oteryn:creature.fury";
const GATE: TilePos = TilePos {
    x: 32265,
    y: 32164,
    floor: -7,
};
const DUNGEON: TilePos = TilePos {
    x: 33290,
    y: 31786,
    floor: -13,
};
const SEAL: TilePos = TilePos {
    x: 33290,
    y: 31785,
    floor: -13,
};
const GOAL: u32 = 10;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(470), verdict::observe(journey(clients)))
            .await
            .unwrap_or_else(|_| Err("step=journey observed=deadline".into()));
    let (status, detail) = match result {
        Ok(()) => ("PASS", "fury-gates-completion-survived-relog".to_owned()),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=A06.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn record(failures: &mut Vec<String>, step: &str, result: TestResult) {
    match result {
        Ok(()) => evidence(&format!("A06_CHECK step={step} status=PASS")),
        Err(error) => {
            let detail = format!("step={step} observed={error}");
            evidence(&format!("A06_CHECK status=FAIL {detail}"));
            failures.push(detail);
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let revision = pin["content_revision"]
        .as_str()
        .ok_or("World content revision")?;
    let lowered = loader::load_embedded_quest_state(revision)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    let content = oteryn_gameplay_dispatch::gameplay_transport::quest_log::with_shared_seasons(
        log::loader::load_embedded_quest_log(&lowered)?.content,
    )
    .map_err(|error| format!("seasonal quest catalogue: {error:?}"))?;
    let quest_index = u32::try_from(
        content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST)
            .ok_or("Fury Gates quest index")?,
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    require_open_gate(clients).await?;
    const PLAYER: usize = 1;
    character_prep::declare_seeded(
        "A06",
        &format!("level {W11_BOSS_LEVEL} Knight with axe, rope and shovel, Premium"),
        "the Fury Gate requires Premium and level 60 and the journey requires ten live Fury kills",
    );
    character_prep::prepare_build(clients, PLAYER, W11_BOSS_LEVEL, W11_BOSS_PROFILE).await?;
    let mut client = connect_character(clients, 0xa6, PLAYER).await?;
    character_prep::grant_premium(&client).await?;
    let initial_session = client.join_snapshot().game_session_id;
    let mut failures = Vec::new();
    let completion = verdict::indexed_timeout(
        Duration::from_secs(350),
        complete_fury_gates(&mut client, world, &metadata.spawns, quest_index),
    )
    .await
    .unwrap_or_else(|_| {
        Err("reach the gate, defeat ten Furies and close the seal within 350s".into())
    });
    record(&mut failures, "fury-gates-complete-and-seal", completion);

    let released = logout(&mut client, clients, world).await;
    let can_readmit = released.is_ok();
    record(&mut failures, "logout-before-journal-recheck", released);
    drop(client);
    let durable = async {
        if !can_readmit {
            return Err("fresh admission requires a released session".into());
        }
        let mut fresh = connect_character(clients, 0xa7, PLAYER).await?;
        let result = if fresh.join_snapshot().game_session_id == initial_session {
            Err("admission reused the old session".into())
        } else {
            completed_journal(&mut fresh, quest_index).await
        };
        let cleanup = logout(&mut fresh, clients, world).await;
        record(&mut failures, "logout-after-journal-recheck", cleanup);
        result
    }
    .await;
    record(&mut failures, "fury-gates-completion-after-relog", durable);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(" / ").into())
    }
}

/// The World draws the Fury Gates city at a server save and closes the gates on other days. The
/// stored day of the running World says which it is; only an open Thais gate can be played here.
async fn require_open_gate(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_gameplay_world_change::{daily::DailyWorldChanges, owner::is_active};
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let day: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT d.decision FROM game_world_change_days d JOIN game_world_reset_active a USING (world_id, reset_epoch) WHERE d.world_id = encode($1, 'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    let open = match day {
        Some(day) => is_active(
            &serde_json::from_value::<DailyWorldChanges>(day)?,
            "fury_gates/thais",
        ),
        None => false,
    };
    if !open {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "fury-gates-open-in-thais".into(),
            },
            "step=fury-gates-open observed=closed-on-this-world-day",
        ));
    }
    Ok(())
}

async fn logout(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    if client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight)
    {
        // Creatures beside the gate renew the in-fight lock for as long as they are near.
        if let Err(error) = full_row_s15b::retreat_to_protection_zone(client, world).await {
            evidence(&format!("A06_RETREAT error={error}"));
        }
        return full_row_p01::logout_when_ready(client, clients).await;
    }
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("expected accepted logout, got {detail}").into());
    }
    Ok(())
}

fn beside(a: TilePos, b: TilePos) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) == 1
}

async fn approach(client: &mut DevClientSession, world: &BundleWorld, at: TilePos) -> TestResult {
    let path = route(
        world,
        tile(client.world_spatial().actor_position)?,
        |here| beside(here, at),
    )
    .ok_or_else(|| format!("no walking route to {at:?}"))?;
    walk(client, world, &path).await
}

async fn use_fixture(
    client: &mut DevClientSession,
    world: &BundleWorld,
    at: TilePos,
    appearance: u16,
) -> TestResult {
    let map_tile = world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("authored fixture tile absent")?;
    let ordinal = map_tile
        .ids()
        .iter()
        .zip(map_tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            world
                .facts()
                .base_entry(at, ordinal, *id)
                .filter(|facts| facts.appearance_id == appearance)
                .map(|_| ordinal)
        })
        .ok_or_else(|| format!("authored appearance {appearance} absent at {at:?}"))?;
    let key = crate::map::view::placement_key(at, ordinal).ok_or("fixture placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = world_object::encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: world.facts().object_revision(key),
    })
    .map_err(|error| format!("fixture USE encode: {error:?}"))?;
    // The session sends USE under the interaction version that it negotiated.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let reply = loop {
        let reply = client.session_mut().world_context_use(&payload).await?;
        if !character_prep::is_busy_refusal(reply.status, &reply.payload)
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    if reply.status != CommandStatus::Accepted
        || client
            .session_mut()
            .decode_use_receipt(&reply.payload)
            .map_err(|error| format!("fixture USE receipt: {error:?}"))?
            .disposition
            != UseDisposition::Committed
    {
        return Err(format!("expected committed USE at {at:?}, got {reply:?}").into());
    }
    Ok(())
}

async fn complete_fury_gates(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    quest_index: u32,
) -> TestResult {
    approach(client, world, GATE).await?;
    use_fixture(client, world, GATE, 7066).await?;
    character_prep::await_state(client, "Fury Dungeon teleport", |client, _| {
        (tile(client.world_spatial().actor_position).ok() == Some(DUNGEON)).then_some(())
    })
    .await?;
    // Crossing the dungeon entrance is a step-in callback. The gate teleports
    // onto the same tile, so walk off and step onto it from the south.
    walk(client, world, &[StepDirection::South, StepDirection::North]).await?;
    for kills in 1..=GOAL {
        full_row_p05::hunt_for_race(client, world, spawns, FURY).await?;
        let line = quest_line(client, quest_index).await?;
        if line.completed
            || !line.missions.iter().any(|mission| {
                mission
                    .text
                    .ends_with(&format!(" Progress: {kills}/{GOAL}."))
            })
        {
            return Err(format!(
                "expected Fury Gates journal kill progress {kills}/{GOAL}, got {line:?}"
            )
            .into());
        }
    }
    approach(client, world, SEAL).await?;
    use_fixture(client, world, SEAL, 776).await?;
    character_prep::await_state(client, "Fury Gates return teleport", |client, _| {
        (tile(client.world_spatial().actor_position).ok() == Some(GATE)).then_some(())
    })
    .await?;
    completed_journal(client, quest_index).await
}

async fn quest_line(
    client: &mut DevClientSession,
    quest_index: u32,
) -> TestResult<oteryn_protocol_oteryn::quest_log::QuestLine> {
    let payload = journal::encode_quest_log_query(&journal::QuestLogQuery::Quest { quest_index })
        .map_err(|error| format!("Fury journal query encode: {error:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        journal::CAPABILITY_QUEST_LOG_V1,
        journal::COMMAND_TYPE_QUEST_LOG_QUERY,
        &payload,
    )
    .await?;
    if reply.status != CommandStatus::Accepted || !reply.payload.is_empty() {
        return Err(format!("Fury Gates journal refused: {reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    let log = journal::decode_quest_log(&delta.payload)
        .map_err(|error| format!("Fury journal delta: {error:?}"))?;
    match log.view {
        Some(journal::QuestLogView::Line(line)) if line.quest_index == quest_index => Ok(line),
        other => Err(format!("expected Fury Gates journal line, got {other:?}").into()),
    }
}

async fn completed_journal(client: &mut DevClientSession, quest_index: u32) -> TestResult {
    let line = quest_line(client, quest_index).await?;
    if !line.completed
        || !line.missions.iter().any(|mission| {
            mission.done
                && mission
                    .text
                    .ends_with(&format!(" Progress: {GOAL}/{GOAL}."))
        })
    {
        return Err(format!(
            "expected completed Fury Gates journal with {GOAL} kills, got {line:?}"
        )
        .into());
    }
    Ok(())
}
