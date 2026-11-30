//! P12b exercises the native account badge award through the Cyclopedia request.
//! The dedicated account starts fresh. Qualification supplies the level input,
//! and only the wire request may award the badge. Original award rows must
//! survive terminal logout and fresh admission before another refresh.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::cyclopedia_character::{
    CAPABILITY_CYCLOPEDIA_CHARACTER_V1, COMMAND_TYPE_CYCLOPEDIA_BADGES, badge_visibility,
};
use sqlx::Connection;

// Global reference: https://tibia.fandom.com/wiki/Social#Badges
// Fledgeling Hero requires age > 1 year, Global Player Grade 1 requires a
// sum > 500, and earned account badges are permanent.
pub(super) const ROW_INDEX: usize = 278;
const EXPECTED_BADGES: [u8; 1] = [9];
const DEATH_OBSERVATION_LIMIT: Duration = Duration::from_secs(45);
const COMBAT_CLEAR_LIMIT: Duration = Duration::from_secs(60);
// Eight admissions can each take up to 20 seconds. The death and combat-clear
// phases budget another 105 seconds, leaving 35 seconds for routing, queries,
// and fenced logouts. The individual deadlines still apply.
const JOURNEY_LIMIT: Duration = Duration::from_secs(300);
// The fresh Knight has not departed the tutorial. The pinned Newhaven area
// records the temple islet as its additional component (area.island.newhaven).
const TUTORIAL_TEMPLE: TilePos = TilePos {
    x: 32536,
    y: 32514,
    floor: -7,
};

fn death_cell(at: TilePos) -> Vec<u8> {
    let mut cell = i32::from(at.x).to_be_bytes().to_vec();
    cell.extend_from_slice(&i32::from(at.y).to_be_bytes());
    cell.extend_from_slice(&(-i16::from(at.floor)).to_be_bytes());
    cell
}

async fn reply_badges(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    capture: Option<(&str, &oteryn_dev_client::WireCapture)>,
) -> TestResult<Vec<u8>> {
    let before = durable_inventory(clients).await?;
    if capture.is_some() {
        use oteryn_protocol_oteryn::cyclopedia_character::{
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, CharacterTab,
        };
        // Opening the shipped Cyclopedia requests General Stats before the Badges tab.
        let general = client
            .session_mut()
            .gated_command(
                CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[CharacterTab::GeneralStats as u8, 0, 0, 20],
            )
            .await?;
        evidence(&format!(
            "P12b panel-open command_id={} sequence={} status={:?}",
            general.command_id, general.server_sequence, general.status
        ));
        expect(
            general.status == CommandStatus::Accepted,
            "panel-open",
            &general,
        )?;
        general_stats::validate(&general.payload, general_stats::selected(client))?;
    }
    let query = badge_visibility::Request::Query(None).encode();
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_BADGES,
            &query,
        )
        .await?;
    evidence(&format!(
        "P12b badge-query command_id={} sequence={} status={:?}",
        reply.command_id, reply.server_sequence, reply.status,
    ));
    expect(
        reply.status == CommandStatus::Accepted,
        "badge-query",
        &reply,
    )?;
    let decoded = badge_visibility::Reply::decode(&reply.payload)
        .map_err(|_| "invalid account badge visibility reply")?;
    expect(
        decoded.hidden.is_empty(),
        "unexpected-hidden-badges",
        &decoded,
    )?;
    inspect_events(clients, client).await?;
    let after = durable_inventory(clients).await?;
    expect(
        after == before,
        "badge-command-item-custody",
        (&before, &after),
    )?;
    if let Some((name, recording)) = capture {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let directory =
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P12b capture directory is mandatory")?;
        let (server, client_wire) = recording.snapshot().await?;
        expect(
            !client_wire.is_empty(),
            "capture-missing-command",
            name,
        )?;
        let mut wire = clients.characters[0].to_vec();
        wire.extend_from_slice(client.join_snapshot().game_session_id.as_bytes());
        wire.extend_from_slice(&reply.command_id.to_be_bytes());
        wire.extend_from_slice(&reply.server_sequence.to_be_bytes());
        wire.extend_from_slice(&u32::try_from(server.len())?.to_be_bytes());
        wire.extend_from_slice(&server);
        wire.extend_from_slice(&client_wire);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&directory).join(name))?
            .write_all(&wire)?;
        let digest: String = Sha256::digest(&wire)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!(
            "P12b live-capture file={name} sequence={} sha256={digest}",
            reply.server_sequence
        ));
    }
    Ok(decoded.earned.into_iter().map(|badge| badge.id()).collect())
}

async fn inspect_events(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
    let events = client.take_events();
    inspect_publications(clients, &events).await?;
    let duplicates = client.take_duplicate_outcomes();
    expect(
        duplicates.is_empty(),
        "unexpected-command-results",
        duplicates,
    )?;
    Ok(events)
}

async fn inspect_publications(
    clients: &SeamClients<'_>,
    events: &[oteryn_dev_client::SessionEvent],
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in events {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                let (expected, _) = committed_capacity(clients).await?;
                expect(
                    delta.value == expected,
                    "unexpected-capacity-publication",
                    (delta.server_sequence, expected, delta.value),
                )?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_)
            | SessionEvent::QuestLog(_)
            | SessionEvent::CastRoster(_) => {
                return Err(format!("P12b unexpected item publication {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

// Each row contains an item instance, its entire durable state, and its exact
// custody location. Recurse through carried bags even when their panels are closed.
async fn durable_inventory(clients: &SeamClients<'_>) -> TestResult<Vec<String>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE children AS (
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS location
               FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
               FROM game_item_nested_entries e
         ), roots(item_instance_id, location) AS (
              SELECT item_instance_id, to_jsonb(s) FROM game_item_container_slots s
               WHERE character_id=encode($1,'hex')::uuid
              UNION ALL
              SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
               WHERE character_id=encode($1,'hex')::uuid
              UNION ALL
              SELECT n.item_instance_id, to_jsonb(n) FROM game_item_character_inbox_locations x
                JOIN game_item_instances pouch USING(item_instance_id)
                JOIN game_item_nested_entries n ON n.parent_item_instance_id=x.item_instance_id
               WHERE x.character_id=encode($1,'hex')::uuid
                 AND pouch.definition_production_key='oteryn:item.tibia.i23721'
         ), owned(item_instance_id, location) AS (
             SELECT item_instance_id, location FROM roots
             UNION ALL
             SELECT c.item_instance_id, c.location FROM owned p JOIN children c
               ON c.parent_item_instance_id=p.item_instance_id
         ) CYCLE item_instance_id SET cycle USING path
         SELECT jsonb_build_array(to_jsonb(i), o.location, o.cycle)::text
           FROM owned o JOIN game_item_instances i USING(item_instance_id)
          ORDER BY i.item_instance_id, o.location",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?)
}

async fn assert_peer_progression_after_loss(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, CharacterTab,
    };
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored: (i64, i64) = sqlx::query_as(
        "SELECT level, total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    expect(stored == (1, 0), "post-loss-postgres-progression", stored)?;
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[CharacterTab::GeneralStats as u8, 0, 0, 20],
        )
        .await?;
    evidence(&format!(
        "P12b progression-query command_id={} sequence={} status={:?}",
        reply.command_id, reply.server_sequence, reply.status
    ));
    expect(
        reply.status == CommandStatus::Accepted,
        "post-loss-progression-query",
        &reply,
    )?;
    general_stats::validate(&reply.payload, general_stats::selected(client))?;
    let experience = u64::from_le_bytes(reply.payload[1..9].try_into()?);
    let level = u32::from_le_bytes(reply.payload[9..13].try_into()?);
    expect(
        (level, experience) == (1, 0),
        "post-loss-wire-progression",
        (level, experience),
    )?;
    inspect_events(clients, client).await?;
    Ok(())
}

async fn committed_time_ms(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&mut database)
            .await?,
    )
}

async fn connect_badge_character(
    clients: &SeamClients<'_>,
    tag: u8,
    capture: Option<oteryn_dev_client::WireCapture>,
) -> TestResult<DevClientSession> {
    let mut client = connect_character_recording(clients, tag, 0, capture).await?;
    let (capacity, carried) = committed_capacity(clients).await?;
    let initial = harness_support::capacity_baseline(&mut client, capacity, carried).await?;
    inspect_publications(clients, &initial[1..]).await?;
    Ok(client)
}

async fn committed_capacity(
    clients: &SeamClients<'_>,
) -> TestResult<(
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    u64,
)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    // This lane admits unpromoted Knights and the aged account's Sorcerer.
    // Global capacity is 600 oz at level 1, with +10 oz per rookie/Sorcerer
    // level and +25 oz per Knight level past level 8.
    let whole_ounces = match vocation.as_str() {
        "knight" if level >= 8 => 470 + 25 * level,
        "knight" | "sorcerer" => 590 + 10 * level,
        _ => return Err(format!("P12b unexpected capacity vocation {vocation:?}").into()),
    };
    let carried = carried_weight(&durable_inventory(clients).await?)?;
    let capacity = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
        u64::try_from(whole_ounces)? * 100,
        carried,
    )
    .ok_or("P12b committed capacity overflow")?;
    Ok((capacity, carried))
}

fn carried_weight(inventory: &[String]) -> TestResult<u64> {
    use crate::content::{
        ReferenceItemField,
        native_gameplay::{ItemProfilesDocument, NativeGameplayInput},
    };
    use std::sync::OnceLock;
    type Weights = BTreeMap<(String, String, String), u32>;
    static WEIGHTS: OnceLock<Result<Weights, String>> = OnceLock::new();
    let load_weights = || -> TestResult<Weights> {
        let input = NativeGameplayInput::from_manifest(Path::new(&required(
            "OTERYN_NATIVE_GAMEPLAY_MANIFEST",
        )?))?;
        let profiles: ItemProfilesDocument = serde_json::from_slice(
            &input
                .item_profiles
                .ok_or("missing pinned item profiles")?
                .bytes,
        )?;
        Ok(profiles
            .records
            .into_iter()
            .filter_map(|record| {
                let ReferenceItemField::Known(physical) = record.semantics.physical else {
                    return None;
                };
                let ReferenceItemField::Known(weight) = physical.weight else {
                    return None;
                };
                let definition = record.production_definition;
                Some((
                    (
                        definition.family,
                        definition.production_key,
                        definition.revision_ref,
                    ),
                    weight,
                ))
            })
            .collect())
    };
    let weights = WEIGHTS
        .get_or_init(|| load_weights().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(String::as_str)?;
    let mut total = 0_u64;
    for row in inventory {
        let (item, _, cycle): (serde_json::Value, serde_json::Value, bool) =
            serde_json::from_str(row)?;
        expect(!cycle, "capacity-custody-cycle", &item)?;
        let field = |name: &str| -> TestResult<String> {
            Ok(item[name]
                .as_str()
                .ok_or("missing committed item identity field")?
                .to_owned())
        };
        let identity = (
            field("definition_family")?,
            field("definition_production_key")?,
            field("definition_revision_ref")?,
        );
        let unit = u64::from(
            *weights
                .get(&identity)
                .ok_or_else(|| format!("no pinned weight for committed item {identity:?}"))?,
        );
        let quantity = item["quantity"]
            .as_u64()
            .ok_or("invalid committed item quantity")?;
        total = total
            .checked_add(unit.checked_mul(quantity).ok_or("item weight overflow")?)
            .ok_or("carried weight overflow")?;
    }
    Ok(total)
}

async fn stored_badges(clients: &SeamClients<'_>) -> TestResult<Vec<(i16, i64)>> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT badge, earned_at_unix_ms FROM game_account_badges \
         WHERE account_id=(SELECT account_id FROM game_character_roots \
         WHERE character_id=encode($1,'hex')::uuid) ORDER BY badge",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut connection)
    .await?)
}

async fn seed_level(
    clients: &SeamClients<'_>,
    client: &DevClientSession,
    profile: &str,
    expected: (i64, i64),
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let vocation: String = sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    expect(vocation == "knight", "bootstrap-vocation", &vocation)?;
    evidence(&format!(
        "FIXTURE row=P12b character={} profile={profile} level={} experience={}",
        uuid_text(&clients.characters[0]),
        expected.0,
        expected.1
    ));
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        Some(profile.to_owned()),
    )
    .await?;
    let progression: (i64, i64) = sqlx::query_as(
        "SELECT level, total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    expect(
        progression == expected,
        "seeded-progression",
        (expected, progression),
    )
}

async fn expect_account_levels(clients: &SeamClients<'_>, expected: &[i64]) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let levels: Vec<Option<i64>> = sqlx::query_scalar(
        "SELECT p.level
         FROM game_character_roots r
         LEFT JOIN game_character_progression_state p USING (character_id)
         WHERE r.account_id=$1::uuid ORDER BY 1 LIMIT 3",
    )
    .bind(&clients.accounts[0])
    .fetch_all(&mut database)
    .await?;
    expect(
        levels
            .iter()
            .copied()
            .eq(expected.iter().copied().map(Some)),
        "account-levels",
        (expected, &levels),
    )
}

// A real PvE death changes only the eligibility input. The badge is read on
// either side through the same player route and compared to its original row.
async fn lose_eligibility(clients: &SeamClients<'_>, client: &mut DevClientSession) -> TestResult {
    let world = full_e2ef7::qualification_world(clients)?;
    let town = tile(client.world_spatial().actor_position)?;
    let path = route(world, town, |at| {
        at.floor == town.floor
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|cell| cell.walkable() && !cell.protection_zone())
    })
    .ok_or("P12b death setup has no reachable combat tile")?;
    for direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, before, direction).ok_or("planned step leaves map")?;
        harness_support::route_step_expected(client, direction, expected).await?;
        inspect_events(clients, client).await?;
    }
    let encounter = tile(client.world_spatial().actor_position)?;
    expect(encounter != town, "death-combat-tile", encounter)?;
    inspect_events(clients, client).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    // Global Behemoth has sustained physical attacks and no damaging fields.
    // https://tibia.fandom.com/wiki/Behemoth
    let attacker_ref =
        parse_spawned_entity(&request_spawn(session, "oteryn:creature.behemoth".into()).await?)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=P12b eligibility-loss creature=behemoth attacker={attacker_ref:?} position={encounter:?}"
    ));
    let deadline = tokio::time::Instant::now() + DEATH_OBSERVATION_LIMIT;
    let mut damaged_by_attacker = false;
    let mut seen_attacker = false;
    loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        if let Some(entities) = client.world_entities()
            && entities.get(&attacker_ref).is_some()
        {
            harness_support::exact_visible_actor(entities.iter(), attacker_ref, "Behemoth")?;
            seen_attacker = true;
        }
        for event in inspect_events(clients, client).await? {
            if let oteryn_dev_client::SessionEvent::AnalyserAttributedFacts(delta) = event {
                for fact in delta.value {
                    if matches!(fact.fact, AnalyserFact::DamageInput { .. }) {
                        expect(
                            fact.attacker == Some(attacker_ref),
                            "death-attacker",
                            fact.attacker,
                        )?;
                        damaged_by_attacker = true;
                    }
                }
            }
        }
        let position = tile(client.world_spatial().actor_position)?;
        if seen_attacker && damaged_by_attacker && position == TUTORIAL_TEMPLE {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "P12b eligibility loss did not respawn: attacker_visible={seen_attacker} attacker_damage={damaged_by_attacker} position={position:?}"
            )
            .into());
        }
    }

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let receipts = sqlx::query(
        "SELECT death_occurrence_id::text AS id, level_before, level_after,
                experience_before, experience_after, committed_at,
                death_spatial_position, respawn_position
         FROM game_character_death_receipts
         WHERE character_id=encode($1,'hex')::uuid
           AND death_world_id=encode($2,'hex')::uuid
           AND death_channel_id=encode($3,'hex')::uuid
         ORDER BY committed_at DESC, death_occurrence_id DESC LIMIT 2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .fetch_all(&mut database)
    .await?;
    let [receipt] = receipts.as_slice() else {
        return Err(format!(
            "P12b expected exactly one death receipt, got {}",
            receipts.len()
        )
        .into());
    };
    use sqlx::Row;
    let progression: (i64, i64, i64, i64) = (
        receipt.try_get("level_before")?,
        receipt.try_get("level_after")?,
        receipt.try_get("experience_before")?,
        receipt.try_get("experience_after")?,
    );
    expect(
        progression == (2, 1, 100, 0),
        "eligibility-loss-receipt",
        progression,
    )?;
    let death_position: Vec<u8> = receipt.try_get("death_spatial_position")?;
    let respawn: Vec<u8> = receipt.try_get("respawn_position")?;
    expect(
        death_position == death_cell(encounter) && respawn == death_cell(TUTORIAL_TEMPLE),
        "eligibility-loss-positions",
        (&death_position, &respawn),
    )?;
    let id: String = receipt.try_get("id")?;
    let committed_at: i64 = receipt.try_get("committed_at")?;
    evidence(&format!(
        "P12b death-receipt id={id} committed_at={committed_at} position={encounter:?} respawn={TUTORIAL_TEMPLE:?}"
    ));
    expect_account_levels(clients, &[1, 499]).await?;
    verdict::Harness::global().progress("badge-death-committed");
    let combat_deadline = tokio::time::Instant::now() + COMBAT_CLEAR_LIMIT;
    while !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        if tokio::time::Instant::now() >= combat_deadline {
            return Err("P12b combat lock did not clear after leaving the Behemoth".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        inspect_events(clients, client).await?;
    }
    evidence(&format!(
        "P12b combat-cleared sequence={}",
        client.last_server_sequence()
    ));
    verdict::Harness::global().progress("badge-combat-cleared");
    Ok(())
}

// The original packet account exercises Global Fledgeling Hero (badge 1).
// The dedicated fresh account remains the independent level-sum fixture.
async fn age_award(scope: &SeamClients<'_>) -> TestResult {
    let clients = &SeamClients {
        accounts: &scope.accounts[1..2],
        characters: &scope.characters[1..2],
        ..*scope
    };
    evidence(&format!(
        "FIXTURE row=P12b aged-account={}",
        clients.accounts[0]
    ));
    let before = stored_badges(clients).await?;
    expect(before.is_empty(), "age-badge-pre-admission", &before)?;

    let before_ms = committed_time_ms(clients).await?;
    let client_capture = oteryn_dev_client::WireCapture::default();
    let mut client = connect_badge_character(clients, 0xc4, Some(client_capture.clone())).await?;
    let session = client.join_snapshot().game_session_id;
    // Read once before any Cyclopedia command can grant a missing badge.
    let awarded = stored_badges(clients).await?;
    let after_ms = committed_time_ms(clients).await?;
    expect(
        matches!(awarded.as_slice(), [(1, at)] if (before_ms..=after_ms).contains(at)),
        "fledgeling-hero-login-award-before-query",
        &awarded,
    )?;
    let reply = reply_badges(clients, &mut client, Some(("p12b-age.bin", &client_capture))).await?;
    expect(reply == [1], "fledgeling-hero-wire", &reply)?;
    let after_request = stored_badges(clients).await?;
    expect(
        after_request == awarded,
        "fledgeling-hero-query-preserves-award",
        &after_request,
    )?;
    logout(clients, &mut client).await?;
    let offline = stored_badges(clients).await?;
    expect(offline == awarded, "age-badge-after-logout", &offline)?;

    let mut fresh = connect_badge_character(clients, 0xc5, None).await?;
    expect(
        fresh.join_snapshot().game_session_id != session,
        "age-badge-fresh-session",
        fresh.join_snapshot().game_session_id,
    )?;
    let admitted = stored_badges(clients).await?;
    expect(admitted == awarded, "age-badge-before-refresh", &admitted)?;
    let again = reply_badges(clients, &mut fresh, None).await?;
    expect(again == [1], "fledgeling-hero-relog-wire", &again)?;
    let retained = stored_badges(clients).await?;
    expect(
        retained == awarded,
        "fledgeling-hero-relog-storage",
        &retained,
    )?;
    logout(clients, &mut fresh).await
}

async fn journey(scope: &SeamClients<'_>) -> TestResult<Verdict> {
    age_award(scope).await?;
    evidence("FIXTURE row=P12b account=NODE_BOOT_P12B_ACCOUNT characters=Badge-Knight,Badge-Peer");
    let fixture = character_prep::dedicated_named_character(
        scope,
        "NODE_BOOT_P12B_ACCOUNT",
        Some("Badge Knight"),
    )
    .await?;
    let peer = character_prep::dedicated_named_character(
        scope,
        "NODE_BOOT_P12B_ACCOUNT",
        Some("Badge Peer"),
    )
    .await?;
    let peer_clients = &peer.clients(scope);
    let clients = &fixture.clients(scope);
    let account = crate::node::uuid_bytes(&clients.accounts[0]).ok_or("invalid q_p12b account")?;
    let mut timestamp = [0; 8];
    timestamp[2..].copy_from_slice(&account[..6]);
    let created_ms = u64::from_be_bytes(timestamp);
    let now_ms = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis(),
    )?;
    expect(
        now_ms
            .checked_sub(created_ms)
            .is_some_and(|age| age < 86_400_000),
        "fresh-account",
        (created_ms, now_ms),
    )?;

    let before = stored_badges(clients).await?;
    expect(before.is_empty(), "badge-pre-admission", &before)?;
    let mut peer_at_birth = connect_badge_character(peer_clients, 0xc0, None).await?;
    logout(peer_clients, &mut peer_at_birth).await?;
    let mut client = connect_badge_character(clients, 0xc1, None).await?;
    let unqualified = reply_badges(clients, &mut client, None).await?;
    expect(
        unqualified.is_empty(),
        "unqualified-badge-reply",
        &unqualified,
    )?;
    let unqualified_stored = stored_badges(clients).await?;
    expect(
        unqualified_stored.is_empty(),
        "unqualified-badge-storage",
        &unqualified_stored,
    )?;

    character_prep::declare_seeded(
        "P12b.full",
        "knight-level-499,knight-peer-level-2",
        "Cyclopedia level-sum badge",
    );
    seed_level(clients, &client, "p12b-knight", (499, 2_046_099_400)).await?;
    expect_account_levels(clients, &[1, 499]).await?;
    let boundary = reply_badges(clients, &mut client, None).await?;
    expect(boundary.is_empty(), "level-sum-500-reply", &boundary)?;
    let boundary_rows = stored_badges(clients).await?;
    expect(
        boundary_rows.is_empty(),
        "level-sum-500-storage",
        &boundary_rows,
    )?;
    logout(clients, &mut client).await?;

    let client_capture = oteryn_dev_client::WireCapture::default();
    let mut client = connect_badge_character(peer_clients, 0xc3, Some(client_capture.clone())).await?;
    let session = client.join_snapshot().game_session_id;
    seed_level(peer_clients, &client, "p12b-peer", (2, 100)).await?;
    expect_account_levels(peer_clients, &[2, 499]).await?;
    let knight_clients = clients;
    let clients = peer_clients;
    let before_award = stored_badges(clients).await?;
    expect(before_award.is_empty(), "badge-pre-request", &before_award)?;

    let before_ms = committed_time_ms(clients).await?;
    let reply = reply_badges(clients, &mut client, Some(("p12b-earned.bin", &client_capture))).await?;
    expect(
        reply == EXPECTED_BADGES,
        "qualifying-badges-granted",
        &reply,
    )?;
    let awarded = stored_badges(clients).await?;
    let after_ms = committed_time_ms(clients).await?;
    expect(
        matches!(awarded.as_slice(), [(9, at)] if (before_ms..=after_ms).contains(at)),
        "reply-vs-durable",
        &awarded,
    )?;
    logout(clients, &mut client).await?;
    let offline = stored_badges(clients).await?;
    expect(
        offline == awarded,
        "durable-before-relog",
        (&awarded, &offline),
    )?;

    let mut fresh = connect_badge_character(clients, 0xc2, None).await?;
    expect(
        fresh.join_snapshot().game_session_id != session,
        "fresh-session",
        fresh.join_snapshot().game_session_id,
    )?;
    let admitted = stored_badges(clients).await?;
    expect(
        admitted == awarded,
        "durable-after-admission",
        (&awarded, &admitted),
    )?;
    let again = reply_badges(clients, &mut fresh, None).await?;
    expect(again == EXPECTED_BADGES, "reply-after-relog", &again)?;
    let reread = stored_badges(clients).await?;
    expect(
        reread == awarded,
        "durable-after-relog",
        (&awarded, &reread),
    )?;
    lose_eligibility(clients, &mut fresh).await?;
    let below_threshold = reply_badges(clients, &mut fresh, None).await?;
    expect(
        below_threshold == EXPECTED_BADGES,
        "permanent-badge-after-level-loss",
        &below_threshold,
    )?;
    let retained = stored_badges(clients).await?;
    expect(
        retained == awarded,
        "original-badge-after-level-loss",
        (&awarded, &retained),
    )?;
    logout(clients, &mut fresh).await?;
    let released = stored_badges(clients).await?;
    expect(
        released == awarded,
        "durable-after-final-logout",
        (&awarded, &released),
    )?;
    let before_peer_relog = durable_inventory(clients).await?;
    let fresh_peer_capture = oteryn_dev_client::WireCapture::default();
    let mut fresh_peer = connect_badge_character(clients, 0xc7, Some(fresh_peer_capture.clone())).await?;
    expect(
        fresh_peer.join_snapshot().game_session_id != fresh.join_snapshot().game_session_id,
        "post-loss-fresh-peer",
        fresh_peer.join_snapshot().game_session_id,
    )?;
    expect_account_levels(clients, &[1, 499]).await?;
    let position = tile(fresh_peer.world_spatial().actor_position)?;
    expect(
        position == TUTORIAL_TEMPLE,
        "post-loss-relog-temple",
        position,
    )?;
    let admitted_badges = stored_badges(clients).await?;
    expect(
        admitted_badges == awarded,
        "post-loss-relog-storage-before-query",
        (&awarded, &admitted_badges),
    )?;
    let after_loss_relog =
        reply_badges(clients, &mut fresh_peer, Some(("p12b-after-loss.bin", &fresh_peer_capture))).await?;
    expect(
        after_loss_relog == EXPECTED_BADGES,
        "post-loss-relog-badges",
        &after_loss_relog,
    )?;
    expect(
        stored_badges(clients).await? == awarded,
        "post-loss-relog-storage",
        &awarded,
    )?;
    expect(
        durable_inventory(clients).await? == before_peer_relog,
        "post-loss-relog-item-custody",
        &before_peer_relog,
    )?;
    assert_peer_progression_after_loss(clients, &mut fresh_peer).await?;
    logout(clients, &mut fresh_peer).await?;

    expect(
        knight_clients.accounts[0] == clients.accounts[0]
            && knight_clients.characters[0] != clients.characters[0],
        "cross-character-account-binding",
        &knight_clients.characters[0],
    )?;
    let knight_capture = oteryn_dev_client::WireCapture::default();
    let mut knight = connect_badge_character(knight_clients, 0xc6, Some(knight_capture.clone())).await?;
    let before_knight_request = stored_badges(knight_clients).await?;
    expect(
        before_knight_request == awarded,
        "knight-original-award",
        &before_knight_request,
    )?;
    let knight_reply = reply_badges(
        knight_clients,
        &mut knight,
        Some(("p12b-cross-character.bin", &knight_capture)),
    )
    .await?;
    expect(
        knight_reply == EXPECTED_BADGES,
        "same-account-knight-wire",
        &knight_reply,
    )?;
    let after_knight_request = stored_badges(knight_clients).await?;
    expect(
        after_knight_request == awarded,
        "knight-retained-original-award",
        &after_knight_request,
    )?;
    logout(knight_clients, &mut knight).await?;
    Ok((
        "PASS",
        format!(
            "fledgeling-hero=1;badges={reply:?};account-levels=499+2;level-sum-500-empty;pre-state-empty;original-awards-survive-relog-and-level-loss;knight-badge=9"
        ),
    ))
}

type Verdict = (&'static str, String);

pub(super) async fn run_packet(clients: &SeamClients<'_>, full: bool) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(JOURNEY_LIMIT, verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok((status, detail))) => (status, token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    if full {
        evidence(&format!(
            "e2e_all scenario=P12b.full status={status} seconds={:.3} evidence={detail}",
            started.elapsed().as_secs_f64()
        ));
    }
    if status == "PASS" {
        evidence("e2e_capture scenario=P12b.client status=CAPTURED");
    } else {
        evidence(&format!(
            "e2e_all scenario=P12b.client status=FAIL evidence={detail}"
        ));
    }
}

/// One evidence token: no whitespace, bounded length.
fn token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=<>,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .take(240)
        .collect()
}

fn expect(ok: bool, step: &str, observed: impl std::fmt::Debug) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}

async fn logout(clients: &SeamClients<'_>, client: &mut DevClientSession) -> TestResult {
    let before = durable_inventory(clients).await?;
    harness_support::asserted_logout(client, clients.url).await?;
    inspect_events(clients, client).await?;
    let after = durable_inventory(clients).await?;
    expect(after == before, "logout-item-custody", (&before, &after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_no_whitespace_and_is_bounded() {
        let value = token(&format!("step=a b\tc\n{}", "x".repeat(400)));
        assert!(!value.contains(char::is_whitespace));
        assert!(value.len() <= 240);
        assert!(value.starts_with("step=a-b-c-"));
    }
}
