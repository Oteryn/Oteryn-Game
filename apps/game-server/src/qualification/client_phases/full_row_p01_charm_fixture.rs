//! Disposable P01 inputs. Balances are derived from Bestiary receipts.
use super::*;

const COMPLETED: [&str; 15] = [
    "oteryn:creature.acolyte_of_darkness",
    "oteryn:creature.bane_bringer",
    "oteryn:creature.bane_of_light",
    "oteryn:creature.blue_butterfly",
    "oteryn:creature.bride_of_night",
    "oteryn:creature.butterfly",
    "oteryn:creature.cake_golem",
    "oteryn:creature.cat",
    "oteryn:creature.chocolate_blob",
    "oteryn:creature.cream_blob",
    "oteryn:creature.crustacea_gigantica",
    "oteryn:creature.crystal_wolf",
    "oteryn:creature.diamond_servant",
    "oteryn:creature.dire_penguin",
    "oteryn:creature.troll",
];
pub(super) const INCOMPLETE: &str = "oteryn:creature.wolf";
const RAT: &str = "oteryn:creature.rat";

pub(super) async fn seed(clients: &SeamClients<'_>, full: bool) -> TestResult {
    // Match the character selected by connect_world, in the disposable row database.
    let character = clients.characters[1].as_slice();
    let races = full_row_p05::canonical_races()?;
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = connection.begin().await?;
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots
         WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character)
    .fetch_one(&mut *tx)
    .await?;
    let prior_kills: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_bestiary_progress
         WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(&mut *tx)
    .await?;
    if prior_kills != 0 {
        return Err("P01 fixture requires a clean Bestiary".into());
    }
    // The normal root guard permits one successor at a time. Bulk fixture setup
    // writes the complete receipt chain atomically, as the charm PG fixture does.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let mut points = 0;
    let mut offset = 0_i64;
    let keys: &[&str] = if full {
        &COMPLETED
    } else {
        &["oteryn:creature.troll"]
    };
    let partial: &[&str] = if full { &[RAT, INCOMPLETE] } else { &[] };
    for &key in keys.iter().chain(partial) {
        let (race, award) = races
            .iter()
            .find(|(race, _)| race.key() == key)
            .ok_or_else(|| format!("P01 fixture Bestiary definition missing: {key}"))?;
        let threshold = i64::from(race.final_kill_threshold());
        let kills = if !full {
            if threshold != 250 || *award != 5 {
                return Err("unexpected canonical Troll mastery inputs".into());
            }
            threshold - 1
        } else if key == RAT {
            if threshold != 250 || *award != 5 {
                return Err("unexpected canonical Rat mastery inputs".into());
            }
            threshold - 1
        } else if key == INCOMPLETE {
            if threshold <= 1 {
                return Err("P01 fixture requires a non-mastered refusal entry".into());
            }
            1
        } else {
            points += award;
            threshold
        };
        write_kills(&mut tx, character, race, offset, 0, kills).await?;
        offset += kills;
    }
    if full && points != 400 {
        return Err(
            format!("P01 fixture needs exactly 400 points, catalogue yields {points}").into(),
        );
    }
    advance_revision(&mut tx, character, offset, &revision).await?;
    tx.commit().await?;
    evidence(&format!(
        "P01_FIXTURE charm_points={points} rat_kills={} troll_kills={}",
        if full { 249 } else { 0 },
        if full { 250 } else { 249 }
    ));
    Ok(())
}

/// Completes one Bestiary entry of a character that is not signed in, on top of the kills it
/// already has.
pub(crate) async fn complete(clients: &SeamClients<'_>, index: usize, key: &str) -> TestResult {
    let character = clients.characters[index].as_slice();
    let races = full_row_p05::canonical_races()?;
    let (race, _) = races
        .iter()
        .find(|(race, _)| race.key() == key)
        .ok_or_else(|| format!("Bestiary fixture definition missing: {key}"))?;
    let threshold = i64::from(race.final_kill_threshold());
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = connection.begin().await?;
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots
         WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character)
    .fetch_one(&mut *tx)
    .await?;
    let prior: i64 = sqlx::query_scalar::<_, i64>(
        "SELECT kill_count FROM game_character_bestiary_progress
         WHERE character_id = encode($1,'hex')::uuid AND race_key = $2",
    )
    .bind(character)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(0);
    if prior < threshold {
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        write_kills(&mut tx, character, race, 0, prior, threshold - prior).await?;
        advance_revision(&mut tx, character, threshold - prior, &revision).await?;
        tx.commit().await?;
    }
    evidence(&format!(
        "BESTIARY_FIXTURE race={key} prior={prior} kills={threshold}"
    ));
    Ok(())
}

/// Writes `kills` receipts after `prior` ones and the resulting progress row.
async fn write_kills(
    tx: &mut sqlx::PgConnection,
    character: &[u8],
    race: &crate::domain::bestiary::BestiaryRace,
    offset: i64,
    prior: i64,
    kills: i64,
) -> TestResult {
    let written = sqlx::query(
        "WITH receipts AS (
            INSERT INTO game_character_bestiary_kill_receipts (
                bestiary_occurrence_id, command_binding, race_digest, character_id,
                original_character_revision, committed_character_revision,
                level_before, level_after, experience_before, experience_after,
                race_key, race_definition_revision, final_kill_threshold,
                kill_count_before, kill_count_after, profile_revision, ruleset_revision,
                content_revision, simulation_revision, evidence_revision,
                declaration_revision, policy_revision, reward_revision, committed_at)
            SELECT game_character_uuid_v7(), decode('01','hex'), sha256('P01 fixture'),
                s.character_id, s.character_revision + $5 + k.n - 1,
                s.character_revision + $5 + k.n, s.level, s.level,
                s.total_experience, s.total_experience, $2, $4, $3, $7 + k.n - 1, $7 + k.n,
                s.profile_revision, s.ruleset_revision, s.content_revision, s.simulation_revision,
                s.evidence_revision, s.declaration_revision, s.policy_revision, s.reward_revision, 0
            FROM game_character_progression_state s
            CROSS JOIN generate_series(1::bigint, $6::bigint) k(n)
            WHERE s.character_id = encode($1,'hex')::uuid
            RETURNING character_id, race_key, kill_count_after, committed_character_revision,
                bestiary_occurrence_id)
        INSERT INTO game_character_bestiary_progress (
            character_id, race_key, kill_count, committed_character_revision,
            last_bestiary_occurrence_id)
        SELECT character_id, race_key, kill_count_after, committed_character_revision,
            bestiary_occurrence_id FROM receipts WHERE kill_count_after = $7 + $6
        ON CONFLICT (character_id, race_key) DO UPDATE SET
            kill_count = EXCLUDED.kill_count,
            committed_character_revision = EXCLUDED.committed_character_revision,
            last_bestiary_occurrence_id = EXCLUDED.last_bestiary_occurrence_id",
    )
    .bind(character)
    .bind(race.key())
    .bind(i64::from(race.final_kill_threshold()))
    .bind(race.definition_revision())
    .bind(offset)
    .bind(kills)
    .bind(prior)
    .execute(tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err(format!(
            "P01 fixture did not create the Bestiary entry for {}",
            race.key()
        )
        .into());
    }
    Ok(())
}

async fn advance_revision(
    tx: &mut sqlx::PgConnection,
    character: &[u8],
    kills: i64,
    revision: &str,
) -> TestResult {
    for statement in [
        "UPDATE game_character_roots SET character_revision = character_revision + $2
         WHERE character_id = encode($1,'hex')::uuid AND character_revision = $3::text::numeric",
        "UPDATE game_character_progression_state SET character_revision = character_revision + $2
         WHERE character_id = encode($1,'hex')::uuid AND character_revision = $3::text::numeric",
    ] {
        if sqlx::query(statement)
            .bind(character)
            .bind(kills)
            .bind(revision)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            != 1
        {
            return Err("P01 fixture progression revision mismatch".into());
        }
    }
    Ok(())
}
