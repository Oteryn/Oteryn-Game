use super::super::fixture::Harness;
use super::TestResult;
use super::support;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, StepDirection, StepDisposition};
use std::time::Duration;

#[test]
fn client_e2e_m10_spike_trap() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M10)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_step_peer(owner, admitted, async |mut session| {
        let start = session.world_spatial().actor_position;
        let hp = session.actor_vitals().ok_or("initial trap vitals")?.health;
        let at = ActorPosition { x: 6, ..start };
        let (_, appearance, open_revision) = support::object_pose(&session, at)?;
        assert_eq!(appearance, 3944);
        assert_eq!(
            session.step(StepDirection::East).await?.disposition,
            StepDisposition::Blocked
        );
        assert_eq!(
            session.actor_vitals().ok_or("retained trap vitals")?.health,
            hp
        );
        assert_eq!(session.world_spatial().actor_position, start);

        assert_eq!(
            session
                .step_retrying(StepDirection::West)
                .await?
                .disposition,
            StepDisposition::Moved
        );
        assert_eq!(session.world_spatial().actor_position, at);
        assert_eq!(
            super::m02::wait_for_object_change(&mut session, at, open_revision).await?.0,
            3945
        );
        let health = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let health = session.actor_vitals().ok_or("damaged trap vitals")?.health;
                if health != hp {
                    return Ok::<_, Box<dyn std::error::Error>>(health);
                }
                session.wait_for_events(Duration::from_secs(20)).await?;
            }
        })
        .await??;
        let damage = hp.checked_sub(health).ok_or("trap healed the actor")?;
        assert!((15..=30).contains(&damage));
        support::logout_position(h, &mut session, (6, 0, 7)).await?;
        assert_eq!(
            support::count(
                h,
                "SELECT health::bigint FROM game_character_last_positions"
            )
            .await?,
            i64::from(health)
        );
        Ok(())
    })
    .await
}
