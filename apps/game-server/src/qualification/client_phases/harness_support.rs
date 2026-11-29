use super::*;
use oteryn_dev_client::DevClientSession;

pub(super) async fn asserted_logout(client: &mut DevClientSession, url: &str) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    use sqlx::Connection as _;

    let mut db = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let reply = client.session_mut().logout().await?;
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
    }
    if reply.status != CommandStatus::Accepted || reply.result != Some(LogoutResult::Accepted) {
        return Err(format!("asserted logout refused: {reply:?}").into());
    }
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
           AND current_transport_ref IS NULL)",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    if !released {
        return Err(format!("release absent at Accepted logout: {reply:?}").into());
    }
    client.session_mut().drain_through_logout(reply).await?;
    Ok(())
}

tokio::task_local! {
    pub(super) static STRICT_ROUTE: ();
}

pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult {
    let outcome = client.step(direction).await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
        || outcome.world_spatial_delta.is_none()
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!(
            "route STEP {direction:?} expected {expected:?}, observed {outcome:?}"
        )
        .into());
    }
    verdict::Harness::global().progress("walk");
    client
        .session_mut()
        .service_liveness_discarding_events(Duration::from_millis(u64::from(outcome.step_wait_ms)))
        .await?;
    Ok(())
}
