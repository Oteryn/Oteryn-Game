//! One kill must cost the same on a long receipt history as on a short one: the deferred
//! progression guard proves the new link, not the whole chain, and still refuses a broken one.
use crate::bestiary_postgres_harness as fixture;
use crate::domain::bestiary::BestiaryRace;
use crate::durability::bestiary_progress::{
    BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest,
};
use sqlx::Executor;

const RAT: &str = "oteryn:creature.rat";
const CHAIN: &str = "Character progression revision/receipt chain is inconsistent";
const BESTIARY: &str = "Character Bestiary progress is inconsistent with its kill receipts";

/// 200 kills and 200 one-point awards, alternating, as one consistent history of 400 receipts.
/// Only this setup bypasses the triggers.
const HISTORY: &str = "
SET LOCAL session_replication_role = replica;
INSERT INTO game_character_bestiary_kill_receipts(
    bestiary_occurrence_id, command_binding, race_digest, character_id,
    original_character_revision, committed_character_revision, level_before, level_after,
    experience_before, experience_after, race_key, race_definition_revision,
    final_kill_threshold, kill_count_before, kill_count_after, profile_revision,
    ruleset_revision, content_revision, simulation_revision, evidence_revision,
    declaration_revision, policy_revision, reward_revision, committed_at, kill_count_increment)
SELECT ('01900000-0000-7000-8001-' || lpad(to_hex(n), 12, '0'))::uuid, '\\x01',
       decode(repeat('ab', 32), 'hex'), s.character_id, 2 * n - 1, 2 * n, 50, 50, 999 + n, 999 + n,
       'oteryn:creature.rat', 'definition-r1', 1000, n - 1, n, s.profile_revision,
       s.ruleset_revision, s.content_revision, s.simulation_revision, s.evidence_revision,
       s.declaration_revision, s.policy_revision, s.reward_revision, 1, 1
  FROM game_character_progression_state s, generate_series(1, 200) n;
INSERT INTO game_character_xp_receipts(
    reward_occurrence_id, command_binding, policy_digest, character_id,
    original_character_revision, committed_character_revision, level_before, level_after,
    experience_before, experience_after, experience_awarded, profile_revision,
    ruleset_revision, content_revision, simulation_revision, evidence_revision,
    declaration_revision, policy_revision, reward_revision, committed_at)
SELECT ('01900000-0000-7000-8002-' || lpad(to_hex(n), 12, '0'))::uuid, '\\x01',
       decode(repeat('ab', 32), 'hex'), s.character_id, 2 * n, 2 * n + 1, 50, 50, 999 + n, 1000 + n, 1,
       s.profile_revision, s.ruleset_revision, s.content_revision, s.simulation_revision,
       s.evidence_revision, s.declaration_revision, s.policy_revision, s.reward_revision, 1
  FROM game_character_progression_state s, generate_series(1, 200) n;
INSERT INTO game_character_bestiary_progress(
    character_id, race_key, kill_count, committed_character_revision, last_bestiary_occurrence_id)
SELECT character_id, race_key, kill_count_after, committed_character_revision,
       bestiary_occurrence_id
  FROM game_character_bestiary_kill_receipts WHERE committed_character_revision = 400;
UPDATE game_character_progression_state SET character_revision = 401, total_experience = 1200;
UPDATE game_character_roots SET character_revision = 401;
";

/// Records, inside the transaction of the real writer and after the guard of its receipt, how
/// many receipt rows that transaction has read since it first wrote the Character root. The
/// statistics view also holds earlier, not yet flushed transactions of the same connection
/// (the authority proof reads the whole history), so the count at that write is the baseline.
const PROBE: &str = "
CREATE TABLE progression_guard_reads(
    xact xid8 PRIMARY KEY DEFAULT pg_current_xact_id(), rows_read bigint NOT NULL);
CREATE FUNCTION progression_guard_rows() RETURNS bigint LANGUAGE sql AS $$
    SELECT coalesce(sum(coalesce(seq_tup_read, 0) + coalesce(idx_tup_fetch, 0)), 0)::bigint
      FROM pg_stat_xact_user_tables WHERE relname ~ '^game_character_.*_receipts$'
$$;
CREATE FUNCTION progression_guard_baseline() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path FROM CURRENT AS $$
BEGIN
    INSERT INTO progression_guard_reads(rows_read) VALUES (progression_guard_rows())
    ON CONFLICT DO NOTHING;
    RETURN NEW;
END $$;
CREATE TRIGGER aa_progression_guard_baseline
    BEFORE UPDATE ON game_character_roots
    FOR EACH ROW EXECUTE FUNCTION progression_guard_baseline();
CREATE FUNCTION progression_guard_probe() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path FROM CURRENT AS $$
BEGIN
    UPDATE progression_guard_reads SET rows_read = progression_guard_rows() - rows_read
     WHERE xact = pg_current_xact_id();
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER zz_progression_guard_probe
    AFTER INSERT ON game_character_bestiary_kill_receipts
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION progression_guard_probe();
";

/// An experience receipt at revision 100, which already belongs to a kill.
const SECOND_RECEIPT_AT_100: &str = "
INSERT INTO game_character_xp_receipts
SELECT (jsonb_populate_record(x, jsonb_build_object(
           'reward_occurrence_id', '01900000-0000-7000-8003-000000000001',
           'original_character_revision', 99, 'committed_character_revision', 100))).*
  FROM game_character_xp_receipts x WHERE committed_character_revision = 101;
";

/// The next kill, but its count starts one above the last proven one.
const KILL_COUNT_GAP: &str = "
UPDATE game_character_roots SET character_revision = 402;
UPDATE game_character_progression_state SET character_revision = 402;
INSERT INTO game_character_bestiary_kill_receipts
SELECT (jsonb_populate_record(b, jsonb_build_object(
           'bestiary_occurrence_id', '01900000-0000-7000-8003-000000000002',
           'original_character_revision', 401, 'committed_character_revision', 402,
           'experience_before', 1200, 'experience_after', 1200,
           'kill_count_before', 201, 'kill_count_after', 202))).*
  FROM game_character_bestiary_kill_receipts b WHERE committed_character_revision = 400;
UPDATE game_character_bestiary_progress
   SET kill_count = 202, committed_character_revision = 402,
       last_bestiary_occurrence_id = '01900000-0000-7000-8003-000000000002';
";

async fn refused(pool: &sqlx::PgPool, case: &str, sql: &str, message: &str) -> fixture::TestResult {
    let mut tx = pool.begin().await?;
    tx.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned())))
        .await?;
    let error = tx
        .commit()
        .await
        .err()
        .ok_or_else(|| format!("{case} committed"))?;
    let error = error
        .as_database_error()
        .ok_or_else(|| format!("{case} failed outside PostgreSQL"))?;
    assert_eq!(error.code().as_deref(), Some("23514"), "{case}");
    assert_eq!(error.message(), message, "{case}");
    Ok(())
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let mut tx = h.pool.begin().await?;
    tx.execute(sqlx::raw_sql(HISTORY)).await?;
    tx.commit().await?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    h.pool.execute(sqlx::raw_sql(PROBE)).await?;

    refused(&h.pool, "old revision", SECOND_RECEIPT_AT_100, CHAIN).await?;
    let nested = format!("SAVEPOINT nested;{SECOND_RECEIPT_AT_100}RELEASE SAVEPOINT nested;");
    refused(&h.pool, "old revision in a savepoint", &nested, CHAIN).await?;
    refused(&h.pool, "kill count gap", KILL_COUNT_GAP, BESTIARY).await?;

    // The next kill of the known race, then the first kill of a race the history never saw.
    for (tag, race, revision, counts) in [
        (201, RAT, 401, (200, 201)),
        (202, "oteryn:creature.cave_rat", 402, (0, 1)),
    ] {
        let outcome = h
            .root
            .commit_bestiary_kill(
                &authority,
                &h.node,
                fixture::fence(revision)?,
                BestiaryKillRequest {
                    occurrence: BestiaryKillOccurrence::from_bytes(fixture::id(tag))
                        .map_err(fixture::debug)?,
                    race: BestiaryRace::new(race, "definition-r1", vec![1, 2, 1000])
                        .map_err(fixture::debug)?,
                    context: fixture::context(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                },
            )
            .await
            .map_err(fixture::debug)?;
        let BestiaryKillOutcome::Committed(kill) = outcome else {
            return Err(format!("expected a fresh {race} kill, got {outcome:?}").into());
        };
        assert_eq!((kill.kill_count_before, kill.kill_count_after), counts);
    }
    let rows_read: Vec<i64> = sqlx::query_scalar("SELECT rows_read FROM progression_guard_reads")
        .fetch_all(&h.pool)
        .await?;
    assert_eq!(rows_read.len(), 2, "one probe row per committed kill");
    assert!(
        rows_read.iter().all(|rows| *rows < 200),
        "kills read {rows_read:?} receipt rows of a 400-receipt history"
    );
    Ok(())
}

#[test]
fn kill_on_a_long_history_reads_a_bounded_chain_and_still_refuses_a_broken_one()
-> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "guard_long_chain", true).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "long chain PostgreSQL thread failed")?
        .map_err(Into::into)
}
