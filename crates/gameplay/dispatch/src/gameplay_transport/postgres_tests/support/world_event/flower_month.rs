use super::*;

pub(super) async fn assert_reset_decisions(h: &Harness, world: WorldId) -> TestResult {
    assert_eq!(h.root.world_change_calendar(world, 2).await?, (7, 1));
    let decisions: Vec<(i16, i16, bool)> = sqlx::query_as(
        "SELECT c.month, c.day,
                (convert_from(o.decision, 'UTF8')::jsonb #>> '{native,flower_month}')::boolean
         FROM game_world_change_occurrences o JOIN game_world_change_calendar c USING (world_id, reset_epoch)
         WHERE o.world_id=encode($1,'hex')::uuid ORDER BY o.reset_epoch",
    )
    .bind(world.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(decisions, [(6, 30, true), (7, 1, false)]);
    assert_eq!(h.root.active_world_event_epoch(world).await?, Some(2));
    Ok(())
}

pub(super) async fn exchange_across_reset(
    h: &Harness,
    world: WorldId,
    june_owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut july_owner: ComposedFreshAdmission<'_, '_, '_>,
    fresh: AdmittedSession,
) -> TestResult {
    let mut admitted = fresh;
    set_epoch(h, world, 1).await?;
    june_owner.reset_epoch = 1;
    assert_eq!(h.root.world_change_calendar(world, 1).await?, (6, 30));
    let june = exchange(june_owner, &mut admitted, &[(1, &[])]).await?;
    let june_state = state(&june)?;
    assert_eq!(june_state.reset_epoch, 1);
    assert!(june_state.active);
    assert!(june_state.announcement.contains("Flower Month"));
    assert_eq!(receipt_count(h).await?, 1);

    set_epoch(h, world, 2).await?;
    july_owner.reset_epoch = 2;
    assert_eq!(h.root.world_change_calendar(world, 2).await?, (7, 1));
    admitted = fresh;
    assert_eq!(
        exchange(&july_owner, &mut admitted, &[(1, &[])]).await?,
        june
    );
    assert_eq!(receipt_count(h).await?, 1);
    let july = exchange(&july_owner, &mut admitted, &[(2, &[])]).await?;
    let july_state = state(&july)?;
    assert_eq!(july_state.reset_epoch, 2);
    assert!(!july_state.announcement.contains("Flower Month"));
    assert_eq!(receipt_count(h).await?, 2);
    Ok(())
}

async fn set_epoch(h: &Harness, world: WorldId, epoch: u64) -> TestResult {
    // Both immutable decisions were finalized by the reset owner. Advance just
    // the active selection so the same fenced session can query each decision.
    let updated = sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric
         WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .execute(&h.pool)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    // The World counters follow the active reset; only their epoch moves here.
    sqlx::query(
        "UPDATE game_world_change_counters SET reset_epoch=$2::text::numeric,
             state=state || jsonb_build_object('epoch', $2::text::numeric, 'entered_epoch',
                 LEAST((state->>'entered_epoch')::numeric, $2::text::numeric))
         WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .execute(&h.pool)
    .await?;
    Ok(())
}

fn state(results: &[(CommandStatus, Vec<u8>)]) -> TestResult<wire::WorldEventState> {
    let [(CommandStatus::Accepted, bytes)] = results else {
        return Err(format!("expected one accepted World Event response, got {results:?}").into());
    };
    wire::decode_world_event_state(bytes).map_err(debug)
}
