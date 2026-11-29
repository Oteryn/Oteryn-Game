//! Shared strict logout assertion from q-harness2.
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
        use oteryn_dev_client::SessionEvent;
        if client.take_events().iter().any(|event| matches!(
            event,
            SessionEvent::Inventory(_) | SessionEvent::OpenContainer(_) | SessionEvent::ContainerViews(_)
        )) {
            return Err("unexpected custody publication through asserted logout".into());
        }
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
            let session = super::uuid_text(session.as_bytes());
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

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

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

/// Send one paced step and require the selected route's exact landing.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult {
    let before = client.world_spatial().actor_position;
    let reply = client.step(direction).await?;
    let position = client.world_spatial().actor_position;
    super::evidence(&format!(
        "ROUTE_STEP command_id={} server_sequence={} status={:?} disposition={:?} expected={expected:?} actual={position:?}",
        reply.command_id, reply.result_server_sequence, reply.status, reply.disposition,
    ));
    if reply.disposition == super::StepDisposition::Blocked {
        let occupant = route_occupant(
            position == before,
            client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter_map(|entity| {
                    (entity.position.x == i32::from(expected.x)
                        && entity.position.y == i32::from(expected.y)
                        && entity.position.floor == -i16::from(expected.floor)
                        && matches!(
                            entity.kind,
                            oteryn_dev_client::EntityKind::Npc
                                | oteryn_dev_client::EntityKind::Creature
                                | oteryn_dev_client::EntityKind::Player
                        ))
                    .then_some(entity.entity)
                }),
        )?;
        return Err(format!("route blocked by {occupant:?}: {reply:?}").into());
    }
    if reply.status != CommandStatus::Accepted
        || reply.disposition != super::StepDisposition::Moved
        || super::tile(position)? != expected
    {
        return Err(format!("route step did not reach {expected:?}: {reply:?}").into());
    }
    client
        .service_liveness(std::time::Duration::from_millis(u64::from(
            reply.step_wait_ms,
        )))
        .await?;
    Ok(())
}
