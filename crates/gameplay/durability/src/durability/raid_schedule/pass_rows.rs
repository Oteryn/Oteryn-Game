//! The schedule rows of one scheduler pass. They are read once, after the World lock and every
//! raid lock of the pass, and the changes that start no raid are written together.
//!
//! A pass checks every raid of the World about once a minute and starts almost none of them.
//! One statement per raid and step kept the holder for the whole catalogue.
use super::{ProductionKey, RaidSchedule, RaidTransition, WorldId, storage};
use crate::durability::DurabilityError;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use std::collections::BTreeMap;

pub(super) struct PassRows {
    world: WorldId,
    stored: BTreeMap<String, PgRow>,
    /// Rows the pass has to create, by raid key.
    missing: BTreeMap<String, Missing>,
    /// The revision each row still has in the database, and its state after this pass.
    changed: BTreeMap<String, (u64, RaidSchedule)>,
}

struct Missing {
    /// `None` when only the source row is missing.
    initial: Option<RaidSchedule>,
    source_kind: i16,
}

impl PassRows {
    /// Takes the raid locks in candidate order and only then reads the rows, so a writer that
    /// held one of those locks is finished and visible. The caller holds the World lock.
    pub(super) async fn lock_and_load(
        tx: &mut Transaction<'_, Postgres>,
        world: WorldId,
        keys: Vec<String>,
    ) -> Result<Self, DurabilityError> {
        // The same lock name as `super::lock`.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:raid:' || encode($1,'hex') || ':' || k.raid_key,0)) FROM (SELECT raid_key FROM unnest($2::text[]) WITH ORDINALITY AS c(raid_key,n) ORDER BY n OFFSET 0) k")
            .bind(world.as_bytes().as_slice()).bind(keys.clone()).execute(&mut **tx).await?;
        let mut stored = BTreeMap::new();
        for row in storage::load_rows(tx, world, keys).await? {
            let key: String = row.try_get("raid_key")?;
            stored.insert(key, row);
        }
        Ok(Self {
            world,
            stored,
            missing: BTreeMap::new(),
            changed: BTreeMap::new(),
        })
    }

    /// The raid's schedule. A raid without rows gets its initial schedule and source here;
    /// a stored source of another kind is an error.
    pub(super) fn take(
        &mut self,
        key: &ProductionKey,
        source_kind: i16,
        reset_epoch: u64,
        now_ms: i64,
    ) -> Result<RaidSchedule, DurabilityError> {
        let (schedule, initial, recorded): (_, _, Option<i16>) =
            match self.stored.remove(key.as_str()) {
                Some(row) => {
                    let schedule =
                        storage::decode(&row).map_err(|_| DurabilityError::InvalidStoredState)?;
                    (schedule, None, row.try_get("source_kind")?)
                }
                None => {
                    let initial = RaidSchedule::initial_at_world_epoch(reset_epoch, now_ms)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    (initial.clone(), Some(initial), None)
                }
            };
        match recorded {
            Some(kind) if kind != source_kind => return Err(DurabilityError::InvalidStoredState),
            Some(_) => {}
            None => {
                self.missing.insert(
                    key.as_str().to_owned(),
                    Missing {
                        initial,
                        source_kind,
                    },
                );
            }
        }
        Ok(schedule)
    }

    /// Creates the missing rows now, for a caller about to write a row that refers to them.
    pub(super) async fn insert_missing(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), DurabilityError> {
        if self.missing.is_empty() {
            return Ok(());
        }
        let missing = std::mem::take(&mut self.missing);
        let mut initial = Columns::default();
        let (mut keys, mut kinds) = (Vec::new(), Vec::new());
        for (key, row) in &missing {
            if let Some(schedule) = &row.initial {
                initial.push(key, schedule);
            }
            keys.push(key.clone());
            kinds.push(row.source_kind);
        }
        if !initial.keys.is_empty() {
            initial.insert(tx, self.world).await?;
        }
        sqlx::query("INSERT INTO public.game_world_raid_schedule_sources(world_id,raid_key,source_kind) SELECT encode($1,'hex')::uuid,u.raid_key,u.source_kind FROM unnest($2::text[],$3::smallint[]) AS u(raid_key,source_kind) ON CONFLICT DO NOTHING")
            .bind(self.world.as_bytes().as_slice()).bind(keys.clone()).bind(kinds).execute(&mut **tx).await?;
        // A row that was already there keeps its values, and must then be the expected one.
        let rows = storage::load_rows(tx, self.world, keys).await?;
        if rows.len() != missing.len() {
            return Err(DurabilityError::InvalidStoredState);
        }
        for row in rows {
            let key: String = row.try_get("raid_key")?;
            let expected = missing
                .get(&key)
                .ok_or(DurabilityError::InvalidStoredState)?;
            if row.try_get::<Option<i16>, _>("source_kind")? != Some(expected.source_kind) {
                return Err(DurabilityError::InvalidStoredState);
            }
            if let Some(initial) = &expected.initial {
                let stored =
                    storage::decode(&row).map_err(|_| DurabilityError::InvalidStoredState)?;
                if stored != *initial {
                    return Err(DurabilityError::InvalidStoredState);
                }
            }
        }
        Ok(())
    }

    /// Records one transition. A change of the raid's firing is written at once, because its
    /// targets refer to it; every other change waits for [`Self::finish`].
    pub(super) async fn write(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        key: &ProductionKey,
        transition: &RaidTransition,
    ) -> Result<(), DurabilityError> {
        let (before, after) = (transition.before(), transition.after());
        if before.latest_firing == after.latest_firing {
            self.changed
                .entry(key.as_str().to_owned())
                .and_modify(|(_, state)| *state = after.clone())
                .or_insert_with(|| (before.revision, after.clone()));
            return Ok(());
        }
        self.insert_missing(tx).await?;
        // This write carries the whole state, an earlier waiting change of the raid included.
        self.changed.remove(key.as_str());
        storage::write_transition(tx, self.world, key, transition)
            .await
            .map_err(|_| DurabilityError::Unavailable)
    }

    /// Writes everything that still waits. The caller commits after it.
    pub(super) async fn finish(
        mut self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<(), DurabilityError> {
        self.insert_missing(tx).await?;
        if self.changed.is_empty() {
            return Ok(());
        }
        let mut after = Columns::default();
        let mut expected = Vec::with_capacity(self.changed.len());
        for (key, (revision, state)) in &self.changed {
            after.push(key, state);
            expected.push(revision.to_string());
        }
        if after.update(tx, self.world, expected).await? != self.changed.len() as u64 {
            return Err(DurabilityError::InvalidStoredState);
        }
        Ok(())
    }
}

/// Schedule rows as one array per column.
#[derive(Default)]
struct Columns {
    keys: Vec<String>,
    revision: Vec<String>,
    reset_epoch: Vec<String>,
    check_ordinal: Vec<String>,
    next_firing_ordinal: Vec<String>,
    next_check_at_ms: Vec<i64>,
    last_fired_at_ms: Vec<Option<i64>>,
    last_fixed_slot_ms: Vec<Option<i64>>,
    retired: Vec<bool>,
}

impl Columns {
    fn push(&mut self, key: &str, state: &RaidSchedule) {
        self.keys.push(key.to_owned());
        self.revision.push(state.revision.to_string());
        self.reset_epoch.push(state.reset_epoch.to_string());
        self.check_ordinal.push(state.check_ordinal.to_string());
        self.next_firing_ordinal
            .push(state.next_firing_ordinal.to_string());
        self.next_check_at_ms.push(state.next_check_at_ms);
        self.last_fired_at_ms.push(state.last_fired_at_ms);
        self.last_fixed_slot_ms.push(state.last_fixed_slot_ms);
        self.retired.push(state.retired);
    }

    async fn insert(
        self,
        tx: &mut Transaction<'_, Postgres>,
        world: WorldId,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT INTO public.game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,last_fired_at_ms,last_fixed_slot_ms,retired) SELECT encode($1,'hex')::uuid,u.raid_key,u.revision::numeric,u.reset_epoch::numeric,u.check_ordinal::numeric,u.next_firing_ordinal::numeric,u.next_check_at_ms,u.last_fired_at_ms,u.last_fixed_slot_ms,u.retired FROM unnest($2::text[],$3::text[],$4::text[],$5::text[],$6::text[],$7::bigint[],$8::bigint[],$9::bigint[],$10::boolean[]) AS u(raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,last_fired_at_ms,last_fixed_slot_ms,retired) ON CONFLICT DO NOTHING")
            .bind(world.as_bytes().as_slice()).bind(self.keys).bind(self.revision).bind(self.reset_epoch)
            .bind(self.check_ordinal).bind(self.next_firing_ordinal).bind(self.next_check_at_ms)
            .bind(self.last_fired_at_ms).bind(self.last_fixed_slot_ms).bind(self.retired)
            .execute(&mut **tx).await?;
        Ok(())
    }

    /// Updates the rows still at their `expected` revision and returns how many those were.
    async fn update(
        self,
        tx: &mut Transaction<'_, Postgres>,
        world: WorldId,
        expected: Vec<String>,
    ) -> Result<u64, sqlx::Error> {
        let written = sqlx::query("UPDATE public.game_world_raid_schedules s SET revision=u.revision::numeric,reset_epoch=u.reset_epoch::numeric,check_ordinal=u.check_ordinal::numeric,next_firing_ordinal=u.next_firing_ordinal::numeric,next_check_at_ms=u.next_check_at_ms,last_fired_at_ms=u.last_fired_at_ms,last_fixed_slot_ms=u.last_fixed_slot_ms,retired=u.retired FROM unnest($2::text[],$3::text[],$4::text[],$5::text[],$6::text[],$7::bigint[],$8::bigint[],$9::bigint[],$10::boolean[],$11::text[]) AS u(raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,last_fired_at_ms,last_fixed_slot_ms,retired,expected) WHERE s.world_id=encode($1,'hex')::uuid AND s.raid_key=u.raid_key AND s.revision=u.expected::numeric")
            .bind(world.as_bytes().as_slice()).bind(self.keys).bind(self.revision).bind(self.reset_epoch)
            .bind(self.check_ordinal).bind(self.next_firing_ordinal).bind(self.next_check_at_ms)
            .bind(self.last_fired_at_ms).bind(self.last_fixed_slot_ms).bind(self.retired).bind(expected)
            .execute(&mut **tx).await?;
        Ok(written.rows_affected())
    }
}
