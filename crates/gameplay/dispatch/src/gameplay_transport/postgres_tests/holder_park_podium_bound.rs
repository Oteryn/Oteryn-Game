//! Slice B (#3760) 3d: a pre-issue spell-lane wait is bounded by the holder deadline the podium
//! walk sets around its STEP. With the lane held by another owner, the permit checkout must
//! return `Busy` at that limit instead of waiting for the lane.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};

#[test]
fn spell_lane_permit_returns_busy_at_holder_deadline_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "holder park podium bound fixture panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "holder_park_podium_bound", true, false)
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

        // Another owner holds the spell lane for longer than the podium limit.
        let lane = owner.spell_lane.try_acquire().ok_or("spell lane")?;
        let limit = std::time::Duration::from_millis(300);
        let margin = std::time::Duration::from_millis(250);
        let started = tokio::time::Instant::now();
        let bounded = tokio::time::timeout(
            limit + margin,
            crate::durability::with_holder_deadline(started + limit, owner.try_spell_lane_permit()),
        )
        .await
        .map_err(|_| "spell-lane permit outlived its holder deadline")?;
        let waited = started.elapsed();
        assert!(
            matches!(
                bounded.checkout_outcome(),
                crate::gameplay_transport::CheckoutOutcome::Busy(_)
            ),
            "a held spell lane must refuse Busy at the holder deadline"
        );
        assert!(waited >= limit, "Busy before the holder deadline: {waited:?}");
        assert!(waited < limit + margin, "Busy past the holder deadline: {waited:?}");
        println!("holder_park_podium_bound: Busy after {waited:?} (limit {limit:?})");

        drop(lane);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
