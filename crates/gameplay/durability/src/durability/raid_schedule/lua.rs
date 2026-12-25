use super::WorldId;
use crate::durability::DurabilityError;
use oteryn_gameplay_encounter_rules::raid::{LuaRaidPolicy, LuaRaidState};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct LuaRaidScheduleCandidate {
    pub policy: LuaRaidPolicy,
}

/// Lock and read the adaptive state of one pass's Lua raids.
pub(super) async fn load_all(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    keys: &[&str],
) -> Result<BTreeMap<String, LuaRaidState>, DurabilityError> {
    if keys.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT raid_key,state::text FROM game_world_raid_lua_states WHERE world_id=encode($1,'hex')::uuid AND raid_key=ANY($2::text[]) ORDER BY raid_key FOR UPDATE")
        .bind(world.as_bytes().as_slice()).bind(keys).fetch_all(&mut **tx).await?;
    rows.into_iter()
        .map(|(key, raw)| {
            serde_json::from_str(&raw)
                .map(|state| (key, state))
                .map_err(|_| DurabilityError::InvalidStoredState)
        })
        .collect()
}

pub(super) async fn write_all(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    states: &BTreeMap<String, LuaRaidState>,
) -> Result<(), DurabilityError> {
    let bodies = states
        .values()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query("INSERT INTO game_world_raid_lua_states(world_id,raid_key,state) SELECT encode($1,'hex')::uuid,n.raid_key,n.state::jsonb FROM unnest($2::text[],$3::text[]) AS n(raid_key,state) ORDER BY n.raid_key ON CONFLICT(world_id,raid_key) DO UPDATE SET state=EXCLUDED.state")
        .bind(world.as_bytes().as_slice()).bind(states.keys().cloned().collect::<Vec<_>>())
        .bind(bodies).execute(&mut **tx).await?;
    Ok(())
}

// A raid may already have checked after civil midnight under the old calendar.
// Retain that recorded day through cutover so its budget cannot rewind. The
// caller still rejects a recorded day beyond the current civil date.
pub(super) fn check_calendar(
    save_day: i64,
    weekday: u8,
    civil_day: i64,
    recorded_day: i64,
) -> (i64, u8) {
    if recorded_day > save_day && recorded_day == civil_day {
        (recorded_day, weekday % 7 + 1)
    } else {
        (save_day, weekday)
    }
}

#[cfg(test)]
mod tests {
    use super::check_calendar;

    #[test]
    fn raid_cutover_preserves_only_the_already_recorded_civil_day() {
        // Sunday is still open at 09:59 on Monday. A raid that already checked
        // under the old rule keeps Monday's counter through the first save.
        assert_eq!(check_calendar(20_779, 7, 20_780, 20_780), (20_780, 1));
        assert_eq!(check_calendar(20_779, 7, 20_780, 20_779), (20_779, 7));
        assert_eq!(check_calendar(20_779, 7, 20_780, 20_781), (20_779, 7));
        assert_eq!(check_calendar(20_780, 1, 20_780, 20_780), (20_780, 1));
    }
}
