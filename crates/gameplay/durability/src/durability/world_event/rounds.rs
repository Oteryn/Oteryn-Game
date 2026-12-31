//! World-scoped credits and outcomes for timed rounds.
use super::*;
use oteryn_gameplay_world_change::rounds::{Phase, Series, bewitched};

fn rule() -> Result<&'static Series, DurabilityError> {
    bewitched().map_err(|_| DurabilityError::InvalidStoredState)
}

async fn occurrence(
    tx: &mut Transaction<'_, Postgres>,
    rule: &Series,
    now: i64,
) -> Result<i64, DurabilityError> {
    // World calendar follows the 10:00 Europe/Berlin Server Save.
    Ok(sqlx::query_scalar(
        "SELECT extract(epoch FROM (make_date(
            extract(year FROM to_timestamp($1::bigint) AT TIME ZONE 'Europe/Berlin')::int,$2,$3)
            + time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint",
    )
    .bind(now)
    .bind(rule.start_month)
    .bind(rule.start_day)
    .fetch_one(&mut **tx)
    .await?)
}

pub(crate) async fn contribute(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
    override_now: Option<i64>,
) -> Result<bool, DurabilityError> {
    use oteryn_gameplay_quests::quest::bewitched;
    let subject = callback
        .item_on_target
        .as_ref()
        .ok_or(DurabilityError::InvalidStoredState)?;
    let rule = rule()?;
    lock(tx, world, rule, false).await?;
    // Sample AFTER the shared lock. A turn waiting across a deadline must not
    // change the outcome of a closed round. The supplied clock is for test time.
    let now = match override_now {
        Some(now) => now,
        None => clock(tx).await?,
    };
    let start = occurrence(tx, rule, now).await?;
    let Phase::Round(round) = phase(tx, world, rule, start, now).await? else {
        return Ok(false);
    };
    if subject.item == bewitched::FIREWOOD {
        return Ok(true);
    }
    let index = i16::try_from(round).map_err(|_| DurabilityError::InvalidStoredState)?;
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT quantity FROM game_world_event_rounds
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at=$3 AND round_index=$4",
    )
    .bind(world.as_bytes().as_slice()).bind(&rule.key).bind(start).bind(index)
    .fetch_optional(&mut **tx).await?;
    let Some(total) = rule.credit(
        round,
        &subject.item,
        current.unwrap_or_default(),
        i32::from(subject.count),
    ) else {
        return Ok(false);
    };
    sqlx::query(
        "INSERT INTO game_world_event_rounds(world_id,event_key,starts_at,round_index,quantity)
         VALUES(encode($1,'hex')::uuid,$2,$3,$4,$5)
         ON CONFLICT(world_id,event_key,starts_at,round_index) DO UPDATE SET quantity=EXCLUDED.quantity",
    )
    .bind(world.as_bytes().as_slice()).bind(&rule.key).bind(start).bind(index).bind(total)
    .execute(&mut **tx).await?;
    Ok(true)
}

async fn lock(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    rule: &Series,
    shared: bool,
) -> Result<(), DurabilityError> {
    let sql = if shared {
        "SELECT pg_advisory_xact_lock_shared(hashtextextended($2 || ':' || encode($1,'hex'),0))"
    } else {
        "SELECT pg_advisory_xact_lock(hashtextextended($2 || ':' || encode($1,'hex'),0))"
    };
    sqlx::query(sql)
        .bind(world.as_bytes().as_slice())
        .bind(&rule.key)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn clock(tx: &mut Transaction<'_, Postgres>) -> Result<i64, DurabilityError> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut **tx)
            .await?,
    )
}

pub(crate) async fn bewitched_wave_due(
    tx: &mut Transaction<'_, Postgres>,
    now_ms: i64,
    previous_ms: Option<i64>,
) -> Result<bool, DurabilityError> {
    let rule = rule()?;
    let now = now_ms / 1000;
    let start = occurrence(tx, rule, now).await?;
    if now < start || now >= rule.end(start) {
        return Ok(false);
    }
    let bytes: Vec<u8> =
        sqlx::query_scalar("SELECT decode(current_setting('oteryn.raid_world'),'hex')")
            .fetch_one(&mut **tx)
            .await?;
    let world = WorldId::decode(&bytes).map_err(|_| DurabilityError::InvalidStoredState)?;
    let Some((slot, _)) = slot(tx, rule, world, start, now).await? else {
        return Ok(false);
    };
    Ok(previous_ms.is_none_or(|last| last / 1000 < slot)
        && matches!(phase(tx, world, rule, start, now).await?, Phase::Round(_)))
}

async fn slot(
    tx: &mut Transaction<'_, Postgres>,
    rule: &Series,
    world: WorldId,
    start: i64,
    now: i64,
) -> Result<Option<(i64, bool)>, DurabilityError> {
    // A daily save must not reset the 25-minute clock. Retain the offset of
    // the first boot of this occurrence, even on a later Channel replay.
    let boot: Option<i64> = sqlx::query_scalar(
        "SELECT floor(extract(epoch FROM activated_at))::bigint FROM game_world_reset_epochs
         WHERE world_id=encode($1,'hex')::uuid AND activated_at>=to_timestamp($2::bigint)
         AND activated_at<=to_timestamp($3::bigint) ORDER BY reset_epoch LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .bind(start)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(boot.and_then(|boot| rule.raid_slot(world.as_bytes(), start, boot, now)))
}

pub(crate) async fn select_wave(
    tx: &mut Transaction<'_, Postgres>,
    key: &str,
    firing: [u8; 16],
    fired_at_ms: i64,
    creatures: &mut Vec<crate::durability::raid_runner::RaidCreaturePlan>,
) -> Result<(), DurabilityError> {
    let rule = rule()?;
    if key != rule.raid.key {
        return Ok(());
    }
    let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(world_id) FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid")
        .bind(firing.as_slice()).fetch_one(&mut **tx).await?;
    let world = WorldId::decode(&bytes).map_err(|_| DurabilityError::InvalidStoredState)?;
    let now = fired_at_ms / 1000;
    let start = occurrence(tx, rule, now).await?;
    if !matches!(slot(tx, rule, world, start, now).await?, Some((_, true))) {
        creatures.retain(|entry| entry.creature.as_str() != rule.raid.boss);
    }
    Ok(())
}

pub(crate) async fn bewitched_xp_percent(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    died_at_ms: u64,
) -> Result<i64, DurabilityError> {
    let now = i64::try_from(died_at_ms / 1000).map_err(|_| DurabilityError::InvalidStoredState)?;
    let rule = rule()?;
    let start = occurrence(tx, rule, now).await?;
    let end = rule.end(start);
    if now < end || now >= end + rule.bonus_seconds {
        return Ok(0);
    }
    Ok(rule.experience_percent(
        start,
        now,
        completed(tx, world, rule, start, rule.rounds()).await?,
    ))
}

async fn phase(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    rule: &Series,
    start: i64,
    now: i64,
) -> Result<Phase, DurabilityError> {
    let closed = rule.closed(start, now);
    let count = if closed == 0 {
        0
    } else {
        completed(tx, world, rule, start, closed).await?
    };
    Ok(rule.phase(start, now, count))
}

async fn completed(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    rule: &Series,
    start: i64,
    closed: u16,
) -> Result<u16, DurabilityError> {
    // Wait for in-flight offerings at the boundary without serializing
    // concurrent XP settlements for the duration of the bonus.
    lock(tx, world, rule, true).await?;
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_world_event_rounds
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at=$3
         AND round_index < $4 AND quantity=$5",
    )
    .bind(world.as_bytes().as_slice())
    .bind(&rule.key)
    .bind(start)
    .bind(i32::from(closed))
    .bind(rule.goal)
    .fetch_one(&mut **tx)
    .await?;
    u16::try_from(completed).map_err(|_| DurabilityError::InvalidStoredState)
}

pub(super) async fn announcement(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<Option<String>, DurabilityError> {
    let now = clock(tx).await?;
    let rule = rule()?;
    let start = occurrence(tx, rule, now).await?;
    if now < start || now >= rule.end(start) + rule.bonus_seconds {
        return Ok(None);
    }
    let phase = phase(tx, world, rule, start, now).await?;
    let message = match phase {
        Phase::Upcoming => return Ok(None),
        Phase::Round(round) => {
            let subject = &rule.subjects[usize::from(round)];
            let count: Option<i32> = sqlx::query_scalar(
                "SELECT quantity FROM game_world_event_rounds
                 WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at=$3 AND round_index=$4",
            )
            .bind(world.as_bytes().as_slice()).bind(&rule.key).bind(start).bind(i32::from(round))
            .fetch_optional(&mut **tx).await?;
            format!(
                "Bewitched: {} ({}/{}).",
                subject.name,
                count.unwrap_or_default(),
                rule.goal
            )
        }
        Phase::Succeeded => format!(
            "Bewitched succeeded. Creature experience is increased by {}%.",
            rule.experience_percent
        ),
        Phase::Failed => "Bewitched failed. The witches did not finish their brew.".into(),
    };
    Ok(Some(message))
}

pub(crate) async fn first_redemption_this_year(
    tx: &mut Transaction<'_, Postgres>,
    now: i64,
    previous: i64,
) -> Result<bool, DurabilityError> {
    if previous == 0 {
        return Ok(true);
    }
    Ok(sqlx::query_scalar(
        "SELECT extract(year FROM to_timestamp($1::bigint) AT TIME ZONE 'Europe/Berlin') >
                extract(year FROM to_timestamp($2::bigint) AT TIME ZONE 'Europe/Berlin')",
    )
    .bind(now)
    .bind(previous)
    .fetch_one(&mut **tx)
    .await?)
}
