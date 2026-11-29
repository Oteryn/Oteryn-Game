//! G10: Cyclopedia titles, analyser, boss tracker and minimap markers.
//! Live title selection, analyser currency lookup, native minimap replay, and a lever-earned cooldown.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_encounter as boss;
use oteryn_dev_client::client_runtime::character_info_panel as info;
use oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse;

const ANALYSER_CAPABILITY: u32 = 10;
// Global: https://tibia.fandom.com/wiki/Cyclopedia#Titles
const TROLLTRASHER: u8 = 42;
const EXALTED: u8 = 25;
const MARKER_TEST: &str = "bevy_shell::game_ui::minimap::tests::e2e_g10::g10_replays_live_admissions_and_persists_exact_marker";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut replay_passed = false;
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(clients, &mut replay_passed)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "server-and-live-minimap-replay".to_owned()),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    if !replay_passed {
        evidence(&format!(
            "e2e_all scenario=G10.client status=FAIL seconds={:.3} evidence=replay-incomplete:{detail}",
            started.elapsed().as_secs_f64()
        ));
    }
    evidence(&format!(
        "e2e_all scenario=G10.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn send(
    client: &mut DevClientSession,
    operation: info::CharacterInfoOperation,
) -> TestResult<ServerMechanicResponse> {
    command(
        client,
        info::CAPABILITY_CHARACTER_INFO_V1,
        info::COMMAND_TYPE_CHARACTER_INFO,
        &info::encode_operation(operation),
    )
    .await
}

async fn command(
    client: &mut DevClientSession,
    capability: u32,
    kind: u32,
    payload: &[u8],
) -> TestResult<ServerMechanicResponse> {
    let reply = client
        .session_mut()
        .gated_command(capability, kind, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G10_REFUSAL kind={kind} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    Ok(reply)
}

/// The earned title ids and the selected id of a QuerySelf reply.
fn titles(operation: info::CharacterInfoOperation, bytes: &[u8]) -> TestResult<(Vec<u8>, u8)> {
    info::result_text(operation, bytes).ok_or("step=query;observed=malformed-client-reply")?;
    // Global: https://tibia.fandom.com/wiki/Experience_Table
    if bytes[1..9] != 50i64.to_le_bytes()
        || bytes[9..17] != 1_847_300i64.to_le_bytes()
        || bytes[65..69] != [0; 4]
    {
        return Err("step=query;observed=unexpected-level-experience-or-history".into());
    }
    let count = usize::from(bytes[69]);
    Ok((bytes[70..70 + count].to_vec(), bytes[70 + count]))
}

fn selection_ack(operation: info::CharacterInfoOperation, bytes: &[u8]) -> TestResult {
    info::result_text(operation, bytes).ok_or("step=select;observed=malformed-client-reply")?;
    if bytes[1..] != 1u64.to_le_bytes() {
        return Err("step=select;observed=unexpected-initial-selection-revision".into());
    }
    Ok(())
}

async fn query(client: &mut DevClientSession) -> TestResult<(Vec<u8>, u8)> {
    let page = info::PageRequest::new(0, 1).ok_or("step=query;observed=page")?;
    let operation = info::CharacterInfoOperation::QuerySelf(page);
    let reply = send(client, operation).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=query;observed={:?}", reply.status).into());
    }
    titles(operation, &reply.payload)
}

async fn audit_analyser(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::analyser_catalogue as wire;
    let index = provisioning::item_index()?;
    // Global currency denominations: https://tibia.fandom.com/wiki/Currency
    let expected = [
        (3031, "gold coin", 1),
        (3043, "crystal coin", 10_000),
        (3035, "platinum coin", 100),
        (2854, "backpack", 0),
    ]
    .into_iter()
    .map(|(id, name, worth)| -> TestResult<wire::ItemInfo> {
        Ok(wire::ItemInfo {
            item_type: provisioning::item_reference(&index, id)?.get(),
            name: name.into(),
            coin_worth: worth,
        })
    })
    .collect::<TestResult<Vec<_>>>()?;
    let requested: Vec<_> = expected.iter().map(|entry| entry.item_type).collect();
    let reply = command(
        client,
        ANALYSER_CAPABILITY,
        wire::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
        &wire::encode_request(&requested)?,
    )
    .await?;
    if reply.status != CommandStatus::Accepted || wire::decode_reply(&reply.payload)? != expected {
        return Err(format!("step=analyser;observed={reply:?};expected={expected:?}").into());
    }
    Ok(())
}

async fn cooldown_snapshot(client: &mut DevClientSession) -> TestResult<boss::Snapshot> {
    let query = boss::query_taints("").ok_or("step=cooldowns;observed=encoder")?;
    let reply = command(client, query.capability, query.kind, &query.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=cooldowns;observed={reply:?}").into());
    }
    boss::decode(&reply.payload).ok_or_else(|| "step=cooldowns;observed=malformed".into())
}

async fn boss_catalogue(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::boss_encounter as wire;
    // Global: https://tibia.fandom.com/wiki/Grand_Master_Oberon
    // Global: https://tibia.fandom.com/wiki/Bosstiary/Categories
    let mut query = wire::catalogue::Query {
        after: 0,
        category: 2,
        search: "Grand Master Oberon".into(),
    };
    let mut found = false;
    // The cursor advances over scanned records, even when the filter produces no matches.
    loop {
        let payload = query
            .encode()
            .ok_or("step=boss-catalogue;observed=encoder")?;
        let reply = command(
            client,
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::COMMAND_TYPE_BOSS_COOLDOWNS,
            &payload,
        )
        .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("step=boss-catalogue;observed={reply:?}").into());
        }
        let page = wire::catalogue::Page::decode(&reply.payload)
            .ok_or("step=boss-catalogue;observed=malformed-page")?;
        if page.points != 0 {
            return Err(format!("step=boss-catalogue;observed=points-{}", page.points).into());
        }
        for entry in page.entries {
            if found
                || entry.key != "oteryn:creature.grand_master_oberon"
                || entry.name != "Grand Master Oberon"
                || entry.category != 2
                || entry.kills != 0
                || entry.thresholds != [5, 20, 60]
                || entry.points != [10, 40, 100]
                || entry.look == 0
                || entry.object
            {
                return Err(format!("step=boss-catalogue;observed={entry:?}").into());
            }
            found = true;
        }
        match page.next {
            Some(next) if next.checked_sub(query.after) == Some(64) => query.after = next,
            Some(next) => {
                return Err(
                    format!("step=boss-catalogue;observed=invalid-scan-cursor-{next}").into(),
                );
            }
            None if found => return Ok(()),
            None => return Err("step=boss-catalogue;observed=missing-grand-master-oberon".into()),
        }
    }
}

// Sugar Daddy's Global cooldown is two hours: https://tibia.fandom.com/wiki/Sugar_Daddy
const COOLDOWN_BOSS: &str = "oteryn:boss.sugar_daddy";
const COOLDOWN_MS: i64 = 2 * 60 * 60 * 1000;

async fn boss_cooldown_journey(clients: &SeamClients<'_>, carried: &[CarriedItem]) -> TestResult {
    use oteryn_protocol_oteryn::{activity_scope::ActivityScope, boss_encounter as wire};

    // Source lever staging tile. Only placement is arranged. The wire lever earns the cooldown.
    const LEVER: ActorPosition = ActorPosition {
        x: 33339,
        y: 32221,
        floor: 9,
    };
    const ENTRY: ActorPosition = ActorPosition {
        x: 33372,
        y: 32234,
        floor: 9,
    };
    let character = clients.characters[0].as_slice();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=G10.full character={} boss={COOLDOWN_BOSS} tile={LEVER:?}",
        uuid_text(&clients.characters[0])
    ));
    let placed = sqlx::query(
        "UPDATE game_character_last_positions SET tile_x=$2, tile_y=$3, tile_floor=$4
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($5,'hex')::uuid
           AND house_key IS NULL",
    )
    .bind(character)
    .bind(LEVER.x)
    .bind(LEVER.y)
    .bind(-LEVER.floor)
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    if placed.rows_affected() != 1 {
        return Err("step=boss-placement;needed=one-committed-channel-position".into());
    }

    let mut client = connect_character(clients, 0xd3, 0).await?;
    if client.world_spatial().actor_position != LEVER {
        return Err(format!(
            "step=boss-placement;observed={:?}",
            client.world_spatial().actor_position
        )
        .into());
    }
    let before = cooldown_snapshot(&mut client).await?;
    if !before.cooldowns.is_empty() || before.cooldown_next.is_some() {
        return Err(format!("step=boss-cooldown-baseline;observed={before:?}").into());
    }
    let source = client.join_snapshot().game_session_id;
    let payload = wire::encode_boss_key(COOLDOWN_BOSS)
        .map_err(|error| format!("boss lever encoder: {error:?}"))?;
    let reply = command(
        &mut client,
        wire::CAPABILITY_BOSS_ENCOUNTER_V1,
        wire::COMMAND_TYPE_BOSS_LEVER,
        &payload,
    )
    .await?;
    let outcome = wire::decode_boss_activity_reply(&reply.payload)
        .map_err(|error| format!("step=boss-lever;reply={reply:?};decode={error:?}"))?;
    let handoff = match (reply.status, outcome) {
        (CommandStatus::Accepted, wire::BossActivityReply::Accepted { handoff, .. }) => handoff,
        (status, outcome) => {
            return Err(format!(
                "step=boss-lever;command_id={};server_sequence={};status={status:?};outcome={outcome:?}",
                reply.command_id, reply.server_sequence
            ).into());
        }
    };
    if client.join_snapshot().game_session_id != source {
        return Err("step=boss-lever;observed=handoff-before-reply".into());
    }
    let limit = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.join_snapshot().game_session_id == source {
        if tokio::time::Instant::now() >= limit {
            return Err(format!("step=boss-handoff;missing={handoff:?}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let instance_session = client.join_snapshot().game_session_id;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("step=boss-handoff;missing=activity-scope")?;
    let ActivityScope::Instance { world, instance } = scope.scope else {
        return Err(format!("step=boss-handoff;observed={scope:?}").into());
    };
    if scope.handoff != handoff
        || scope.source_session != *source.as_bytes()
        || scope.session != *instance_session.as_bytes()
        || world != clients.world
        || client.world_spatial().actor_position != ENTRY
    {
        return Err("step=boss-handoff;observed=wrong-session-scope-or-entry-tile".into());
    }

    // Independently read the activity's opening time, never derive it from the cooldown.
    let opened_at: i64 = sqlx::query_scalar(
        "SELECT activity.opened_at
         FROM game_boss_room_activities activity
         JOIN game_boss_room_participants participant USING (admission)
         WHERE activity.admission=encode($1,'hex')::uuid AND activity.instance_id=encode($2,'hex')::uuid
           AND activity.world_id=encode($3,'hex')::uuid AND activity.boss_key=$4
           AND participant.character_id=encode($5,'hex')::uuid
           AND participant.origin_game_session_id=encode($6,'hex')::uuid",
    )
    .bind(handoff.as_slice())
    .bind(instance.as_slice())
    .bind(world.as_slice())
    .bind(COOLDOWN_BOSS)
    .bind(character)
    .bind(source.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    let expires = u64::try_from(
        opened_at
            .checked_add(COOLDOWN_MS)
            .ok_or("boss cooldown overflow")?,
    )?;
    let expected = vec![(COOLDOWN_BOSS.to_owned(), expires)];
    let after = cooldown_snapshot(&mut client).await?;
    if after.cooldowns != expected
        || after.cooldown_next.is_some()
        || !(u64::try_from(opened_at)?..expires).contains(&after.now)
        || after.progress != before.progress
        || after.points != before.points
        || after.progress_next != before.progress_next
        || after.taints != before.taints
    {
        return Err(format!(
            "step=boss-cooldown;opened_at={opened_at};expected={expected:?};observed={after:?}"
        )
        .into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    let mut fresh = connect_character(clients, 0xd4, 0).await?;
    if fresh.join_snapshot().game_session_id == instance_session
        || fresh.join_snapshot().game_session_id == source
    {
        return Err("step=boss-relog;observed=reused-session".into());
    }
    let retained = cooldown_snapshot(&mut fresh).await?;
    let durable: Vec<(String, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT boss_key, available_at, uuid_send(admission) FROM game_character_boss_cooldowns
         WHERE character_id=encode($1,'hex')::uuid ORDER BY boss_key",
    )
    .bind(character)
    .fetch_all(&mut db)
    .await?;
    if durable
        != [(
            COOLDOWN_BOSS.into(),
            i64::try_from(expires)?,
            handoff.to_vec(),
        )]
        || retained.now < after.now
        || retained.now >= expires
        || retained
            != (boss::Snapshot {
                now: retained.now,
                ..after
            })
        || durable_inventory(clients).await? != carried
    {
        return Err(
            format!("step=boss-cooldown-relog;observed={retained:?};durable={durable:?}").into(),
        );
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    evidence(&format!(
        "G10_CHECK boss={COOLDOWN_BOSS} command_id={} server_sequence={} opened_at={opened_at} expires={expires} durable=true",
        reply.command_id, reply.server_sequence
    ));
    Ok(())
}

#[derive(sqlx::FromRow, PartialEq, Eq)]
struct CarriedItem {
    instance: String,
    definition: String,
    quantity: i64,
    location: String,
    stored_item: String,
}

async fn durable_inventory(clients: &SeamClients<'_>) -> TestResult<Vec<CarriedItem>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    // Preserve both slot/location and instance identity, including nested entries.
    Ok(sqlx::query_as(
        "WITH RECURSIVE locations AS (
            SELECT item_instance_id, character_id AS owner, NULL::uuid AS parent, to_jsonb(s)::text AS location, false AS inbox
              FROM game_item_container_slots s
            UNION ALL
            SELECT item_instance_id, character_id, NULL::uuid, to_jsonb(s)::text, false
              FROM game_character_equipment_slots s
            UNION ALL
            SELECT item_instance_id, character_id, NULL::uuid, to_jsonb(s)::text, true
              FROM game_item_character_inbox_locations s WHERE world_id=encode($2,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, NULL::uuid, parent_item_instance_id, to_jsonb(s)::text, false
              FROM game_item_container_entries s
            UNION ALL
            SELECT item_instance_id, NULL::uuid, parent_item_instance_id, to_jsonb(s)::text, false
              FROM game_item_nested_entries s
          ), carried(item_instance_id, location) AS (
            SELECT item_instance_id, location FROM locations l
              JOIN game_item_instances i USING (item_instance_id)
              WHERE owner=encode($1,'hex')::uuid
                AND (NOT inbox OR i.definition_production_key='oteryn:item.tibia.i23721')
            UNION
            SELECT l.item_instance_id, l.location FROM carried c
              JOIN locations l ON l.parent=c.item_instance_id
          )
          SELECT i.item_instance_id::text AS instance, i.definition_production_key AS definition,
                 i.quantity::bigint AS quantity, c.location, to_jsonb(i)::text AS stored_item
            FROM carried c JOIN game_item_instances i USING (item_instance_id)
            WHERE i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1
            ORDER BY i.item_instance_id, c.location LIMIT 501",
    )
    .bind(clients.characters[0].as_slice()).bind(clients.world.as_slice()).fetch_all(&mut db).await?)
}

fn carried_weight(items: &[CarriedItem]) -> TestResult<u64> {
    if items.len() == 501
        || items
            .windows(2)
            .any(|pair| pair[0].instance == pair[1].instance)
    {
        return Err("step=inventory-baseline;observed=oversize-tree-or-duplicate-instance".into());
    }
    // Global item weights in centi-oz from the corresponding Tibia Wiki pages.
    // Scorcher and the lit starter torch use the documented starter presentation weights.
    let mut carried = 0;
    for item in items {
        let unit = match item.definition.as_str() {
            "oteryn:item.tibia.i21348" => 1500, // Scorcher
            "oteryn:item.tibia.i21351" => 210,  // Light Stone Shower Rune
            "oteryn:item.tibia.i21400" => 1400, // Spellbook of the Novice
            "oteryn:item.tibia.i266" | "oteryn:item.tibia.i268" => 270, // Health and Mana Potion
            "oteryn:item.tibia.i2854" => 1800,  // Backpack
            "oteryn:item.tibia.i3003" => 1800,  // Rope
            "oteryn:item.tibia.i3031" => 1,     // Gold Coin
            "oteryn:item.tibia.i3276" => 3500,  // Hatchet
            "oteryn:item.tibia.i3355" => 2200,  // Leather Helmet
            "oteryn:item.tibia.i34017" => 500,  // Torch
            "oteryn:item.tibia.i3457" => 3500,  // Shovel
            "oteryn:item.tibia.i3552" => 900,   // Leather Boots
            "oteryn:item.tibia.i3559" => 1800,  // Leather Legs
            "oteryn:item.tibia.i3561" => 2400,  // Jacket
            "oteryn:item.tibia.i3578" => 520,   // Fish
            "oteryn:item.tibia.i23721" => 0,    // Only the contents of the inbox pouch contribute
            key => {
                return Err(
                    format!("step=inventory-baseline;observed=unqualified-item-{key}").into(),
                );
            }
        };
        let count = u64::try_from(item.quantity)?;
        carried += unit * count;
    }
    Ok(carried)
}

fn observe_read_only_events(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    use oteryn_dev_client::native_session::SessionEvent;
    for event in client.take_events() {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("step=collateral;observed={event:?}").into());
            }
            _ => {}
        }
    }
    capacity.require_initial()
}

async fn durable_titles(clients: &SeamClients<'_>, earned: &[u8], selected: u8) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let ids: Vec<i16> = sqlx::query_scalar(
        "SELECT title FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid ORDER BY title",
    )
    .bind(clients.characters[0].as_slice()).fetch_all(&mut db).await?;
    let selection: Option<(Option<i16>, i64)> = sqlx::query_as(
        "SELECT title,revision FROM game_character_title_selection WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice()).fetch_optional(&mut db).await?;
    let expected_ids: Vec<_> = earned.iter().copied().map(i16::from).collect();
    if ids != expected_ids || selection != Some((Some(i16::from(selected)), 1)) {
        return Err(format!("step=durable-title;observed={ids:?}/{selection:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, replay_passed: &mut bool) -> TestResult {
    let root = std::path::PathBuf::from(
        std::env::var_os("NODE_BOOT_G10_REPLAY_DIR")
            .ok_or("step=minimap;needed=fresh-replay-directory")?,
    );
    std::fs::create_dir(&root)?;
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_G10_ACCOUNT").await?;
    let clients = &identity.clients(clients);

    let mut setup = connect_character(clients, 0xd0, 0).await?;
    let setup_session = setup.join_snapshot().game_session_id;
    evidence(&format!(
        "FIXTURE row=G10.full character={} session={setup_session:?} profile=g10-title vocation=sorcerer level=50",
        uuid_text(&clients.characters[0]),
    ));
    request_fixture_control(
        uuid_text(setup_session.as_bytes()),
        "--profile",
        "g10-title".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut setup, clients.url).await?;
    drop(setup);
    let carried = durable_inventory(clients).await?;
    if carried.is_empty() {
        return Err("step=inventory-baseline;observed=no-committed-items".into());
    }
    let weight = carried_weight(&carried)?;
    // G10's local Newhaven build applies the 200 oz base offset to Global's level-50 formula.
    const ADMISSION_CAPACITY: u64 = 109_000;
    let mut first_frames = Vec::new();
    let mut client = connect_character_recording(clients, 0xd1, 0, Some(&mut first_frames)).await?;
    let first_sequence = client.session_mut().last_server_sequence();
    let session = client.join_snapshot().game_session_id;
    let mut capacity = harness_support::capacity_baseline(
        client.selected_capabilities(),
        ADMISSION_CAPACITY,
        weight,
        first_sequence,
    )?;
    if setup_session == session {
        return Err("step=admission;observed=reused-setup-session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    // Level-50 Sorcerer maxima from https://tibia.fandom.com/wiki/Formulae.
    const HEALTH: u32 = 395;
    const MANA: u32 = 1350;
    if level != 50
        || !client
            .actor_vitals()
            .is_some_and(|vitals| vitals.max_health == HEALTH && vitals.max_mana == MANA)
    {
        return Err(format!("step=fixture;observed=level-{level}-or-vitals-mismatch").into());
    }
    if !client
        .selected_capabilities()
        .contains(&ANALYSER_CAPABILITY)
    {
        return Err("step=admission;needed:analyser-capability-10-selected".into());
    }
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("step=admission;observed=no-inventory")?;
    let containers = client.session_mut().container_views().cloned();
    let open = client.open_container().cloned();
    let (earned, before) = query(&mut client).await?;
    let title = info::CharacterTitle::Trolltrasher;
    let chosen = TROLLTRASHER;
    if title.id() != chosen
        || title.name() != "Trolltrasher"
        || !earned.contains(&chosen)
        || earned.windows(2).any(|ids| ids[0] >= ids[1])
        || before != 0
    {
        return Err(
            format!("step=select-prestate;observed=earned-{earned:?}-selected-{before}").into(),
        );
    }
    evidence("G10_CHECK fixture-level-50-derived-vitals-and-earned-trolltrasher");
    let select_operation = info::CharacterInfoOperation::Select(Some(title));
    let select = send(&mut client, select_operation).await?;
    if select.status != CommandStatus::Accepted {
        return Err(format!("step=select;observed={:?}", select.status).into());
    }
    selection_ack(select_operation, &select.payload)?;
    if query(&mut client).await? != (earned.clone(), chosen) {
        return Err("step=select-delta;observed=incorrect-title-state".into());
    }
    let unearned = info::CharacterTitle::Exalted;
    if unearned.id() != EXALTED || unearned.name() != "Exalted" || earned.contains(&EXALTED) {
        return Err("step=refuse-prestate;observed=exalted-already-earned".into());
    }
    let refused = send(
        &mut client,
        info::CharacterInfoOperation::Select(Some(unearned)),
    )
    .await?;
    if refused.status != CommandStatus::Rejected
        || refused.payload != info::TITLE_NOT_EARNED_REFUSAL
    {
        return Err(format!("step=refuse;needed=title-not-earned;observed={refused:?}").into());
    }
    evidence(&format!(
        "G10_CHECK refusal=title-not-earned command_id={} server_sequence={}",
        refused.command_id, refused.server_sequence
    ));
    if query(&mut client).await? != (earned.clone(), chosen) {
        return Err("step=refusal-state;observed=title-state-changed".into());
    }
    durable_titles(clients, &earned, chosen).await?;
    audit_analyser(&mut client).await?;
    boss_catalogue(&mut client).await?;
    let boss_before = cooldown_snapshot(&mut client).await?;
    if boss_before.points != 0
        || !boss_before.cooldowns.is_empty()
        || !boss_before.progress.is_empty()
        || boss_before.cooldown_next.is_some()
        || boss_before.progress_next.is_some()
        || boss_before.taints
            != Some(boss::Taints {
                soul_war: 0,
                rotten_blood: 0,
                rotten_blood_flags: 0,
                rotten_blood_final: false,
            })
    {
        return Err(format!("step=boss-fresh;observed={boss_before:?}").into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&inventory)
        || client.open_container() != open.as_ref()
        || client.session_mut().container_views() != containers.as_ref()
    {
        return Err("step=logout;observed=inventory-or-container-change".into());
    }
    observe_read_only_events(&mut client, &mut capacity)?;
    drop(client);
    let mut second_frames = Vec::new();
    let mut again = connect_character_recording(clients, 0xd2, 0, Some(&mut second_frames)).await?;
    let second_sequence = again.session_mut().last_server_sequence();
    let mut relog_capacity = harness_support::capacity_baseline(
        again.selected_capabilities(),
        ADMISSION_CAPACITY,
        weight,
        second_sequence,
    )?;
    if durable_inventory(clients).await? != carried {
        return Err("step=relog;observed=committed-item-tree-changed".into());
    }
    let relog_inventory = again
        .inventory()
        .cloned()
        .ok_or("step=relog;observed=no-inventory")?;
    let relog_containers = again.session_mut().container_views().cloned();
    let relog_open = again.open_container().cloned();
    let second_session = again.join_snapshot().game_session_id;
    if again.join_snapshot().game_session_id == session {
        return Err("step=persist;observed=reused-session".into());
    }
    if query(&mut again).await? != (earned.clone(), chosen) {
        return Err("step=persist;observed=earned-or-selected-title-state-changed".into());
    }
    durable_titles(clients, &earned, chosen).await?;
    let boss_after = cooldown_snapshot(&mut again).await?;
    if boss_after.now < boss_before.now
        || boss_after
            != (boss::Snapshot {
                now: boss_after.now,
                ..boss_before
            })
    {
        return Err(format!("step=boss-relog;observed={boss_after:?}").into());
    }
    harness_support::asserted_logout(&mut again, clients.url).await?;
    if again.inventory() != Some(&relog_inventory)
        || again.open_container() != relog_open.as_ref()
        || again.session_mut().container_views() != relog_containers.as_ref()
    {
        return Err("step=relog-logout;observed=inventory-or-container-change".into());
    }
    observe_read_only_events(&mut again, &mut relog_capacity)?;
    use sha2::{Digest, Sha256};
    let mut digests = Vec::new();
    for (name, frames) in [
        ("entry.frames", first_frames),
        ("relog.frames", second_frames),
    ] {
        let mut digest = Sha256::new();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?;
        for frame in frames {
            let length = oteryn_protocol_oteryn::FrameLength::new(u32::try_from(frame.len())?)?;
            let prefix = length.to_prefix();
            digest.update(prefix);
            digest.update(&frame);
            file.write_all(&prefix)?;
            file.write_all(&frame)?;
        }
        digests.push(
            digest
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        );
    }
    let [entry_digest, relog_digest] = digests.as_slice() else {
        return Err("step=minimap;needed=two-capture-digests".into());
    };
    let executable = std::env::var_os("NODE_BOOT_G10_REPLAY_BIN")
        .ok_or("step=minimap;needed=native-client-replay-binary")?;
    let child = tokio::process::Command::new(executable)
        .args([
            MARKER_TEST,
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("G10_REPLAY_DIR", &root)
        .env("G10_REPLAY_ENTRY_SHA256", entry_digest)
        .env("G10_REPLAY_RELOG_SHA256", relog_digest)
        .env("G10_REPLAY_CHARACTER", uuid_text(&clients.characters[0]))
        .env("G10_REPLAY_WORLD", uuid_text(&clients.world))
        .env("G10_REPLAY_ENTRY_SESSION", uuid_text(session.as_bytes()))
        .env("G10_REPLAY_ENTRY_SEQUENCE", first_sequence.to_string())
        .env(
            "G10_REPLAY_RELOG_SESSION",
            uuid_text(second_session.as_bytes()),
        )
        .env("G10_REPLAY_RELOG_SEQUENCE", second_sequence.to_string())
        .kill_on_drop(true)
        .output()
        .await?;
    let stdout = String::from_utf8(child.stdout)?;
    let marker_prefix = format!("test {MARKER_TEST} ... ");
    let checks: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix(&marker_prefix))
        .filter(|line| line.starts_with("G10_MINIMAP_REPLAY "))
        .collect();
    std::fs::write(
        root.join("replay.log"),
        format!(
            "{stdout}
{}",
            String::from_utf8_lossy(&child.stderr)
        ),
    )?;
    if !child.status.success()
        || checks.len() != 1
        || !stdout
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
    {
        return Err(format!(
            "step=minimap;observed=replay-failed;stdout={stdout};stderr={}",
            String::from_utf8_lossy(&child.stderr)
        )
        .into());
    }
    evidence(checks[0]);
    evidence(&format!(
        "G10_CAPTURE entry_sha256={entry_digest} relog_sha256={relog_digest}"
    ));
    evidence(&format!(
        "e2e_all scenario=G10.client status=PASS capture={} replay={MARKER_TEST}",
        root.display()
    ));
    *replay_passed = true;
    boss_cooldown_journey(clients, &carried).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_rejects_truncated_duplicate_unknown_and_unearned_selected_ids() {
        let operation = info::CharacterInfoOperation::QuerySelf(info::PageRequest {
            offset: 0,
            limit: 1,
        });
        assert!(titles(operation, &[0; 10]).is_err());
        let mut reply = vec![0u8; 69];
        reply[1..9].copy_from_slice(&50i64.to_le_bytes());
        reply[9..17].copy_from_slice(&1_847_300i64.to_le_bytes());
        reply.extend_from_slice(&[1, 7, 7]);
        assert_eq!(titles(operation, &reply).ok(), Some((vec![7], 7)));
        for tail in [&[2, 7, 7, 7][..], &[1, 255, 0], &[1, 7, 8]] {
            reply.truncate(69);
            reply.extend_from_slice(tail);
            assert!(titles(operation, &reply).is_err());
        }
    }

    #[test]
    fn selection_rejects_truncated_mistagged_and_wrong_revision_acknowledgements() {
        let operation =
            info::CharacterInfoOperation::Select(Some(info::CharacterTitle::Trolltrasher));
        let mut reply = vec![3];
        reply.extend_from_slice(&1u64.to_le_bytes());
        assert!(selection_ack(operation, &reply).is_ok());
        assert!(selection_ack(operation, &reply[..8]).is_err());
        reply[0] = 2;
        assert!(selection_ack(operation, &reply).is_err());
        reply[0] = 3;
        reply[1] = 0;
        assert!(selection_ack(operation, &reply).is_err());
    }

    #[test]
    fn evidence_token_has_no_spaces() {
        assert_eq!(token("a\nb"), "a-b");
    }
}
