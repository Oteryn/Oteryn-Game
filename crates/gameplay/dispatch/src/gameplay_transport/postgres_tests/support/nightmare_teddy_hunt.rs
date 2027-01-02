//! The isolated claim fixtures have a one-tile map. Fight at the nearest
//! Terrorsleep position, using separate native deaths, before exercising USE.
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::debug};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_quests::quest::native_kills::claim_counter;

pub(super) async fn qualify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    claim: &str,
) -> TestResult {
    let Some(hunt) = claim_counter(claim)? else {
        return Ok(());
    };
    let at = MovementLocalPosition {
        x: 33445,
        y: 32606,
        floor: 11,
    };
    owner
        .runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    for serial in 1..=u16::try_from(hunt.maximum)? {
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let pin = runtime.content_pin().clone();
            runtime
                .realize_native_qualification_spawn_for_source(serial, pin, hunt.creature, at)
                .map_err(debug)?
                .actor
        };
        super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            admitted,
            target,
            90_000 + u64::from(serial),
            hunt.creature,
        )
        .await?;
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
    }
    Ok(())
}
