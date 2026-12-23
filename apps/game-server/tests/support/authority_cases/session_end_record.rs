//! Memory design 8.1, part A2, on the production schema. A session end with a release record, a
//! newer scope generation or an ended holder registration records nothing; any other end commits
//! and records exactly one row. The external revision rises only with its transaction.
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, debug, id,
};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::session_end::{external_revisions, raise_external_revision};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};

const HOUSE: &str = "oteryn:content.house.session_end_test";
/// A Character seed no fixture row uses.
const NEVER_RAISED: u8 = 99;
const ACCOUNT: &str = "28020304-0506-7008-800a-0b0c0d0e0f28";
const END: &str = "UPDATE game_durability_reconnect_sessions \
    SET session_state=3,current_transport_ref=NULL,prepared_attempt_ref=NULL \
    WHERE game_session_id=encode($1,'hex')::uuid AND session_state IN (1,2)";
const RELEASE: &str = "SELECT game_record_session_release(encode($1,'hex')::uuid,1::smallint)";

/// Runs `case` with a fresh admission of the fixture Character in `SESSION`.
fn run(
    name: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                    let result: TestResult = async {
                        super::engnpc2_live_transport::fresh(&h).await?;
                        case(&h).await
                    }
                    .await;
                    h.cleanup().await?;
                    result?;
                    println!("SESSION_END_PG_EXECUTED {name}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

/// The session state, the release records and the anomaly records, as committed.
async fn ended(h: &Harness) -> TestResult<(i16, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT s.session_state, \
         (SELECT count(*) FROM game_session_releases r \
          WHERE r.game_session_id=s.game_session_id \
            AND r.character_lease_generation=s.character_lease_generation), \
         (SELECT count(*) FROM game_session_end_anomalies a \
          WHERE a.game_session_id=s.game_session_id AND a.character_id=s.character_id \
            AND a.database_user=session_user) \
         FROM game_durability_reconnect_sessions s \
         WHERE s.game_session_id=encode($1,'hex')::uuid",
    )
    .bind(id(SESSION).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

/// Commits one fixture change of the scope that the production guards would not allow alone.
async fn change_scope(h: &Harness, sql: &'static str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(sql)
        .bind(id(WORLD).as_slice())
        .bind(id(CHANNEL).as_slice())
        .execute(&mut *tx)
        .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn end_bare(h: &Harness) -> TestResult {
    let changed = sqlx::query(END)
        .bind(id(SESSION).as_slice())
        .execute(&h.pool)
        .await?;
    assert_eq!(changed.rows_affected(), 1);
    Ok(())
}

#[test]
fn session_end_record_ordinary_release_records_no_anomaly() -> TestResult {
    run("end_release", async |h| {
        let session = GameSessionId::decode(&id(SESSION)).map_err(debug)?;
        let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
        let released = FreshAdmissionStore::from_root(h.root.clone())
            .release_logout_session(session, ACCOUNT, transport)
            .await?;
        assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
        assert_eq!(ended(h).await?, (3, 1, 0));
        Ok(())
    })
}

#[test]
fn session_end_record_bare_update_commits_and_records_once() -> TestResult {
    run("end_bare", async |h| {
        end_bare(h).await?;
        assert_eq!(ended(h).await?, (3, 0, 1));
        let grants: (bool, bool) = sqlx::query_as(
            "SELECT has_table_privilege('oteryn_game_runtime','game_session_end_anomalies','INSERT'), \
             has_table_privilege('oteryn_game_runtime','game_session_releases','INSERT')",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(grants, (false, true));
        Ok(())
    })
}

/// Every table the record and the check use is gone: both fail inside, and the session still ends.
#[test]
fn session_end_record_failure_never_refuses_the_end() -> TestResult {
    run("end_failure", async |h| {
        for table in ["game_session_releases", "game_session_end_anomalies"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "ALTER TABLE {table} RENAME TO {table}_gone"
            )))
            .execute(&h.pool)
            .await?;
        }
        let session = GameSessionId::decode(&id(SESSION)).map_err(debug)?;
        let transport = AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?;
        let released = FreshAdmissionStore::from_root(h.root.clone())
            .release_logout_session(session, ACCOUNT, transport)
            .await?;
        assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
        let state: i16 = sqlx::query_scalar(
            "SELECT session_state FROM game_durability_reconnect_sessions \
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(id(SESSION).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(state, 3);
        Ok(())
    })
}

/// The control role has no right on the record. Its call is a warning, not an error.
#[test]
fn session_end_record_role_without_a_grant_is_not_refused() -> TestResult {
    run("end_no_grant", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_control")
            .execute(&mut *tx)
            .await?;
        sqlx::query(RELEASE)
            .bind(id(SESSION).as_slice())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        assert_eq!(ended(h).await?.1, 0);
        Ok(())
    })
}

#[test]
fn session_end_record_keeps_only_the_newest_anomalies() -> TestResult {
    run("end_bound", async |h| {
        sqlx::query(
            "INSERT INTO game_session_end_anomalies(game_session_id,character_id,\
             character_lease_generation,runtime_scope_kind,runtime_scope_world_id,\
             scope_ownership_generation) \
             SELECT gen_random_uuid(),gen_random_uuid(),1,1,gen_random_uuid(),1 \
             FROM generate_series(1,10020)",
        )
        .execute(&h.pool)
        .await?;
        end_bare(h).await?;
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM game_session_end_anomalies")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(kept, 10_000);
        Ok(())
    })
}

#[test]
fn session_end_record_newer_scope_generation_records_nothing() -> TestResult {
    run("end_newer_scope", async |h| {
        change_scope(
            h,
            "UPDATE game_runtime_scope_assignments \
             SET ownership_generation=ownership_generation+1 \
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid",
        )
        .await?;
        end_bare(h).await?;
        assert_eq!(ended(h).await?, (3, 0, 0));
        Ok(())
    })
}

#[test]
fn session_end_record_ended_holder_registration_records_nothing() -> TestResult {
    run("end_node_ended", async |h| {
        change_scope(
            h,
            "UPDATE game_node_registrations SET state=2, ended_at=registered_at \
             WHERE node_id=(SELECT holder_node_id FROM game_runtime_scope_assignments \
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid)",
        )
        .await?;
        end_bare(h).await?;
        assert_eq!(ended(h).await?, (3, 0, 0));
        Ok(())
    })
}

/// Inside a house only its live eviction is a valid reason for a bare end.
#[test]
fn session_end_record_house_eviction_records_nothing() -> TestResult {
    for (name, evicted, anomalies) in [("end_evicted", true, 0), ("end_in_house", false, 1)] {
        run(name, async move |h| {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            let moved = sqlx::query(
                "UPDATE game_durability_reconnect_sessions SET runtime_scope_kind=2, \
                 origin_channel_id=runtime_scope_channel_id, runtime_scope_channel_id=NULL, \
                 runtime_scope_house_key=$2, runtime_scope_instance_id= \
                 game_house_scope_instance_id(runtime_scope_world_id,$2) \
                 WHERE game_session_id=encode($1,'hex')::uuid",
            )
            .bind(id(SESSION).as_slice())
            .bind(HOUSE)
            .execute(&mut *tx)
            .await?;
            assert_eq!(moved.rows_affected(), 1);
            if evicted {
                sqlx::query(
                    "INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,\
                     ownership_revision,state,noticed_at,due_at,cause) \
                     VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,1,1,1,1,'EVICTION')",
                )
                .bind(id(WORLD).as_slice())
                .bind(HOUSE)
                .bind(id(CHARACTER).as_slice())
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            end_bare(h).await?;
            assert_eq!(ended(h).await?, (3, 0, anomalies));
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn session_end_record_statement_order_inside_the_transaction_does_not_matter() -> TestResult {
    run("end_order", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query(END)
            .bind(id(SESSION).as_slice())
            .execute(&mut *tx)
            .await?;
        let judged: i64 = sqlx::query_scalar("SELECT count(*) FROM game_session_end_anomalies")
            .fetch_one(&mut *tx)
            .await?;
        assert_eq!(judged, 0, "the check is deferred to COMMIT");
        sqlx::query(RELEASE)
            .bind(id(SESSION).as_slice())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        assert_eq!(ended(h).await?, (3, 1, 0));
        Ok(())
    })
}

#[test]
fn session_end_record_runtime_role_can_write_a_release_and_raise_a_revision() -> TestResult {
    run("end_runtime_role", async |h| {
        let character = CharacterId::decode(&id(CHARACTER)).map_err(debug)?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        sqlx::query(RELEASE)
            .bind(id(SESSION).as_slice())
            .execute(&mut *tx)
            .await?;
        let written: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_session_releases WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(id(SESSION).as_slice())
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(written, 1);
        assert_eq!(raise_external_revision(&mut tx, character).await?, 1);
        assert_eq!(raise_external_revision(&mut tx, character).await?, 2);
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn session_end_record_external_revision_follows_its_transaction() -> TestResult {
    run("end_revision", async |h| {
        let character = CharacterId::decode(&id(CHARACTER)).map_err(debug)?;
        let unraised = CharacterId::decode(&id(NEVER_RAISED)).map_err(debug)?;
        let mut tx = h.pool.begin().await?;
        assert_eq!(raise_external_revision(&mut tx, character).await?, 1);
        assert_eq!(raise_external_revision(&mut tx, character).await?, 2);
        tx.rollback().await?;
        assert_eq!(
            external_revisions(&h.pool, &[character]).await?,
            vec![(character, 0)]
        );
        for expected in [1, 2] {
            let mut tx = h.pool.begin().await?;
            assert_eq!(raise_external_revision(&mut tx, character).await?, expected);
            tx.commit().await?;
        }
        let mut read = external_revisions(&h.pool, &[unraised, character]).await?;
        read.sort_unstable();
        assert_eq!(read, vec![(character, 2), (unraised, 0)]);
        Ok(())
    })
}
