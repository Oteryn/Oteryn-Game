//! Live Cyclopedia map replies for the production client reducer replay.
use super::*;
use oteryn_dev_client::client_runtime::cyclopedia_map as wire;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use sqlx::Connection;
use std::collections::BTreeSet;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::write(root.join(name), bytes)?;
    Ok(())
}

const FULL_STAGE: TilePos = TilePos {
    x: 33713,
    y: 31185,
    floor: -7,
};
const CLIENT_STAGE: TilePos = TilePos {
    x: 32551,
    y: 32515,
    floor: -7,
};
const DISCOVERY_NOTICE: &str = "Subarea discovered! All seven points of interest found.";
pub(super) const DONATION_FUNDS: i64 = 10_000_001;

pub(super) async fn staged_character(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    funded: bool,
) -> TestResult<character_prep::DedicatedCharacter> {
    let (name, stage, membership) = if funded {
        ("Cyclopedia Explorer", FULL_STAGE, (305, 306))
    } else {
        ("Cyclopedia Surveyor", CLIENT_STAGE, (24, 514))
    };
    if world.base().subareas.resolve(stage.x, stage.y, stage.floor) != Some(membership)
        || !world.enterable(stage)
    {
        return Err(
            format!("W12 staging tile is not enterable in {membership:?}: {stage:?}").into(),
        );
    }
    let dedicated =
        character_prep::dedicated_named_character(clients, "NODE_BOOT_W12_ACCOUNT", Some(name))
            .await?;
    let scope = dedicated.clients(clients);
    let mut initial = connect_character(&scope, 0xfa, 0).await?;
    logout_once(&mut initial).await?;
    drop(initial);
    wait_character_released(&scope, 0).await?;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let mut tx = db.begin().await?;
    let changed = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(scope.characters[0].as_slice())
    .bind(scope.world.as_slice())
    .bind(i32::from(stage.x))
    .bind(i32::from(stage.y))
    .bind(i16::from(-stage.floor))
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err("W12 staging requires one saved offline position".into());
    }
    if funded {
        // Match the PostgreSQL bank fixture's opening deposit shape. No game
        // command or postcondition runs with fixture-only trigger settings.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "WITH opening AS (
               INSERT INTO game_account_bank_operations(
                   operation_occurrence_id,transaction_id,event_id,kind,request_binding,
                   acting_character_id,account_id,world_id,channel_id,
                   runtime_scope_ownership_generation,amount,outcome,occurred_at,
                   envelope_sha256,committed_at,planned_platinum_item_instance_id,
                   planned_gold_item_instance_id,backpack_item_instance_id)
               VALUES(game_character_uuid_v7(),game_character_uuid_v7(),game_character_uuid_v7(),
                   1,sha256('w12 opening deposit'),encode($1,'hex')::uuid,$2::uuid,
                   encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,$6,
                   0,1,sha256('w12 opening deposit'),0,game_character_uuid_v7(),
                   game_character_uuid_v7(),game_character_uuid_v7())
               RETURNING transaction_id,acting_character_id,account_id,world_id,amount
             ), head AS (
               INSERT INTO game_account_bank_entries(
                   entry_id,transaction_id,account_id,world_id,kind,amount,
                   balance_before,balance_after,acting_character_id)
               SELECT game_character_uuid_v7(),transaction_id,account_id,world_id,1,amount,
                   0,amount,acting_character_id FROM opening
               RETURNING entry_id,account_id,world_id,balance_after
             )
             INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
             SELECT account_id,world_id,balance_after,entry_id FROM head",
        )
        .bind(scope.characters[0].as_slice())
        .bind(&scope.accounts[0])
        .bind(scope.world.as_slice())
        .bind(scope.channel.as_slice())
        .bind(scope.scope_generation.to_string())
        .bind(DONATION_FUNDS)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    evidence(&format!(
        "W12_FIXTURE character={name:?} position={stage:?} bank={}",
        if funded { DONATION_FUNDS } else { 0 }
    ));
    Ok(dedicated)
}

pub(super) fn check_staged_position(client: &DevClientSession, funded: bool) -> TestResult {
    let expected = if funded { FULL_STAGE } else { CLIENT_STAGE };
    let actual = tile(client.world_spatial().actor_position)?;
    if actual != expected {
        return Err(format!("W12 expected placement {expected:?}, landed at {actual:?}").into());
    }
    Ok(())
}

pub(super) fn check_events(client: &mut DevClientSession) -> TestResult {
    drain_events(client, false, None)
}

fn drain_events(
    client: &mut DevClientSession,
    discovered: bool,
    root: Option<&Path>,
) -> TestResult {
    use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
    let mut notice = None;
    for event in client.take_events() {
        match event {
            SessionEvent::TutorialNotice(delta) if matches!(&delta.value, TutorialNotice::StatusText(text) if text == DISCOVERY_NOTICE) => {
                if !discovered || notice.replace(delta).is_some() {
                    return Err("W12 unexpected or duplicate discovery notice".into());
                }
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("W12 unexpected collateral frame: {event:?}").into());
            }
            _ => {}
        }
    }
    if discovered {
        let delta = notice.ok_or("W12 completion did not send its discovery notice")?;
        if let Some(root) = root {
            let TutorialNotice::StatusText(text) = delta.value else {
                return Err("W12 discovery notice was not status text".into());
            };
            let mut observed = delta.server_sequence.to_le_bytes().to_vec();
            observed.extend_from_slice(&delta.base_revision.to_le_bytes());
            observed.extend_from_slice(&delta.new_revision.to_le_bytes());
            observed.extend_from_slice(text.as_bytes());
            capture(root, "w12-notice.bin", &observed)?;
        }
    }
    Ok(())
}

pub(super) async fn logout_once(client: &mut DevClientSession) -> TestResult {
    let result = client.session_mut().logout().await?;
    if result.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("W12 first logout refused: {result:?}").into());
    }
    check_events(client)
}

type Reply = oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse;

fn capture_reply(root: &Path, file: &str, reply: &Reply) -> TestResult {
    let mut frame = reply.command_id.to_le_bytes().to_vec();
    frame.extend_from_slice(&reply.server_sequence.to_le_bytes());
    frame.extend_from_slice(&(reply.status as u32).to_le_bytes());
    frame.extend_from_slice(&reply.payload);
    capture(root, file, &frame)
}

async fn exchange(
    client: &mut DevClientSession,
    operation: u8,
) -> TestResult<(wire::MapResult, Reply)> {
    let (kind, payload) = wire::request(operation, 0).map_err(|_| "map request encoder")?;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("map operation {operation} status={:?}", reply.status).into());
    }
    let state = wire::decode_result(&reply.payload)
        .map_err(|_| format!("operation {operation} result malformed"))?;
    Ok((state, reply))
}

pub(super) fn exploration_tiles(
    world: &BundleWorld,
    origin: TilePos,
    subarea: u32,
) -> TestResult<BTreeSet<TilePos>> {
    use crate::domain::cyclopedia::{BasicArea, Point};
    let sampling = BasicArea::embedded().ok_or("W12 discovery sampling unavailable")?;
    let point = |at: TilePos| Point {
        x: at.x.into(),
        y: at.y.into(),
        floor: at.floor.into(),
    };
    // Cover the eligible terrain. The selected private points and their seed are
    // available only through the game; neither is read by qualification.
    let tiles = world
        .base()
        .subareas
        .runs
        .iter()
        .filter(|run| run.subarea == subarea)
        .flat_map(|run| {
            (run.begin..run.end).map(|x| TilePos {
                x,
                y: run.y,
                floor: run.floor,
            })
        })
        .filter(|at| {
            !point(*at).in_window(point(origin))
                && !world.facts().doors().at(*at)
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.walkable())
                && world.enterable(*at)
        })
        .take(sampling.pool_limit)
        .collect::<BTreeSet<_>>();
    if tiles.len() < sampling.generated_count {
        return Err(format!(
            "W12 exploration terrain has only {} eligible tiles",
            tiles.len()
        )
        .into());
    }
    if let Some(unreachable) = tiles.iter().find(|&&target| {
        route_avoiding(
            world,
            origin,
            |at| at == target,
            |at| {
                world
                    .base()
                    .subareas
                    .resolve(at.x, at.y, at.floor)
                    .is_some_and(|(_, id)| id == subarea)
            },
        )
        .is_none()
    }) {
        return Err(
            format!("W12 placement has an unreachable POI candidate: {unreachable:?}").into(),
        );
    }
    Ok(tiles)
}

fn occupant(
    client: &DevClientSession,
    at: TilePos,
) -> Option<oteryn_dev_client::WorldSpatialEntity> {
    use oteryn_dev_client::EntityKind;
    let entities = client.world_entities()?;
    entities
        .iter()
        .find(|entity| {
            &entity.entity.identity != entities.own_identity()
                && matches!(
                    entity.kind,
                    EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                )
                && tile(entity.position).ok() == Some(at)
        })
        .copied()
}

pub(super) async fn explore(
    client: &mut DevClientSession,
    world: &BundleWorld,
    subarea: u32,
    completion_percent: u8,
    mut pending: BTreeSet<TilePos>,
    mut observed: wire::MapResult,
    capture_root: Option<&Path>,
) -> TestResult<wire::MapResult> {
    use crate::domain::cyclopedia::Point;
    let point = |at: TilePos| Point {
        x: at.x.into(),
        y: at.y.into(),
        floor: at.floor.into(),
    };
    let mut known = BTreeSet::new();
    for _ in 0..512 {
        let from = tile(client.world_spatial().actor_position)?;
        for &(x, y, floor) in &observed.visible {
            let at = TilePos {
                x,
                y,
                floor: -floor,
            };
            if !pending.contains(&at) && !known.contains(&at) {
                return Err(
                    format!("W12 revealed a point outside its terrain coverage: {at:?}").into(),
                );
            }
            known.insert(at);
        }
        pending.retain(|at| !point(*at).in_window(point(from)));
        let path = route_avoiding(
            world,
            from,
            |at| {
                if known.is_empty() {
                    pending.iter().any(|candidate| point(*candidate).in_window(point(at)))
                } else {
                    known.contains(&at)
                }
            },
            |at| world.base().subareas.resolve(at.x, at.y, at.floor)
                .is_some_and(|(_, id)| id == subarea)
                && (known.contains(&at) || occupant(client, at).is_none()),
        ).ok_or_else(|| format!(
            "W12 has no route to a revealed point or uncovered viewport from {from:?}: known={known:?} uncovered={}",
            pending.len()
        ))?;
        let direction = *path
            .first()
            .ok_or("W12 exploration planned an empty step")?;
        let expected =
            destination(world, from, direction).ok_or("W12 planned landing disappeared")?;
        let stepped = client.session_mut().step(direction).await?;
        if stepped.disposition == StepDisposition::Blocked {
            let occupant = occupant(client, expected);
            let classification = if occupant.is_none() {
                "BLOCKER-SERVER"
            } else {
                "W12"
            };
            return Err(format!("{classification} movement blocked {from:?} -> {expected:?} occupant={occupant:?} frame={stepped:?}").into());
        }
        let landed = tile(client.world_spatial().actor_position)?;
        if stepped.disposition != StepDisposition::Moved
            || stepped.world_spatial_delta.is_none()
            || landed != expected
        {
            return Err(format!(
                "W12 movement {from:?} -> {expected:?} landed {landed:?}: {stepped:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("w12-exploration-step");
        let (next, reply) = exchange(client, 0).await?;
        // STEP and QUERY have applied these deltas to the session view. Consume the
        // event queue so a long survey cannot exhaust the session's envelope budget.
        let expected_found = observed.found + u8::from(known.remove(&landed));
        if next.code != 0
            || next.found != expected_found
            || (next.found > observed.found && next.revision <= observed.revision)
            || next.discovered != (next.found == 7)
        {
            return Err(format!(
                "W12 invalid movement discovery at {landed:?} expected_found={expected_found}: {observed:?} -> {next:?}"
            ).into());
        }
        drain_events(client, next.discovered, capture_root)?;
        if let Some(root) = capture_root
            && next.found == 6
            && observed.found == 5
        {
            capture_reply(root, "w12-progress.bin", &reply)?;
            capture(
                root,
                "w12-progress.txt",
                describe("progress", &next).as_bytes(),
            )?;
        }
        if next.discovered {
            if observed.found != 6
                || next.area_percent != completion_percent
                || !next.visible.is_empty()
            {
                return Err(format!(
                    "W12 incomplete completion evidence: {observed:?} -> {next:?}"
                )
                .into());
            }
            if let Some(root) = capture_root {
                capture_reply(root, "w12-complete.bin", &reply)?;
            }
            tokio::time::sleep(Duration::from_millis(stepped.step_wait_ms.into())).await;
            return Ok(next);
        }
        observed = next;
        tokio::time::sleep(Duration::from_millis(stepped.step_wait_ms.into())).await;
    }
    Err(format!("W12 exhausted its 512-step exploration budget: {observed:?}").into())
}

fn describe(prefix: &str, result: &wire::MapResult) -> String {
    format!(
        "{prefix}_code={}\n{prefix}_revision={}\n{prefix}_discovered={}\n{prefix}_found={}\n{prefix}_percent={}\n{prefix}_pool={}\n{prefix}_epoch={}\n{prefix}_improved={}\n{prefix}_visible={:?}\n",
        result.code,
        result.revision,
        result.discovered,
        result.found,
        result.area_percent,
        result.pool,
        result.epoch,
        result.improved,
        result.visible
    )
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing capture directory")?,
    )
    .join("w12");
    std::fs::create_dir(&root)?;
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let dedicated = staged_character(clients, world, false).await?;
    let clients = &dedicated.clients(clients);
    let mut client = connect_character(clients, 0xfc, 0).await?;
    check_staged_position(&client, false)?;
    let origin = tile(client.world_spatial().actor_position)?;
    let (region, subarea) = world
        .base()
        .subareas
        .resolve(origin.x, origin.y, origin.floor)
        .ok_or("W12 origin has no admitted subarea")?;
    let region_size = world
        .base()
        .subareas
        .areas
        .iter()
        .filter(|area| area.parent == Some(region))
        .count();
    let completion_percent = u8::try_from(
        100usize
            .checked_div(region_size)
            .ok_or("W12 empty region")?,
    )?;
    let terrain = exploration_tiles(world, origin, subarea)?;
    let (query, initial_reply) = exchange(&mut client, 0).await?;
    if query.code != 0 || query.found != 0 || query.discovered || query.area_percent != 0 {
        return Err(format!("W12 expected a new exploration: {query:?}").into());
    }
    capture_reply(&root, "w12-query.bin", &initial_reply)?;
    let complete = explore(
        &mut client,
        world,
        subarea,
        completion_percent,
        terrain,
        query.clone(),
        Some(&root),
    )
    .await?;
    let (find, find_reply) = exchange(&mut client, 3).await?;
    if find != complete {
        return Err(format!(
            "stationary FIND changed completed exploration: {complete:?} -> {find:?}"
        )
        .into());
    }
    capture_reply(&root, "w12-find.bin", &find_reply)?;
    let (start, start_reply) = exchange(&mut client, 1).await?;
    let mut expected_refusal = complete.clone();
    expected_refusal.code = 3;
    if start != expected_refusal {
        return Err(format!("legacy START did not refuse a completed area: {start:?}").into());
    }
    capture_reply(&root, "w12-start.bin", &start_reply)?;
    let refused = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            &[1, 2, 0, 0, 0, 0, 0, 0, 0],
        )
        .await?;
    if refused.status != CommandStatus::Rejected || !refused.payload.is_empty() {
        return Err(format!("malformed intent was not refused: {refused:?}").into());
    }
    capture_reply(&root, "w12-refused.bin", &refused)?;
    let (retained, _) = exchange(&mut client, 0).await?;
    if retained != complete {
        return Err(format!("W12 refusal changed discovery: {complete:?} -> {retained:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    let saved_position = tile(client.world_spatial().actor_position)?;
    logout_once(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xfd, 0).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    let landed = tile(fresh.world_spatial().actor_position)?;
    if fresh_session == session
        || landed != saved_position
        || world
            .base()
            .subareas
            .resolve(landed.x, landed.y, landed.floor)
            .is_none_or(|(_, id)| id != subarea)
    {
        return Err(
            format!("W12 re-admission did not restore the test subarea: {landed:?}").into(),
        );
    }
    let (after, after_reply) = exchange(&mut fresh, 0).await?;
    let mut expected_after = complete.clone();
    expected_after.revision = after.revision;
    if after != expected_after || after.revision < complete.revision {
        return Err(
            format!("W12 discovery changed across relog: {complete:?} -> {after:?}").into(),
        );
    }
    capture_reply(&root, "w12-relog.bin", &after_reply)?;
    logout_once(&mut fresh).await?;
    let binding = format!(
        "session={session:?} sequence={} relog_session={fresh_session:?} relog_sequence={}",
        refused.server_sequence, after_reply.server_sequence
    );
    let expected = format!(
        "binding={binding}\n{}{}{}{}{}{}",
        describe("query", &query),
        std::fs::read_to_string(root.join("w12-progress.txt"))?,
        describe("complete", &complete),
        describe("find", &find),
        describe("start", &start),
        describe("relog", &after),
    );
    capture(&root, "w12-expected.txt", expected.as_bytes())?;
    Ok(binding)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(360), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W12.client status=CAPTURED {observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W12.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W12.client status=FAIL evidence=timeout"),
    }
}
