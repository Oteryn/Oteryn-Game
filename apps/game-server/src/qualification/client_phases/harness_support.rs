//! Shared qualification assertions from q-harness2 (99d0ddcc6).

use super::TestResult;
use oteryn_dev_client::native_session::LogoutOutcome;
use oteryn_dev_client::{DevClientSession, EntityRef};
use oteryn_protocol_oteryn::{CommandStatus, logout::LogoutResult};

/// Assert the first logout, read the release once, and finish the TLS exchange.
pub(super) async fn asserted_logout(
    client: &mut DevClientSession,
    url: &str,
) -> TestResult<LogoutOutcome> {
    use sqlx::Connection;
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
    if let Some(path) =
        std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty())
    {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
        let session = super::uuid_text(session.as_bytes());
        while let Some(line) = lines.next_line().await? {
            if let Some(trace) = logout_recovery_trace(&line, &session) {
                super::evidence(&format!(
                    "ASSERTED_LOGOUT_RECOVERY event=logout_fence_recovered session={session} trace={trace}"
                ));
                break;
            }
        }
    }
    Ok(outcome)
}

fn logout_recovery_trace<'a>(line: &'a str, session: &str) -> Option<&'a str> {
    let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
    if !fields().any(|word| word == "event=logout_fence_recovered")
        || !fields().any(|word| {
            word.strip_prefix("session=")
                .or_else(|| word.strip_prefix("game_session_id="))
                == Some(session)
        })
    {
        return None;
    }
    fields().find_map(|word| {
        word.strip_prefix("trace=").filter(|trace| {
            !trace.is_empty()
                && trace
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        })
    })
}

/// A stationary Blocked step can detour only around an identified live occupant.
pub(super) fn route_occupant(
    stationary: bool,
    occupants: impl IntoIterator<Item = EntityRef>,
) -> TestResult<EntityRef> {
    if !stationary {
        return Err("Blocked route step changed actor position".into());
    }
    occupants
        .into_iter()
        .next()
        .ok_or_else(|| "Blocked route tile has no visible occupant".into())
}
