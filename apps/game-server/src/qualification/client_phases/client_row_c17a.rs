//! Client replay capture for SCENARIO_MATRIX C17a (Haste / Strong Haste).
//! The owning client seam is `ConditionStatusPanel::finish` in
//! `crates/client-ui/src/features/0276-condition-status/state.rs`; it decodes the real condition
//! query reply, while `panel_text`/`status_text` in that feature's `view.rs` exposes Haste.

use super::*;
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::condition_status::{
    CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatus,
};
use oteryn_protocol_oteryn::premium_overview::State as PremiumState;
use sqlx::Connection;
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence("SEAM_EVIDENCE e2e_all scenario=C17a.client status=CAPTURED"),
        Ok(Err(error)) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C17a.client status=FAIL evidence={error}"
        )),
        Err(_) => {
            evidence("SEAM_EVIDENCE e2e_all scenario=C17a.client status=FAIL evidence=timeout")
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "C17a.client",
        "level-20-sorcerer,free,health=245,mana=450",
        "cast and capture both support spells within the row budget",
    );
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_Q_C17A_ACCOUNT").await?;
    let clients = &fixture.clients(clients);
    let mut client = connect_character(clients, 0xca, 0).await?;
    let session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "c17a-client".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, 0xca, 0).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("C17a seeded build reused its original session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    let vocation = full_e2ef5::current_vocation(&mut client).await?;
    let vitals = client.actor_vitals().ok_or("C17a caster vitals absent")?;
    if level != 20
        || vocation != crate::spell::Vocation::Sorcerer
        || vitals.mana != vitals.max_mana
        || vitals.mana != 450
        || vitals.health != vitals.max_health
        || vitals.health != 245
    {
        return Err(format!("C17a seeded build mismatch: {level} {vocation:?} {vitals:?}").into());
    }
    evidence(&format!(
        "C17A_SEEDED_BUILD level={level} vocation={vocation:?} vitals={vitals:?}"
    ));
    let book = native_spell_book()?;
    let haste_spell = book.spoken("utani hur").ok_or("C17a Haste absent")?.spell;
    if haste_spell.premium {
        return Err("C17a Global Haste must be available to free accounts".into());
    }
    let strong_spell = book
        .spoken("utani gran hur")
        .ok_or("C17a Strong Haste absent")?
        .spell;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let inventory = client.inventory().cloned();
    let world = full_e2ef7::qualification_world(clients)?;
    let start = tile(client.world_spatial().actor_position)?;
    let (outward, inward, neighbor) = [
        (StepDirection::North, StepDirection::South),
        (StepDirection::East, StepDirection::West),
        (StepDirection::South, StepDirection::North),
        (StepDirection::West, StepDirection::East),
    ]
    .into_iter()
    .find_map(|(outward, inward)| {
        let neighbor = destination(world, start, outward)?;
        (neighbor.floor == start.floor
            && world.ground_speed(neighbor) == world.ground_speed(start)
            && destination(world, neighbor, inward) == Some(start)
            && world
                .base()
                .tile(neighbor.x, neighbor.y, neighbor.floor)
                .is_some_and(|tile| tile.protection_zone()))
        .then_some((outward, inward, neighbor))
    })
    .ok_or("C17a no same-ground protected speed probe from the start")?;
    let ground = world.ground_speed(start);
    let pace = global_step_pace(ground).ok_or("C17a terrain has no distinct reference paces")?;
    check_step(&mut client, outward, neighbor, 129, pace[0]).await?;
    require_premium_state(&mut client, "before_free_cast", PremiumState::None).await?;
    let strong_index = client
        .session_mut()
        .spell_catalog()?
        .and_then(|catalog| {
            catalog
                .entries
                .into_iter()
                .find(|entry| entry.words == "utani gran hur" && !entry.available)
        })
        .and_then(|entry| std::num::NonZeroU32::new(entry.cast_index))
        .ok_or("C17a Strong Haste index absent on free admission")?;
    assert_refusal(
        &mut client,
        strong_index,
        oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::NotAvailable,
        None,
    )
    .await?;
    let (_, _, free_ready) = cast_and_query(&mut client, "utani hur", 390, 30_000, 26).await?;
    check_step(&mut client, inward, start, 155, pace[1]).await?;
    character_prep::declare_seeded(
        "C17a.client",
        "premium",
        "enable Strong Haste on the same actor after the free-account probe",
    );
    character_prep::grant_premium(&client).await?;
    require_premium_state(&mut client, "after_free_cast", PremiumState::Active).await?;
    wait_support_cooldown(&mut client, free_ready).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if client
            .session_mut()
            .spell_catalog()?
            .is_some_and(|catalog| {
                ["utani hur", "utani gran hur"].iter().all(|words| {
                    catalog
                        .entries
                        .iter()
                        .any(|entry| entry.words == *words && entry.available)
                })
            })
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17a current Premium did not reach the live spell catalog".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    if !strong_spell.premium {
        return Err("C17a Global Strong Haste must require Premium".into());
    }
    full_e2ef5::prepare_spell_access(&mut client, strong_spell).await?;
    let (_, haste_payload, support_ready) =
        cast_and_query(&mut client, "utani hur", 330, 30_000, 26).await?;
    let haste_sequence = client.last_server_sequence();
    assert_refusal(
        &mut client,
        strong_index,
        oteryn_protocol_oteryn::actor_spell::SpellCastDisposition::CoolingDown,
        Some(support_ready),
    )
    .await?;
    let before_strong = wait_support_cooldown(&mut client, support_ready).await?;
    if haste_remaining(&before_strong)? <= 22_000 {
        return Err("C17a pre-Strong Haste condition does not distinguish replacement".into());
    }
    let (_, strong_payload, _) =
        cast_and_query(&mut client, "utani gran hur", 230, 22_000, 62).await?;
    let strong_sequence = client.last_server_sequence();
    check_step(&mut client, outward, neighbor, 191, pace[2]).await?;
    let cast_session = client.join_snapshot().game_session_id;
    let strong_position = client.world_spatial().actor_position;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_no_inventory_frames(&mut client)?;
    let remaining_at_logout =
        durable_state(&mut database, &clients.characters[0], strong_position, true)
            .await?
            .ok_or("C17a Strong Haste absent after the committed logout")?;
    drop(client);
    let mut client = connect_character(clients, 0xca, 0).await?;
    if client.join_snapshot().game_session_id == cast_session {
        return Err("C17a durability check reused the casting session".into());
    }
    require_premium_state(&mut client, "after_relog", PremiumState::Active).await?;
    let restored = owner_receipt(&client, "CONDITION_RESTORE_OWNER", "", 0)?;
    let expiry = owner_number::<u64>(&restored, "server_us")?
        .checked_add(remaining_at_logout)
        .ok_or("C17a restored expiry overflow")?;
    let (retained, _, now) = query_conditions(&mut client).await?;
    assert_condition_at(&retained, now, expiry)?;
    if now >= expiry
        || client
            .actor_vitals()
            .map(|vitals| (vitals.health, vitals.mana))
            != Some((245, 230))
        || client.world_spatial().actor_position != strong_position
        || client.inventory() != inventory.as_ref()
    {
        return Err("C17a fresh admission did not retain Strong Haste and its mana debit".into());
    }
    check_step(&mut client, inward, start, 191, pace[2]).await?;
    let expiry_watchdog = tokio::time::Instant::now() + Duration::from_secs(22);
    let expiry_payload = loop {
        let (status, payload, now) = query_conditions(&mut client).await?;
        assert_condition_at(&status, now, expiry)?;
        if now >= expiry {
            break payload;
        }
        if tokio::time::Instant::now() >= expiry_watchdog {
            return Err("C17a Strong Haste did not expire after relog".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    };
    check_step(&mut client, outward, neighbor, 129, pace[0]).await?;
    let expiry_position = client.world_spatial().actor_position;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_no_inventory_frames(&mut client)?;
    durable_state(
        &mut database,
        &clients.characters[0],
        expiry_position,
        false,
    )
    .await?;

    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C17a capture directory missing")?;
    {
        for (name, bytes) in [
            ("c17a-haste.bin", haste_payload),
            ("c17a-strong-haste.bin", strong_payload),
            ("c17a-expired.bin", expiry_payload),
        ] {
            use sha2::{Digest, Sha256};
            let digest: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            std::fs::File::create_new(Path::new(&path).join(name))?.write_all(&bytes)?;
            evidence(&format!("C17A_CAPTURE_SHA {digest}  {name}"));
        }
    }
    evidence(&format!(
        "C17A_CAPTURE session={} haste_sequence={haste_sequence} strong_sequence={strong_sequence}",
        uuid_text(cast_session.as_bytes())
    ));
    Ok(())
}

fn assert_no_inventory_frames(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for event in client.take_events() {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
        ) {
            return Err(format!("C17a collateral inventory frame: {event:?}").into());
        }
    }
    Ok(())
}

async fn durable_state(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    active: bool,
) -> TestResult<Option<u64>> {
    let row: (i32, i32, i16, Option<i32>, Option<i32>, serde_json::Value) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,health,mana,snapshot
         FROM game_character_last_positions JOIN game_character_condition_snapshots USING (character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    if (row.0, row.1, row.2, row.3, row.4)
        != (position.x, position.y, position.floor, Some(245), Some(230))
    {
        return Err(format!("C17a committed position or vitals differ: {row:?}").into());
    }
    let conditions = row.5["conditions"]
        .as_array()
        .ok_or("C17a durable conditions absent")?;
    let remaining = match (active, conditions.as_slice()) {
        (false, []) => None,
        (true, [haste]) => {
            let remaining = haste["ends_at"]
                .as_u64()
                .ok_or("C17a missing durable deadline")?;
            let elapsed = haste["elapsed_before_start"]
                .as_u64()
                .ok_or("C17a missing durable elapsed time")?;
            // Global TibiaWiki Strong Haste: 70% of modifiable base speed for 22 s.
            if remaining == 0
                || remaining.checked_add(elapsed) != Some(22_000_000)
                || haste["speed_delta"].as_i64() != Some(62)
            {
                return Err(format!("C17a invalid committed Strong Haste: {haste}").into());
            }
            Some(remaining)
        }
        _ => return Err(format!("C17a unexpected durable condition slots: {conditions:?}").into()),
    };
    evidence(&format!(
        "C17A_DURABLE position={position:?} health=245 mana=230 remaining_us={remaining:?}"
    ));
    Ok(remaining)
}

// Tibia Formulae gives the level-20 base speed 129. Applying the 30% and
// 70% buffs to the modifiable 89 gives 155 and 191 respectively.
// Tibia Fandom Speed Breakpoints gives the corresponding cardinal step times:
// https://tibia.fandom.com/wiki/Formulae
// https://tibia.fandom.com/wiki/Speed_Breakpoints
fn global_step_pace(friction: u16) -> Option<[u32; 3]> {
    match friction {
        100 | 110 => Some([350, 300, 250]),
        140 => Some([450, 400, 350]),
        150 => Some([500, 400, 350]),
        160 => Some([500, 450, 400]),
        _ => None,
    }
}

async fn check_step(
    client: &mut oteryn_dev_client::DevClientSession,
    direction: StepDirection,
    destination: TilePos,
    expected_speed: u32,
    expected_ms: u32,
) -> TestResult {
    let frame = harness_support::route_step(client, direction, destination).await?;
    evidence(&format!(
        "C17A_STEP direction={direction:?} destination={destination:?} speed_reference={expected_speed} expected_step_wait_ms={expected_ms} frame={frame:?}"
    ));
    if frame.step_wait_ms != expected_ms {
        return Err(format!(
            "C17a movement mismatch speed_reference={expected_speed} expected_ms={expected_ms} frame={frame:?}"
        ).into());
    }
    Ok(())
}

async fn assert_refusal(
    client: &mut oteryn_dev_client::DevClientSession,
    spell: std::num::NonZeroU32,
    expected: oteryn_protocol_oteryn::actor_spell::SpellCastDisposition,
    support_ready: Option<u64>,
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::SpellTarget;
    let vitals = client.actor_vitals().copied();
    let refusal = client.cast_spell(spell, SpellTarget::None, false).await?;
    evidence(&format!(
        "C17A_REFUSAL expected={expected:?} frame={refusal:?}"
    ));
    let owner = owner_receipt(
        client,
        "HASTE_OWNER",
        &format!("command_id={} ", refusal.command_id),
        0,
    )?;
    let (after, _, now) = query_conditions(client).await?;
    let unchanged = match support_ready {
        Some(ready) => {
            assert_condition_at(&after, now, haste_expiry(ready)?)?;
            owner
                .get("result")
                .is_some_and(|value| value == "CoolingDown")
                && owner_number::<u64>(&owner, "before_group")? == ready
                && owner_number::<u64>(&owner, "before_spell")? == 0
                && owner_number::<u64>(&owner, "server_us")? < ready
        }
        None => {
            owner
                .get("result")
                .is_some_and(|value| value == "NotAvailable")
                && owner
                    .get("access")
                    .is_some_and(|v| v == "Err(UnavailablePremium)")
                && after.conditions.is_empty()
        }
    };
    if refusal.status != CommandStatus::Accepted
        || refusal.disposition != expected
        || refusal.actor_vitals_delta.is_some()
        || client.actor_vitals().copied() != vitals
        || !unchanged
    {
        return Err(
            format!("C17a expected {expected:?} without a state change: {refusal:?}").into(),
        );
    }
    Ok(())
}

async fn require_premium_state(
    client: &mut oteryn_dev_client::DevClientSession,
    phase: &str,
    expected: PremiumState,
) -> TestResult {
    use oteryn_protocol_oteryn::{character_info, premium_overview};
    let reply = client
        .session_mut()
        .gated_command(
            character_info::CAPABILITY_CHARACTER_INFO_V1,
            character_info::COMMAND_TYPE_CHARACTER_INFO,
            &[premium_overview::OPERATION],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C17a Premium query refused phase={phase}: {:?}",
            reply.status
        )
        .into());
    }
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("C17a malformed Premium overview")?;
    evidence(&format!(
        "C17A_PREMIUM phase={phase} state={:?} valid_for_us={} authority_revision={}",
        overview.state, overview.valid_for_us, overview.authority_revision
    ));
    if overview.state != expected
        || (overview.valid_for_us > 0) != (expected == PremiumState::Active)
    {
        return Err(format!(
            "C17a entitlement mismatch phase={phase} expected={expected:?} observed={overview:?}"
        )
        .into());
    }
    Ok(())
}

fn owner_receipt(
    client: &oteryn_dev_client::DevClientSession,
    event: &str,
    key: &str,
    offset: u64,
) -> TestResult<BTreeMap<String, String>> {
    use std::io::{BufRead, Seek};
    let session = client.join_snapshot().game_session_id;
    let mut session_hex = String::new();
    for byte in session.as_bytes() {
        use std::fmt::Write as _;
        write!(session_hex, "{byte:02x}")?;
    }
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let mut log = std::io::BufReader::new(std::fs::File::open(path)?);
    log.seek(std::io::SeekFrom::Start(offset))?;
    let prefix = format!("SEAM_EVIDENCE {event} session={session_hex} {key}");
    let mut receipt = None;
    for line in log.lines() {
        let line = line?;
        if let Some(fields) = line.strip_prefix(&prefix) {
            if receipt.is_some() {
                return Err(format!("C17a duplicate owner receipt: {prefix}").into());
            }
            evidence(&line);
            receipt = Some(
                fields
                    .split_ascii_whitespace()
                    .filter_map(|field| field.split_once('='))
                    .map(|(key, value)| (key.to_owned(), value.to_owned()))
                    .collect(),
            );
        }
    }
    receipt.ok_or_else(|| format!("C17a owner receipt missing: {prefix}").into())
}

fn owner_number<T: std::str::FromStr>(
    receipt: &BTreeMap<String, String>,
    key: &str,
) -> TestResult<T>
where
    T::Err: std::error::Error + 'static,
{
    Ok(receipt
        .get(key)
        .ok_or_else(|| format!("C17a owner field missing: {key}"))?
        .parse()?)
}

fn haste_expiry(support_ready: u64) -> TestResult<u64> {
    support_ready
        .checked_add(28_000_000)
        .ok_or("C17a Haste deadline overflow".into())
}

fn assert_condition_at(status: &ConditionStatus, now: u64, expiry: u64) -> TestResult {
    let remaining = i64::try_from(expiry.saturating_sub(now).div_ceil(1_000))?;
    if remaining == 0 && status.conditions.is_empty()
        || remaining > 0 && status.conditions.len() == 1 && haste_remaining(status)? == remaining
    {
        return Ok(());
    }
    Err(format!("C17a condition mismatch at server_us={now} expiry_us={expiry}: {status:?}").into())
}

async fn cast_and_query(
    client: &mut oteryn_dev_client::DevClientSession,
    words: &str,
    expected_mana: u32,
    duration_ms: i64,
    speed_delta: i64,
) -> TestResult<(ConditionStatus, Vec<u8>, u64)> {
    let cast = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.into(),
        })
        .await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        for event in client.take_events() {
            if matches!(
                event,
                oteryn_dev_client::SessionEvent::ServerMessage(_)
                    | oteryn_dev_client::SessionEvent::ActorCooldowns(_)
            ) {
                evidence(&format!(
                    "C17A_CAST_REFUSAL_EVENT words={words:?} {event:?}"
                ));
            }
        }
        return Err(format!(
            "C17a support cast refused: {words} {cast:?} vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    let owner = owner_receipt(
        client,
        "HASTE_OWNER",
        &format!("command_id={} ", cast.command_id),
        0,
    )?;
    let now: u64 = owner_number::<u64>(&owner, "server_us")?;
    let ready = now
        .checked_add(2_000_000)
        .ok_or("C17a cooldown deadline overflow")?;
    if owner.get("result").is_none_or(|value| value != "Cast")
        || owner_number::<u64>(&owner, "group_ready")? != ready
        || owner_number::<u64>(&owner, "spell_ready")? != ready
        || owner_number::<u64>(&owner, "before_group")? > now
        || owner_number::<i64>(&owner, "duration_ms")? != duration_ms
        || owner_number::<i64>(&owner, "speed_delta")? != speed_delta
    {
        return Err(
            format!("C17a committed support cast has wrong timing or speed: {owner:?}").into(),
        );
    }
    let (status, payload, queried_at) = query_conditions(client).await?;
    let expiry = now
        .checked_add(u64::try_from(duration_ms)? * 1_000)
        .ok_or("C17a cast expiry overflow")?;
    assert_condition_at(&status, queried_at, expiry)?;
    let remaining = haste_remaining(&status)?;
    if client.actor_vitals().map(|vitals| vitals.mana) != Some(expected_mana) {
        return Err(format!(
            "C17a {words} outcome mismatch: remaining_ms={remaining} vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    Ok((status, payload, ready))
}

async fn query_conditions(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(ConditionStatus, Vec<u8>, u64)> {
    let offset = std::fs::metadata(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?.len();
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CONDITION_STATUS_V1,
            COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err("C17a condition query refused".into());
    }
    let status = ConditionStatus::decode(&reply.payload).ok_or("C17a malformed condition reply")?;
    let receipt = owner_receipt(client, "CONDITION_QUERY_OWNER", "", offset)?;
    let now = owner_number(&receipt, "server_us")?;
    evidence(&format!(
        "C17A_CONDITION command_id={} server_sequence={} server_us={now} {status:?}",
        reply.command_id, reply.server_sequence
    ));
    Ok((status, reply.payload, now))
}

fn haste_remaining(status: &ConditionStatus) -> TestResult<i64> {
    let mut haste = status
        .conditions
        .iter()
        .filter(|condition| condition.icon == 13);
    let condition = haste.next().ok_or("C17a Haste icon absent")?;
    if haste.next().is_some() || condition.sub_id != 0 || condition.remaining_ms <= 0 {
        return Err("C17a invalid Haste condition slot or duration".into());
    }
    Ok(condition.remaining_ms)
}

async fn wait_support_cooldown(
    client: &mut oteryn_dev_client::DevClientSession,
    ready: u64,
) -> TestResult<ConditionStatus> {
    // The Haste condition and support cooldown start on the same server cast.
    // Use the server's countdown to prove two seconds elapsed. Local time only
    // bounds the observation, and never opens the cast gate.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let (status, _, now) = query_conditions(client).await?;
        assert_condition_at(&status, now, haste_expiry(ready)?)?;
        if now >= ready {
            return Ok(status);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17a support cooldown did not elapse on the server".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}
