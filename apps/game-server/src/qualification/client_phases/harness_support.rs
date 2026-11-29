//! Shared assertions for indexed qualification rows.

use super::TestResult;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{CommandStatus, logout::LogoutResult};
use sqlx::Connection;

/// Assert a single logout, read the terminal release once and require TLS close_notify.
pub(super) async fn asserted_logout(client: &mut DevClientSession, url: &str) -> TestResult {
    let mut database = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let outcome = client.session_mut().logout().await?;
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
    }
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("asserted logout refused: {outcome:?}").into());
    }
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
           AND current_transport_ref IS NULL)",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&mut database)
    .await?;
    if !released {
        return Err(
            format!("release absent at Accepted logout: session={session:?} {outcome:?}").into(),
        );
    }
    client.session_mut().drain_through_logout(outcome).await?;
    super::evidence(&format!(
        "ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed",
        outcome.command_id, outcome.result_server_sequence
    ));
    Ok(())
}
