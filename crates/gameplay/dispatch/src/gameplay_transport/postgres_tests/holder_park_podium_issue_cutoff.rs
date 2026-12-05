//! #3760 r1 item 2 (T2): a Podium STEP takes the spell lane just before its limit and then
//! waits on a lock past it. The House step read it would issue next
//! (`try_house_step_read` -> `try_issue_semantic_pass`) is refused as busy at the
//! issuance cutoff the walk installs around its STEP, so no step read is issued past the
//! limit; the same checkout outside the cutoff is issued.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};

#[test]
fn podium_step_issues_no_house_step_read_after_its_cutoff_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "holder park podium issue cutoff fixture panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(
            admin,
            "holder_park_podium_issue_cutoff",
            true,
            false,
        )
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

        let limit = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
        let issued_late = crate::durability::with_issue_cutoff(limit, async {
            // The lane is free, so the STEP takes it before the limit ...
            let permit = match owner.try_spell_lane_permit().await.checkout_outcome() {
                crate::gameplay_transport::CheckoutOutcome::Acquired(permit) => permit,
                crate::gameplay_transport::CheckoutOutcome::Busy(busy) => {
                    return Err(format!("the free spell lane refused the STEP: {busy:?}"));
                }
                crate::gameplay_transport::CheckoutOutcome::Failed(error) => {
                    return Err(format!("the spell lane checkout failed: {error:?}"));
                }
            };
            // ... then waits on a runtime or spell-state lock past the limit.
            tokio::time::sleep_until(limit + std::time::Duration::from_millis(50)).await;
            let read = matches!(
                owner.root.checkout_semantic_pass().checkout_outcome(),
                crate::gameplay_transport::CheckoutOutcome::Acquired(_)
            );
            drop(permit);
            Ok(read)
        })
        .await?;
        assert!(
            !issued_late,
            "a STEP past its issuance cutoff must not issue its House step read"
        );
        assert!(
            matches!(
                owner.root.checkout_semantic_pass().checkout_outcome(),
                crate::gameplay_transport::CheckoutOutcome::Acquired(_)
            ),
            "outside the cutoff the same holder checkout is issued"
        );

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
