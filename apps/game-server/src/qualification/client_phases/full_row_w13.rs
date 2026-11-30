//! W13 player scenario, derived from the matrix/re-audit and the daily-boost,
//! kill-reward, spawn-realization, and world-respawn owners:
//! 1. Admit the provisioned character and send DAILY_BOOST_QUERY; expect an
//!    accepted view naming the day's creature, boss, and reset epoch.
//! 2. Send the query again; expect the identical selection (the stable-day path).
//! 3. Send a malformed DAILY_BOOST_QUERY payload; expect a rejected reply and no view.
//! 4. Bind the authored spawn point to its live creature, attack it until death, open
//!    its corpse and move real loot; expect combat/entity/container/inventory deltas.
//! 5. Observe the selected creature respawn, kill and loot it again; the owner must
//!    apply boosted creature XP and extra loot rolls without a player shortcut.
//! 6. Walk to the selected boss, fight and loot it; expect boss bonus loot while
//!    its unique drop is not duplicated, followed by its owner-driven respawn clock.
//! 7. Log out, obtain a fresh admission, query again, and expect the same durable
//!    reset epoch and creature/boss selection.
//!
//! A runtime failure records the first uncompleted step and the actual reply or
//! missing delta. The journey never substitutes a source-only verdict for an attempt.
use super::*;
use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_dev_client::client_ui::daily_boost::{self, DailyBoostPanel, Intent};
use oteryn_dev_client::{DevClientSession, EntityKind};
use oteryn_protocol_oteryn::{boss_encounter as boss, daily_boost as wire};

const BAELOC: &str = "oteryn:creature.sir_baeloc";
const NICTROS: &str = "oteryn:creature.sir_nictros";
const GRAVE_LEVER: &str = "oteryn:boss.sir_nictros";

// Crystal actions_sir_baeloc_sir_nictros_lever.lua. The authored entry
// selects the two-actor encounter through the Sir Nictros lever key.
fn grave_slot(at: TilePos) -> bool {
    at.floor == -13 && at.y == 31_413 && (33_424..=33_428).contains(&at.x)
}

fn served_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<Vec<StepDirection>> {
    find_route(from, goal, |at, direction| {
        let next = destination(world, at, direction)?;
        // W13 searches only connected, served cells, with a row-local envelope
        // that includes the Grave Danger room and the served Braindeath spawns.
        (next.x.abs_diff(from.x) <= 1_200
            && next.y.abs_diff(from.y) <= 1_200
            && next.floor.abs_diff(from.floor) <= 8)
            .then_some(next)
    })
    .ok()
}

async fn enter_grave(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = served_route(world, from, grave_slot).ok_or_else(|| {
        format!("step-6: no connected served route from {from:?} to the Grave Danger lever slots")
    })?;
    walk(client, world, &path).await?;
    verdict::Harness::global().progress("grave-lever");
    let origin = client.join_snapshot().game_session_id;
    let payload = boss::encode_boss_key(GRAVE_LEVER).map_err(|error| format!("{error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            boss::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss::COMMAND_TYPE_BOSS_LEVER,
            &payload,
        )
        .await?;
    let decoded = boss::decode_boss_activity_reply(&reply.payload);
    let Ok(boss::BossActivityReply::Accepted { handoff, .. }) = decoded else {
        return Err(format!(
            "step-6: Grave Danger lever returned {:?}: {decoded:?}",
            reply.status
        )
        .into());
    };
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step-6: Grave Danger handoff status {:?}", reply.status).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let current = client.join_snapshot().game_session_id;
        if current != origin {
            let scope = client
                .session_mut()
                .activity_scope()
                .ok_or("step-6: missing Grave Danger scope")?;
            if scope.handoff != handoff
                || scope.source_session != *origin.as_bytes()
                || scope.session != *current.as_bytes()
                || !matches!(
                    scope.scope,
                    oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
                )
            {
                return Err(format!("step-6: wrong Grave Danger handoff {scope:?}").into());
            }
            if client.world_entities().is_some_and(|view| {
                ["Sir Baeloc", "Sir Nictros"].iter().all(|name| {
                    view.iter().any(|actor| {
                        actor.kind == EntityKind::Creature
                            && actor
                                .display_name
                                .is_some_and(|display| display.as_str() == Ok(*name))
                    })
                })
            }) {
                evidence("W13_CHECK step=6 native-Grave-Danger-handoff-and-boss-pair");
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step-6: Grave Danger handoff did not expose both authored bosses".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

const BRAINDEATH: &str = "oteryn:creature.braindeath";
const BRAINDEATH_SOURCE: &str = "oteryn:spawn.x32077_y31832_z9";
const BRAINDEATH_HOME: TilePos = TilePos {
    x: 32075,
    y: 31829,
    floor: -9,
};

// Global's Braindeath article describes a regular spawn but gives no point interval.
// Crystal 201189f8 world-monster.xml:89914-89915, offsets (-2,-3) from (32077,31832,9):
// https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L89914-L89915
const BRAINDEATH_INTERVAL_US: u64 = 90_000_000;
// https://tibia.fandom.com/wiki/Boosted_Creature
const BOOSTED_BRAINDEATH_INTERVAL_US: u64 = BRAINDEATH_INTERVAL_US / 2;
const W13_SPAWN_TICK_US: u64 = 50_000;
const BRAINDEATH_APPROACH: TilePos = TilePos {
    x: 32075,
    y: 31830,
    floor: -9,
};

fn fixture_approach(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<TilePos> {
    let source = spawns
        .sources
        .iter()
        .find(|source| source.key == BRAINDEATH_SOURCE)
        .ok_or("W13 authored spawn source absent from served bundle")?;
    let point = source
        .points
        .iter()
        .find(|point| {
            (point.x, point.y, source.floor)
                == (BRAINDEATH_HOME.x, BRAINDEATH_HOME.y, BRAINDEATH_HOME.floor)
                && spawns
                    .creatures
                    .get(point.creature as usize)
                    .is_some_and(|row| row.key == BRAINDEATH)
        })
        .ok_or("W13 authored Braindeath spawn point absent from served bundle")?;
    if u64::from(point.respawn_ms) * 1_000 != BRAINDEATH_INTERVAL_US {
        return Err(format!("W13 {BRAINDEATH_SOURCE} authored interval {} ms differs from Crystal 201189f8 (90000 ms)", point.respawn_ms).into());
    }
    let at = BRAINDEATH_APPROACH;
    if !world.enterable(at) {
        return Err(format!("W13 authored spawn approach is blocked: {at:?}").into());
    }
    Ok(at)
}

struct SpawnObservation {
    source: u16,
    point: u8,
    window: u64,
    live: Option<oteryn_dev_client::EntityRef>,
    step: String,
    due: u64,
    attempt: u8,
    successor: u32,
    scheduled: Option<u64>,
    fired: Option<u64>,
    admitted: Option<u64>,
    trace: String,
}

impl SpawnObservation {
    fn blocked(&self, reason: &str) -> Box<dyn std::error::Error> {
        format!("BLOCKER-SERVER spawn={BRAINDEATH_SOURCE} source={} point={} trace={} window_us={} step={} due_us={} attempt={} successor={} reason={reason}",
            self.source, self.point, self.trace, self.window, self.step, self.due, self.attempt, self.successor).into()
    }
}

async fn observe_spawn(client: &DevClientSession) -> TestResult<SpawnObservation> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let mut stream = tokio::net::UnixStream::connect(required("NODE_BOOT_CONTROL_SOCKET")?).await?;
    stream
        .write_all(format!("inspect-w13-spawn {session}\n").as_bytes())
        .await?;
    stream.shutdown().await?;
    let mut answer = String::new();
    stream.take(512).read_to_string(&mut answer).await?;
    let fields: Vec<_> = answer.split_ascii_whitespace().collect();
    let [
        "w13-spawn",
        source,
        point,
        interval,
        effective,
        window,
        identity,
        generation,
        step,
        due,
        attempt,
        successor,
        scheduled,
        fired,
        admitted,
        trace,
    ] = fields.as_slice()
    else {
        return Err(
            format!("BLOCKER-SERVER spawn={BRAINDEATH_SOURCE} observation={answer:?}").into(),
        );
    };
    if interval.parse::<u64>()? != BRAINDEATH_INTERVAL_US
        || effective.parse::<u64>()? != BOOSTED_BRAINDEATH_INTERVAL_US
    {
        return Err(
            format!("W13 server interval differs from Crystal 201189f8: {answer:?}").into(),
        );
    }
    let live = if *identity == "-" && *generation == "0" {
        None
    } else {
        Some(parse_spawned_entity(&format!(
            "spawned {identity} {generation}"
        ))?)
    };
    let time = |value: &str| (value != "-").then(|| value.parse()).transpose();
    Ok(SpawnObservation {
        source: source.parse()?,
        point: point.parse()?,
        window: window.parse()?,
        live,
        step: (*step).into(),
        due: due.parse()?,
        attempt: attempt.parse()?,
        successor: successor.parse()?,
        scheduled: time(scheduled)?,
        fired: time(fired)?,
        admitted: time(admitted)?,
        trace: (*trace).into(),
    })
}

async fn wait_for_respawn(
    client: &mut DevClientSession,
    first: &SpawnObservation,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let mut reported_due = None;
    let mut read_window = Duration::from_millis(20);
    let mut enters = Vec::new();
    let first_after_hunt = observe_spawn(client).await?.window;
    loop {
        client.service_liveness(read_window).await?;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::WorldSpatialEntities(delta) = event {
                enters.extend(
                    delta
                        .value
                        .enter
                        .into_iter()
                        .filter(|entry| tile(entry.position).ok() == Some(BRAINDEATH_HOME)),
                );
            }
        }
        let current = observe_spawn(client).await?;
        if (current.source, current.point) != (first.source, first.point) {
            return Err(current.blocked("spawn point identity changed"));
        }
        if current.successor != 0 || current.attempt != 0 {
            return Err(current.blocked("first respawn occurrence was blocked, skipped or retried"));
        }
        let Some(scheduled) = current.scheduled else {
            if current.window
                > first_after_hunt + BOOSTED_BRAINDEATH_INTERVAL_US + W13_SPAWN_TICK_US
            {
                return Err(
                    current.blocked("spawn owner did not report a first respawn occurrence")
                );
            }
            continue;
        };
        let due = scheduled + BOOSTED_BRAINDEATH_INTERVAL_US;
        if reported_due.replace(due).is_none() {
            evidence(&format!(
                "W13_RESPAWN_SCHEDULE spawn={BRAINDEATH_SOURCE} source={} point={} trace={} scheduled_us={scheduled} due_us={due}",
                current.source, current.point, current.trace
            ));
        }
        let until_due = current.due.saturating_sub(current.window);
        read_window = Duration::from_micros(
            until_due
                .saturating_sub(W13_SPAWN_TICK_US)
                .clamp(20_000, 500_000),
        );
        if current.step == "Due" && current.due != due {
            return Err(current.blocked("server scheduled a different interval"));
        }
        let Some(fired) = current.fired else {
            if current.window >= due + W13_SPAWN_TICK_US {
                return Err(current.blocked("spawn owner passed the first due tick without firing"));
            }
            continue;
        };
        if !(due..=due + W13_SPAWN_TICK_US).contains(&fired) {
            return Err(current.blocked("respawn fired outside the boosted interval plus one tick"));
        }
        // A non-blockable point fires the spawn warning first, followed by admission.
        let admission_due = fired + 4_200_000;
        if current.step == "Admit" && current.due != admission_due {
            return Err(current.blocked("server scheduled a different warning interval"));
        }
        if let (Some(admitted), Some(live)) = (
            current.admitted,
            current.live.filter(|live| Some(*live) != first.live),
        ) {
            if !(admission_due..=admission_due + W13_SPAWN_TICK_US).contains(&admitted) {
                return Err(
                    current.blocked("replacement was admitted outside the first admission tick")
                );
            }
            if let Some(actor) = enters.iter().find(|entry| entry.entity == live) {
                confirm_braindeath(actor, live, BRAINDEATH_HOME)?;
                evidence(&format!(
                    "W13_RESPAWN_ADMITTED spawn={BRAINDEATH_SOURCE} source={} point={} trace={} fired_us={fired} admitted_us={admitted} identity={live:?}",
                    current.source, current.point, current.trace
                ));
                return Ok(*actor);
            }
            if current.window > admission_due + 2 * W13_SPAWN_TICK_US {
                return Err(current.blocked(
                    "server admitted the replacement without publishing its enter frame",
                ));
            }
        } else if current.window >= admission_due + W13_SPAWN_TICK_US {
            return Err(
                current.blocked("spawn owner passed the admission tick without a replacement")
            );
        }
    }
}

// Global Relic Sword, one-handed, level 50, attack 42.
const HUNTER_SWORD_ID: u32 = 7383;

async fn stage_hunter(clients: &SeamClients<'_>, approach: TilePos) -> TestResult {
    wait_character_released(clients, 0).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let changed = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND (p.tile_x,p.tile_y,p.tile_floor) IS DISTINCT FROM ($3,$4,$5)
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(approach.x))
    .bind(i32::from(approach.y))
    .bind(i32::from(-approach.floor))
    .execute(&mut db)
    .await?;
    db.close().await?;
    if changed.rows_affected() != 1 {
        return Err("W13 fixture requires one different saved offline world position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W13.full character={} tile={approach:?}",
        uuid_text(&clients.characters[0])
    ));
    Ok(())
}

pub(super) async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
    step: u8,
) -> TestResult<wire::DailyBoostView> {
    let mut panel = DailyBoostPanel {
        selected: true,
        ..Default::default()
    };
    let command = daily_boost::request(
        &mut panel,
        Intent {
            command: wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            payload: Vec::new(),
        },
    )
    .ok_or_else(|| format!("step-{step}: client did not encode DAILY_BOOST_QUERY"))?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step-{step}: DAILY_BOOST_QUERY observed reply {reply:?}, refusal={:?}",
            wire::DailyBoostRefusal::decode(&reply.payload)
        )
        .into());
    }
    daily_boost::apply_result(&mut panel, &reply);
    panel
        .boost
        .ok_or_else(|| format!("step-{step}: accepted query had no decoded view delta").into())
}

async fn required_hunt(
    client: &mut oteryn_dev_client::DevClientSession,
    step: u8,
    target: &str,
    exact: Option<oteryn_dev_client::WorldSpatialEntity>,
) -> TestResult<String> {
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1)
    {
        return Err(format!(
            "step-{step}: {target} hunt cannot run; admission omitted world-map capability"
        )
        .into());
    }
    let before = client
        .inventory()
        .cloned()
        .ok_or_else(|| format!("step-{step}: {target} hunt had no inventory before combat"))?;
    let result = match exact {
        Some(entity) => {
            let position = tile(entity.position)?;
            let active = client.world_entities()
                .and_then(|view| view.get(&entity.entity))
                .copied()
                .ok_or_else(|| format!("W13 hunt expected visible identity={:?} position={position:?} health=100%; observed absent", entity.entity))?;
            confirm_braindeath(&active, entity.entity, position)?;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(85);
            match tokio::time::timeout_at(
                deadline,
                client_hunt::hunt_target(client, entity, Some(Duration::from_secs(75))),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => {
                    let observed = client
                        .world_entities()
                        .and_then(|view| view.get(&entity.entity));
                    Err(format!("hunt deadline waiting for damage, death and loot: target={:?} observed={observed:?} player={:?} open_container={:?}",
                        entity.entity, client.world_spatial().actor_position, client.open_container()).into())
                }
            }
        }
        None => client_hunt::hunt(client).await,
    };
    result.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        verdict::context(
            format!("step-{step}: {target} combat/loot observed {error}"),
            error,
        )
    })?;
    let after = client
        .inventory()
        .cloned()
        .ok_or_else(|| format!("step-{step}: {target} hunt had no inventory after looting"))?;
    if after == before {
        return Err(format!(
            "step-{step}: {target} hunt returned Ok but observed no inventory delta; inventory={after:?}"
        )
        .into());
    }
    Ok(format!(
        "hunt=Ok inventory-before={before:?} inventory-after={after:?}"
    ))
}

fn confirm_braindeath(
    actor: &oteryn_dev_client::WorldSpatialEntity,
    identity: oteryn_dev_client::EntityRef,
    expected: TilePos,
) -> TestResult {
    let observed = tile(actor.position)?;
    let name = actor
        .display_name
        .as_ref()
        .and_then(|name| name.as_str().ok());
    let health = match actor.detail {
        oteryn_dev_client::EntityDetail::Actor { health_percent, .. } => Some(health_percent),
        _ => None,
    };
    if actor.entity != identity
        || actor.kind != EntityKind::Creature
        || name != Some("Braindeath")
        || observed != expected
        || health != Some(100)
    {
        return Err(format!(
            "W13 Braindeath target expected identity={identity:?} kind=Creature name=Braindeath position={expected:?} health=100%; observed identity={:?} kind={:?} name={name:?} position={observed:?} health={health:?}",
            actor.entity, actor.kind
        ).into());
    }
    Ok(())
}

async fn enable_chase(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode};

    let before = client
        .session_mut()
        .combat_state()
        .ok_or("W13 chase setup missing the combat state snapshot")?
        .modes;
    if before.chase != ChaseMode::Stand {
        return Err(format!("W13 chase expected Stand before command; observed {before:?}").into());
    }
    let expected = oteryn_protocol_oteryn::attack::FightModes {
        chase: ChaseMode::Chase,
        ..before
    };
    let reply = client.session_mut().set_fight_modes(&expected).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W13 chase expected accepted fight mode; observed {reply:?}").into());
    }
    // The command result precedes the combat state delta on the wire.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    tokio::time::timeout_at(deadline, async {
        while client.session_mut().combat_state().map(|state| state.modes) != Some(expected) {
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        TestResult::Ok(())
    })
    .await
    .map_err(|_| {
        let observed = client.session_mut().combat_state().map(|state| state.modes);
        format!("W13 chase state deadline: expected {expected:?}; observed {observed:?}, reply={reply:?}")
    })??;
    evidence("W13_CHECK chase changed from Stand to Chase");
    Ok(())
}

async fn prepare_hunter(
    clients: &SeamClients<'_>,
    approach: TilePos,
) -> TestResult<DevClientSession> {
    use crate::qualification_spell_character::W13_SWORD_SKILL;
    use oteryn_protocol_oteryn::cyclopedia_character as stats;

    character_prep::declare_seeded("W13.full", "knight-level-200", "daily boost combat");
    let mut initial = connect_character(clients, 0xd3, 0).await?;
    let session = initial.join_snapshot().game_session_id;
    request_fixture_control(uuid_text(session.as_bytes()), "--profile", Some("q_w13".to_owned())).await?;
    character_prep::grant_item(&initial, HUNTER_SWORD_ID, 1).await?;
    harness_support::asserted_logout(&mut initial, clients.url).await?;
    drop(initial);
    let mut equipped = connect_character(clients, 0xd3, 0).await?;
    equip_hunter_sword(&mut equipped).await?;
    harness_support::asserted_logout(&mut equipped, clients.url).await?;
    drop(equipped);
    stage_hunter(clients, approach).await?;

    let mut client = connect_character(clients, 0xd3, 0).await?;
    if !hunter_sword_equipped(&client, hunter_sword_definition()?) {
        return Err("W13 persisted sword is missing from the hunter's right hand".into());
    }
    let admitted = tile(client.world_spatial().actor_position)?;
    if admitted != approach {
        return Err(format!("W13 fixture position {admitted:?}, expected {approach:?}").into());
    }
    evidence(&format!(
        "W13_CHECK fixture source={BRAINDEATH_SOURCE} home={BRAINDEATH_HOME:?} approach={approach:?}"
    ));
    if client.join_snapshot().game_session_id == session {
        return Err("W13 preparation reused its original session".into());
    }
    let reply = client
        .session_mut()
        .gated_command(
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[stats::CharacterTab::GeneralStats as u8, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("W13 seeded GeneralStats refused: {:?}", reply.status).into());
    }
    let data = &reply.payload;
    let vocation = general_stats::validate(data, general_stats::selected(&client))?;
    let level = u32::from_le_bytes(data[9..13].try_into()?);
    let xp = u64::from_le_bytes(data[1..9].try_into()?);
    if vocation != stats::vocation_id("knight") || level != 200 || xp != 129_389_800 {
        return Err(format!(
            "W13 seeded stats mismatch: vocation={vocation:?} level={level} xp={xp}"
        )
        .into());
    }
    // The GeneralStats wire layout lists Fist, Club, then Sword after Magic Level.
    let sword_skill = u16::from_le_bytes(data[19..21].try_into()?);
    if sword_skill != W13_SWORD_SKILL {
        return Err(format!(
            "W13 fixture sword skill was {sword_skill}, expected {W13_SWORD_SKILL}"
        )
        .into());
    }
    evidence(&format!(
        "FIXTURE row=W13.full level={level} sword_skill={sword_skill} weapon={HUNTER_SWORD_ID}"
    ));
    verdict::Harness::global().progress("seeded-hunter");
    evidence(&format!("W13_CHECK seeded-knight level={level} xp={xp}"));
    Ok(client)
}

fn hunter_sword_definition() -> TestResult<std::num::NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, HUNTER_SWORD_ID)
}

fn hunter_sword_equipped(client: &DevClientSession, definition: std::num::NonZeroU32) -> bool {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    client.inventory().is_some_and(|inventory| {
        inventory.equipment.iter().any(|entry| {
            entry.slot == EquipmentSlot::RightHand && entry.item.item_definition_ref == definition
        })
    })
}

async fn equip_hunter_sword(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::ItemMoveDestination;
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

    let definition = hunter_sword_definition()?;
    let equipped = |client: &DevClientSession| hunter_sword_equipped(client, definition);
    if equipped(client) {
        return Err("W13 fixture sword was already equipped before the equip command".into());
    }
    let source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
        })
        .ok_or("W13 fixture sword missing from backpack after readmission")?
        .handle;
    let moved = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source,
            destination: ItemMoveDestination::Equipment(EquipmentSlot::RightHand),
            count: None,
        })
        .await
        .map_err(|error| format!("W13 fixture sword equip command: {error}"))?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("W13 fixture sword equip observed {moved:?}").into());
    }
    full_row_p05::wait_for_inventory(client, "w13-fixture-sword-equip", equipped).await
}

// Item handles belong to one session. Preserve every visible field and slot across relog.
fn inventory_contents(
    view: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> impl PartialEq + use<> {
    fn item(entry: oteryn_protocol_oteryn::item_view::ItemEntry) -> (u16, u32, u32, u32) {
        (
            entry.appearance_id,
            entry.item_definition_ref.get(),
            entry.count.get(),
            entry.sub_type,
        )
    }
    (
        view.main_backpack.map(item),
        view.entries.iter().copied().map(item).collect::<Vec<_>>(),
        view.equipment
            .iter()
            .map(|entry| (entry.slot, item(entry.item)))
            .collect::<Vec<_>>(),
    )
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_Q_W13_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let approach = fixture_approach(world, &metadata.spawns)?;
    let mut client = prepare_hunter(clients, approach).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_DAILY_BOOST_V1)
    {
        return Err("step-1: admission did not offer daily-boost capability 151".into());
    }
    let committed = client_row_w13::persisted(clients).await?;
    client_row_w13::require_global_boss(&committed.2)?;
    let selected = query(&mut client, 1).await?;
    if (
        selected.reset_epoch.to_string(),
        selected.creature_key.clone(),
        selected.boss_key.clone(),
    ) != committed
    {
        return Err("step-1: daily boost query differs from the committed World selection".into());
    }
    evidence(&format!(
        "W13_CHECK step=1 accepted epoch={} creature={} boss={}",
        selected.reset_epoch, selected.creature_key, selected.boss_key
    ));
    let repeated = query(&mut client, 2).await?;
    if repeated != selected {
        return Err(format!(
            "step-2: repeated query changed view from {selected:?} to {repeated:?}"
        )
        .into());
    }
    let refused = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_DAILY_BOOST_V1,
            wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
            &[0],
        )
        .await?;
    if refused.status != CommandStatus::Rejected
        || wire::DailyBoostRefusal::decode(&refused.payload)
            != Ok(wire::DailyBoostRefusal::MalformedQuery)
    {
        return Err(format!("step-3: malformed query observed reply {refused:?}").into());
    }
    evidence(&format!(
        "W13_REFUSAL command_id={} server_sequence={} code=MalformedQuery",
        refused.command_id, refused.server_sequence
    ));

    if selected.creature_key != BRAINDEATH {
        return Err(format!(
            "W13 fixture targets Braindeath, selected {}",
            selected.creature_key
        )
        .into());
    }
    verdict::Harness::global().progress("daily-boost-verified");
    enable_chase(&mut client).await?;
    let spawn = observe_spawn(&client).await?;
    let identity = spawn
        .live
        .ok_or_else(|| spawn.blocked("authored point has no initial live actor"))?;
    let first = client
        .world_entities()
        .and_then(|view| view.get(&identity))
        .copied()
        .ok_or_else(|| spawn.blocked("authored actor is absent from the approach view"))?;
    confirm_braindeath(&first, identity, BRAINDEATH_HOME)?;
    evidence(&format!(
        "W13_SPAWN source={BRAINDEATH_SOURCE} runtime_source={} point={} interval_us={BRAINDEATH_INTERVAL_US} boosted_interval_us={BOOSTED_BRAINDEATH_INTERVAL_US} identity={identity:?} trace={}",
        spawn.source, spawn.point, spawn.trace
    ));
    verdict::Harness::global().progress("dedicated-braindeath-visible");
    required_hunt(&mut client, 4, "selected creature", Some(first)).await?;
    verdict::Harness::global().progress("braindeath-killed-and-looted");
    evidence("W13_CHECK step=4 selected-creature-killed-and-looted");
    let respawned = wait_for_respawn(&mut client, &spawn).await?;
    verdict::Harness::global().progress("braindeath-respawned");
    let step_5_observed = required_hunt(
        &mut client,
        5,
        "respawned selected creature",
        Some(respawned),
    )
    .await?;
    verdict::Harness::global().progress("respawned-braindeath-killed-and-looted");

    if matches!(selected.boss_key.as_str(), BAELOC | NICTROS) {
        enter_grave(&mut client, world).await?;
        return Err("step-6: native Grave Danger entry verified, selected boss loot and respawn evidence still required".into());
    }
    let [_, boss_name] = client_row_w13::expected_names(&committed)?;
    travel_to_spawn(&mut client, world, &metadata.spawns, &selected.boss_key)
        .await
        .map_err(|error| {
            verdict::context(
                format!("step-6: selected boss route/spawn observed {error}"),
                error,
            )
        })?;
    let mut targets = client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.iter())
        .filter(|actor| {
            actor.kind == EntityKind::Creature
                && actor
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    == Some(boss_name.as_str())
        });
    let target = *targets.next().ok_or("selected boss is not visible")?;
    if targets.next().is_some() {
        return Err("selected boss identity is ambiguous".into());
    }
    drop(targets);
    // Use the exact server-issued actor reference, never an adjacent substitute.
    client_hunt::hunt_target(&mut client, target, Some(Duration::from_secs(75))).await?;
    let step_6_observed = format!("selected boss actor {:?} killed", target.entity);

    // The player protocol currently exposes neither the XP award nor which
    // loot rolls were bonus/unique, and it publishes no boss-respawn clock.
    // A successful generic hunt therefore cannot prove either numbered step.
    let unobservable_combat_deltas = format!(
        "step-5: boosted XP and extra-loot deltas are not observable; observed {step_5_observed}; \
         step-6: boss bonus/unique-loot and respawn-clock deltas are not observable; observed {step_6_observed}"
    );

    let lock_deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    while !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        if tokio::time::Instant::now() >= lock_deadline {
            return Err("W13 combat lock did not publish expiry before logout".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    let character = &clients.characters[0];
    let custody = client_row_w13::committed_inventory(clients.url, character).await?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("W13 hunter inventory absent")?;
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let mut fresh = connect_character(clients, 0xd4, 0).await?;
    let fresh_inventory = fresh.inventory().ok_or("W13 relog inventory absent")?;
    if fresh.join_snapshot().game_session_id == session
        || client_row_w13::committed_inventory(clients.url, character).await? != custody
        || inventory_contents(fresh_inventory) != inventory_contents(&inventory)
    {
        return Err("step-7: fresh admission changed W13 item custody or inventory".into());
    }
    let durable = query(&mut fresh, 7).await?;
    if durable != selected || client_row_w13::persisted(clients).await? != committed {
        return Err(format!(
            "step-7: fresh admission changed durable view from {selected:?} to {durable:?}"
        )
        .into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    evidence("W13_CHECK step=7 durable-selection-rechecked");
    Err(unobservable_combat_deltas.into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
            .await;
    let (status, gap) = match result {
        Ok(Ok(())) => ("PASS", None),
        Ok(Err(error)) => ("FAIL", Some(error.to_string())),
        Err(_) => (
            "FAIL",
            Some("step-timeout: no required reply/delta within 420s".into()),
        ),
    };
    if let Some(gap) = gap {
        evidence(&format!("W13_GAP {gap}"));
    }
    evidence(&format!(
        "e2e_all scenario=W13.full status={status} seconds={:.3}",
        started.elapsed().as_secs_f64()
    ));
}
