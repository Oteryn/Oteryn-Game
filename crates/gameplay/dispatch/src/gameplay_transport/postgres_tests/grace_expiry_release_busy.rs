//! A transiently busy durability holder must not strand an expired lost session.

use super::fixture::{Harness, debug, id, run};
use super::fresh_fixture::fresh::Source;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::foundation::{CharacterId, GameSessionState};
use crate::gameplay_transport::canonical_uuid;
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};

#[test]
fn grace_expiry_releases_after_busy_holder_and_allows_same_character_join_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "grace expiry busy-holder fixture panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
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
        assert_eq!(
            owner
                .lose_control(deps.admitted, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );

        // Stop after the staff poll and all release preparation, then take the only holder for
        // the release commit. The retry barrier proves that exact commit observed HolderBusy.
        use crate::gameplay_transport::last_position::PRE_FINAL_POSITION_RELEASE;
        use crate::gameplay_transport::logout::{DURABILITY_RETRY_BARRIER, RetryBarrier};
        let released = {
            let before_commit = RetryBarrier::default();
            let retry = RetryBarrier::default();
            let release = PRE_FINAL_POSITION_RELEASE.scope(
                std::cell::Cell::new(Some(before_commit.clone())),
                DURABILITY_RETRY_BARRIER.scope(
                    ("release_commit", std::cell::Cell::new(Some(retry.clone()))),
                    owner.release_after_grace(deps.admitted),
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
                () = retry.0.notified() => {}
            }
            drop(holder);
            retry.1.notify_one();
            release.await
        };
        assert_eq!(released, GraceExpiryResult::Released);

        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert_eq!(
            store
                .current_session(deps.admitted.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Terminal
        );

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
        next.rows = AdmissionGuardStore::from_root(h.root.clone())
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("missing current admission guard")?;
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
