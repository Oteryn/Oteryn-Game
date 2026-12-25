use super::{Harness, ItemMoveStep, TestResult, footprint, mint_and_move_counts};
use crate::durability::DurabilityRoot;
use crate::gameplay_transport::{ComposedFreshAdmission, WriteState, with_command_write};

pub(super) async fn assert_parked(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    before: &[i64],
    moving: impl std::future::Future<Output = ItemMoveStep>,
) -> TestResult {
    sqlx::raw_sql(
        "CREATE FUNCTION wait_for_mint_reservation() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM pg_advisory_xact_lock(8041); RETURN NEW; END $$;
         CREATE TRIGGER wait_for_mint_reservation BEFORE INSERT ON game_map_item_mint_reservations
         FOR EACH ROW EXECUTE FUNCTION wait_for_mint_reservation()",
    )
    .execute(&harness.pool)
    .await?;
    let mut gate = harness.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(8041)")
        .execute(&mut *gate)
        .await?;
    super::super::maintain_ready(owner.root).await?;
    let operation =
        DurabilityRoot::with_holder_owner(with_command_write(WriteState::not_issued(), moving));
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => return Err(format!(
            "pickup finished before the reservation: {result:?}"
        ).into()),
        waiting = super::super::ground_move_interleaving::wait_for_drop_gate(
            &harness.pool, 8041
        ) => waiting?,
    }
    gate.commit().await?;
    let (outcome, write) = crate::gameplay_transport::with_next_checkout_taken(
        owner.root,
        std::future::ready(()),
        operation,
    )
    .await;
    assert!(
        matches!(outcome, ItemMoveStep::HolderBusy(_)),
        "{outcome:?}"
    );
    assert_eq!(write, WriteState::not_issued());

    let reserved = footprint(&harness.pool).await?;
    assert_eq!(reserved[0], before[0]);
    assert_eq!(reserved[1], before[1] + 1);
    assert_eq!(reserved[2..], before[2..]);
    assert_eq!(mint_and_move_counts(&harness.pool).await?, (0, 0, 0));
    super::super::maintain_ready(owner.root).await
}
