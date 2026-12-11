use super::super::{
    fixture::{Harness, id},
    item_forge_fixtures::support::seed_items,
};
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, SessionError, StepDirection, StepDisposition};
use std::time::Duration;

#[test]
fn client_e2e_m06_key_unlock() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M06)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(
        h,
        &[
            (80, "oteryn:item.tibia.i2967", 1, 0),
            (81, "oteryn:item.tibia.i2968", 1, 0),
        ],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (tag, number) in [(80, 4321), (81, 4322)] {
        sqlx::query("INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) VALUES(encode($1,'hex')::uuid,$2,game_character_uuid_v7())")
            .bind(id(tag).as_slice()).bind(number).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let initial = session.world_spatial().actor_position;
        let position = ActorPosition { x: 6, ..initial };
        let wrong = support::use_tool(&session, position, 2968)?;
        assert_eq!(
            interaction::send(&mut session, &wrong).await?,
            "Use with: wrong key"
        );
        let (_, appearance, revision) = support::object_pose(&session, position)?;
        assert_eq!((appearance, revision), (1628, 0));
        assert_eq!(session.world_spatial().actor_position, initial);

        let correct = support::use_tool(&session, position, 2967)?;
        let reply = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let reply = interaction::send(&mut session, &correct).await?;
                if reply != "Use with: exhausted" {
                    return Ok::<_, SessionError>(reply);
                }
                assert_eq!(session.world_spatial().actor_position, initial);
                session.service_liveness(Duration::from_millis(50)).await?;
            }
        })
        .await??;
        assert_eq!(reply, "Use with: completed");
        let (appearance, revision) =
            super::m02::wait_for_object_change(&mut session, position, revision).await?;
        assert_eq!((appearance, revision), (1630, 1));
        assert_eq!(
            session
                .step_retrying(StepDirection::West)
                .await?
                .disposition,
            StepDisposition::Moved
        );
        assert_eq!(session.world_spatial().actor_position, position);
        support::logout_position(h, &mut session, (6, 0, 7)).await
    })
    .await
}
