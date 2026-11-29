//! C20a client replay capture: query GeneralStats before and after a real lethal PvE encounter.

use super::*;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_ui::cyclopedia_character::{
    self as panel, CyclopediaCharacterPanel, Intent, TabExtensions,
};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use sha2::{Digest, Sha256};
use sqlx::Connection;

const CREATURE: &str = "oteryn:creature.dragon";
const BEFORE: (u64, u32) = (9300, 10);
// Global: https://tibia.fandom.com/wiki/Death and https://tibia.fandom.com/wiki/Experience_Table
const AFTER: (u64, u32) = (8370, 9);
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia_character as wire};

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(240),
        capture_journey(clients, world, spawns),
    )
    .await
    .map_err(|_| "C20a client capture timed out".into())
    .and_then(|result| result);
    match result {
        Ok(()) => evidence(
            "SEAM_EVIDENCE e2e_all scenario=C20a.client status=CAPTURED evidence=exact-death-loss-and-relog",
        ),
        Err(error) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C20a.client status=FAIL evidence={error}"
        )),
    }
}

type StatsCapture = (bool, (u32, u32, Vec<u8>), Vec<u8>);

async fn stats(
    client: &mut DevClientSession,
    expected: (u64, u32),
) -> TestResult<(GatedCommandResult, StatsCapture)> {
    let vocation = general_stats::selected(client);
    let mut view = CyclopediaCharacterPanel {
        selected: true,
        limit: 1,
        extensions: TabExtensions {
            vocation,
            death_details: false,
        },
        ..Default::default()
    };
    let request = panel::request(
        &mut view,
        Intent::SelectTab(wire::CharacterTab::GeneralStats),
    )
    .ok_or("C20a stats request unavailable")?;
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(request.capability, request.kind, &request.payload)
        .await?;
    if reply.status != CommandStatus::Accepted || !panel::apply_result(&mut view, &reply) {
        return Err(format!("C20a invalid GeneralStats reply: {reply:?}").into());
    }
    let observed = view.general.ok_or("C20a GeneralStats payload missing")?;
    if (observed.experience, observed.level) != expected {
        return Err(format!("C20a expected {expected:?}, GeneralStats reply={reply:?}").into());
    }
    let command = (request.capability, request.kind, request.payload);
    Ok((reply, (vocation, command, frame)))
}

async fn capture_journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20a capture directory missing")?;
    let directory = Path::new(&directory);
    character_prep::declare_seeded(
        "C20a.client",
        "sorcerer-level-10",
        "earnable XP exceeds the row budget",
    );
    let mut client = connect_world(clients, 0xca).await?;
    let setup_session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=C20a.client session={setup_session:?} profile=c20a level=10 xp=9300 vocation=sorcerer"
    ));
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(setup_session.as_bytes()),
        "--profile",
        "c20a".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_world(clients, 0xcb).await?;
    let session = client.join_snapshot().game_session_id;
    if setup_session == session {
        return Err("C20a preparation reused the original session".into());
    }
    let character = clients.characters[1];
    let before = stats(&mut client, BEFORE).await?;
    let home = world
        .base()
        .subareas
        .default_town
        .and_then(|id| world.base().subareas.town(id))
        .and_then(|town| town.temple)
        .ok_or("C20a compiled temple missing")?;
    let basis = spatial_basis::current(&mut client)?;
    let temple = ActorPosition {
        x: i32::from(home.x),
        y: i32::from(home.y),
        floor: basis.floor(home.floor),
    };
    let baseline = *client
        .actor_vitals()
        .ok_or("C20a pre-encounter vitals missing")?;
    if baseline.health == 0 || baseline.health != baseline.max_health {
        return Err(format!("C20a fixture did not enter at full health: {baseline:?}").into());
    }
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("C20a admission inventory missing")?;
    audit_events(client.take_events(), &inventory)?;
    let session_label = uuid_text(session.as_bytes());
    if !spawns.creatures.iter().any(|entry| entry.key == CREATURE) {
        return Err("C20a native Dragon definition missing from the world bundle".into());
    }
    let open = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    };
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| {
        at.floor == from.floor
            && open(at)
            && destination(world, at, StepDirection::North).is_some_and(open)
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .filter(|direction| destination(world, at, *direction).is_some_and(open))
            .count()
                >= 3
    })
    .ok_or("C20a no reachable open encounter staging ground")?;
    let expected = path
        .iter()
        .try_fold(from, |at, direction| destination(world, at, *direction))
        .ok_or("C20a route does not reach its encounter site")?;
    let mut at = from;
    for direction in path {
        let landing = destination(world, at, direction).ok_or("C20a route step has no landing")?;
        harness_support::route_step(&mut client, direction, landing).await?;
        at = landing;
    }
    let encounter = client.world_spatial().actor_position;
    if tile(encounter)? != expected || encounter == temple {
        return Err(format!(
            "C20a wrong encounter position: {encounter:?}, expected={expected:?}, temple={temple:?}"
        )
        .into());
    }
    if !client
        .actor_vitals()
        .is_some_and(|vitals| vitals.health == baseline.health)
    {
        return Err("C20a incoming damage before the controlled encounter".into());
    }
    audit_events(client.take_events(), &inventory)?;
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("C20a live attacker attribution capability missing".into());
    }
    let placement = ActorPosition {
        y: encounter
            .y
            .checked_sub(1)
            .ok_or("C20a north placement overflow")?,
        ..encounter
    };
    if client
        .world_entities()
        .is_some_and(|entries| entries.iter().any(|entry| entry.position == placement))
    {
        return Err(format!("C20a planned placement occupied: {placement:?}").into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=C20a.client session={session_label} creature={CREATURE} planned={placement:?}"
    ));
    let answer = request_spawn(session_label.clone(), format!("north:{CREATURE}")).await?;
    let actor = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "C20A_ENCOUNTER session={session_label} input=fixture-native-dragon spawn={answer:?} player={encounter:?} temple={temple:?} baseline_health={}",
        baseline.health
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut spawn_visible = false;
    let mut attacker_sequence = None;
    let mut damage_sequence = None;
    let mut observed_damage = 0_u64;
    loop {
        let events = client.take_events();
        audit_events(events.iter(), &inventory)?;
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                for entry in delta
                    .value
                    .enter
                    .iter()
                    .filter(|entry| entry.entity == actor)
                {
                    if spawn_visible
                        || entry.kind != oteryn_dev_client::EntityKind::Creature
                        || entry.position != placement
                        || !entry
                            .display_name
                            .is_some_and(|name| name.as_str().is_ok_and(|name| name == "Dragon"))
                    {
                        return Err(format!("C20a wrong native spawn: expected={placement:?} actual={entry:?} sequence={}", delta.server_sequence).into());
                    }
                    spawn_visible = true;
                    evidence(&format!(
                        "C20A_SPAWN_VISIBLE session={session_label} actor={actor:?} server_sequence={}",
                        delta.server_sequence
                    ));
                }
            }
            if let SessionEvent::AnalyserAttributedFacts(ref delta) = event {
                for fact in &delta.value {
                    if let AnalyserFact::DamageInput { value, .. } = fact.fact {
                        if fact.attacker != Some(actor)
                            || observed_damage >= u64::from(baseline.health)
                        {
                            return Err(format!("C20a invalid damage attribution: expected={actor:?} fact={fact:?} sequence={}", delta.server_sequence).into());
                        }
                        observed_damage += u64::from(value.get());
                        attacker_sequence = Some(delta.server_sequence);
                        evidence(&format!(
                            "C20A_DAMAGE session={session_label} actor={actor:?} server_sequence={} hit={value} total={observed_damage}",
                            delta.server_sequence
                        ));
                    }
                    if matches!(fact.fact, AnalyserFact::Dropped(_)) {
                        return Err(format!(
                            "C20a analyser lost damage evidence at {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                }
            }
            if let SessionEvent::ActorVitals(delta) = event
                && delta.value.health < baseline.health
            {
                damage_sequence.get_or_insert(delta.server_sequence);
            }
        }
        let position = client.world_spatial().actor_position;
        if spawn_visible
            && observed_damage >= u64::from(baseline.health)
            && damage_sequence.is_some()
            && position == temple
            && client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health > 0 && vitals.health == vitals.max_health)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C20a missing temple respawn: session={session_label} spawn_visible={spawn_visible} attacker_sequence={attacker_sequence:?} first_damage_sequence={damage_sequence:?} observed_damage={observed_damage} position={position:?} expected={temple:?}"
            ).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let after = stats(&mut client, AFTER).await?;
    let combat_deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(combat_deadline, "c20a-combat-lock");
    while client
        .session_mut()
        .combat_state()
        .ok_or("C20a combat state missing before logout")?
        .in_fight
    {
        if tokio::time::Instant::now() >= combat_deadline {
            return Err("C20a combat lock did not clear at the respawn tile".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        audit_events(client.take_events(), &inventory)?;
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    audit_events(client.take_events(), &inventory)?;
    drop(client);
    let mut fresh = connect_world(clients, 0xcc).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session || fresh_session == setup_session {
        return Err("C20a relog did not admit the same character in a fresh session".into());
    }
    let relog = stats(&mut fresh, AFTER).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let durable: (i64, i64) = sqlx::query_as(
        "SELECT total_experience::bigint, level::bigint FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid
           AND EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
                       WHERE game_session_id=encode($2,'hex')::uuid AND character_id=encode($1,'hex')::uuid)",
    )
    .bind(character.as_slice())
    .bind(fresh_session.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    let receipt: Vec<(i64, i64, i64, i64, i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT d.experience_before::bigint,d.level_before::bigint,
                d.experience_after::bigint,d.level_after::bigint,d.experience_lost::bigint,
                k.creature_key,k.name
         FROM game_character_death_receipts d
         LEFT JOIN game_public_death_killers k USING (death_occurrence_id)
         WHERE d.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_all(&mut db)
    .await?;
    if durable != (8370, 9)
        || receipt
            != [(
                9300,
                10,
                8370,
                9,
                930,
                Some(CREATURE.to_owned()),
                Some("Dragon".to_owned()),
            )]
    {
        return Err(format!(
            "C20a wrong committed death result: progression={durable:?} receipt={receipt:?}"
        )
        .into());
    }
    let relog_inventory = fresh
        .inventory()
        .cloned()
        .ok_or("C20a relog inventory missing")?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    audit_events(fresh.take_events(), &relog_inventory)?;
    if before.0.server_sequence >= after.0.server_sequence
        || before.0.command_id >= after.0.command_id
    {
        return Err("C20a captures did not have distinct ordered live replies".into());
    }
    let path = directory.join("c20a-general-stats.json");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let captures = [before, after, relog].map(|(_, capture)| capture);
    use std::io::Write;
    let bytes = serde_json::to_vec(&captures)?;
    file.write_all(&bytes)?;
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!(
        "C20A_CAPTURE path={} session={session_label} sha256={digest}",
        path.display()
    ));
    Ok(())
}

fn audit_events<E: std::borrow::Borrow<SessionEvent>>(
    events: impl IntoIterator<Item = E>,
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> TestResult {
    for event in events {
        let event = event.borrow();
        let unexpected = match event {
            SessionEvent::Inventory(delta) => &delta.value != inventory,
            SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::QuestLog(_) => true,
            _ => false,
        };
        if unexpected {
            return Err(format!("C20a unexpected collateral event: {event:?}").into());
        }
    }
    Ok(())
}
