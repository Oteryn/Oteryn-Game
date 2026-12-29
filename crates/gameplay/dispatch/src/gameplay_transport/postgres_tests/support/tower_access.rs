//! The same New Frontier playthrough up through the supplies report, plus the two portal crops.
use super::l6_world_pickups_fixtures::NativeCrop;
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness,
    new_frontier_journey_fixtures as frontier,
};
use crate::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub(super) const ROUTE: &str = "tower-access";

pub(super) fn world(
    native: &NativeGameplayState,
    entry: &Callback,
    exit: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    let crop = |callback: &Callback, bytes: &'static [u8]| -> TestResult<NativeCrop> {
        let p = callback.selector.position.ok_or("portal")?;
        let landing = if callback == entry { exit } else { entry }
            .teleport
            .ok_or("portal landing")?;
        Ok(NativeCrop {
            bytes,
            region: (p.floor.unsigned_abs(), p.x / 256, p.y / 256),
            bounds: (p.x, p.y, p.x + 1, landing.y + 1),
            start: (p.x, p.y + 1),
            expected: vec![],
        })
    };
    frontier::world_with(
        native,
        vec![
            crop(
                entry,
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z02-x129-y123.b3"
                ),
            )?,
            crop(
                exit,
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z08-x128-y123.b3"
                ),
            )?,
        ],
    )
}

pub(super) async fn earn(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    Box::pin(frontier::exercise(owner, admitted, h, ROUTE)).await
}
