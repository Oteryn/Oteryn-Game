//! Shared assertions for indexed qualification rows.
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

/// A read-only journey has no command that can explain any capacity change.
pub(super) struct CapacityAssertions {
    committed: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    initial_sequence: u64,
    observed: bool,
}

pub(super) fn capacity_baseline(
    client: &mut DevClientSession,
    committed: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
) -> TestResult<CapacityAssertions> {
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err("capacity capability was not negotiated".into());
    }
    Ok(CapacityAssertions {
        committed,
        initial_sequence: client
            .session_mut()
            .last_server_sequence()
            .checked_add(1)
            .ok_or("admission sequence overflow")?,
        observed: false,
    })
}

impl CapacityAssertions {
    pub(super) fn observe(
        &mut self,
        delta: &oteryn_dev_client::native_session::AppliedDelta<
            oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
        >,
    ) -> TestResult {
        if delta.value != self.committed
            || (!self.observed && delta.server_sequence != self.initial_sequence)
        {
            return Err(format!(
                "capacity {delta:?} did not match {:?} (initial sequence {})",
                self.committed, self.initial_sequence,
            )
            .into());
        }
        self.observed = true;
        Ok(())
    }

    pub(super) fn require_initial(&self) -> TestResult {
        if !self.observed {
            return Err("initial committed capacity was not published".into());
        }
        Ok(())
    }
}
