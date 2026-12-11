use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::target_move};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{StepDirection, StepDisposition};

#[test]
fn client_e2e_m01_paced_walk() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M01)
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
        assert_eq!(session.world_spatial().actor_position, start);

        let moved = session.step_retrying(StepDirection::West).await?;
        assert_eq!(moved.disposition, StepDisposition::Moved);
        assert!(moved.step_wait_ms > 0);
        let after_step = session.world_spatial().actor_position;
        assert_eq!(
            after_step,
            target_move::ActorPosition {
                x: start.x - 1,
                ..start
            }
        );
        let target = target_move::ActorPosition {
            x: start.x - 2,
            ..start
        };
        let walk = target_move::send(&mut session, target).await?;
        assert_eq!(walk.status, target_move::CommandStatus::Accepted);
        assert_eq!(walk.disposition, Some(target_move::WalkDisposition::NoPath));
        assert_eq!(session.world_spatial().actor_position, after_step);
        support::logout_position(h, &mut session, (6, 0, 7)).await
    })
    .await
}
