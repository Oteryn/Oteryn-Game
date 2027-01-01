//! Shared timers and character participation join the existing reset and quest transactions.
use super::{DurabilityError, WorldId};
use crate::domain::CharacterId;
use crate::durability::account_achievement::EARNED_AWARDS;
use oteryn_gameplay_quests::quest::lightbearer::{self, Action};
use oteryn_gameplay_world_change::timed_objects::{Phase, Window};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

const HOUR: i64 = 3_600_000;

#[derive(sqlx::FromRow)]
struct Occurrence {
    starts_at_ms: i64,
    ends_at_ms: i64,
    rewards_until_ms: i64,
    refresh_ms: i64,
    deadlines_ms: Vec<i64>,
}

impl Occurrence {
    fn window(&self) -> Window {
        Window {
            starts_at: self.starts_at_ms,
            ends_at: self.ends_at_ms,
            rewards_until: self.rewards_until_ms,
            refresh_ms: self.refresh_ms,
        }
    }
}

pub(super) async fn record_reset(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<(), DurabilityError> {
    // BR 450104 specifies 10:00 local time and a 96-hour maintenance window.
    // The first reset can predate the opening by several hours.
    sqlx::query(
        "WITH local_reset AS (
            SELECT activated_at AT TIME ZONE 'Europe/Berlin' AS local_time
              FROM game_world_reset_epochs
             WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric
         ), bounds AS (
            SELECT (extract(epoch FROM ((date_trunc('year',local_time)
                         + interval '10 months 10 days 10 hours')
                         AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint AS start_ms,
                   (extract(epoch FROM ((date_trunc('year',local_time)
                         + interval '11 months') AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint AS reward_ms
              FROM local_reset WHERE extract(month FROM local_time)=11
                               AND extract(day FROM local_time)>=11
         )
         INSERT INTO game_world_timed_objects
         (world_id,event_key,starts_at_ms,ends_at_ms,rewards_until_ms,refresh_ms,deadlines_ms)
         SELECT encode($1,'hex')::uuid,$3,start_ms,start_ms+$4,reward_ms,$5,array_fill(start_ms+$5,ARRAY[$6])
           FROM bounds ON CONFLICT DO NOTHING",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .bind(lightbearer::EVENT)
    .bind(96 * HOUR)
    .bind(3 * HOUR)
    .bind(i32::try_from(lightbearer::BASINS).map_err(|_| DurabilityError::InvalidStoredState)?)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn clock(tx: &mut Transaction<'_, Postgres>) -> Result<i64, DurabilityError> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?,
    )
}

async fn load(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
    at: i64,
    lock: bool,
) -> Result<Option<Occurrence>, DurabilityError> {
    let query = if lock {
        "SELECT starts_at_ms,ends_at_ms,rewards_until_ms,refresh_ms,deadlines_ms
           FROM game_world_timed_objects WHERE world_id=encode($1,'hex')::uuid AND event_key=$2
             AND starts_at_ms<=$3 ORDER BY starts_at_ms DESC LIMIT 1 FOR UPDATE"
    } else {
        "SELECT starts_at_ms,ends_at_ms,rewards_until_ms,refresh_ms,deadlines_ms
           FROM game_world_timed_objects WHERE world_id=encode($1,'hex')::uuid AND event_key=$2
             AND starts_at_ms<=$3 ORDER BY starts_at_ms DESC LIMIT 1 FOR SHARE"
    };
    Ok(sqlx::query_as(query)
        .bind(world.as_bytes().as_slice())
        .bind(key)
        .bind(at)
        .fetch_optional(&mut **tx)
        .await?)
}

pub(crate) async fn status(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
    at: Option<i64>,
) -> Result<(Phase, i64), DurabilityError> {
    let lookup = match at {
        Some(at) => at,
        None => clock(tx).await?,
    };
    let Some(run) = load(tx, world, key, lookup, false).await? else {
        return Ok((Phase::Closed, 0));
    };
    let now = match at {
        Some(at) => at,
        None => clock(tx).await?,
    };
    let phase = run.window().phase(&run.deadlines_ms, now);
    Ok((
        phase,
        if phase == Phase::Reward {
            run.rewards_until_ms
        } else {
            0
        },
    ))
}

/// The existing quest writer invokes these operations only after physical proof.
#[derive(Clone, Copy)]
enum Participation {
    Visit,
    Issue { permit_ms: i64 },
    Refresh(usize),
    Claim { all: bool },
}

pub(crate) async fn admit_lightbearer(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    character: CharacterId,
    action: Action,
) -> Result<Option<i64>, DurabilityError> {
    let participation = match action {
        Action::Visit => Participation::Visit,
        Action::Torch => Participation::Issue {
            permit_ms: 24 * HOUR,
        },
        Action::Basin(index) => Participation::Refresh(index),
        Action::Reward { all } => Participation::Claim { all },
        Action::Deed => Participation::Claim { all: true },
    };
    let Some((start, all)) = admit(tx, world, character, lightbearer::EVENT, participation).await?
    else {
        return Ok(None);
    };
    if let Action::Basin(index) = action {
        let occurrence = Sha256::new()
            .chain_update(world.as_bytes())
            .chain_update(character.as_bytes())
            .chain_update(start.to_be_bytes())
            .chain_update(
                u32::try_from(index)
                    .map_err(|_| DurabilityError::InvalidStoredState)?
                    .to_be_bytes(),
            )
            .finalize();
        let keys = [EARNED_AWARDS.basin, EARNED_AWARDS.all_basins];
        crate::durability::account_achievement::grant_missing(
            tx,
            character,
            &keys[..1 + usize::from(all)],
            "oteryn:lightbearer",
            &occurrence,
        )
        .await?;
    }
    Ok(Some(start))
}

async fn admit(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    character: CharacterId,
    key: &str,
    action: Participation,
) -> Result<Option<(i64, bool)>, DurabilityError> {
    let lookup = clock(tx).await?;
    let Some(mut run) = load(tx, world, key, lookup, true).await? else {
        return Ok(None);
    };
    // Evaluate after acquiring the World lock. Waiting cannot revive an expired basin.
    let now = clock(tx).await?;
    let phase = run.window().phase(&run.deadlines_ms, now);
    let world = world.as_bytes().as_slice();
    let id = character.as_bytes().as_slice();
    let start = run.starts_at_ms;
    if matches!(action, Participation::Visit) {
        return Ok(matches!(phase, Phase::Active | Phase::Reward).then_some((start, false)));
    }
    if let Participation::Issue { permit_ms } = action
        && phase == Phase::Active
    {
        let inserted = sqlx::query(
            "INSERT INTO game_world_timed_object_participants
             (world_id,event_key,starts_at_ms,character_id,permit_until_ms)
             VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,$5)
             ON CONFLICT DO NOTHING",
        )
        .bind(world)
        .bind(key)
        .bind(start)
        .bind(id)
        .bind(now.saturating_add(permit_ms))
        .execute(&mut **tx)
        .await?
        .rows_affected()
            == 1;
        return Ok(inserted.then_some((start, false)));
    }

    let participant: Option<(i64, i64)> = sqlx::query_as(
        "SELECT permit_until_ms,contributions FROM game_world_timed_object_participants
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at_ms=$3
           AND character_id=encode($4,'hex')::uuid",
    )
    .bind(world)
    .bind(key)
    .bind(start)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((permit, credits)) = participant else {
        return Ok(None);
    };
    match action {
        Participation::Refresh(index) if permit > now && index < run.deadlines_ms.len() => {
            let bit = 1_i64 << index;
            if credits & bit != 0 || !run.window().refresh(&mut run.deadlines_ms, index, now) {
                return Ok(None);
            }
            sqlx::query(
                "UPDATE game_world_timed_objects SET deadlines_ms=$4
                 WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at_ms=$3",
            )
            .bind(world)
            .bind(key)
            .bind(start)
            .bind(&run.deadlines_ms)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "UPDATE game_world_timed_object_participants SET contributions=contributions|$5
                 WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND starts_at_ms=$3
                   AND character_id=encode($4,'hex')::uuid",
            )
            .bind(world)
            .bind(key)
            .bind(start)
            .bind(id)
            .bind(bit)
            .execute(&mut **tx)
            .await?;
            let all = (credits | bit).count_ones() as usize == run.deadlines_ms.len();
            Ok(Some((start, all)))
        }
        Participation::Claim { all } if phase == Phase::Reward => {
            let count = credits.count_ones() as usize;
            Ok((count > 0 && (!all || count == run.deadlines_ms.len())).then_some((start, false)))
        }
        _ => Ok(None),
    }
}

impl super::DurabilityRoot {
    /// Advisory read for a currently visible timed object. Refresh uses the
    /// independently fenced Quest writer and rechecks every timer.
    pub async fn timed_world_object_remaining_ms(
        &self,
        world: WorldId,
        event: &'static str,
        index: usize,
    ) -> Result<Option<i64>, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    let lookup = clock(&mut tx).await?;
                    let Some(run) = load(&mut tx, world, event, lookup, false).await? else {
                        return Ok(None);
                    };
                    let now = clock(&mut tx).await?;
                    let remaining = if run.window().phase(&run.deadlines_ms, now) == Phase::Active {
                        run.deadlines_ms
                            .get(index)
                            .map(|expiry| expiry.saturating_sub(now))
                    } else {
                        None
                    };
                    super::commit_semantic_read(tx, deadline).await?;
                    Ok(remaining)
                })
            })
            .await
    }
}
