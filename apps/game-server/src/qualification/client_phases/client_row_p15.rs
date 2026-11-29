//! P15 client replay capture: the real exercise-training replies (STATUS, refused START, running
//! START, STOP) of a legitimately carried exercise weapon and an authored exercise dummy. The
//! consumer is `apply` in `apps/client/src/features/0054-training/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    item_view::ItemHandle,
    loop_training as wire,
    skill_progress::{self, SkillProgressSnapshot},
};

use super::full_row_p15::{
    DummyView, carried_weapon, dummy_distance, dummy_positions, exercise_character, walk_to_probe,
};
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use std::io::Write;

// The retained Global comparison leaves integer accumulation open.
// LOOP-TRAIN-1 uses seven integer tries per charge on the public dummy.
const PUBLIC_CHARGES_USED: u32 = 5;
const PUBLIC_SWORD_GAIN: u64 = 35;
const CADENCE_US: u64 = 2_000_000;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::File::create_new(root.join(name))?.write_all(bytes)?;
    Ok(())
}

fn take_varint(bytes: &[u8], cursor: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let byte = *bytes.get(*cursor)?;
        *cursor += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Some(value);
        }
    }
    None
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Decode a training reply exactly as the wire encoder lays it out (used by P14 and P15).
pub(super) fn training_reply(bytes: &[u8]) -> Option<wire::TrainingResult> {
    let mut values = [None; 4];
    let mut cursor = 0;
    while cursor < bytes.len() {
        let tag = take_varint(bytes, &mut cursor)?;
        if !matches!(tag, 8 | 16 | 24 | 32) {
            return None;
        }
        let slot = &mut values[usize::try_from(tag / 8 - 1).ok()?];
        if slot.is_some() {
            return None;
        }
        *slot = Some(take_varint(bytes, &mut cursor)?);
    }
    let result = wire::TrainingResult {
        disposition: u8::try_from(values[0]?).ok()?,
        revision: values[1]?,
        pool_seconds: u32::try_from(values[2]?).ok()?,
        charges: u32::try_from(values[3]?).ok()?,
    };
    (wire::encode_training_result(result).ok()?.as_slice() == bytes).then_some(result)
}

async fn exercise(
    client: &mut DevClientSession,
    intent: wire::ExerciseIntent,
    expected_status: CommandStatus,
) -> TestResult<(Vec<u8>, wire::TrainingResult)> {
    let mut payload = vec![8];
    match intent {
        wire::ExerciseIntent::Start { weapon, dummy } => {
            payload.extend([1, 16]);
            push_varint(&mut payload, weapon.get());
            payload.push(24);
            push_varint(&mut payload, dummy.get());
        }
        wire::ExerciseIntent::Status => payload.push(2),
        wire::ExerciseIntent::Stop => payload.push(3),
    }
    let reply: GatedCommandResult = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_TRAINING_V1,
            wire::COMMAND_TYPE_EXERCISE_TRAINING,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "P15_REFUSAL intent={intent:?} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    if reply.status != expected_status {
        return Err(format!("exercise command status={:?}", reply.status).into());
    }
    let decoded = training_reply(&reply.payload).ok_or("malformed training reply")?;
    let captured = serde_json::to_vec(&(
        *client.join_snapshot().game_session_id.as_bytes(),
        reply.command_id,
        reply.server_sequence,
        reply.status as u32,
        payload,
        reply.payload,
    ))?;
    Ok((captured, decoded))
}

async fn skills(client: &mut DevClientSession) -> TestResult<SkillProgressSnapshot> {
    let reply = client
        .session_mut()
        .gated_command(
            skill_progress::CAPABILITY_SKILL_PROGRESS_V1,
            skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("exercise skill query status={:?}", reply.status).into());
    }
    SkillProgressSnapshot::decode(&reply.payload)
        .ok_or_else(|| "malformed exercise skill snapshot".into())
}

fn verify_sword_gain(before: SkillProgressSnapshot, after: SkillProgressSnapshot) -> TestResult {
    // The accepted integer fallback yields exactly 35 tries across five charges.
    let mut expected = before;
    let sword = &mut expected.skills[3];
    sword.progress = sword
        .progress
        .checked_add(PUBLIC_SWORD_GAIN)
        .ok_or("sword progress overflow")?;
    if sword.progress >= sword.required {
        return Err(
            "exercise fixture needs enough Sword Fighting headroom for five charges".into(),
        );
    }
    sword.percent = u16::try_from(
        (u128::from(sword.progress) * 10_000 + u128::from(sword.required) / 2)
            / u128::from(sword.required),
    )?;
    if after != expected {
        return Err(format!("five public-dummy charges must advance Sword Fighting by exactly 35 tries: before={before:?} after={after:?} expected={expected:?}").into());
    }
    Ok(())
}

fn clear_public_sight(world: &BundleWorld, from: TilePos, target: TilePos) -> bool {
    use crate::map::view::MapFacts;

    let movement = |at: TilePos| crate::foundation::MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    };
    !world.facts().house_tile(from)
        && !world.facts().house_tile(target)
        && crate::spell::world_execution::source_sight_steps(movement(from), movement(target))
            .is_ok_and(|steps| {
                steps.into_iter().all(|(at, exempt)| {
                    exempt
                        || (|| {
                            let ray = TilePos {
                                x: u16::try_from(at.x).ok()?,
                                y: u16::try_from(at.y).ok()?,
                                floor: i8::try_from(-at.floor).ok()?,
                            };
                            let tile = world.base().tile(ray.x, ray.y, ray.floor)?;
                            Some(
                                tile.ids()
                                    .iter()
                                    .zip(tile.depths())
                                    .filter(|(_, depth)| **depth == 0)
                                    .enumerate()
                                    .all(|(ordinal, (id, _))| {
                                        u8::try_from(ordinal)
                                            .ok()
                                            .and_then(|ordinal| {
                                                world.facts().base_entry(ray, ordinal, *id)
                                            })
                                            .is_some_and(|fact| !fact.blocks_projectile)
                                    }),
                            )
                        })() == Some(true)
                })
            })
}

fn in_protection_zone(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.protection_zone())
}

async fn refused_at(
    client: &mut DevClientSession,
    weapon: ItemHandle,
    dummy: ItemHandle,
    reason: &str,
    cooldown_started_us: Option<u64>,
) -> TestResult<Vec<u8>> {
    use CommandStatus::{Accepted, Rejected};

    let position = client.world_spatial().actor_position;
    let trained = skills(client).await?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("exercise probe inventory missing")?;
    let (_, baseline) = exercise(client, wire::ExerciseIntent::Status, Accepted).await?;
    let command_id = client.next_command_id();
    let (bytes, refusal) = exercise(
        client,
        wire::ExerciseIntent::Start { weapon, dummy },
        Rejected,
    )
    .await
    .map_err(|error| format!("{reason} at {position:?}: {error}"))?;
    let (_, after) = exercise(client, wire::ExerciseIntent::Status, Accepted).await?;
    if refusal != wire::TrainingResult::REFUSED
        || after != baseline
        || skills(client).await? != trained
        || client.inventory() != Some(&inventory)
        || client.world_spatial().actor_position != position
    {
        return Err(format!("{reason} failed to leave state unchanged: {refusal:?} baseline={baseline:?} after={after:?}").into());
    }
    let session = format!(
        "session={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes())
    );
    let command = format!("command_id={command_id}");
    let reason = format!("reason={reason}");
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let event = if cooldown_started_us.is_some() {
        "event=exercise_cooldown_refused"
    } else {
        "event=exercise_target_refused"
    };
    let lines = log
        .lines()
        .filter(|line| {
            let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
            [event, &session, &command, &reason]
                .iter()
                .all(|expected| fields().any(|field| field == *expected))
        })
        .collect::<Vec<_>>();
    let [line] = lines.as_slice() else {
        return Err(format!(
            "expected one exercise refusal for {session} {command} {reason}, got {lines:?}"
        )
        .into());
    };
    if let Some(started) = cooldown_started_us {
        let attempted = line
            .split(|ch: char| ch.is_ascii_whitespace() || ch == '"')
            .find_map(|field| field.strip_prefix("attempted_us="))
            .ok_or("missing server timestamp for cooldown refusal")?
            .parse()?;
        verify_early_restart_window(started, attempted)?;
    }
    evidence(line);
    Ok(bytes)
}

// Include equipped items and all descendants of the carried container roots.
async fn durable_inventory(
    clients: &SeamClients<'_>,
) -> TestResult<Vec<(String, String, i32, String)>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as(
        "WITH RECURSIVE roots(item, location) AS (
            SELECT item_instance_id, to_jsonb(s)::text
              FROM game_item_container_slots s WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, to_jsonb(s)::text
              FROM game_character_equipment_slots s WHERE character_id=encode($1,'hex')::uuid
        ), carried(item, location) AS (
            SELECT item, location FROM roots
            UNION ALL
            SELECT e.item, e.location FROM carried c JOIN (
                SELECT item_instance_id AS item, parent_item_instance_id AS parent, to_jsonb(e)::text AS location
                  FROM game_item_container_entries e
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)::text
                  FROM game_item_nested_entries e
            ) e ON e.parent=c.item
        ) CYCLE item SET cycle USING path
        SELECT i.item_instance_id::text, i.definition_production_key, i.quantity::int, c.location
          FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE NOT c.cycle ORDER BY i.item_instance_id LIMIT 501",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database).await?;
    if rows.is_empty() || rows.len() >= 501 {
        return Err("P15 durable inventory missing or exceeds the audit bound".into());
    }
    Ok(rows)
}

async fn durable_training(
    clients: &SeamClients<'_>,
    first_session: &[u8; 16],
    gained: SkillProgressSnapshot,
) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, String, i32, i32, i16, i64, Option<i32>, String)> = sqlx::query_as(
        "SELECT r.game_session_id::text, r.item_instance_id::text,
                    r.charges_before, r.charges_after, r.family, r.gain,
                    t.charges, t.state_revision::text
             FROM game_character_exercise_receipts r
             JOIN game_item_timed_states t USING (item_instance_id)
             WHERE r.character_id=encode($1,'hex')::uuid
             ORDER BY r.expected_weapon_revision LIMIT 6",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    let Some((_, weapon, ..)) = rows.first() else {
        return Err("no durable exercise receipts".into());
    };
    let expected_session = uuid_text(first_session);
    let expected_revision = rows.len().to_string();
    let mut remaining = 500;
    let mut total_gain = 0;
    for (session, item, before, after, family, gain, timed_charges, revision) in &rows {
        if *before != remaining
            || !(495..remaining).contains(after)
            || *timed_charges != Some(495)
            || *family != 3
            || session != &expected_session
            || item != weapon
            || revision != &expected_revision
        {
            return Err(format!("wrong exercise receipt chain or timed state: {rows:?}").into());
        }
        remaining = *after;
        total_gain += gain;
    }
    if remaining != 495 || total_gain != PUBLIC_SWORD_GAIN as i64 {
        return Err(
            format!("wrong final exercise charges or Sword Fighting gain: {rows:?}").into(),
        );
    }
    let persisted: Vec<(i32, String)> = sqlx::query_as(
        "SELECT skill.level, skill.tries FROM game_character_build_state b
         CROSS JOIN LATERAL (VALUES
            (0, b.magic_level::int, b.mana_spent::text),
            (1, b.fist_level::int, b.fist_tries::text),
            (2, b.club_level::int, b.club_tries::text),
            (3, b.sword_level::int, b.sword_tries::text),
            (4, b.axe_level::int, b.axe_tries::text),
            (5, b.distance_level::int, b.distance_tries::text),
            (6, b.shielding_level::int, b.shielding_tries::text),
            (7, b.fishing_level::int, b.fishing_tries::text)
         ) AS skill(ordinal, level, tries)
         WHERE character_id=encode($1,'hex')::uuid ORDER BY skill.ordinal",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    let expected = gained
        .skills
        .map(|skill| (i32::from(skill.level), skill.progress.to_string()));
    if persisted != expected {
        return Err(
            format!("durable exercise skills {persisted:?} != wire skills {expected:?}").into(),
        );
    }
    Ok(weapon.clone())
}

fn verify_charge_cadence(session: &[u8; 16], weapon: &str, command_id: u64) -> TestResult<u64> {
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let session = format!("session={}", uuid_text(session));
    let weapon = format!("weapon={weapon}");
    let command = format!("command_id={command_id}");
    let records = |event: &str| {
        log.lines()
            .filter(|line| {
                let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
                fields().any(|field| field == event)
                    && fields().any(|field| field == session)
                    && fields().any(|field| field == weapon)
            })
            .collect::<Vec<_>>()
    };
    let starts = records("event=exercise_started");
    let ticks = records("event=exercise_charge_due");
    let [start] = starts.as_slice() else {
        return Err(format!("exercise requires one START: {starts:?}").into());
    };
    if ticks.len() != PUBLIC_CHARGES_USED as usize {
        return Err(format!("wrong number of exercise ticks: {ticks:?}").into());
    }
    let timestamp = |line: &str, key: &str| -> TestResult<u64> {
        Ok(line
            .split(|ch: char| ch.is_ascii_whitespace() || ch == '"')
            .find_map(|field| field.strip_prefix(key))
            .ok_or("missing exercise timestamp")?
            .parse()?)
    };
    let started = timestamp(start, "started_us=")?;
    if !start
        .split(|ch: char| ch.is_ascii_whitespace() || ch == '"')
        .any(|field| field == command)
        || started.checked_add(CADENCE_US) != Some(timestamp(start, "due_us=")?)
    {
        return Err(format!("exercise START cadence mismatch: {start}").into());
    }
    evidence(&format!("P15_CADENCE {start}"));
    for (index, tick) in ticks.iter().enumerate() {
        let due = timestamp(tick, "due_us=")?;
        let observed = timestamp(tick, "observed_us=")?;
        if started.checked_add(CADENCE_US * (index as u64 + 1)) != Some(due)
            || observed
                .checked_sub(due)
                .is_none_or(|delay| delay >= CADENCE_US)
        {
            return Err(format!("exercise tick cadence mismatch: {start} / {tick}").into());
        }
        evidence(&format!("P15_CADENCE {tick}"));
    }
    Ok(started)
}

const RESTART_COOLDOWN_US: u64 = 30_000_000;

fn verify_early_restart_window(started: u64, attempted: u64) -> TestResult {
    // The lower bound excludes a refusal from the shipped ten-second gate.
    if !attempted
        .checked_sub(started)
        .is_some_and(|elapsed| (10_000_000..RESTART_COOLDOWN_US).contains(&elapsed))
    {
        return Err(format!(
            "cooldown probe missed the discriminating window: {started} -> {attempted}"
        )
        .into());
    }
    Ok(())
}

fn verify_restart_cooldown(started: u64, resumed: u64) -> TestResult {
    // EXERCISE0-RL-02 measures the same-dummy cooldown from the admitted START.
    if resumed
        .checked_sub(started)
        .is_none_or(|elapsed| elapsed < RESTART_COOLDOWN_US)
    {
        return Err(
            format!("same-dummy START admitted during cooldown: {started} -> {resumed}").into(),
        );
    }
    Ok(())
}

async fn observe_autonomous_charges(client: &mut DevClientSession) -> TestResult {
    let session = format!(
        "session={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes())
    );
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(14);
    loop {
        let log = tokio::fs::read_to_string(&path).await?;
        let ticks = log
            .lines()
            .filter(|line| {
                let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
                fields().any(|field| field == "event=exercise_charge_due")
                    && fields().any(|field| field == session)
            })
            .count();
        if ticks == PUBLIC_CHARGES_USED as usize {
            return Ok(());
        }
        if ticks > PUBLIC_CHARGES_USED as usize || tokio::time::Instant::now() >= deadline {
            return Err(format!("P15 observed {ticks} autonomous ticks before STOP").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use CommandStatus::{Accepted, Rejected};

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P15 capture directory missing")?;
    let root = Path::new(&root);
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_P15_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = exercise_character(clients, "P15.client", 0x41).await?;
    let target = TilePos {
        x: 32347,
        y: 32240,
        floor: -7,
    };
    let mut view = DummyView::admitted(&mut client, target)?;
    let durable_before = durable_inventory(clients).await?;
    let mut weapons = durable_before
        .iter()
        .filter(|(_, definition, _, _)| definition == "oteryn:item.tibia.i28552");
    let (weapon_identity, _, 1, _) = weapons
        .next()
        .ok_or("exact durable Exercise Sword missing")?
    else {
        return Err("Exercise Sword quantity must be one".into());
    };
    if weapons.next().is_some() {
        return Err("P15 requires one unique Exercise Sword".into());
    }
    let (status_bytes, status) =
        exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if status.disposition != 2 || status.revision == 0 || status.charges != 0 {
        return Err(format!("STATUS reply={status:?}").into());
    }
    capture(root, "p15-status.json", &status_bytes)?;

    let before_refusal = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("inventory frame missing")?;
    let missing = ItemHandle::new(u64::MAX).ok_or("nonzero refusal handle")?;
    let (refused_bytes, refused) = exercise(
        &mut client,
        wire::ExerciseIntent::Start {
            weapon: missing,
            dummy: missing,
        },
        Rejected,
    )
    .await?;
    if refused != wire::TrainingResult::REFUSED {
        return Err(format!("invalid START reply={refused:?}").into());
    }
    capture(root, "p15-refused.json", &refused_bytes)?;
    let (_, after_refusal) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if after_refusal != status
        || client.world_spatial().actor_position != before_refusal
        || client.inventory() != Some(&inventory)
    {
        return Err(
            format!("refused START changed exercise, position, or inventory state: STATUS {status:?} -> {after_refusal:?}").into(),
        );
    }

    let (weapon, full, range) = carried_weapon(&client)?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    if !dummy_positions(&bytes)?.contains(&target) {
        return Err("P15's authored public dummy is missing".into());
    }
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let legal = |at, target| {
        dummy_distance(at, target) == Some(range)
            && in_protection_zone(world, at)
            && in_protection_zone(world, target)
            && clear_public_sight(world, at, target)
    };
    let boundary_probe = |at| {
        dummy_distance(at, target) == Some(range)
            && !in_protection_zone(world, at)
            && clear_public_sight(world, at, target)
    };
    let path = route(world, from, |at| legal(at, target))
        .ok_or("no player-walkable route to the P15 exercise dummy")?;
    let nearby = path.iter().try_fold(from, |at, &direction| {
        destination(world, at, direction).ok_or("planned exercise route has no landing")
    })?;
    let outside_zone = route(world, nearby, boundary_probe)
        .ok_or("P15 fixture has no reachable clear-sight protection boundary probe")?;
    let outside_zone_tile = outside_zone.iter().try_fold(nearby, |at, &direction| {
        destination(world, at, direction).ok_or("P15 boundary route has no landing")
    })?;
    let back_from_boundary = route(world, outside_zone_tile, |at| at == nearby)
        .ok_or("P15 fixture has no return route from the protection boundary probe")?;
    walk_to_probe(&mut client, world, &path, &mut view).await?;
    let in_range_dummy = view.handle(&mut client).await?;
    let outside = route(world, nearby, |at| {
        dummy_distance(at, target) == Some(range + 1)
            && clear_public_sight(world, at, target)
            && in_protection_zone(world, at)
    })
    .ok_or("no same-zone public tile with clear sight exactly one square beyond exercise range")?;
    walk_to_probe(&mut client, world, &outside, &mut view).await?;
    let outside = tile(client.world_spatial().actor_position)?;
    let dummy = view.handle(&mut client).await?;
    if dummy != in_range_dummy || dummy_distance(outside, target) != Some(range + 1) {
        return Err("range probe did not retain the live dummy handle at exactly range + 1".into());
    }
    let range_bytes = refused_at(&mut client, weapon, dummy, "out_of_range", None).await?;
    capture(root, "p15-range-refused.json", &range_bytes)?;
    evidence(&format!(
        "P15_CLIENT_CHECK range_refused distance={} limit={range} position={outside:?} dummy={target:?}",
        range + 1
    ));

    let back = route(world, outside, |at| at == nearby)
        .ok_or("cannot return to the selected legal exercise tile")?;
    walk_to_probe(&mut client, world, &back, &mut view).await?;
    walk_to_probe(&mut client, world, &outside_zone, &mut view).await?;
    let position = tile(client.world_spatial().actor_position)?;
    let dummy = view.handle(&mut client).await?;
    if dummy != in_range_dummy {
        return Err("protection probe changed the target handle".into());
    }
    let bytes = refused_at(&mut client, weapon, dummy, "outside_protection_zone", None).await?;
    capture(root, "p15-protection-refused.json", &bytes)?;
    evidence(&format!(
        "P15_CLIENT_CHECK protection_refused distance={range} position={position:?} dummy={target:?}"
    ));
    if position != outside_zone_tile {
        return Err("protection probe did not land on the planned fixture tile".into());
    }
    walk_to_probe(&mut client, world, &back_from_boundary, &mut view).await?;
    let before_gain = skills(&mut client).await?;
    let dummy = view.handle(&mut client).await?;
    if dummy != in_range_dummy {
        return Err("in-range START did not use the same live dummy handle as the refusals".into());
    }
    let start_command_id = client.next_command_id();
    let (running_bytes, running) = exercise(
        &mut client,
        wire::ExerciseIntent::Start { weapon, dummy },
        Accepted,
    )
    .await?;
    if running.disposition != 1 || running.revision == 0 || running.charges != full {
        return Err(format!("START reply={running:?}").into());
    }
    let start_acknowledged = tokio::time::Instant::now();
    capture(root, "p15-running.json", &running_bytes)?;
    observe_autonomous_charges(&mut client).await?;
    let (stopped_bytes, stopped) =
        exercise(&mut client, wire::ExerciseIntent::Stop, Accepted).await?;
    if stopped.disposition != 2
        || stopped.charges != full - PUBLIC_CHARGES_USED
        || stopped.revision < running.revision
    {
        return Err(format!("STOP reply={stopped:?} after {running:?}").into());
    }
    capture(root, "p15-stopped.json", &stopped_bytes)?;
    // Query STATUS before Skill Progress. A different command can itself interrupt training.
    client.service_liveness(Duration::from_secs(2)).await?;
    let (_, still_stopped) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if still_stopped != stopped {
        return Err(format!(
            "exercise did not remain stopped online: STOP={stopped:?} STATUS={still_stopped:?}"
        )
        .into());
    }
    let gained = skills(&mut client).await?;
    evidence(&format!(
        "P15_CLIENT_CHECK stopped_online charges={} sword={:?}",
        still_stopped.charges, gained.skills[3]
    ));

    let session = client.join_snapshot().game_session_id;
    let first_start_us =
        verify_charge_cadence(session.as_bytes(), weapon_identity, start_command_id)?;
    let refused_online =
        refused_at(&mut client, weapon, dummy, "cooldown", Some(first_start_us)).await?;
    capture(root, "p15-cooldown-online.json", &refused_online)?;
    let position = client.world_spatial().actor_position;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    view.finish(&mut client)?;
    drop(client);
    let mut client = connect_character(clients, 0x42, 0).await?;
    if client.join_snapshot().game_session_id == session
        || client.world_spatial().actor_position != position
    {
        return Err("exercise relog must restore the same tile in a fresh session".into());
    }
    if durable_inventory(clients).await? != durable_before {
        return Err("exercise changed durable carried items or container placement".into());
    }

    let durable_weapon = durable_training(clients, session.as_bytes(), gained).await?;
    if &durable_weapon != weapon_identity {
        return Err(format!(
            "exercise receipt used item {durable_weapon}, expected {weapon_identity}"
        )
        .into());
    }
    verify_sword_gain(before_gain, gained)?;
    let (relogged_bytes, relogged) =
        exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if relogged.disposition != 2
        || relogged.charges != 0
        || relogged.revision < stopped.revision
        || skills(&mut client).await? != gained
    {
        return Err(format!("exercise relog did not preserve stopped state and exact Sword Fighting progress: {relogged:?}").into());
    }
    let (weapon, _, _) = carried_weapon(&client)?;
    let mut view = DummyView::admitted(&mut client, target)?;
    let dummy = view.handle(&mut client).await?;
    let refused_relog =
        refused_at(&mut client, weapon, dummy, "cooldown", Some(first_start_us)).await?;
    capture(root, "p15-cooldown-relog.json", &refused_relog)?;
    let restart_at = start_acknowledged + Duration::from_micros(RESTART_COOLDOWN_US);
    while let Some(remaining) = restart_at.checked_duration_since(tokio::time::Instant::now()) {
        client
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
    }
    let resume_command = client.next_command_id();
    let (resumed_bytes, resumed) = exercise(
        &mut client,
        wire::ExerciseIntent::Start { weapon, dummy },
        Accepted,
    )
    .await?;
    let resumed_session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let resume_line = log
        .lines()
        .find(|line| {
            let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
            fields().any(|field| field == "event=exercise_started")
                && fields().any(|field| field == format!("session={resumed_session}"))
                && fields().any(|field| field == format!("command_id={resume_command}"))
        })
        .ok_or("missing server timestamp for resumed exercise")?;
    let resumed_us: u64 = resume_line
        .split_ascii_whitespace()
        .find_map(|field| field.strip_prefix("started_us="))
        .ok_or("missing resumed exercise timestamp")?
        .trim_end_matches('"')
        .parse()?;
    verify_restart_cooldown(first_start_us, resumed_us)?;
    if resumed.disposition != 1
        || resumed.charges != stopped.charges
        || resumed.revision < stopped.revision
    {
        return Err(format!("exercise relog did not restore exact charges: {resumed:?}").into());
    }
    let interrupt = [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ]
    .into_iter()
    .find(|&direction| {
        destination(world, nearby, direction).is_some_and(|at| at != nearby && legal(at, target))
    })
    .ok_or("no distinct one-step destination still inside the dummy's range and protection zone")?;
    walk_to_probe(&mut client, world, &[interrupt], &mut view).await?;
    let (interrupted_bytes, interrupted) =
        exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if interrupted.disposition != 2 || interrupted.charges != resumed.charges {
        return Err(format!("in-range protection-zone movement did not interrupt exercise without spending another charge: START={resumed:?} STATUS={interrupted:?}").into());
    }
    evidence(&format!(
        "P15_CLIENT_CHECK movement_interrupted charges={} position={:?}",
        interrupted.charges,
        client.world_spatial().actor_position
    ));
    let (_, restored) = exercise(&mut client, wire::ExerciseIntent::Stop, Accepted).await?;
    if restored.disposition != 2
        || restored.charges != stopped.charges
        || skills(&mut client).await? != gained
    {
        return Err(
            format!("exercise relog readback changed the persisted outcome: {restored:?}").into(),
        );
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    view.finish(&mut client)?;
    if durable_inventory(clients).await? != durable_before
        || durable_training(clients, session.as_bytes(), gained).await? != durable_weapon
    {
        return Err(
            "the movement interruption or second logout altered the settled exercise state".into(),
        );
    }
    capture(root, "p15-relogged.json", &relogged_bytes)?;
    capture(root, "p15-resumed.json", &resumed_bytes)?;
    capture(root, "p15-interrupted.json", &interrupted_bytes)?;
    use sha2::{Digest, Sha256};
    let digest_hex = |bytes: &[u8]| -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let mut manifest = String::new();
    for name in [
        "p15-status.json",
        "p15-refused.json",
        "p15-range-refused.json",
        "p15-protection-refused.json",
        "p15-running.json",
        "p15-stopped.json",
        "p15-cooldown-online.json",
        "p15-relogged.json",
        "p15-cooldown-relog.json",
        "p15-resumed.json",
        "p15-interrupted.json",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        manifest.push_str(&format!("{}  {name}\n", digest_hex(&bytes)));
    }
    capture(root, "p15.sha256", manifest.as_bytes())?;
    let capture_sha256 = digest_hex(manifest.as_bytes());
    Ok(format!(
        "session={session:?} charges={} sword_progress={} capture_sha256={capture_sha256}",
        stopped.charges, gained.skills[3].progress
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => {
            evidence(&format!(
                "e2e_capture scenario=P15.client status=CAPTURED evidence={expected}"
            ));
        }
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P15.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P15.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skill_progress::SkillProgress;

    #[test]
    fn training_reply_decoder_rejects_missing_fields() {
        assert_eq!(training_reply(&[8, 2]), None);
        let decoded = wire::encode_training_result(wire::TrainingResult {
            disposition: 2,
            revision: 7,
            pool_seconds: 0,
            charges: 495,
        })
        .ok()
        .and_then(|encoded| training_reply(&encoded));
        assert_eq!(decoded.map(|reply| reply.charges), Some(495));
    }

    #[test]
    fn early_restart_probe_rejects_a_missed_window() -> TestResult {
        assert!(verify_early_restart_window(500, 10_000_499).is_err());
        assert!(verify_early_restart_window(500, 30_000_500).is_err());
        verify_early_restart_window(500, 10_000_500)?;
        verify_early_restart_window(500, 30_000_499)
    }

    #[test]
    fn same_dummy_restart_requires_full_cooldown() -> TestResult {
        assert!(verify_restart_cooldown(500, 30_000_499).is_err());
        assert!(verify_restart_cooldown(500, 499).is_err());
        verify_restart_cooldown(500, 30_000_500)
    }

    #[test]
    fn sword_gain_rejects_no_gain_wrong_family_and_wrong_amount() -> TestResult {
        let before = SkillProgressSnapshot {
            skills: [SkillProgress {
                level: 10,
                progress: 0,
                required: 50,
                percent: 0,
            }; 8],
        };
        assert!(verify_sword_gain(before, before).is_err());
        let mut expected = before;
        expected.skills[3].progress = 35;
        expected.skills[3].percent = 7_000;
        verify_sword_gain(before, expected)?;
        let mut wrong_family = expected;
        wrong_family.skills.swap(2, 3);
        assert!(verify_sword_gain(before, wrong_family).is_err());
        let mut wrong_amount = expected;
        wrong_amount.skills[3].progress = 36;
        wrong_amount.skills[3].percent = 7_200;
        assert!(verify_sword_gain(before, wrong_amount).is_err());
        Ok(())
    }
}
