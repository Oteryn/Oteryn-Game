//! Shared strict logout support from the qualification harness.
use super::TestResult;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::LogoutOutcome;
use oteryn_protocol_oteryn::{CommandStatus, logout::LogoutResult};

type MechanicLogoutReport = (Option<LogoutResult>, String, usize, bool);

/// Assert the first logout, read the release once, and finish the TLS exchange.
pub(super) async fn asserted_logout(
    client: &mut DevClientSession,
    url: &str,
) -> TestResult<MechanicLogoutReport> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    mechanic_logout_once(async || {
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
            return Err(format!("release absent at Accepted logout: session={session:?} {outcome:?}").into());
        }
        client.session_mut().drain_through_logout(outcome).await?;
        super::evidence(&format!("ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed", outcome.command_id, outcome.result_server_sequence));
        if let Some(path) = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty()) {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
            let s = session
                .as_bytes()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let session = format!("{}-{}-{}-{}-{}", &s[..8], &s[8..12], &s[12..16], &s[16..20], &s[20..]);
            while let Some(line) = lines.next_line().await? {
                if let Some(trace) = logout_recovery_trace(&line, &session) {
                    super::evidence(&format!("ASSERTED_LOGOUT_RECOVERY event=logout_fence_recovered session={session} trace={trace}"));
                    break;
                }
            }
        }
        Ok(outcome)
    }).await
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

async fn mechanic_logout_once(
    send: impl AsyncFnOnce() -> TestResult<LogoutOutcome>,
) -> TestResult<MechanicLogoutReport> {
    let outcome = send().await?;
    let detail = format!("{outcome:?}");
    if outcome.result == Some(LogoutResult::Busy) {
        return Err(format!("mechanic logout refused Busy on first attempt: {detail}").into());
    }
    Ok((outcome.result, detail, 1, false))
}
/// Require the one planned step and bind a blocker to the live entity view.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult<super::TilePos> {
    use super::{StepDisposition, tile};
    let before = tile(client.world_spatial().actor_position)?;
    let outcome = client.step(direction).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    if outcome.status == CommandStatus::Accepted
        && outcome.disposition == StepDisposition::Moved
        && outcome.world_spatial_delta.is_some()
        && actual == expected
    {
        return Ok(actual);
    }
    let occupant = (outcome.disposition == StepDisposition::Blocked && actual == before)
        .then(|| {
            let entities = client.world_entities()?;
            entities
                .iter()
                .find(|entity| {
                    &entity.entity.identity != entities.own_identity()
                        && matches!(
                            entity.kind,
                            oteryn_dev_client::EntityKind::Creature
                                | oteryn_dev_client::EntityKind::Npc
                                | oteryn_dev_client::EntityKind::Player
                        )
                        && tile(entity.position).ok() == Some(expected)
                })
                .map(|entity| &entity.entity)
        })
        .flatten();
    super::evidence(&format!(
        "ROUTE_STEP_REFUSAL command_id={} server_sequence={} expected={expected:?} actual={actual:?} occupant={occupant:?} outcome={outcome:?}",
        outcome.command_id, outcome.result_server_sequence
    ));
    Err("qualification route failed on the first refused step or wrong landing".into())
}
