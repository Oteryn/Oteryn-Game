use super::super::fixture::{Harness, id};
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    equipment::WorldTilePosition,
    inventory::{self, ItemMoveDestination, ItemMoveOutcome, MoveRequest, RefusalDetail},
};

#[test]
fn client_e2e_add0066_out_of_reach_feedback_and_legal_retry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::Add0066)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::play_selected(owner, admitted, async |mut session| {
        let coins = |session: &support::Client| {
            session.inventory()?.entries.iter().find(|item| item.appearance_id == 3031).copied()
        };
        let stack = coins(&session).ok_or("carried gold")?;
        assert_eq!(stack.count.get(), 5);
        let request = MoveRequest {
            source: stack.handle,
            destination: ItemMoveDestination::Ground(WorldTilePosition { x: 30, y: 0, floor: 7 }),
            count: None,
        };
        let ground = async || -> TestResult<Option<i64>> {
            Ok(sqlx::query_scalar(
                "SELECT i.quantity FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid",
            ).bind(id(72).as_slice()).fetch_optional(&h.pool).await?)
        };
        let refused = inventory::send(&mut session, request).await?.ok_or("move result")?;
        assert_eq!(refused.outcome, ItemMoveOutcome::TooFar);
        assert_eq!(refused.detail, Some(RefusalDetail::TooFarAway));
        assert_eq!(inventory::feedback(Some(refused)), "Too far away.");
        assert_eq!(coins(&session), Some(stack));
        assert_eq!(ground().await?, None);

        let nearby = MoveRequest {
            destination: ItemMoveDestination::Ground(WorldTilePosition { x: 7, y: 0, floor: 7 }),
            ..request
        };
        let moved = inventory::send(&mut session, nearby).await?.ok_or("move result")?;
        assert_eq!((moved.outcome, moved.detail), (ItemMoveOutcome::Moved, None));
        assert_eq!(inventory::feedback(Some(moved)), "Item moved");
        support::wait_for_session_events(&mut session, |session| coins(session).is_none()).await?;
        assert_eq!(ground().await?, Some(5));
        Ok(())
    }).await
}
