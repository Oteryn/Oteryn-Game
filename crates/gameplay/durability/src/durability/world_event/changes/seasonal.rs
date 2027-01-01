//! World-keyed seasonal progress and Character-keyed claims use the existing event owner.
use super::*;
use crate::durability::{
    account_achievement::{
        AchievementCatalogueLookup, AchievementGrantRequest, AchievementSourceEvent,
        FencedGrantingCharacter, record_achievement_grant,
    },
    character_authority::observe_recovery_fence,
    character_progression::{assert_item_only_fence, assert_runtime_scope_fence},
    db::begin_observation_transaction,
    item_transfer::CurrentCharacterItemFence,
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::{CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
pub use oteryn_gameplay_world_change::owner::seasonal::Journal;
use oteryn_gameplay_world_change::owner::seasonal::{Progress, Season, Timing, seasons};

#[derive(Debug, Clone)]
pub struct BossDeath {
    pub season: &'static Season,
    pub cohort_year: u64,
    pub phase: usize,
    pub boss: String,
    pub at_ms: i64,
    pub participants: Vec<CharacterId>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub season: &'static Season,
    pub phase: Option<usize>,
    pub year: u64,
    pub available: Vec<String>,
}

async fn clock(
    tx: &mut Transaction<'_, Postgres>,
    season: &Season,
    at: Option<i64>,
) -> Result<(i32, i64, Timing), DurabilityError> {
    let (year, now, opens_at, closes_at, bonus_until, next_save_at) =
        sqlx::query_as::<_, (i32, i64, i64, i64, i64, i64)>(
            "WITH t AS (SELECT coalesce(to_timestamp($1::bigint / 1000.0),clock_timestamp()) AT TIME ZONE 'Europe/Berlin' AS local),
             d AS (SELECT local, extract(year FROM local)::integer AS y FROM t)
             SELECT y, floor(extract(epoch FROM local AT TIME ZONE 'Europe/Berlin')*1000)::bigint,
             (extract(epoch FROM make_timestamptz(y,$2,$3,10,0,0,'Europe/Berlin'))*1000)::bigint,
             (extract(epoch FROM make_timestamptz(y,$2,$4,10,0,0,'Europe/Berlin'))*1000)::bigint,
             (extract(epoch FROM make_timestamptz(y,$2,$5,10,0,0,'Europe/Berlin'))*1000)::bigint,
             (extract(epoch FROM game_server_save_at(game_server_save_day(local AT TIME ZONE 'Europe/Berlin')+1))*1000)::bigint
             FROM d",
        )
        .bind(at)
        .bind(i32::from(season.month))
        .bind(i32::from(season.first_day))
        .bind(i32::from(season.last_day))
        .bind(i32::from(season.reward_last_day))
        .fetch_one(&mut **tx)
        .await?;
    Ok((
        year,
        now,
        Timing {
            opens_at,
            closes_at,
            bonus_until,
            next_save_at,
        },
    ))
}

async fn progress(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    season: &Season,
    year: i32,
    lock: bool,
) -> Result<Progress, DurabilityError> {
    let statement = if lock {
        "SELECT progress FROM game_world_change_seasons
         WHERE world_id=encode($1,'hex')::uuid AND season_key=$2 AND season_year=$3 FOR UPDATE"
    } else {
        "SELECT progress FROM game_world_change_seasons
         WHERE world_id=encode($1,'hex')::uuid AND season_key=$2 AND season_year=$3"
    };
    let row = sqlx::query_scalar::<_, sqlx::types::Json<Progress>>(statement)
        .bind(world.as_bytes().as_slice())
        .bind(&season.key)
        .bind(year)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(row.map_or_else(Progress::default, |row| row.0))
}

impl DurabilityRoot {
    pub async fn credit_seasonal_boss(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        death: BossDeath,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                        return Ok(false);
                    }
                    let real_now: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    if death.at_ms < 0 || death.at_ms > real_now {
                        return Ok(false);
                    }
                    let world = scope.world_id();
                    let season = death.season;
                    let (year, now, timing) = clock(&mut tx, season, Some(death.at_ms)).await?;
                    if u64::try_from(year).ok() != Some(death.cohort_year)
                        || !(timing.opens_at..timing.closes_at).contains(&now)
                        || death.participants.is_empty()
                    {
                        return Ok(false);
                    }
                    sqlx::query(
                        "INSERT INTO game_world_change_seasons (world_id,season_key,season_year)
                VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(&season.key)
                    .bind(year)
                    .execute(&mut *tx)
                    .await?;
                    let mut state = progress(&mut tx, world, season, year, true).await?;
                    if !state.credit(&season.phases, timing, death.phase, &death.boss, now) {
                        return Ok(false);
                    }
                    sqlx::query(
                        "UPDATE game_world_change_seasons SET progress=$4
                WHERE world_id=encode($1,'hex')::uuid AND season_key=$2 AND season_year=$3",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(&season.key)
                    .bind(year)
                    .bind(sqlx::types::Json(state))
                    .execute(&mut *tx)
                    .await?;
                    let qualifies = season.participant_bosses.contains(&death.boss);
                    for character in death.participants.into_iter().filter(|_| qualifies) {
                        sqlx::query(
                            "INSERT INTO game_world_change_season_participants
                    (world_id,season_key,season_year,character_id)
                    SELECT world_id,$2,$3,character_id FROM game_character_roots
                    WHERE world_id=encode($1,'hex')::uuid AND character_id=encode($4,'hex')::uuid
                    ON CONFLICT DO NOTHING",
                        )
                        .bind(world.as_bytes().as_slice())
                        .bind(&season.key)
                        .bind(year)
                        .bind(character.as_bytes().as_slice())
                        .execute(&mut *tx)
                        .await?;
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(true)
                })
            })
            .await
    }

    pub async fn seasonal_bosses(&self, world: WorldId) -> Result<Vec<Snapshot>, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let mut result = Vec::new();
                for season in seasons() {
                    let (year, now, timing) = clock(tx, season, None).await?;
                    let state = progress(tx, world, season, year, false).await?;
                    let phase = state.active_phase(timing, now);
                    let available = phase.and_then(|idx| season.phases.get(idx)).map_or_else(
                        Vec::new,
                        |phase| {
                            phase
                                .bosses
                                .iter()
                                .filter(|boss| state.boss_available(phase, boss, now))
                                .cloned()
                                .collect()
                        },
                    );
                    result.push(Snapshot {
                        season,
                        phase,
                        year: u64::try_from(year)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        available,
                    });
                }
                Ok(result)
            })
        })
        .await
    }

    pub async fn seasonal_regeneration(
        &self,
        world: WorldId,
    ) -> Result<Option<(u64, u32)>, DurabilityError> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let mut bonus = None;
                for season in seasons() {
                    let (year, now, timing) = clock(tx, season, None).await?;
                    if progress(tx, world, season, year, false)
                        .await?
                        .bonus_active(timing, now)
                    {
                        bonus = bonus.max(Some((
                            season.regeneration_percent,
                            timing.bonus_until.abs_diff(now),
                        )));
                    }
                }
                Ok(bonus.map(|(percent, remaining)| (remaining, percent)))
            })
        })
        .await
    }

    pub async fn seasonal_journal(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        season: &'static Season,
        claim: bool,
    ) -> Result<Journal, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        // Only a claim writes. A read is a projection, which a later claim proves again.
        self.run_read(!claim, &mut (), move |holder, deadline, ()| Box::pin(async move {
            let mut tx = if claim {
                begin_semantic_transaction(holder, deadline).await?
            } else {
                begin_observation_transaction(holder, deadline).await?
            };
            let current = if claim {
                assert_recovery_fence(&mut tx, &recovery).await?;
                assert_item_only_fence(&mut tx, &fence, &node).await?.is_ok()
            } else {
                observe_recovery_fence(&mut tx, &recovery).await?;
                observe_item_only_fence(&mut tx, &fence, &node).await?.is_ok()
            };
            if !current {
                return Err(DurabilityError::Unavailable);
            }
            let world = fence.runtime_scope.world_id();
            let (year, now, timing) = clock(&mut tx, season, None).await?;
            let state = progress(&mut tx, world, season, year, false).await?;
            let participant = sqlx::query_scalar::<_, bool>("SELECT claimed FROM game_world_change_season_participants
                WHERE world_id=encode($1,'hex')::uuid AND season_key=$2 AND season_year=$3 AND character_id=encode($4,'hex')::uuid")
                .bind(world.as_bytes().as_slice()).bind(&season.key).bind(year)
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let result = state.journal(timing, now, participant);
            if !claim || result != Journal::Eligible {
                commit_semantic_read(tx, deadline).await?;
                return Ok(result);
            }
            let entries = oteryn_gameplay_progression::achievement_catalogue::parse_shards(
                &oteryn_gameplay_progression::achievement_catalogue::SHARDS,
            ).map_err(|_| DurabilityError::InvalidStoredState)?;
            let entry = entries.get(&season.achievement).filter(|entry| !entry.retired)
                .ok_or(DurabilityError::InvalidStoredState)?;
            let updated = sqlx::query("UPDATE game_world_change_season_participants SET claimed=true
                WHERE world_id=encode($1,'hex')::uuid AND season_key=$2 AND season_year=$3 AND character_id=encode($4,'hex')::uuid AND NOT claimed")
                .bind(world.as_bytes().as_slice()).bind(&season.key).bind(year)
                .bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
            if updated.rows_affected() != 0 {
                let granter = FencedGrantingCharacter::in_transaction(&mut tx, fence.character_id).await?;
                let event_id = Sha256::new().chain_update(world.as_bytes())
                    .chain_update(season.key.as_bytes()).chain_update(year.to_be_bytes())
                    .chain_update(fence.character_id.as_bytes()).finalize().to_vec();
                record_achievement_grant(&mut tx, granter, &AchievementGrantRequest {
                    achievement_key: season.achievement.clone(),
                    catalogue: AchievementCatalogueLookup::Earnable { revision: entry.revision.clone() },
                    source: AchievementSourceEvent { kind: "oteryn:world-change-season".into(), event_id },
                }).await?.map_err(|_| DurabilityError::InvalidStoredState)?;
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Journal::Claimed)
        })).await
    }
}
