use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, StepDirection, StepDisposition};

#[test]
fn client_e2e_m05_door_opens_passage() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let start = session.world_spatial().actor_position;
        let blocked = session.step(StepDirection::West).await?;
        assert_eq!(blocked.disposition, StepDisposition::Blocked);
        assert_eq!(session.world_spatial().actor_position, start);
        let door = ActorPosition {
            x: 6,
            y: 0,
            floor: 7,
        };
        let (_, closed, revision) = support::object_pose(&session, door)?;
        assert_eq!((closed, revision), (1629, 0));

        let command = support::object_use(&session, door)?;
        assert_eq!(
            interaction::send(&mut session, &command).await?,
            "Use: completed"
        );
        let (opened, revision) =
            super::m02::wait_for_object_change(&mut session, door, revision).await?;
        assert_eq!((opened, revision), (1630, 1));

        assert_eq!(
            session
                .step_retrying(StepDirection::West)
                .await?
                .disposition,
            StepDisposition::Moved
        );
        assert_eq!(session.world_spatial().actor_position, door);
        support::logout_position(h, &mut session, (6, 0, 7)).await
    })
    .await
}
