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

use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_dev_client::client_ui::cyclopedia_character as cyc;

async fn panel_call(
    client: &mut DevClientSession,
    panel: &mut cyc::CyclopediaCharacterPanel,
    intent: cyc::Intent,
) -> TestResult {
    let command = cyc::request(panel, intent).ok_or_else(|| {
        format!(
            "step=cyclopedia-request observed=local-refusal:{:?}",
            panel.feedback
        )
    })?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted || !cyc::apply_result(panel, &reply) {
        return Err(format!("step=cyclopedia-response observed={reply:?}").into());
    }
    Ok(())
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
    // https://www.tibiawiki.com.br/wiki/Titles lists Trolltrasher at 50 and Cyclopscamper at 100.
    let title = CharacterTitle::Cyclopscamper.id();
    evidence("FIXTURE row=G29.full account=q_g29 profile=f5-c18a level=1");
    // This existing build profile initializes progression without awarding XP or items.
    request_fixture_control(
        uuid_text(entry_session.as_bytes()),
        "--profile",
        "f5-c18a".to_owned(),
    )
    .await?;
    let baseline_level = full_e2ef7::player_level(&mut entry).await?;
    if baseline_level != 1 {
        return Err(format!("step=title-precondition observed=level-{baseline_level}").into());
    }
    let (before, selected) = title_state(&mut entry).await?;
    if !before.is_empty() || selected != 0 {
        return Err(format!("step=title-precondition observed={before:?}/{selected}").into());
    }
    evidence("FIXTURE row=G29.full account=q_g29 profile=g29-level-100 level=100");
    request_fixture_control(
        uuid_text(entry_session.as_bytes()),
        "--profile",
        "g29-level-100".to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut entry, clients.url).await?;
    drop(entry);

    let mut client = connect_character(clients, 0xd9, 0).await?;
    if client.join_snapshot().game_session_id == entry_session {
        return Err("step=seed observed=reused-session".into());
    }
    let carried = full_row_g27::carried_items(clients, 0).await?;
    let level = full_e2ef7::player_level(&mut client).await?;
    if level != 100 {
        return Err(format!("step=seed observed=level-{level}").into());
    }
    let (earned, selected) = title_state(&mut client).await?;
    if earned != [title, CharacterTitle::Trolltrasher.id()] || selected != 0 {
        return Err(format!("step=title-initial observed={earned:?}/{selected}").into());
    }
    let reply = title_command(&mut client, &[3, title]).await?;
    if reply != [3, 1, 0, 0, 0, 0, 0, 0, 0] {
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
    panel_call(&mut client, &mut panel, cyc::Intent::Achievements).await?;
    if !panel
        .achievement_profile
        .as_ref()
        .is_some_and(|(id, name)| *id == clients.characters[0] && name == "Quest Tracker")
    {
        return Err("step=achievements observed=reply-not-applied".into());
    }
    panel_call(&mut client, &mut panel, cyc::Intent::Protection).await?;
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
    panel_call(
        &mut client,
        &mut panel,
        cyc::Intent::SelectTab(CharacterTab::Defence),
    )
    .await?;
    use oteryn_protocol_oteryn::cyclopedia_character::combat::CombatStat;
    // TibiaWiki's Cyclopedia overview gives no field inventory. Use the pinned
    // Crystal 201189f8 ProtocolGame::sendCyclopediaCharacterDefenceStats fallback.
    // The unnamed zero placeholders in Dodge and Mitigation have no semantic row.
    let expected_defence = [
        CombatStat::Dodge,
        CombatStat::DodgeEquipment,
        CombatStat::DodgeAmplification,
        CombatStat::DodgeWheel,
        CombatStat::MagicShieldCapacity,
        CombatStat::MagicShieldCapacityFlat,
        CombatStat::MagicShieldCapacityBonus,
        CombatStat::PhysicalReflection,
        CombatStat::Armor,
        CombatStat::Mantra,
        CombatStat::DefenceTotal,
        CombatStat::DefenceEquipment,
        CombatStat::DefenceSkillId,
        CombatStat::ShieldingSkill,
        CombatStat::DefenceWheel,
        CombatStat::Mitigation,
        CombatStat::MitigationEquipment,
        CombatStat::MitigationSkill,
        CombatStat::MitigationWheel,
        CombatStat::AbsorbPhysical,
        CombatStat::AbsorbFire,
        CombatStat::AbsorbEarth,
        CombatStat::AbsorbEnergy,
        CombatStat::AbsorbIce,
        CombatStat::AbsorbHoly,
        CombatStat::AbsorbDeath,
    ];
    let defence = cyc::combat_rows(&panel);
    if defence.iter().map(|row| row.key).ne(expected_defence) {
        return Err(format!("step=defence observed={defence:?}").into());
    }
    let rows = defence.len();
    let command =
        cyc::request_blessings(&mut panel).ok_or("step=blessings observed=local-refusal")?;
    let reply = raw_feature::send(client.session_mut(), &command).await?;
    if reply.status != CommandStatus::Accepted
        || !cyc::apply_result(&mut panel, &reply)
        || panel.blessings.snapshot.is_none()
    {
        return Err(format!("step=blessings observed={reply:?}").into());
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
    if after.iter().filter(|entry| entry.quest_index != quest_index).ne(&before) {
        return Err("step=quest-start observed=other-quest-entries-changed".into());
    }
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
        || !matches!(line.missions.as_slice(), [mission]
            if mission.name == "Mission 1: Interrogation" && !mission.done)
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
    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_item_events(&mut client)?;
    drop(client);
    let mut fresh = connect_character(clients, 0xd9, 0).await?;
    if full_row_g27::carried_items(clients, 0).await? != carried {
        return Err("step=relog observed=collateral-carried-item-or-placement".into());
    }
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("step=relog observed=reused-session".into());
    }
    let position = tile(fresh.world_spatial().actor_position)?;
    if position != HENRICUS_APPROACH {
        return Err(
            format!("step=relog expected={HENRICUS_APPROACH:?} position={position:?}").into(),
        );
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored_position: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let expected_position = (
        i32::from(HENRICUS_APPROACH.x),
        i32::from(HENRICUS_APPROACH.y),
        -i16::from(HENRICUS_APPROACH.floor),
    );
    if stored_position != expected_position {
        return Err(format!("step=relog observed=durable-position:{stored_position:?}").into());
    }
    let stored_title: (i16, i64) = sqlx::query_as(
        "SELECT title, revision FROM game_character_title_selection
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    if stored_title != (i16::from(title), 1) {
        return Err(format!("step=relog observed=durable-title:{stored_title:?}").into());
    }
    let quest_tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key, value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid
           AND starts_with(track_key, $2)
         ORDER BY track_key",
    )
    .bind(clients.characters[0].as_slice())
    .bind("oteryn:quest-progress/quest/u8_2/the_inquisition_quest/")
    .fetch_all(&mut database)
    .await?;
    if quest_tracks.iter().map(|(key, value)| (key.as_str(), *value)).ne([
        ("oteryn:quest-progress/quest/u8_2/the_inquisition_quest/mission01", 1),
        ("oteryn:quest-progress/quest/u8_2/the_inquisition_quest/questline", 2),
    ]) {
        return Err(format!("step=relog observed=durable-quest:{quest_tracks:?}").into());
    }
    let stored_titles: Vec<i16> = sqlx::query_scalar(
        "SELECT title FROM game_character_titles
         WHERE character_id=encode($1,'hex')::uuid ORDER BY title",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    if stored_titles.into_iter().ne(earned.iter().copied().map(i16::from)) {
        return Err("step=relog observed=durable-eligible-titles-changed".into());
    }
    if title_state(&mut fresh).await? != (earned, title) {
        return Err("step=relog observed=title-selection-changed".into());
    }
    let persisted = quest_query(&mut fresh, &journal::QuestLogQuery::Quest { quest_index }).await?;
    if persisted.view != Some(journal::QuestLogView::Line(line)) {
        return Err("step=relog observed=quest-progress-changed".into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_item_events(&mut fresh)?;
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
    evidence(&format!("FIXTURE_PLACEMENT row=G29.full account=q_g29 tile={entrance:?}"));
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
    let visible = client.world_entities().ok_or("step=henricus no-entity-view")?;
    let mut named = visible.iter().filter(|entity| {
        entity.kind == oteryn_dev_client::EntityKind::Npc
            && entity.display_name.as_ref().and_then(|name| name.as_str().ok()) == Some("Henricus")
    });
    let henricus = named.next().ok_or("step=henricus observed=actor-not-visible")?;
    if named.next().is_some()
        || (henricus.position.x, henricus.position.y, henricus.position.floor)
            != (i32::from(placement.x), i32::from(placement.y), -i16::from(placement.floor))
    {
        return Err(format!("step=henricus observed=unexpected-npc:{henricus:?}").into());
    }
    let actor = henricus.entity;
    drop(named);
    // https://www.tibiawiki.com.br/wiki/The_Inquisition_Quest, Henricus transcript.
    for (text, expected, keywords) in [
        ("hi", &["Greetings, fellow believer Quest Tracker!"][..], &["believer"][..]),
        ("inquisitor", &["The churches of the gods entrusted me with the enormous and responsible task to lead the inquisition. I leave the field work to inquisitors who I recruit from fitting people that cross my way."][..], &[][..]),
        ("join", &["Do you want to join the inquisition?"][..], &[][..]),
        ("yes", &["So be it. Now you are a member of the inquisition. You might ask me for a mission to raise in my esteem."][..], &["mission"][..]),
        ("mission", &[
            "Let's see if you are worthy. Take an inquisitor's field guide from the box in the back room. ...",
            "Follow the instructions in the guide to talk to the Thaian guards that protect the walls and gates of the city and test their loyalty. Then report to me about your mission.",
        ][..], &["mission"][..]),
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
        let (plain_lines, marked_keywords) = dialogue_keywords(&conversation.lines)
            .ok_or_else(|| format!("step=inquisition malformed markup: {conversation:?}"))?;
        if delta.server_sequence <= reply.server_sequence
            || conversation.open != Some((actor, npc::NpcConversationState::Open))
            || plain_lines != expected
            || marked_keywords != keywords
        {
            return Err(format!("step=inquisition text={text} observed={conversation:?}").into());
        }
        let mut panel = oteryn_dev_client::client_ui::npc_dialogue::DialoguePanel::default();
        panel.apply(conversation);
        if panel.keywords() != keywords {
            return Err(format!("step=inquisition text={text} observed=panel-keywords:{:?}", panel.keywords()).into());
        }
    }
    Ok(())
}

fn dialogue_keywords(lines: &[String]) -> Option<(Vec<String>, Vec<&str>)> {
    let mut plain_lines = Vec::with_capacity(lines.len());
    let mut keywords = Vec::new();
    for line in lines {
        let mut rest = line.as_str();
        let mut plain = String::with_capacity(line.len());
        while let Some((prefix, marked)) = rest.split_once('{') {
            let (keyword, suffix) = marked.split_once('}')?;
            if prefix.contains('}')
                || keyword.contains('{')
                || keyword.is_empty()
                || keyword != keyword.trim()
                || keyword.len() > npc::MAX_TALK_TEXT_BYTES
                || keyword.chars().any(char::is_control)
            {
                return None;
            }
            plain.push_str(prefix);
            plain.push_str(keyword);
            keywords.push(keyword);
            rest = suffix;
        }
        if rest.contains('}') {
            return None;
        }
        plain.push_str(rest);
        plain_lines.push(plain);
    }
    Some((plain_lines, keywords))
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
    let outcome = client.step(direction).await?;
    if outcome.disposition == StepDisposition::Blocked
        && client.world_spatial().actor_position == before
    {
        let occupants = client.world_entities().into_iter().flat_map(|view| {
            view.iter().filter_map(|entity| {
                (matches!(entity.kind, oteryn_dev_client::EntityKind::Creature
                    | oteryn_dev_client::EntityKind::Npc
                    | oteryn_dev_client::EntityKind::Player)
                    && tile(entity.position).ok() == Some(expected)).then_some(entity.entity)
            })
        });
        let blocker = harness_support::route_occupant(true, occupants);
        evidence(&format!(
            "G29 movement refused tile={expected:?} occupant={blocker:?} frame={outcome:?}"
        ));
        return Err(format!("step=henricus blocked={expected:?} occupant={blocker:?} frame={outcome:?}").into());
    }
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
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
    check_item_events(client)?;
    tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
    Ok(())
}

fn check_item_events(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;

    for event in client.take_events() {
        if matches!(event, SessionEvent::Inventory(_) | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_) | SessionEvent::AchievementEarned(_))
        {
            return Err(format!("step=collateral unexpected-event={event:?}").into());
        }
    }
    Ok(())
}


#[test]
fn dialogue_markup_preserves_text_and_keyword_order() {
    let lines = vec![
        "Greetings, fellow {believer}!".to_owned(),
        "Ask about a {mission} or the {inquisition}.".to_owned(),
    ];
    assert_eq!(
        dialogue_keywords(&lines),
        Some((
            vec![
                "Greetings, fellow believer!".to_owned(),
                "Ask about a mission or the inquisition.".to_owned(),
            ],
            vec!["believer", "mission", "inquisition"],
        ))
    );
    for malformed in ["{miss", "mission}", "{}", "{{mission}}", "{ mission }"] {
        assert_eq!(dialogue_keywords(&[malformed.to_owned()]), None);
    }
}
