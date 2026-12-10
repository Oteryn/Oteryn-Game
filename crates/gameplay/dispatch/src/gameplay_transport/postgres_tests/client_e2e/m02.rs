use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::world_interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::ActorPosition;

#[test]
fn client_e2e_m02_far_door_use_walks_then_retries() -> TestResult {
    support::scenario(support::Case::M02)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let start = session.world_spatial().actor_position;
        let unreachable = ActorPosition { x: 1, ..start };
        let inaccessible = support::object_use(&session, unreachable)?;
        assert_eq!(
            world_interaction::send(&mut session, &inaccessible).await?,
            "Use: move closer"
        );
        assert_eq!(session.world_spatial().actor_position, start);
        assert_eq!(support::object_pose(&session, unreachable)?.1, 1629);

        let reachable = ActorPosition { x: 4, ..start };
        let use_door = support::object_use(&session, reachable)?;
        assert_eq!(
            world_interaction::send(&mut session, &use_door).await?,
            "Use: completed"
        );
        session
            .service_liveness(std::time::Duration::from_millis(50))
            .await?;
        assert_eq!(support::object_pose(&session, reachable)?.1, 1630);
        assert_eq!(
            session.world_spatial().actor_position,
            ActorPosition { x: 5, ..start }
        );
        support::logout_position(h, &mut session, (5, 0, 7)).await
    })
    .await
}
