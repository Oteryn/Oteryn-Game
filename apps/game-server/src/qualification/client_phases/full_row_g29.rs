//! G29: live quest tracker and filters, achievements, titles, defence and blessings.
use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::{DevClientSession, client_ui::quest_log as journal};
use oteryn_protocol_oteryn::{
    character_info::{CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterTitle},
    cyclopedia_character::CharacterTab,
    npc_service as npc,
};
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G29.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_dev_client::client_ui::cyclopedia_character as cyc;

async fn panel_call(
    client: &mut DevClientSession,
    panel: &mut cyc::CyclopediaCharacterPanel,
    intent: cyc::Intent,
) -> TestResult<bool> {
    let command = cyc::request(panel, intent).ok_or_else(|| {
        format!(
            "step=cyclopedia-request observed=local-refusal:{:?}",
            panel.feedback
        )
    })?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    Ok(reply.status == CommandStatus::Accepted && cyc::apply_result(panel, &reply))
}

fn require_cyclopedia(client: &DevClientSession) -> TestResult {
    if !client.selected_capabilities().contains(&199) {
        return Err("step=admit observed=capability-199-not-selected".into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let accounts = [required("NODE_BOOT_G29_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[0]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    seed_quest_approach(clients).await?;
    let mut entry = connect_character(clients, 0xd9, 0).await?;
    let admitted = tile(entry.world_spatial().actor_position)?;
    if admitted != HENRICUS_DOORS[0].0 {
        return Err(format!(
            "step=seed-placement expected={:?} observed={admitted:?}",
            HENRICUS_DOORS[0].0
        )
        .into());
    }
    evidence(&format!(
        "G29 fixture account=q_g29 admitted_at={admitted:?}"
    ));
    let entry_session = entry.join_snapshot().game_session_id;
    let title = CharacterTitle::Cyclopscamper.id();
    character_prep::declare_seeded(
        "G29.full",
        "sorcerer-level-1-progression",
        "initialize progression for the baseline title read",
    );
    // This existing build profile initializes progression without awarding XP or items.
    request_fixture_control(
        uuid_text(entry_session.as_bytes()),
        "--profile",
        "f5-c18a".into(),
    )
    .await?;
    let baseline_level = full_e2ef7::player_level(&mut entry).await?;
    if baseline_level != 1 {
        return Err(format!("step=title-precondition observed=level-{baseline_level}").into());
    }
    let (before, _) = title_state(&mut entry).await?;
    if before.contains(&title) {
        return Err("step=title-precondition observed=already-earned".into());
    }
    character_prep::declare_seeded(
        "G29.full",
        "sorcerer-level-100",
        "leveling exceeds the row budget",
    );
    request_fixture_control(
        uuid_text(entry_session.as_bytes()),
        "--profile",
        "sorcerer".into(),
    )
    .await?;
    logout(&mut entry).await?;
    drop(entry);

    let mut client = connect_character(clients, 0xd9, 0).await?;
    if client.join_snapshot().game_session_id == entry_session {
        return Err("step=seed observed=reused-session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    if level != 100 {
        return Err(format!("step=seed observed=level-{level}").into());
    }
    let (earned, selected) = title_state(&mut client).await?;
    if !earned.contains(&title) || selected == title {
        return Err(format!("step=title-initial observed={earned:?}/{selected}").into());
    }
    let reply = title_command(&mut client, &[3, title]).await?;
    if reply.len() != 9 || reply.first() != Some(&3) || reply[1..] == [0; 8] {
        return Err("step=title-select observed=wrong-revision-reply".into());
    }
    if title_state(&mut client).await? != (earned.clone(), title) {
        return Err("step=title-select observed=wrong-title-state".into());
    }
    require_cyclopedia(&client)?;
    let mut panel = cyc::CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    if !panel_call(&mut client, &mut panel, cyc::Intent::Achievements).await?
        || !panel
            .achievement_profile
            .as_ref()
            .is_some_and(|(id, name)| *id == clients.characters[0] && name == "Quest Tracker")
    {
        return Err("step=achievements observed=reply-not-applied".into());
    }
    if !panel_call(&mut client, &mut panel, cyc::Intent::Protection).await? {
        return Err("step=defence-stats observed=reply-not-applied".into());
    }
    let forecast = panel
        .protection
        .forecast
        .ok_or("step=protection observed=no-forecast")?;
    let level_number = u64::from(level);
    let expected_xp =
        50 * (level_number.pow(3) + 17 * level_number - 6 * level_number.pow(2) - 12) / 3;
    if forecast.level != level
        || forecast.experience != expected_xp
        || forecast.regular_blessings != 0
        || forecast.twist
    {
        return Err(format!("step=protection observed={forecast:?}").into());
    }
    if !panel_call(
        &mut client,
        &mut panel,
        cyc::Intent::SelectTab(CharacterTab::Defence),
    )
    .await?
    {
        return Err("step=defence observed=missing-projection".into());
    }
    let rows = cyc::combat_rows(&panel).len();
    if rows
        != oteryn_protocol_oteryn::cyclopedia_character::combat::CombatStat::for_tab(
            CharacterTab::Defence,
        )
        .len()
        || rows == 0
    {
        return Err(format!("step=defence observed=rows-{rows}").into());
    }
    let command =
        cyc::request_blessings(&mut panel).ok_or("step=blessings observed=local-refusal")?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted
        || !cyc::apply_result(&mut panel, &reply)
        || panel.blessings.snapshot.is_none()
    {
        return Err("step=blessings observed=no-store-summary".into());
    }
    let owned = panel
        .blessings
        .snapshot
        .as_ref()
        .map_or(0, |store| store.blessings.len());
    if owned != 0 {
        return Err(format!("step=blessings expected=unblessed observed={owned}").into());
    }
    let before = quest_list(&mut client).await?;
    start_inquisition(clients, &mut client).await?;
    let after = quest_list(&mut client).await?;
    let added: Vec<_> = after
        .iter()
        .filter(|entry| {
            !before
                .iter()
                .any(|prior| prior.quest_index == entry.quest_index)
        })
        .collect();
    let [quest] = added.as_slice() else {
        return Err(format!("step=quest-start observed={added:?}").into());
    };
    let quest_index = quest.quest_index;
    let log = quest_query(
        &mut client,
        &journal::QuestLogQuery::Track {
            quest_indexes: vec![quest_index],
        },
    )
    .await?;
    let [line] = log.tracked.as_slice() else {
        return Err("step=quest-track observed=wrong-line-count".into());
    };
    if quest.completed
        || line.quest_index != quest_index
        || line.completed
        || !line
            .missions
            .iter()
            .any(|mission| mission.name == "Mission 1: Interrogation" && !mission.done)
    {
        return Err(format!("step=quest-track observed={line:?}").into());
    }
    let line = line.clone();
    let mut tracker = journal::QuestPanel::default();
    tracker.state.log = log;
    for filter in [
        journal::TrackerFilter::All,
        journal::TrackerFilter::Active,
        journal::TrackerFilter::Completed,
    ] {
        tracker.tracker.filter = filter;
        let expected = if filter == journal::TrackerFilter::Completed {
            &[][..]
        } else {
            std::slice::from_ref(&line)
        };
        if journal::tracker_lines(&tracker).into_iter().ne(expected) {
            return Err(format!("step=quest-filter filter={filter:?} observed=wrong-lines").into());
        }
    }

    let old_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xd9, 0).await?;
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("step=relog observed=reused-session".into());
    }
    let position = tile(fresh.world_spatial().actor_position)?;
    if position != HENRICUS_APPROACH {
        return Err(
            format!("step=relog expected={HENRICUS_APPROACH:?} position={position:?}").into(),
        );
    }
    if title_state(&mut fresh).await? != (earned, title) {
        return Err("step=relog observed=title-selection-changed".into());
    }
    let persisted = quest_query(&mut fresh, &journal::QuestLogQuery::Quest { quest_index }).await?;
    if persisted.view != Some(journal::QuestLogView::Line(line)) {
        return Err("step=relog observed=quest-progress-changed".into());
    }
    logout(&mut fresh).await?;
    Ok(format!(
        "quest={quest_index};selected-title={title};defence-rows={rows};blessings={owned}"
    ))
}

async fn title_command(client: &mut DevClientSession, payload: &[u8]) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CHARACTER_INFO_V1,
            COMMAND_TYPE_CHARACTER_INFO,
            payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=title request={payload:?} observed={reply:?}").into());
    }
    Ok(reply.payload)
}

async fn title_state(client: &mut DevClientSession) -> TestResult<(Vec<u8>, u8)> {
    let reply = title_command(client, &[0, 0, 0, 1]).await?;
    if reply.first() != Some(&0) || reply.len() < 71 || reply.len() != 71 + usize::from(reply[69]) {
        return Err(format!("step=title-query observed=malformed-reply:{reply:?}").into());
    }
    Ok((reply[70..reply.len() - 1].to_vec(), reply[reply.len() - 1]))
}

async fn quest_query(
    client: &mut DevClientSession,
    query: &journal::QuestLogQuery,
) -> TestResult<journal::QuestLog> {
    let payload = journal::encode_quest_log_query(query)
        .map_err(|error| format!("step=quest-query encode={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            journal::CAPABILITY_QUEST_LOG_V1,
            journal::COMMAND_TYPE_QUEST_LOG_QUERY,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted || !reply.payload.is_empty() {
        return Err(format!("step=quest-query query={query:?} observed={reply:?}").into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(journal::STATE_DOMAIN_QUEST_LOG, 1)
        .await?;
    if delta.server_sequence <= reply.server_sequence {
        return Err("step=quest-query observed=stale-delta".into());
    }
    journal::decode_quest_log(&delta.payload)
        .map_err(|error| format!("step=quest-query decode={error:?}").into())
}

async fn quest_list(client: &mut DevClientSession) -> TestResult<Vec<journal::QuestListEntry>> {
    match quest_query(client, &journal::QuestLogQuery::List)
        .await?
        .view
    {
        Some(journal::QuestLogView::List(entries)) => Ok(entries),
        other => Err(format!("step=quest-list observed={other:?}").into()),
    }
}

// The entrance on the street and the door into Henricus's room below it.
const HENRICUS_DOORS: [(TilePos, TilePos, StepDirection); 2] = [
    (
        TilePos {
            x: 32328,
            y: 32273,
            floor: -7,
        },
        TilePos {
            x: 32328,
            y: 32274,
            floor: -7,
        },
        StepDirection::South,
    ),
    (
        TilePos {
            x: 32319,
            y: 32272,
            floor: -8,
        },
        TilePos {
            x: 32319,
            y: 32271,
            floor: -8,
        },
        StepDirection::North,
    ),
];
const HENRICUS_APPROACH: TilePos = TilePos {
    x: 32316,
    y: 32268,
    floor: -8,
};

// The walk from the temple is setup. Seed only this dedicated character's
// entry position at the street door; both doors and the quest still require
// the same first-attempt player commands and observations.
async fn seed_quest_approach(clients: &SeamClients<'_>) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let world_id = WorldId::decode(&clients.world)?;
    let entrance = HENRICUS_DOORS[0].0;
    if !world.enterable(entrance)
        || world.facts().house_tile(entrance)
        || !world
            .base()
            .tile(entrance.x, entrance.y, entrance.floor)
            .is_some_and(|tile| tile.walkable())
    {
        return Err("step=seed-placement expected=public-walkable-street".into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let written = sqlx::query(
        "INSERT INTO game_character_last_positions (
             character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
             map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence
         )
         SELECT r.character_id,r.world_id,$4,$5,$6,$7,$8,a.server_artifact_digest,1,1
         FROM game_character_roots r
         JOIN LATERAL (
             SELECT server_artifact_digest FROM game_content_activations
             WHERE world_id=r.world_id AND channel_id=encode($3,'hex')::uuid
             ORDER BY activation_sequence DESC LIMIT 1
         ) a ON true
         WHERE r.character_id=encode($1,'hex')::uuid AND r.account_id=$2::text::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions s
               WHERE s.character_id=r.character_id
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(&clients.accounts[0])
    .bind(clients.channel.as_slice())
    .bind(i32::from(entrance.x))
    .bind(i32::from(entrance.y))
    .bind(-i16::from(entrance.floor))
    .bind(world.frame_binding_digest(world_id).as_slice())
    .bind(world.map_revision_digest().as_slice())
    .execute(&mut database)
    .await?;
    if written.rows_affected() != 1 {
        return Err("step=seed-placement expected=one-dedicated-character".into());
    }
    character_prep::declare_seeded(
        "G29.full",
        "q_g29-placement",
        "street outside the authored quest entrance",
    );
    Ok(())
}

fn henricus_leg(world: &BundleWorld, from: TilePos, to: TilePos) -> TestResult<Vec<StepDirection>> {
    route(world, from, |at| at == to).ok_or_else(|| {
        format!("step=henricus observed=no-walking-route from={from:?} to={to:?}").into()
    })
}

const HENRICUS_DOOR_ORDINAL: u8 = 1;

fn henricus_door(world: &BundleWorld, door: TilePos) -> TestResult<(Vec<u8>, u16)> {
    let ordinal = HENRICUS_DOOR_ORDINAL;
    let key =
        crate::map::view::placement_key(door, ordinal).ok_or("step=henricus invalid-door-key")?;
    if world.facts().doors().authored_closed(key)
        != Some(crate::map::door::AuthoredClosedDoor::KeyUnlocked)
    {
        return Err(
            format!("step=henricus door={door:?} expected=authored-closed-unlocked").into(),
        );
    }
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let base = world
        .base()
        .tile(door.x, door.y, door.floor)
        .ok_or("step=henricus door-base-missing")?;
    let (id, _) = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))
        .ok_or("step=henricus door-item-missing")?;
    let item = world
        .facts()
        .base_entry(door, ordinal, *id)
        .ok_or("step=henricus door-facts-missing")?;
    Ok((placement, item.appearance_id))
}

async fn start_inquisition(clients: &SeamClients<'_>, client: &mut DevClientSession) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let [placement] = metadata
        .npcs
        .npcs
        .iter()
        .find(|record| record.key == "oteryn:npc.henricus")
        .ok_or("step=henricus observed=missing-from-bundle")?
        .placements
        .as_slice()
    else {
        return Err("step=henricus observed=ambiguous-placement".into());
    };
    for (approach, door, direction) in HENRICUS_DOORS {
        let path = henricus_leg(
            world,
            tile(client.world_spatial().actor_position)?,
            approach,
        )?;
        walk_to_henricus(world, client, &path).await?;
        let (target, closed_appearance) = henricus_door(world, door)?;
        let map = client
            .session_mut()
            .world_map_snapshot()
            .ok_or("step=henricus live-map-missing")?;
        let closed = map
            .tiles
            .iter()
            .filter(|cell| tile(cell.position).ok() == Some(door))
            .flat_map(|cell| &cell.items)
            .any(|item| {
                item.appearance_id == closed_appearance
                    && item.origin
                        == oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
                            ordinal: HENRICUS_DOOR_ORDINAL,
                            object_revision: 0,
                        }
            });
        if !closed {
            return Err(
                format!("step=henricus door={door:?} observed=no-closed-door-in-live-map").into(),
            );
        }
        let opened = client.use_object(&target, 0).await?;
        if opened.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
            return Err(format!("step=henricus door={door:?} observed={opened:?}").into());
        }
        // Crossing the previously solid tile proves USE changed collision.
        henricus_step(client, direction, door).await?;
    }
    let path = henricus_leg(
        world,
        tile(client.world_spatial().actor_position)?,
        HENRICUS_APPROACH,
    )?;
    walk_to_henricus(world, client, &path).await?;
    let actor = client
        .world_entities()
        .and_then(|view| {
            view.iter().find(|e| {
                e.kind == oteryn_dev_client::EntityKind::Npc
                    && e.position.x == i32::from(placement.x)
                    && e.position.y == i32::from(placement.y)
                    && e.position.floor == -i16::from(placement.floor)
            })
        })
        .map(|e| e.entity)
        .ok_or("step=henricus observed=actor-not-visible")?;
    for (text, prefix) in [
        ("hi", "Greetings, fellow "),
        ("join", "Do you want to join the inquisition?"),
        ("yes", "So be it. Now you are a member of the inquisition."),
        ("mission", "Let's see if you are worthy."),
    ] {
        let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
            npc_actor: actor,
            text: text.into(),
        })
        .map_err(|error| format!("step=inquisition text={text} encode={error:?}"))?;
        let reply = client
            .session_mut()
            .gated_command(
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        if reply.status != CommandStatus::Accepted
            || npc::decode_npc_intent_result(&reply.payload).ok()
                != Some(npc::NpcIntentDisposition::Ok)
        {
            return Err(format!("step=inquisition text={text} observed={reply:?}").into());
        }
        let delta = client
            .session_mut()
            .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        let conversation = npc::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("step=inquisition text={text} decode={error:?}"))?;
        if delta.server_sequence <= reply.server_sequence
            || conversation.open.map(|(open, _)| open) != Some(actor)
            || !conversation
                .lines
                .iter()
                .any(|line| line.starts_with(prefix))
        {
            return Err(format!("step=inquisition text={text} observed={conversation:?}").into());
        }
    }
    Ok(())
}

async fn walk_to_henricus(
    world: &BundleWorld,
    client: &mut DevClientSession,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = client.world_spatial().actor_position;
        let expected = destination(world, tile(before)?, direction)
            .ok_or("step=henricus observed=planned-landing-disappeared")?;
        henricus_step(client, direction, expected).await?;
    }
    Ok(())
}

async fn henricus_step(
    client: &mut DevClientSession,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult {
    let before = client.world_spatial().actor_position;
    let mut outcome = client.step(direction).await?;
    if outcome.disposition == StepDisposition::Blocked
        && client.world_spatial().actor_position == before
    {
        let blocker = client.world_entities().and_then(|view| view.iter().find(|e| {
                matches!(e.kind, oteryn_dev_client::EntityKind::Creature | oteryn_dev_client::EntityKind::Npc | oteryn_dev_client::EntityKind::Player)
                    && tile(e.position).ok() == Some(expected)
            })).map(|e| e.entity).ok_or_else(|| {
                format!("BLOCKER-SERVER step=henricus blocked={expected:?} occupant=none frame={outcome:?}")
            })?;
        evidence(&format!(
            "G29 movement blocked tile={expected:?} actor={blocker:?} frame={outcome:?}"
        ));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let position = client
                .world_entities()
                .and_then(|view| view.iter().find(|e| e.entity == blocker))
                .map(|e| e.position);
            if position.is_some_and(|position| tile(position).ok() != Some(expected)) {
                evidence(&format!(
                    "G29 movement blocker-cleared actor={blocker:?} position={position:?}"
                ));
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(
                    format!("step=henricus blocker={blocker:?} observed={position:?}").into(),
                );
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        outcome = client.step(direction).await?;
    }
    if outcome.disposition != StepDisposition::Moved
        || outcome.world_spatial_delta.is_none()
        || before == client.world_spatial().actor_position
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!(
            "step=henricus from={before:?} expected={expected:?} frame={outcome:?}"
        )
        .into());
    }
    verdict::Harness::global().progress("walk");
    client.take_events();
    tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
    Ok(())
}
