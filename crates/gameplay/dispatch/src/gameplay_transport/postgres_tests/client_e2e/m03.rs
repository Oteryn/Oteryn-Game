use super::super::fixture::Harness;
use super::TestResult;
use super::support;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{StepDirection, StepDisposition};

#[test]
fn client_e2e_m03_teleport_floor_change() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M03)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let start = session.world_spatial().actor_position;
        let refused = session.step(StepDirection::East).await?;
        assert_eq!(refused.disposition, StepDisposition::Blocked);
        assert!(refused.world_spatial_delta.is_none());
        assert_eq!(session.world_spatial().actor_position, start);

        let moved = session.step_retrying(StepDirection::West).await?;
        assert_eq!(moved.disposition, StepDisposition::Moved);
        let landing = moved
            .world_spatial_delta
            .ok_or("teleport movement delta")?
            .value
            .actor_position;
        assert_eq!((landing.x, landing.y, landing.floor), (2, 0, 6));
        assert_eq!(session.world_spatial().actor_position, landing);
        support::logout_position(h, &mut session, (2, 0, 6)).await
    })
    .await
}
