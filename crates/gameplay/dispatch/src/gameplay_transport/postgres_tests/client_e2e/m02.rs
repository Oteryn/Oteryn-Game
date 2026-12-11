use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime::world_interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, SessionError};
use std::time::Duration;

#[test]
fn client_e2e_m02_far_door_use_walks_then_retries() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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
        let (_, _, closed_revision) = support::object_pose(&session, reachable)?;
        let use_door = support::object_use(&session, reachable)?;
        let reply = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let reply = world_interaction::send(&mut session, &use_door).await?;
                if reply != "Use: exhausted" {
                    return Ok::<_, SessionError>(reply);
                }
                // The unreachable USE spends the action cooldown. Only retry
                // a refusal that left the actor in place, before any autowalk.
                assert_eq!(session.world_spatial().actor_position, start);
                session.service_liveness(Duration::from_millis(50)).await?;
            }
        })
        .await??;
        assert_eq!(reply, "Use: completed");
        assert_eq!(
            wait_for_object_change(&mut session, reachable, closed_revision).await?.0,
            1630
        );
        assert_eq!(
            session.world_spatial().actor_position,
            ActorPosition { x: 5, ..start }
        );
        support::logout_position(h, &mut session, (5, 0, 7)).await
    })
    .await
}


pub(super) async fn wait_for_object_change(
    session: &mut support::Client,
    position: ActorPosition,
    before: u64,
) -> TestResult<(u16, u64)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let (_, appearance, revision) = support::object_pose(session, position)?;
        if revision != before {
            return Ok((appearance, revision));
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("object at {position:?} retained revision {before}").into());
        }
        session.wait_for_events(remaining).await?;
    }
}
