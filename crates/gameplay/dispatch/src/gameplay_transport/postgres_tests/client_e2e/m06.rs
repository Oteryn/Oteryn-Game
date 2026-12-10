use super::super::{
    fixture::{Harness, id},
    item_forge_fixtures::support::seed_items,
};
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::{ActorPosition, StepDirection, StepDisposition};

#[test]
fn client_e2e_m06_key_unlock() -> TestResult {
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

        *owner
            .states
            .world_gate
            .lock()
            .map_err(super::super::fixture::debug)? = Default::default();
        let correct = support::use_tool(&session, position, 2967)?;
        assert_eq!(
            interaction::send(&mut session, &correct).await?,
            "Use with: completed"
        );
        session
            .service_liveness(std::time::Duration::from_millis(50))
            .await?;
        let (_, appearance, revision) = support::object_pose(&session, position)?;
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
