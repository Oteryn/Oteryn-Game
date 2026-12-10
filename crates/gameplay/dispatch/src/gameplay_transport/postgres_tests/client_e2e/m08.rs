use super::super::{fixture::Harness, item_forge_fixtures::support::seed_items};
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::ActorPosition;

#[test]
fn client_e2e_m08_shovel_opens_terrain() -> TestResult {
    support::scenario(support::Case::M08)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(
        h,
        &[
            (80, "oteryn:item.tibia.i3457", 1, 0),
            (81, "oteryn:item.tibia.i3577", 1, 0),
        ],
    )
    .await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let position = ActorPosition {
            x: 6,
            ..session.world_spatial().actor_position
        };
        let (_, appearance, revision) = support::object_pose(&session, position)?;
        assert_eq!((appearance, revision), (867, 0));
        let wrong = support::use_tool(&session, position, 3577)?;
        assert_eq!(
            interaction::send(&mut session, &wrong).await?,
            "Use with: nothing to use here"
        );
        let (_, appearance, revision) = support::object_pose(&session, position)?;
        assert_eq!((appearance, revision), (867, 0));
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_terrain_tool_transforms").await?,
            0
        );

        let shovel = support::use_tool(&session, position, 3457)?;
        assert_eq!(
            interaction::send(&mut session, &shovel).await?,
            "Use with: completed"
        );
        session
            .service_liveness(std::time::Duration::from_millis(50))
            .await?;
        let (_, appearance, revision) = support::object_pose(&session, position)?;
        assert_eq!((appearance, revision), (868, 1));
        let durable: (i32, i64) = sqlx::query_as(
            "SELECT state_item_id,object_revision::bigint FROM game_terrain_tool_transforms",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(durable, (868, 1));
        Ok(())
    })
    .await
}
