//! The rows one scheduler pass reads and writes as sets, so its round trips do
//! not grow with the catalogue. The caller holds the World raid lock.
use super::calendar::{self, RaidCalendarClock};
use super::storage::{self, StoredSchedule};
use super::{ProductionKey, RaidSchedule, RaidTransition, WorldId, activity, lua};
use crate::durability::DurabilityError;
use oteryn_gameplay_encounter_rules::raid::{
    LuaRaidCheck, LuaRaidPolicy, LuaRaidState, LuaRaidTransition, lua_raid_roll,
};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeMap;

pub(super) enum LuaSelection {
    NotDue,
    AwaitActivity,
    Checked(LuaRaidTransition),
}

pub(super) struct RaidPass {
    world: WorldId,
    reset_epoch: u64,
    now_ms: i64,
    clock: Option<RaidCalendarClock>,
    active_players: Option<Option<u32>>,
    stored: BTreeMap<String, StoredSchedule>,
    lua: BTreeMap<String, LuaRaidState>,
    schedules: BTreeMap<String, RaidSchedule>,
    sources: BTreeMap<String, i16>,
    lua_states: BTreeMap<String, LuaRaidState>,
}

impl RaidPass {
    pub(super) fn new(world: WorldId, reset_epoch: u64, now_ms: i64) -> Self {
        Self {
            world,
            reset_epoch,
            now_ms,
            clock: None,
            active_players: None,
            stored: BTreeMap::new(),
            lua: BTreeMap::new(),
            schedules: BTreeMap::new(),
            sources: BTreeMap::new(),
            lua_states: BTreeMap::new(),
        }
    }

    /// The calendar of this pass. Most checks never need it.
    pub(super) async fn clock(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<RaidCalendarClock, DurabilityError> {
        if let Some(clock) = self.clock {
            return Ok(clock);
        }
        let clock = calendar::clock(tx, self.world, self.now_ms).await?;
        self.clock = Some(clock);
        Ok(clock)
    }

    /// The World's active players, or None while a current report is missing.
    async fn active_players(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<Option<u32>, DurabilityError> {
        if let Some(count) = self.active_players {
            return Ok(count);
        }
        let count = activity::world_count(tx, self.world, self.reset_epoch, self.now_ms).await?;
        self.active_players = Some(count);
        Ok(count)
    }

    /// Lock every key in one stable order, then read. The read is a later
    /// statement, so its snapshot includes whatever a lock waited for.
    pub(super) async fn load(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        keys: &[&str],
        lua_keys: &[&str],
    ) -> Result<(), DurabilityError> {
        if keys.is_empty() {
            return Ok(());
        }
        // The same lock key as `super::lock`. The sort is finished in the
        // subquery before the outer select takes the first lock.
        sqlx::query("SELECT pg_advisory_xact_lock(k.lock_key) FROM (SELECT hashtextextended('oteryn:raid:' || encode($1,'hex') || ':' || n.raid_key,0) AS lock_key FROM unnest($2::text[]) AS n(raid_key) ORDER BY n.raid_key COLLATE \"C\") k")
            .bind(self.world.as_bytes().as_slice()).bind(keys).execute(&mut **tx).await?;
        self.stored = storage::load_all(tx, self.world, keys)
            .await
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.lua = lua::load_all(tx, self.world, lua_keys).await?;
        Ok(())
    }

    /// The stored schedule, or a new one that the next flush inserts.
    pub(super) fn open(
        &mut self,
        key: &ProductionKey,
        source_kind: i16,
    ) -> Result<RaidSchedule, DurabilityError> {
        let (schedule, recorded_source) = match self.stored.get(key.as_str()) {
            Some((schedule, source)) => (schedule.clone(), *source),
            None => {
                let initial = RaidSchedule::initial_at_world_epoch(self.reset_epoch, self.now_ms)
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                self.record(key, initial.clone());
                (initial, None)
            }
        };
        match recorded_source {
            Some(recorded) if recorded != source_kind => {
                return Err(DurabilityError::InvalidStoredState);
            }
            Some(_) => {}
            None => {
                self.sources.insert(key.as_str().to_owned(), source_kind);
            }
        }
        Ok(schedule)
    }

    pub(super) fn record(&mut self, key: &ProductionKey, schedule: RaidSchedule) {
        self.schedules.insert(key.as_str().to_owned(), schedule);
    }

    async fn lua_state(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        key: &ProductionKey,
    ) -> Result<LuaRaidState, DurabilityError> {
        if let Some(state) = self.lua.get(key.as_str()) {
            return Ok(state.clone());
        }
        let clock = self.clock(tx).await?;
        let initial = LuaRaidState::initial(self.now_ms, clock.day)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.record_lua(key, initial.clone());
        Ok(initial)
    }

    /// Plan one Lua check. The caller records the returned state with the
    /// schedule transition it selects.
    pub(super) async fn check_lua(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        key: &ProductionKey,
        policy: &LuaRaidPolicy,
        due_at_ms: i64,
        running: bool,
    ) -> Result<LuaSelection, DurabilityError> {
        let before = self.lua_state(tx, key).await?;
        if self.now_ms < due_at_ms || self.now_ms < before.next_check_at_ms {
            return Ok(LuaSelection::NotDue);
        }
        let active_players = if policy.min_active_players == 0 || running {
            0
        } else if let Some(count) = self.active_players(tx).await? {
            count
        } else {
            return Ok(LuaSelection::AwaitActivity);
        };
        let clock = self.clock(tx).await?;
        let (day, weekday) =
            lua::check_calendar(clock.day, clock.weekday, clock.civil_day, before.check_day);
        let check = LuaRaidCheck {
            now_ms: self.now_ms,
            day,
            weekday,
            server_save_at_ms: clock.server_save_at_ms,
            active_players,
            running,
            roll: lua_raid_roll(self.world, key, before.check_ordinal)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        };
        before
            .plan(policy, check)
            .map(LuaSelection::Checked)
            .map_err(|_| DurabilityError::InvalidStoredState)
    }

    pub(super) fn record_lua(&mut self, key: &ProductionKey, state: LuaRaidState) {
        self.lua.insert(key.as_str().to_owned(), state.clone());
        self.lua_states.insert(key.as_str().to_owned(), state);
    }

    /// Write everything recorded so far: schedules, then the rows that
    /// reference them.
    pub(super) async fn flush(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), DurabilityError> {
        let schedules = std::mem::take(&mut self.schedules);
        if !schedules.is_empty() {
            storage::write_schedules(tx, self.world, &schedules)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        }
        let sources = std::mem::take(&mut self.sources);
        if !sources.is_empty() {
            let (keys, kinds): (Vec<_>, Vec<_>) = sources.into_iter().unzip();
            sqlx::query("INSERT INTO game_world_raid_schedule_sources(world_id,raid_key,source_kind) SELECT encode($1,'hex')::uuid,n.raid_key,n.source_kind FROM unnest($2::text[],$3::smallint[]) AS n(raid_key,source_kind) ORDER BY n.raid_key ON CONFLICT DO NOTHING")
                .bind(self.world.as_bytes().as_slice()).bind(&keys).bind(&kinds).execute(&mut **tx).await?;
            // Another writer may own the row; only the stored class counts.
            let matching: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_schedule_sources s JOIN unnest($2::text[],$3::smallint[]) AS n(raid_key,source_kind) ON n.raid_key=s.raid_key AND n.source_kind=s.source_kind WHERE s.world_id=encode($1,'hex')::uuid")
                .bind(self.world.as_bytes().as_slice()).bind(&keys).bind(&kinds).fetch_one(&mut **tx).await?;
            if usize::try_from(matching) != Ok(keys.len()) {
                return Err(DurabilityError::InvalidStoredState);
            }
        }
        let lua_states = std::mem::take(&mut self.lua_states);
        if !lua_states.is_empty() {
            lua::write_all(tx, self.world, &lua_states).await?;
        }
        Ok(())
    }

    /// Any transition that writes a firing is planned from the row as stored,
    /// not from this pass's snapshot. A runner of another Channel of this World,
    /// on this node or another one, writes firings without the World raid lock;
    /// today the admission relation fence serializes it with this pass. The
    /// reload keeps the firing right without relying on that fence.
    pub(super) async fn flush_and_reload(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        key: &ProductionKey,
    ) -> Result<RaidSchedule, DurabilityError> {
        self.flush(tx).await?;
        storage::load(tx, self.world, key)
            .await
            .map_err(|_| DurabilityError::InvalidStoredState)?
            .filter(|schedule| schedule.reset_epoch == self.reset_epoch)
            .ok_or(DurabilityError::InvalidStoredState)
    }

    /// Write one transition that inserts or changes a firing row.
    pub(super) async fn write_firing(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        transition: &RaidTransition,
        class: storage::PublicRaidClass,
    ) -> Result<(), DurabilityError> {
        storage::write_transition(tx, self.world, transition.key(), transition, class)
            .await
            .map_err(|_| DurabilityError::Unavailable)
    }
}
