//! Shared timed creature state under the existing World/reset authority.
use super::*;
use crate::durability::character_progression::assert_runtime_scope_fence;
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
pub use oteryn_gameplay_world_change::owner::creature_cycle::{
    Cohort, Cycle, HORSE_STATION, HORSE_STATION_STABLED, Rule,
};

#[derive(Clone, Copy)]
pub struct Observation {
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    pub reset_epoch: u64,
    pub qualifying_return: Option<i64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub cycle_generation: i64,
    pub wave: Option<u16>,
}

struct State {
    epoch: u64,
    cycle: Cycle,
    started_this_epoch: bool,
}

async fn lock_state(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    rule: Rule,
) -> Result<Option<(State, u64, i64, i64)>, DurabilityError> {
    let id = world.as_bytes().as_slice();
    // A lock even for the absent initial row serializes startup, rental and travel.
    occurrence::lock(tx, world).await?;
    let reset: Option<(String, i64)> = sqlx::query_as(
        "SELECT a.reset_epoch::text,floor(extract(epoch FROM e.activated_at)*1000)::bigint \
         FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) \
         WHERE a.world_id=encode($1,'hex')::uuid AND NOT EXISTS(SELECT 1 FROM game_world_reset_jobs j \
         WHERE j.world_id=a.world_id AND j.phase='RETIRING')",
    ).bind(id).fetch_optional(&mut **tx).await?;
    let Some((epoch_id, activated)) = reset else { return Ok(None); };
    let epoch = epoch_id.parse().map_err(|_| DurabilityError::InvalidStoredState)?;
    let previous: Option<(String, i64, Option<i64>, bool)> = sqlx::query_as(
        "SELECT reset_epoch::text,generation,started_ms,started_this_epoch \
         FROM game_world_change_creature_cycles WHERE world_id=encode($1,'hex')::uuid AND change_key=$2",
    ).bind(id).bind(rule.key).fetch_optional(&mut **tx).await?;
    let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
        .fetch_one(&mut **tx).await?;
    let state = match previous {
        Some((previous, generation, started_ms, started_this_epoch)) => State {
            epoch: previous.parse().map_err(|_| DurabilityError::InvalidStoredState)?,
            cycle: Cycle { generation, started_ms },
            started_this_epoch,
        },
        None => State { epoch, cycle: Cycle::default(), started_this_epoch: false },
    };
    Ok(Some((state, epoch, activated, now)))
}

impl State {
    fn advance(&mut self, rule: Rule, epoch: u64, activated: i64, now: i64) {
        if self.epoch < epoch {
            // Wiki BR rev 404829: insufficient rentals cause escape at the next save.
            let fallback = rule.fallback_at_reset
                && !self.started_this_epoch && self.cycle.expire(rule, activated).started_ms.is_none();
            self.epoch = epoch;
            self.started_this_epoch = self.cycle.wave(rule, activated).is_some() || fallback;
            if fallback {
                self.cycle = self.cycle.expire(rule, activated).start(activated);
            }
        }
        self.cycle = self.cycle.expire(rule, now);
    }
}

async fn store(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    rule: Rule,
    state: &State,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_world_change_creature_cycles(world_id,change_key,reset_epoch,generation,started_ms,started_this_epoch) \
         VALUES(encode($1,'hex')::uuid,$2,$3::text::numeric,$4,$5,$6) \
         ON CONFLICT (world_id,change_key) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch, \
         generation=EXCLUDED.generation,started_ms=EXCLUDED.started_ms,started_this_epoch=EXCLUDED.started_this_epoch \
         WHERE (game_world_change_creature_cycles.reset_epoch,game_world_change_creature_cycles.generation, \
         game_world_change_creature_cycles.started_ms,game_world_change_creature_cycles.started_this_epoch) \
         IS DISTINCT FROM (EXCLUDED.reset_epoch,EXCLUDED.generation,EXCLUDED.started_ms,EXCLUDED.started_this_epoch)",
    ).bind(world.as_bytes().as_slice()).bind(rule.key).bind(state.epoch.to_string())
        .bind(state.cycle.generation).bind(state.cycle.started_ms).bind(state.started_this_epoch)
        .execute(&mut **tx).await?;
    Ok(())
}

pub(super) async fn station_active(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
) -> Result<bool, DurabilityError> {
    let Some((mut state, epoch, activated, now)) = lock_state(tx, world, HORSE_STATION).await?
    else { return Ok(false); };
    state.advance(HORSE_STATION, epoch, activated, now);
    let escaped = state.cycle.wave(HORSE_STATION, now).is_some();
    Ok(if key == HORSE_STATION_STABLED { !escaped } else { escaped })
}

impl DurabilityRoot {
    pub async fn poll_world_creature_cycle(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        rule: Rule,
        observed: Observation,
    ) -> Result<Option<Projection>, DurabilityError> {
        let recovery = authority.record_for(self).map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if !assert_runtime_scope_fence(&mut tx, observed.scope, observed.generation, &node).await? {
                return Ok(None);
            }
            let world = observed.scope.world_id();
            let Some((mut state, epoch, activated, now)) = lock_state(&mut tx, world, rule).await?
            else { return Ok(None); };
            if epoch != observed.reset_epoch {
                return Ok(None);
            }
            state.advance(rule, epoch, activated, now);
            if observed.qualifying_return == Some(state.cycle.generation) {
                state.cycle = state.cycle.stable_entry(rule, now, 0);
            }
            store(&mut tx, world, rule, &state).await?;
            let projection = Projection { cycle_generation: state.cycle.generation, wave: state.cycle.wave(rule, now) };
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Some(projection))
        })).await
    }
}

pub(crate) async fn rent_station_horse(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<bool, DurabilityError> {
    let rule = HORSE_STATION;
    let Some((mut state, epoch, activated, now)) = lock_state(tx, world, rule).await?
    else { return Ok(false); };
    state.advance(rule, epoch, activated, now);
    if state.cycle.wave(rule, now).is_some() {
        return Ok(false);
    }
    let draw: i64 = sqlx::query_scalar("SELECT floor(random()*$1::integer)::bigint")
        .bind(i32::try_from(rule.start_outcomes).map_err(|_| DurabilityError::InvalidStoredState)?)
        .fetch_one(&mut **tx)
        .await?;
    let draw = u64::try_from(draw).map_err(|_| DurabilityError::InvalidStoredState)?;
    state.cycle = state.cycle.paid_start(rule, now, draw);
    state.started_this_epoch |= state.cycle.started_ms.is_some();
    store(tx, world, rule, &state).await?;
    Ok(true)
}

impl DurabilityRoot {
    /// Remaining seconds from the durable rental's Quest clock, rechecked
    /// against the exact current gameplay session.
    pub async fn station_horse_rental(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    ) -> Result<Option<(u8, u64)>, DurabilityError> {
        use crate::durability::character_progression::assert_gameplay_fence;
        use oteryn_gameplay_quests::quest::authored_bindings::HORSE_RENTAL_TRACK;
        let recovery = authority.record_for(self).map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if assert_gameplay_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(None);
            }
            let rental: Option<(i64, i64)> = sqlx::query_as(
                "SELECT value,floor(extract(epoch FROM clock_timestamp()))::bigint \
                 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
            ).bind(fence.character_id.as_bytes().as_slice()).bind(HORSE_RENTAL_TRACK)
                .fetch_optional(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            let duration = HORSE_RENTAL_SECONDS;
            Ok(rental.and_then(|(start, now)| {
                let elapsed = u64::try_from(now.checked_sub(start)?).ok()?;
                let left = duration.checked_sub(elapsed).filter(|left| *left > 0)?;
                let variant = u8::try_from((start ^ i64::from(fence.character_id.as_bytes()[15])).rem_euclid(3)).ok()?;
                Some((variant, left))
            }))
        })).await
    }
}

const HORSE_RENTAL_SECONDS: u64 = 86_400;

pub(crate) async fn escape_generation_active(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    generation: i64,
) -> Result<bool, DurabilityError> {
    let rule = HORSE_STATION;
    let Some((mut state, epoch, activated, now)) = lock_state(tx, world, rule).await? else {
        return Ok(false);
    };
    state.advance(rule, epoch, activated, now);
    Ok(state.cycle.generation == generation && state.cycle.wave(rule, now).is_some())
}
