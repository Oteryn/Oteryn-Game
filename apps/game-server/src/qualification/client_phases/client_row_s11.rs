//! S11 client replay capture: query the real ranking snapshot as an ordinary player and capture
//! the original command and result envelopes, which
//! the native Highscores panel consumes through `apply_result`
//! (`crates/client-ui/src/features/0009-highscores/protocol.rs`).
use super::harness_support::{CapacityAssertions, asserted_logout};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{
    highscores::{self, catalogue, wire},
    server_mechanic::ServerMechanicCommand,
};
use oteryn_protocol_oteryn::{
    FoundationProtocolError, decode_command_result, decode_wire_envelope,
    inventory_capacity::InventoryCapacity,
};

/// This admission negotiates Highscores, its Catalogue and Loyalty extensions,
/// the World's required capabilities, and the client inventory/capacity views.
const S11_CAPABILITIES: &[u32] = &[4, 6, 9, 11, 12, 14, 15, 18, 21, 30, 498, 507, 508];

async fn connect_s11(clients: &SeamClients<'_>, tag: u8) -> TestResult<DevClientSession> {
    let client = connect_character_with_capabilities(clients, tag, 1, S11_CAPABILITIES).await?;
    if client.selected_capabilities() != S11_CAPABILITIES {
        return Err(format!(
            "S11 negotiated an unexpected profile: {:?}",
            client.selected_capabilities()
        )
        .into());
    }
    Ok(client)
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S11 requires a live capture directory")?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&root).join(name))?
        .write_all(bytes)?;
    evidence(&format!(
        "S11_CAPTURE name={name} sha256={}",
        super::client_row_p20::hex(Sha256::digest(bytes).as_slice())
    ));
    Ok(())
}

async fn exchange(
    client: &mut DevClientSession,
    capacity: &mut CapacityAssertions,
    label: &str,
    query: wire::HighscoresQuery,
) -> TestResult<(CommandStatus, u32, Vec<u8>)> {
    let command = if client
        .selected_capabilities()
        .contains(&catalogue::CAPABILITY)
    {
        ServerMechanicCommand {
            capability: catalogue::CAPABILITY,
            command_type: catalogue::COMMAND_QUERY,
            payload: catalogue::encode_query(query, None)
                .map_err(|error| format!("ranking input: {error:?}"))?,
        }
    } else {
        highscores::command(query).map_err(|error| format!("ranking input: {error:?}"))?
    };
    capture_exchange(client, capacity, label, command).await
}

async fn capture_catalogue(
    client: &mut DevClientSession,
    capacity: &mut CapacityAssertions,
    label: &str,
    world: [u8; 16],
) -> TestResult {
    if !client
        .selected_capabilities()
        .contains(&catalogue::CAPABILITY)
    {
        return Err("S11 requires the native Highscores World catalogue route".into());
    }
    let (status, code, payload) = capture_exchange(
        client,
        capacity,
        label,
        ServerMechanicCommand {
            capability: catalogue::CAPABILITY,
            command_type: catalogue::COMMAND_CATALOGUE,
            payload: Vec::new(),
        },
    )
    .await?;
    let entries = catalogue::decode_catalogue(&payload)
        .map_err(|error| format!("S11 World catalogue decode: {error:?}"))?;
    let world = wire::WorldId::decode(&world)?;
    if status != CommandStatus::Accepted
        || code != 0
        || !entries
            .iter()
            .any(|entry| entry.world == world && entry.world_type == catalogue::WorldType::Optional)
    {
        return Err(format!(
            "S11 World catalogue status={status:?} code={code} entries={entries:?}"
        )
        .into());
    }
    Ok(())
}

async fn capture_exchange(
    client: &mut DevClientSession,
    capacity: &mut CapacityAssertions,
    label: &str,
    command: ServerMechanicCommand,
) -> TestResult<(CommandStatus, u32, Vec<u8>)> {
    let exchange = client
        .session_mut()
        .capture_highscores_command(command.capability, command.command_type, &command.payload)
        .await?;
    let request = decode_wire_envelope(&exchange.request_frame)?;
    let response = decode_wire_envelope(&exchange.result_frame)?;
    let result = decode_command_result(response.payload())?;
    let session = uuid_text(exchange.game_session_id.as_bytes());
    if result.status != CommandStatus::Accepted {
        evidence(&format!(
            "S11_REFUSAL step={label} session={session} command_id={} server_sequence={} status={:?} code={}",
            result.command_id,
            response.server_sequence(),
            result.status,
            result.error_code
        ));
    }
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S11 requires a live capture directory")?;
    let wire_proof = serde_json::json!({
        "run": Path::new(&root).file_name().and_then(|name| name.to_str()).ok_or("S11 capture directory has no run name")?,
        "session": session,
        "generation": request.connection_generation(),
        "capabilities": client.selected_capabilities(),
        "request": exchange.request_frame,
        "result": exchange.result_frame,
    });
    capture(
        &format!("s11-{label}-wire.json"),
        &serde_json::to_vec(&wire_proof)?,
    )?;
    check_collateral(client, capacity, label)?;
    capacity.require_admission_publication()?;
    if result.status == CommandStatus::Accepted && result.error_code != 0 {
        return Err(format!(
            "S11 Accepted carried an error code step={label} code={}",
            result.error_code
        )
        .into());
    }
    Ok((result.status, exchange.error_code, result.payload.to_vec()))
}

fn check_collateral(
    client: &mut DevClientSession,
    capacity: &mut CapacityAssertions,
    step: &str,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &event {
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
        }
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ItemEffects(_)
                | SessionEvent::AchievementEarned(_)
                | SessionEvent::QuestLog(_)
                | SessionEvent::CastRoster(_)
                | SessionEvent::ActivityScope(_)
        ) {
            return Err(format!("S11 unexpected collateral frame step={step}: {event:?}").into());
        }
    }
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("S11 unexpected duplicate replies step={step}: {duplicates:?}").into());
    }
    Ok(())
}

async fn committed_inventory(
    database: &mut sqlx::PgConnection,
    character: [u8; 16],
) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE roots AS (
           SELECT item_instance_id, to_jsonb(s) AS location
           FROM game_item_container_slots s WHERE character_id=$1::uuid
           UNION ALL
           SELECT item_instance_id, to_jsonb(s) FROM game_character_equipment_slots s
           WHERE character_id=$1::uuid
         ), edges AS (
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS location
           FROM game_item_container_entries e WHERE character_id=$1::uuid
           UNION ALL
           SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
           FROM game_item_nested_entries e
         ), items AS (
           SELECT item_instance_id, location FROM roots
           UNION
           SELECT e.item_instance_id, e.location
             FROM items i JOIN edges e ON e.parent_item_instance_id=i.item_instance_id
         )
         SELECT jsonb_build_array(to_jsonb(state), location)
         FROM items JOIN game_item_instances state USING (item_instance_id)
         ORDER BY item_instance_id LIMIT 10001",
    )
    .bind(uuid_text(&character))
    .fetch_all(database)
    .await?)
}

/// Compute the no-change capacity baseline from the committed character's item
/// records. This checks publication of the configured inventory; it does not
/// use a previously emitted capacity sidecar as its expected value.
async fn capacity_baseline(
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
    client: &DevClientSession,
    items: &[serde_json::Value],
) -> TestResult<CapacityAssertions> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING (character_id) WHERE p.character_id=$1::uuid",
    )
    .bind(uuid_text(&clients.characters[1]))
    .fetch_one(database)
    .await?;
    // Global Capacity: a Sorcerer gains 10 oz/level. The Newhaven profile
    // starts at 600 oz for a vocational character.
    let per_level = match vocation.as_str() {
        "sorcerer" | "druid" => 1_000,
        "paladin" => 2_000,
        "knight" | "monk" => 2_500,
        _ => {
            return Err(format!(
                "S11 expected a vocational fixture, got {vocation} at level {level}"
            )
            .into());
        }
    };
    let gains = u64::try_from(level)?
        .checked_sub(1)
        .ok_or("S11 invalid fixture level")?;
    let total = 60_000 + gains * per_level;
    let manifest = std::path::PathBuf::from(required("NODE_BOOT_SPELL_MANIFEST")?);
    let root = manifest.parent().ok_or("S11 manifest lacks a parent")?;
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest)?)?;
    let profiles = [
        "item_profiles",
        "starting_loadout_item_profiles",
        "item_profile_updates",
    ]
    .into_iter()
    .filter_map(|field| manifest[field]["path"].as_str())
    .map(|path| -> TestResult<serde_json::Value> {
        Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
    })
    .collect::<TestResult<Vec<_>>>()?;
    let mut carried = 0_u64;
    for item in items {
        let stored = &item[0];
        let key = stored["definition_production_key"]
            .as_str()
            .ok_or("S11 item key absent")?;
        let revision = stored["definition_revision_ref"]
            .as_str()
            .ok_or("S11 item revision absent")?;
        let quantity = stored["quantity"]
            .as_u64()
            .ok_or("S11 item quantity absent")?;
        let weight = profiles
            .iter()
            .rev()
            .filter_map(|profile| profile["records"].as_array())
            .flatten()
            .find(|record| {
                record["production_definition"]["production_key"].as_str() == Some(key)
                    && record["production_definition"]["revision_ref"].as_str() == Some(revision)
            })
            .and_then(|record| record["semantics"]["physical"]["value"]["weight"]["value"].as_u64())
            .ok_or_else(|| {
                format!("S11 committed item has no configured weight: {key} {revision}")
            })?;
        carried = carried
            .checked_add(weight.checked_mul(quantity).ok_or("S11 weight overflow")?)
            .ok_or("S11 total weight overflow")?;
    }
    let baseline =
        InventoryCapacity::from_carried(total, carried).ok_or("S11 invalid committed capacity")?;
    CapacityAssertions::new(
        client.selected_capabilities(),
        baseline,
        carried,
        client
            .last_server_sequence()
            .checked_add(1)
            .ok_or("S11 exhausted server sequence")?,
    )
}

async fn check_committed_page(
    database: &mut sqlx::PgConnection,
    page: &wire::HighscoresResult,
    expected: &[wire::HighscoreRow],
    own_character: [u8; 16],
) -> TestResult {
    let rows = sqlx::query_as::<_, (i64, String, String, i64, i64, bool)>(
        "SELECT rank, name, vocation, level, value_primary, character_id=$2::uuid
         FROM game_world_highscore_rows WHERE snapshot_id=$1 AND filter=0
         ORDER BY position LIMIT 51",
    )
    .bind(i64::try_from(page.snapshot_id)?)
    .bind(uuid_text(&own_character))
    .fetch_all(database)
    .await?;
    let mut durable = Vec::with_capacity(rows.len());
    let mut durable_own = None;
    for (rank, name, vocation, level, value, is_own) in rows {
        let row = wire::HighscoreRow {
            rank: rank.try_into()?,
            name,
            vocation,
            level: level.try_into()?,
            value: value.try_into()?,
        };
        if is_own {
            durable_own = Some(row.clone());
        }
        durable.push(row);
    }
    let bound = wire::MAX_HIGHSCORES_PAGE_ROWS;
    if page.has_more != (durable.len() > bound)
        || &durable[..durable.len().min(bound)] != expected
        || durable_own != page.own_row
    {
        return Err(format!(
            "S11 durable rows disagree with the independent expected standings snapshot={}",
            page.snapshot_id
        )
        .into());
    }
    Ok(())
}

fn row_text(row: &wire::HighscoreRow) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        row.rank, row.name, row.vocation, row.level, row.value
    )
}

async fn ranking_facts(
    clients: &SeamClients<'_>,
    loyalty: bool,
) -> TestResult<(Vec<wire::HighscoreRow>, wire::HighscoreRow, u32, bool)> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as::<_, (String, String, i64, i64, i64, bool)>(
        r#"WITH facts AS (
             SELECT r.character_id, r.name, b.vocation,
                    COALESCE(p.level, birth.level)::bigint AS level,
                    CASE WHEN $3 THEN CASE r.character_id
                         WHEN $4::uuid THEN 41 WHEN $2::uuid THEN 73 END
                         ELSE COALESCE(p.total_experience, birth.total_experience) END::bigint AS score
             FROM game_character_roots r
             JOIN game_character_build_state b USING (character_id)
             LEFT JOIN game_character_progression_state p USING (character_id)
             LEFT JOIN game_character_creation_progression birth
                 ON birth.character_id = r.character_id AND r.character_revision = 1
             WHERE (NOT $3 OR r.character_id IN ($4::uuid, $2::uuid)) AND r.world_id = $1::uuid AND r.lifecycle = 1 AND b.vocation <> 'none'
               AND NOT game_account_closure_detached(r.character_id)
           )
           SELECT name, vocation, level, score,
                  rank() OVER (ORDER BY score DESC), character_id = $2::uuid
           FROM facts ORDER BY score DESC, name COLLATE "C", character_id
           LIMIT 51"#,
    )
    .bind(uuid_text(&clients.world))
    .bind(uuid_text(&clients.characters[1]))
    .bind(loyalty)
    .bind(uuid_text(&clients.characters[0]))
    .fetch_all(&mut connection)
    .await?;
    let bound = wire::MAX_HIGHSCORES_PAGE_ROWS;
    let mut own = None;
    let mut own_page = None;
    let mut expected = Vec::new();
    let has_more = rows.len() > bound;
    for (position, (name, vocation, level, value, rank, is_own)) in rows.into_iter().enumerate() {
        let row = wire::HighscoreRow {
            rank: rank.try_into()?,
            name,
            vocation,
            level: level.try_into()?,
            value: value.try_into()?,
        };
        if is_own {
            own_page = Some(u32::try_from(position / bound + 1)?);
            own = Some(row.clone());
        }
        if position < bound {
            expected.push(row);
        }
    }
    Ok((
        expected,
        own.ok_or("S11 qualification player lacks persisted ranking inputs")?,
        own_page.ok_or("S11 qualification player lacks rank position")?,
        has_more,
    ))
}

async fn platform_loyalty_points(
    clients: &SeamClients<'_>,
    connection: &mut sqlx::PgConnection,
) -> TestResult<Vec<i32>> {
    Ok(sqlx::query_scalar::<_, i32>(
        "SELECT l.loyalty_points::integer FROM game_character_roots r
         JOIN game_account_loyalty_projections l USING (account_id)
         WHERE r.character_id IN ($1::uuid, $2::uuid) ORDER BY r.character_id = $2::uuid",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(uuid_text(&clients.characters[1]))
    .fetch_all(connection)
    .await?)
}

async fn await_loyalty_projection(
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
) -> TestResult {
    let mut poll = tokio::time::interval(Duration::from_secs(1));
    let observed = tokio::time::timeout(Duration::from_secs(75), async {
        loop {
            poll.tick().await;
            let points = platform_loyalty_points(clients, database).await?;
            if points == [41, 73] {
                break Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    })
    .await;
    match observed {
        Ok(result) => result,
        Err(_) => {
            let points = platform_loyalty_points(clients, database).await?;
            Err(format!("S11 Platform Loyalty pull missing after two 30-second polls: observed={points:?} expected=[41, 73]").into())
        }
    }
}

/// Observe the node's production scheduler via committed heads. The row never
/// takes the projection-role writer or nudges the scheduler's clock.
async fn await_publication(clients: &SeamClients<'_>, prior: i64) -> TestResult<(u64, i64, u64)> {
    use tokio::io::{AsyncBufReadExt, AsyncSeekExt, BufReader, SeekFrom};
    let mut node_log = tokio::fs::File::open(required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?).await?;
    node_log.seek(SeekFrom::End(0)).await?;
    let mut events = BufReader::new(node_log).lines();
    let world = wire::WorldId::decode(&clients.world)?;
    let failed = format!("event=highscore_snapshot state=failed world={world:?} ");
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut next_read = tokio::time::interval(Duration::from_secs(1));
    loop {
        next_read.tick().await;
        while let Some(line) = events.next_line().await? {
            if line.starts_with(&failed) {
                return Err(format!("S11 first scheduled publication failed: {line}").into());
            }
        }
        verdict::Harness::global().progress("awaiting-scheduled-highscore-cut");
        let publication = sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT xp.current_snapshot_id, cut.computed_at_ms, loyalty.current_snapshot_id
             FROM game_world_highscore_heads xp
             JOIN game_world_highscore_snapshots cut ON cut.snapshot_id = xp.current_snapshot_id
             JOIN game_world_highscore_heads loyalty
                  ON loyalty.world_id = xp.world_id AND loyalty.category = 13
             JOIN game_world_highscore_snapshots lc
                  ON lc.snapshot_id = loyalty.current_snapshot_id
                 AND lc.computed_at_ms = cut.computed_at_ms
             WHERE xp.world_id = $1::uuid AND xp.category = 1
               AND xp.previous_snapshot_id = $2",
        )
        .bind(uuid_text(&clients.world))
        .bind(prior)
        .fetch_optional(&mut database)
        .await?;
        if let Some((xp, time, loyalty)) = publication {
            return Ok((xp.try_into()?, time, loyalty.try_into()?));
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_s11(clients, 0x40).await?;
    let query = wire::HighscoresQuery {
        world: None,
        details: true,
        category: 1,
        vocation: 0,
        page: 1,
        snapshot_id: 0,
    };
    let (expected_rows, expected_own, expected_own_page, expected_has_more) =
        ranking_facts(clients, false).await?;
    let before_session = client.join_snapshot().game_session_id;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let durable_items = committed_inventory(&mut connection, clients.characters[1]).await?;
    if durable_items.len() > 10_000 {
        return Err("S11 durable inventory exceeded the qualification bound".into());
    }
    let mut capacity = capacity_baseline(clients, &mut connection, &client, &durable_items).await?;
    capture_catalogue(
        &mut client,
        &mut capacity,
        "before-catalogue",
        clients.world,
    )
    .await?;
    let (status, _, before) = exchange(&mut client, &mut capacity, "before", query).await?;
    require_mechanic_acceptance(status, "highscore-before-query")?;
    let before = wire::decode_highscores_result(&before)
        .map_err(|error| format!("step=before-decode observed={error:?}"))?;
    if before.category != query.category
        || before.page != query.page
        || before.world != Some(wire::WorldId::decode(&clients.world)?)
    {
        return Err(format!("step=before-metadata observed={before:?}").into());
    }
    let (prior_snapshot, prior_time, prior_count) = sqlx::query_as::<_, (i64, i64, i32)>(
        "SELECT s.snapshot_id, s.computed_at_ms, s.row_count
         FROM game_world_highscore_heads h
         JOIN game_world_highscore_snapshots s ON s.snapshot_id = h.current_snapshot_id
         WHERE h.world_id = $1::uuid AND h.category = 1",
    )
    .bind(uuid_text(&clients.world))
    .fetch_one(&mut connection)
    .await?;
    let prior_snapshot = u64::try_from(prior_snapshot)?;
    if prior_count != 0
        || before.snapshot_id != prior_snapshot
        || before.computed_at != prior_time
        || !before.rows.is_empty()
        || before.own_row.is_some()
        || before.own_page.is_some()
        || before.has_more
    {
        return Err(format!("step=before-empty-cut expected_snapshot={prior_snapshot} expected_time={prior_time} persisted_rows={prior_count} observed={before:?}").into());
    }
    // Global's Loyalty System awards one point per whole day of spent Premium.
    // The probe's two fixed Platform Premium histories therefore imply 41 and 73.
    let (loyalty_rows, loyalty_own, loyalty_own_page, loyalty_has_more) =
        ranking_facts(clients, true).await?;
    if loyalty_rows.len() < 2 || loyalty_own.value != 73 {
        return Err(
            "S11 needs two distinct paid-Premium Loyalty standings through Platform ingestion"
                .into(),
        );
    }
    // The ordinary job publishes every 30 minutes. Close the idle session while
    // awaiting the next cut, then use a fresh admission to read the result.
    asserted_logout(&mut client, clients.url).await?;
    check_collateral(&mut client, &mut capacity, "logout")?;
    await_loyalty_projection(clients, &mut connection).await?;
    let (published, computed_at, loyalty_snapshot) =
        await_publication(clients, i64::try_from(prior_snapshot)?).await?;
    drop(client);
    let mut client = connect_s11(clients, 0x42).await?;
    let mut capacity = capacity_baseline(clients, &mut connection, &client, &durable_items).await?;
    capture_catalogue(
        &mut client,
        &mut capacity,
        "experience-catalogue",
        clients.world,
    )
    .await?;
    let (status, code, retained) = exchange(
        &mut client,
        &mut capacity,
        "prior",
        wire::HighscoresQuery {
            snapshot_id: prior_snapshot,
            ..query
        },
    )
    .await?;
    if status != CommandStatus::Accepted
        || code != 0
        || wire::decode_highscores_result(&retained)
            .map_err(|error| format!("step=prior-retained-decode observed={error:?}"))?
            != before
    {
        return Err("S11 explicit previous-cut query differs from the original result".into());
    }
    // Global updates in-client Highscores every 30 minutes.
    if published <= before.snapshot_id || computed_at < prior_time + 30 * 60 * 1000 {
        return Err("S11 publication did not advance the Experience cut".into());
    }
    let (status, _, accepted) = exchange(&mut client, &mut capacity, "experience", query).await?;
    require_mechanic_acceptance(status, "highscore-query")?;
    let page = wire::decode_highscores_result(&accepted)
        .map_err(|error| format!("step=decode observed={error:?}"))?;
    if page.category != 1
        || page.page != 1
        || page.snapshot_id != published
        || page.computed_at != computed_at
        || page.world != Some(wire::WorldId::decode(&clients.world)?)
        || page.own_page != Some(expected_own_page)
        || page.has_more != expected_has_more
        || page.rows != expected_rows
        || page.own_row.as_ref() != Some(&expected_own)
    {
        return Err(format!("step=persisted-ranking expected_rows={} expected_own={} observed_rows={} observed_own={} snapshot={}", expected_rows.len(), row_text(&expected_own), page.rows.len(), page.own_row.is_some(), page.snapshot_id).into());
    }
    // Global lists Goshnar's Taint and Loyalty as supported Highscores categories.
    // Probe unregistered wire category 18. https://tibia.fandom.com/wiki/Highscores
    let (refused, error_code, refusal_payload) = exchange(
        &mut client,
        &mut capacity,
        "refused",
        wire::HighscoresQuery {
            world: None,
            details: true,
            category: 18,
            ..query
        },
    )
    .await?;
    if refused != CommandStatus::Rejected
        || !refusal_payload.is_empty()
        || error_code != FoundationProtocolError::NotSupported.code()
    {
        return Err(format!("step=refusal observed={refused:?} code={error_code}").into());
    }
    let (status, _, loyalty) = exchange(
        &mut client,
        &mut capacity,
        "loyalty",
        wire::HighscoresQuery {
            category: 13,
            ..query
        },
    )
    .await?;
    require_mechanic_acceptance(status, "highscore-loyalty-query")?;
    let loyalty = wire::decode_highscores_result(&loyalty)
        .map_err(|error| format!("step=loyalty-decode observed={error:?}"))?;
    if loyalty.category != 13
        || loyalty.world != page.world
        || loyalty.page != 1
        || loyalty.snapshot_id != loyalty_snapshot
        || loyalty.computed_at != computed_at
        || loyalty.rows != loyalty_rows
        || loyalty.own_row.as_ref() != Some(&loyalty_own)
        || loyalty.own_page != Some(loyalty_own_page)
        || loyalty.has_more != loyalty_has_more
    {
        return Err(format!("step=loyalty-details observed={loyalty:?}").into());
    }
    let session = client.session_mut().join_snapshot().game_session_id;
    let mut expected = format!(
        "game_session_id={}\nworld={}\nown_page={}\ncategory={}\nvocation=0\npage={}\nsnapshot_id={}\ncomputed_at={}\nhas_more={}\nrows={}\n",
        uuid_text(session.as_bytes()),
        uuid_text(&clients.world),
        expected_own_page,
        query.category,
        query.page,
        published,
        computed_at,
        u8::from(expected_has_more),
        expected_rows.len()
    );
    expected.push_str(&format!(
        "before_session={}\nprior_snapshot={prior_snapshot}\nprior_time={prior_time}\n",
        uuid_text(before_session.as_bytes())
    ));
    for (index, row) in expected_rows.iter().enumerate() {
        expected.push_str(&format!("row{index}={}\n", row_text(row)));
    }
    expected.push_str(&format!(
        "own={}\nrefused={:?}\n",
        row_text(&expected_own),
        refused
    ));
    expected.push_str(&format!(
        "loyalty_snapshot={loyalty_snapshot}\nloyalty_rows={}\nloyalty_own={}\nloyalty_own_page={}\nloyalty_has_more={}\n",
        loyalty_rows.len(),
        row_text(&loyalty_own),
        loyalty_own_page,
        u8::from(loyalty_has_more)
    ));
    for (index, row) in loyalty_rows.iter().enumerate() {
        expected.push_str(&format!("loyalty_row{index}={}\n", row_text(row)));
    }
    asserted_logout(&mut client, clients.url).await?;
    check_collateral(&mut client, &mut capacity, "logout")?;
    drop(client);
    let mut rejoined = connect_s11(clients, 0x41).await?;
    let relog_session = rejoined.session_mut().join_snapshot().game_session_id;
    if relog_session == session {
        return Err("S11 relog reused the original session".into());
    }
    let mut capacity =
        capacity_baseline(clients, &mut connection, &rejoined, &durable_items).await?;
    capture_catalogue(
        &mut rejoined,
        &mut capacity,
        "relog-catalogue",
        clients.world,
    )
    .await?;
    let (status, _, after) = exchange(&mut rejoined, &mut capacity, "relog", query).await?;
    require_mechanic_acceptance(status, "highscore-relog-query")?;
    let after = wire::decode_highscores_result(&after)
        .map_err(|error| format!("step=relog-decode observed={error:?}"))?;
    if after != page {
        return Err("S11 persisted ranking changed after relog".into());
    }
    let (status, _, after_loyalty) = exchange(
        &mut rejoined,
        &mut capacity,
        "relog-loyalty",
        wire::HighscoresQuery {
            category: 13,
            ..query
        },
    )
    .await?;
    require_mechanic_acceptance(status, "highscore-relog-loyalty-query")?;
    let durable_points = platform_loyalty_points(clients, &mut connection).await?;
    if durable_points != [41, 73] {
        return Err(format!(
            "S11 Platform Loyalty projection differs after relog: {durable_points:?}"
        )
        .into());
    }
    if wire::decode_highscores_result(&after_loyalty)
        .map_err(|error| format!("step=relog-loyalty-decode observed={error:?}"))?
        != loyalty
    {
        return Err("S11 persisted Loyalty ranking changed after relog".into());
    }
    check_committed_page(
        &mut connection,
        &page,
        &expected_rows,
        clients.characters[1],
    )
    .await?;
    check_committed_page(
        &mut connection,
        &loyalty,
        &loyalty_rows,
        clients.characters[1],
    )
    .await?;
    asserted_logout(&mut rejoined, clients.url).await?;
    check_collateral(&mut rejoined, &mut capacity, "relog-logout")?;
    if committed_inventory(&mut connection, clients.characters[1]).await? != durable_items {
        return Err(
            "S11 read-only Highscores journey changed the durable inventory or its nested custody"
                .into(),
        );
    }
    expected.push_str(&format!(
        "relog_session={}\n",
        uuid_text(relog_session.as_bytes())
    ));
    capture("s11-expected.txt", expected.as_bytes())?;
    Ok(format!(
        "snapshot={} rows={} own={}",
        page.snapshot_id,
        page.rows.len(),
        page.own_row.is_some()
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(
        Duration::from_secs(31 * 60),
        verdict::observe(journey(clients)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S11.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S11.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S11.client status=FAIL evidence=timeout"),
    }
}
