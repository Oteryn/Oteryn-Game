//! A transiently busy durability holder must not strand an expired lost session.

use super::fixture::{Harness, debug, id, run};
use super::fresh_fixture::fresh::Source;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1, AdmissionAuthorityPublicationV1,
    AdmissionPublicationPreconditionV1,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::foundation::{CharacterId, GameSessionState};
use crate::gameplay_transport::canonical_uuid;
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};
use std::sync::atomic::Ordering;

#[test]
fn grace_expiry_releases_after_busy_holder_and_allows_same_character_join_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_scenario(false)
}

#[test]
fn grace_expiry_defers_for_kill_lock_committed_during_holder_retry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_scenario(true)
}

fn run_scenario(late_kill_lock: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(late_kill_lock).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "grace expiry busy-holder fixture panicked")??;
    Ok(())
}

fn scenario(late_kill_lock: bool) -> TestResult {
    run(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "grace_expiry_release_busy", true, false)
                .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;
        if late_kill_lock {
            deps.bind_current_lease(&owner).await?;
        }
        let released_position = owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let released_generation = store
            .current_session(deps.admitted.game_session_id)
            .await?
            .current_character_lease()
            .generation();
        assert_eq!(
            owner
                .lose_control(deps.admitted, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        sqlx::query(
            "CREATE TABLE grace_expiry_position_writes (character_id uuid PRIMARY KEY, write_count bigint NOT NULL)",
        )
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "CREATE FUNCTION count_grace_expiry_position_write() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$ BEGIN INSERT INTO grace_expiry_position_writes (character_id, write_count) VALUES (NEW.character_id, 1) ON CONFLICT (character_id) DO UPDATE SET write_count = grace_expiry_position_writes.write_count + 1; RETURN NEW; END $$",
        )
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "CREATE TRIGGER count_grace_expiry_position_write AFTER INSERT OR UPDATE ON game_character_last_positions FOR EACH ROW EXECUTE FUNCTION count_grace_expiry_position_write()",
        )
        .execute(&h.pool)
        .await?;

        // Stop after all release preparation, then take the only holder. Contention occurs at
        // current_session_at inside the release commit; both barriers prove the same
        // retry_durability call observed HolderBusy and started its second attempt.
        use crate::gameplay_transport::last_position::PRE_FINAL_POSITION_RELEASE;
        use crate::gameplay_transport::logout::{
            DURABILITY_RETRY_ATTEMPTS, DURABILITY_RETRY_BARRIER, DurabilityRetryAttempts,
            RetryBarrier,
        };
        let retry_barrier = RetryBarrier::default();
        let retry = std::sync::Arc::new(DurabilityRetryAttempts {
            second_attempt_started: tokio::sync::Notify::new(),
            attempts: std::sync::atomic::AtomicUsize::new(0),
        });
        let released = {
            let before_commit = RetryBarrier::default();
            let release = PRE_FINAL_POSITION_RELEASE.scope(
                std::cell::Cell::new(Some(before_commit.clone())),
                DURABILITY_RETRY_BARRIER.scope(
                    (
                        "release_commit",
                        std::cell::Cell::new(Some(retry_barrier.clone())),
                    ),
                    DURABILITY_RETRY_ATTEMPTS.scope(
                        ("release_commit", retry.clone()),
                        owner.release_after_grace(deps.admitted),
                    ),
                ),
            );
            tokio::pin!(release);
            tokio::select! {
                result = &mut release => return Err(format!("grace expiry completed before its release commit: {result:?}").into()),
                () = before_commit.0.notified() => {}
            }
            let holder =
                crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                    .map_err(debug)?;
            before_commit.1.notify_one();
            tokio::select! {
                result = &mut release => {
                    drop(holder);
                    return Err(format!("release commit did not retry HolderBusy: {result:?}").into());
                }
                () = retry_barrier.0.notified() => {}
            }
            if late_kill_lock {
                assert!(
                    owner.runtime.lock().await
                        .bound_attacker_lease(deps.actor, deps.admitted.game_session_id)
                        .is_err()
                );
                // Publish the durable consequence of a victim's death while
                // the release is paused and the contributor is already fenced.
                let written = sqlx::query(
                    "INSERT INTO game_character_pvp_state (character_id, world_id, kill_block_until)
                     VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, clock_timestamp() + interval '15 minutes')",
                )
                .bind(id(41).as_slice())
                .bind(deps.admitted.world_id.as_bytes().as_slice())
                .execute(&h.pool)
                .await?;
                assert_eq!(written.rows_affected(), 1);
            }
            drop(holder);
            retry_barrier.1.notify_one();
            tokio::select! {
                result = &mut release => return Err(format!("release completed before retry attempt 2 started: {result:?}").into()),
                () = retry.second_attempt_started.notified() => {}
            }
            release.await
        };
        assert_eq!(retry.attempts.load(Ordering::SeqCst), 2);
        if late_kill_lock {
            assert_eq!(released, GraceExpiryResult::Unknown);
            assert_eq!(
                store
                    .current_session(deps.admitted.game_session_id)
                    .await?
                    .session_state(),
                GameSessionState::Reconnectable,
            );
            assert!(
                owner.runtime.lock().await
                    .player_control_facts(deps.actor, deps.admitted.game_session_id)
                    .is_ok()
            );
            let writes: i64 = sqlx::query_scalar("SELECT count(*) FROM grace_expiry_position_writes")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(writes, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(released, GraceExpiryResult::Released);
        let position_write_count: i64 = sqlx::query_scalar(
            "SELECT write_count FROM grace_expiry_position_writes WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(position_write_count, 1);

        assert_eq!(
            store
                .current_session(deps.admitted.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Terminal
        );
        let saved: (i32, i32, i16, i64) = sqlx::query_as(
            "SELECT tile_x,tile_y,tile_floor,character_lease_generation::bigint FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            (saved.0, saved.1, saved.2),
            (
                released_position.x,
                released_position.y,
                released_position.floor
            )
        );
        assert_eq!(saved.3, i64::try_from(released_generation)?);
        let release_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_session_ends WHERE game_session_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
        )
        .bind(deps.admitted.game_session_id.as_bytes().as_slice())
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(release_count, 1);
        let saved_release: (serde_json::Value, String) = sqlx::query_as(
            "SELECT to_jsonb(p), p.xmin::text FROM game_character_last_positions p WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        // The replay reconciles the already-terminal session and reports Released again; it
        // must not rewrite the saved row (same xmin) nor add a second session end.
        assert_eq!(
            owner.release_after_grace(deps.admitted).await,
            GraceExpiryResult::Released
        );
        let replayed_position_write_count: i64 = sqlx::query_scalar(
            "SELECT write_count FROM grace_expiry_position_writes WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(replayed_position_write_count, 1);
        let replayed: (serde_json::Value, String, i64) = sqlx::query_as(
            "SELECT (SELECT to_jsonb(p) FROM game_character_last_positions p WHERE character_id=encode($1,'hex')::uuid),(SELECT p.xmin::text FROM game_character_last_positions p WHERE character_id=encode($1,'hex')::uuid),(SELECT count(*) FROM game_character_session_ends WHERE game_session_id=encode($2,'hex')::uuid AND character_id=encode($1,'hex')::uuid)",
        )
        .bind(id(41).as_slice())
        .bind(deps.admitted.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((replayed.0, replayed.1), saved_release);
        assert_eq!(replayed.2, 1);

        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        let account = canonical_uuid(&id(40));
        let character = CharacterId::decode(&id(41)).map_err(debug)?;
        let mut next = Source::appearance_observer(now, account, character)?;
        next.current.character_lease_generation = store
            .current_session(deps.admitted.game_session_id)
            .await?
            .current_character_lease()
            .generation();
        let keys: Vec<_> = next.rows.iter().map(|row| row.key.clone()).collect();
        let guards = AdmissionGuardStore::from_root(h.root.clone());
        next.rows = guards
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("missing current admission guard")?;
        // Release and replay can outlive the five-second Platform evidence window.
        // Publish a new observation while preserving the released account's presence and lease.
        let mut current_rows = next.rows.clone();
        next.rows.retain(|row| {
            matches!(
                row.key,
                AdmissionAuthorityGuardKeyV1::Account { .. }
                    | AdmissionAuthorityGuardKeyV1::SigningTrust { .. }
            )
        });
        for row in &mut next.rows {
            row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
                expected_publication_revision: row.publication_revision,
            };
            row.publication_revision += 1;
            row.source.source_revision += 1;
            row.source.decision_identity = format!("grace-release-{}", row.source.source_revision);
            row.source.source_observed_at = now;
            if let AdmissionAuthorityGuardStateV1::Account { security, .. } = &mut row.state {
                let provenance = &mut security.provenance;
                provenance.publication_revision = row.publication_revision;
                provenance.source_revision = row.source.source_revision;
                provenance.accepted_source_revision = row.source.source_revision;
                provenance.decision_identity = row.source.decision_identity.clone();
                provenance.accepted_decision_identity = row.source.decision_identity.clone();
                provenance.source_observed_at = now;
            }
        }
        guards
            .publish(&AdmissionAuthorityPublicationV1::prepare(&next, now).map_err(debug)?)
            .await?;
        // The shared claimant expects Account and Character in its first two slots.
        for row in &mut current_rows {
            if let Some(refreshed) = next.rows.iter().find(|refreshed| refreshed.key == row.key) {
                row.clone_from(refreshed);
            }
        }
        next.rows = current_rows;
        let request = next.appearance_observer_request(&canonical_uuid(&id(41)), now)?;
        assert!(matches!(
            store.commit(&request).await?,
            FreshAdmissionDurableOutcomeV1::Committed(_)
        ));
        eprintln!("GRACE_EXPIRY_BUSY_RELEASED same-character admission committed");

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
