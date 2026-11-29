//! Shared assertions for indexed qualification rows.
use super::TestResult;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{CommandStatus, logout::LogoutResult};

/// Assert one terminal logout, observe release once, and require clean TLS EOF.
pub(super) async fn asserted_logout(client: &mut DevClientSession, url: &str) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let outcome = client.session_mut().logout().await?;
    super::evidence(&format!(
        "ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} status={:?} result={:?}",
        outcome.command_id, outcome.result_server_sequence, outcome.status, outcome.result
    ));
    require_accepted_logout(outcome)?;
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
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
        return Err(format!("release absent at Accepted logout: session={session:?}").into());
    }
    client.session_mut().drain_through_logout(outcome).await?;
    super::evidence(&format!(
        "ASSERTED_LOGOUT terminal session={session:?} tls=close_notify release=observed"
    ));
    Ok(())
}

fn require_accepted_logout(
    outcome: oteryn_dev_client::native_session::LogoutOutcome,
) -> TestResult {
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("asserted logout refused: {outcome:?}").into());
    }
    Ok(())
}

#[test]
fn challenge_prerequisite_logout_rejects_first_busy_reply() {
    let outcome = oteryn_dev_client::native_session::LogoutOutcome {
        command_id: 15,
        result_server_sequence: 23,
        status: CommandStatus::Rejected,
        result: Some(LogoutResult::Busy),
    };
    let error =
        require_accepted_logout(outcome).expect_err("Busy must remain a failed prerequisite");
    assert!(error.to_string().contains("Busy"));
    assert!(error.to_string().contains("command_id: 15"));
    assert!(error.to_string().contains("result_server_sequence: 23"));
}
