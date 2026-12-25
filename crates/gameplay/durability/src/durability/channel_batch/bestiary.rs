//! The Bestiary kills of a save, behind its experience.
//!
//! What a kill counts, what its receipt binds and what it earns is decided by `bestiary_progress`,
//! as for a kill that is written at once. Each counted kill has a receipt and a Character revision
//! of its own, because the stored chain wants one of each. The kills of different Characters share
//! their statements.
use super::super::DurabilityError;
use super::super::bestiary_progress::{
    BestiaryCredit, BestiaryKillRequest, grant_achievements, grant_when_complete,
};
use super::write::{Root, Written, advance_revision, bytea, ids, row_character, step, uuid};
use super::{ChannelBatch, ExperienceRules};
use crate::domain::CharacterId;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet};

type Counts = BTreeMap<(CharacterId, String), u32>;

/// One kill and the count it leaves behind.
struct Credited {
    character: CharacterId,
    request: BestiaryKillRequest,
    count: u32,
    /// The race was complete before it, so nothing is counted.
    complete: bool,
}

/// The rows of all kills of the save.
#[derive(Default)]
struct Rows {
    /// The guard of the root allows one step for each statement, so the first kills of all
    /// Characters are one statement, then the second ones, and so on.
    rounds: Vec<Vec<Value>>,
    receipts: Vec<Value>,
    /// The last kill of each Character and race.
    progress: BTreeMap<(CharacterId, String), Value>,
}

pub(super) async fn write_bestiary(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
    roots: &mut BTreeMap<CharacterId, Root>,
) -> Written<()> {
    let mut kills: BTreeMap<CharacterId, Vec<&BestiaryCredit>> = BTreeMap::new();
    for kill in &batch.kills {
        if let Some(credit) = &kill.bestiary {
            kills.entry(kill.principal).or_default().push(credit);
        }
    }
    let Some(rules) = batch.rules.as_deref().filter(|_| !kills.is_empty()) else {
        return Ok(());
    };
    let points = read_points(tx, &kills).await?;
    let mut counts = lock_counts(tx, &kills).await?;
    let (mut rows, mut credited) = (Rows::default(), Vec::new());
    for (character, credits) in &kills {
        let point = points
            .get(character)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let mut round = 0;
        for credit in credits {
            let (request, binding, digest) = credit
                .command(*character, rules)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let key = (*character, credit.race().key().to_owned());
            let before = counts.get(&key).copied().unwrap_or(0);
            let Some(after) = credit.count_after(before) else {
                credited.push(Credited {
                    character: *character,
                    request,
                    count: before,
                    complete: true,
                });
                continue;
            };
            let (from, to) = step(roots, *character)?;
            let row = json!({
                "c": uuid(character.as_bytes()),
                "v0": from.to_string(),
                "v1": to.to_string(),
                "o": uuid(credit.occurrence().as_bytes()),
                "b": bytea(&binding),
                "d": bytea(&digest),
                "l": point.0,
                "e": point.1,
                "k": credit.race().key(),
                "r": credit.race().definition_revision(),
                "f": credit.race().final_kill_threshold(),
                "k0": before,
                "k1": after,
                "i": credit.increment(),
            });
            let successor = json!({
                "c": uuid(character.as_bytes()),
                "v0": from.to_string(),
                "v1": to.to_string(),
            });
            if let Some(round) = rows.rounds.get_mut(round) {
                round.push(successor);
            } else {
                rows.rounds.push(vec![successor]);
            }
            round += 1;
            rows.progress.insert(key.clone(), row.clone());
            rows.receipts.push(row);
            counts.insert(key, after);
            credited.push(Credited {
                character: *character,
                request,
                count: after,
                complete: false,
            });
        }
    }
    write_rows(tx, rows, rules).await?;
    for kill in &credited {
        if kill.complete {
            grant_when_complete(tx, kill.character, &kill.request, kill.count).await?;
        } else {
            grant_achievements(tx, kill.character, &kill.request, kill.count).await?;
        }
    }
    Ok(())
}

/// Level and total behind the experience of this save. A kill does not change them, and its
/// receipt says so.
async fn read_points(
    tx: &mut Transaction<'_, Postgres>,
    kills: &BTreeMap<CharacterId, Vec<&BestiaryCredit>>,
) -> Written<BTreeMap<CharacterId, (i64, i64)>> {
    sqlx::query(
        "SELECT character_id::text AS character_id, level, total_experience \
           FROM game_character_progression_state WHERE character_id = ANY($1::text[]::uuid[])",
    )
    .bind(ids(kills.keys().copied()))
    .fetch_all(&mut **tx)
    .await?
    .iter()
    .map(|row| -> Written<_> {
        let point: (i64, i64) = (row.try_get("level")?, row.try_get("total_experience")?);
        Ok((row_character(row)?, point))
    })
    .collect()
}

async fn lock_counts(
    tx: &mut Transaction<'_, Postgres>,
    kills: &BTreeMap<CharacterId, Vec<&BestiaryCredit>>,
) -> Written<Counts> {
    let wanted: BTreeSet<_> = kills
        .iter()
        .flat_map(|(character, credits)| {
            let races = credits.iter().map(|credit| credit.race().key());
            races.map(|race| (*character, race))
        })
        .collect();
    let wanted: Vec<_> = wanted
        .into_iter()
        .map(|(character, race)| json!({"c": uuid(character.as_bytes()), "k": race}))
        .collect();
    sqlx::query(
        "SELECT p.character_id::text AS character_id, p.race_key, p.kill_count \
           FROM game_character_bestiary_progress p \
           JOIN jsonb_to_recordset($1) AS x(c uuid, k text) \
             ON p.character_id = x.c AND p.race_key = x.k \
          ORDER BY p.character_id, p.race_key FOR UPDATE OF p",
    )
    .bind(Value::from(wanted))
    .fetch_all(&mut **tx)
    .await?
    .iter()
    .map(|row| -> Written<_> {
        let count = u32::try_from(row.try_get::<i64, _>("kill_count")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let race: String = row.try_get("race_key")?;
        Ok(((row_character(row)?, race), count))
    })
    .collect()
}

async fn write_rows(
    tx: &mut Transaction<'_, Postgres>,
    rows: Rows,
    rules: &dyn ExperienceRules,
) -> Written<()> {
    if rows.receipts.is_empty() {
        return Ok(());
    }
    for round in rows.rounds {
        advance_revision(tx, &Value::from(round)).await?;
    }
    let races = rows.progress.len();
    let progress: Vec<Value> = rows.progress.into_values().collect();
    let written = sqlx::query(
        "INSERT INTO game_character_bestiary_progress( \
           character_id, race_key, kill_count, committed_character_revision, \
           last_bestiary_occurrence_id) \
         SELECT x.c, x.k, x.k1, x.v1, x.o \
           FROM jsonb_to_recordset($1) AS x(c uuid, k text, k1 bigint, v1 numeric, o uuid) \
         ON CONFLICT (character_id, race_key) DO UPDATE \
            SET kill_count = EXCLUDED.kill_count, \
                committed_character_revision = EXCLUDED.committed_character_revision, \
                last_bestiary_occurrence_id = EXCLUDED.last_bestiary_occurrence_id",
    )
    .bind(Value::from(progress))
    .execute(&mut **tx)
    .await?;
    if usize::try_from(written.rows_affected()).ok() != Some(races) {
        return Err(DurabilityError::InvalidStoredState);
    }
    let context = rules.context();
    sqlx::query(
        "INSERT INTO game_character_bestiary_kill_receipts( \
           bestiary_occurrence_id, command_binding, race_digest, character_id, \
           original_character_revision, committed_character_revision, \
           level_before, level_after, experience_before, experience_after, \
           race_key, race_definition_revision, final_kill_threshold, \
           kill_count_before, kill_count_after, kill_count_increment, \
           profile_revision, ruleset_revision, content_revision, simulation_revision, \
           evidence_revision, declaration_revision, policy_revision, reward_revision, \
           committed_at) \
         SELECT x.o, x.b, x.d, x.c, x.v0, x.v1, x.l, x.l, x.e, x.e, x.k, x.r, x.f, \
                x.k0, x.k1, x.i, $2, $3, $4, $5, $6, $7, $8, $9, \
                floor(extract(epoch FROM statement_timestamp())*1000)::bigint \
           FROM jsonb_to_recordset($1) AS x(o uuid, b bytea, d bytea, c uuid, v0 numeric, \
                v1 numeric, l bigint, e bigint, k text, r text, f bigint, k0 bigint, \
                k1 bigint, i smallint)",
    )
    .bind(Value::from(rows.receipts))
    .bind(&context.profile)
    .bind(&context.ruleset)
    .bind(&context.content)
    .bind(&context.simulation)
    .bind(&context.evidence)
    .bind(&context.declaration)
    .bind(rules.policy_revision())
    .bind(rules.reward_revision())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Who completed a race with a kill of this save.
pub(super) async fn completed_races(
    tx: &mut Transaction<'_, Postgres>,
    batch: &ChannelBatch,
) -> Written<Vec<CharacterId>> {
    let kills: Vec<String> = batch
        .kills
        .iter()
        .filter_map(|kill| Some(uuid(kill.bestiary.as_ref()?.occurrence().as_bytes())))
        .collect();
    if kills.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query(
        "SELECT DISTINCT character_id::text AS character_id \
           FROM game_character_bestiary_kill_receipts \
          WHERE bestiary_occurrence_id = ANY($1::text[]::uuid[]) \
            AND kill_count_after = final_kill_threshold",
    )
    .bind(kills)
    .fetch_all(&mut **tx)
    .await?
    .iter()
    .map(row_character)
    .collect()
}
