//! A transiently busy durability holder must not strand an expired lost session.

use super::fixture::{Harness, debug, id, run};
use super::fresh_fixture::fresh::Source;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::admission_authority_guards::{
    AdmissionGuardStore, GuardPublicationDisposition,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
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

        // Another owner has the only holder when the real grace-expiry release reaches its
        // generation-fenced commit. Returning it inside the command budget must wake that
        // release instead of turning the already-fenced actor into logout_unknown.
        let holder =
            crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                .map_err(debug)?;
        let (released, ()) = tokio::join!(owner.release_after_grace(deps.admitted), async {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            drop(holder);
        });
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
        let mut next = Source::appearance_observer(now, account.clone(), character)?;
        let mut publication = Source::appearance_observer(now, account, character)?;
        publication
            .rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Character(_)));
        let publication =
            AdmissionAuthorityPublicationV1::prepare(&publication, now).map_err(debug)?;
        assert!(matches!(
            AdmissionGuardStore::from_root(h.root.clone())
                .publish(&publication)
                .await?,
            GuardPublicationDisposition::Applied | GuardPublicationDisposition::Existing
        ));
        let keys: Vec<_> = next.rows.iter().map(|row| row.key.clone()).collect();
        next.rows = AdmissionGuardStore::from_root(h.root.clone())
            .load(&keys)
            .await?
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or("missing current admission guard")?;
        let request = next.appearance_observer_request(&canonical_uuid(&id(101)), now)?;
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
