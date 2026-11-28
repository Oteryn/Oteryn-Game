//! Evidence for retrying the shared first-entry logout in the I17c-only batch.
use super::*;

use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::io::{Read, Seek, SeekFrom};

pub(super) struct Entry {
    log: std::fs::File,
    start: u64,
}

pub(super) fn start() -> TestResult<Option<Entry>> {
    if !std::env::var("NODE_BOOT_E2E_ONLY").is_ok_and(|value| value == "rows")
        || !std::env::var("OTERYN_E2E_ROW_BATCH").is_ok_and(|value| value == "272:1")
    {
        return Ok(None);
    }
    let log = std::fs::File::open(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let start = log.metadata()?.len();
    Ok(Some(Entry { log, start }))
}

fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_whitespace()
        .find_map(|word| word.split_once('=').filter(|(key, _)| *key == name))
        .map(|(_, value)| value)
}

fn holder_line(log: &str, send_offset: usize, command_id: u64, typed_busy: bool) -> Option<&str> {
    let mut entries = log.get(..send_offset)?.lines().filter(|line| {
        field(line, "event") == Some("join_progress") && field(line, "phase") == Some("live_ready")
    });
    let trace = field(entries.next()?, "trace")?;
    if entries.next().is_some() {
        return None;
    }
    log.get(send_offset..)?.lines().find(|line| {
        if field(line, "trace") != Some(trace)
            || field(line, "ts")
                .and_then(|ts| ts.parse::<u64>().ok())
                .is_none()
        {
            return false;
        }
        match field(line, "event") {
            Some("command_guard_deferred") => {
                field(line, "guard") == Some("activity_transfer_input")
                    && field(line, "kind") == Some("holder_busy")
                    && field(line, "command_type") == Some("23")
                    && field(line, "command_id").and_then(|id| id.parse().ok()) == Some(command_id)
            }
            Some("logout_busy") if typed_busy => matches!(
                field(line, "stage"),
                Some("release_retry_lifted" | "release_offline_training")
            ),
            _ => false,
        }
    })
}

impl Entry {
    fn recent_log(&mut self) -> TestResult<String> {
        const MAX_BYTES: u64 = 4 * 1024 * 1024;
        self.log.seek(SeekFrom::Start(self.start))?;
        let mut log = String::new();
        self.log
            .by_ref()
            .take(MAX_BYTES + 1)
            .read_to_string(&mut log)?;
        if log.len() as u64 > MAX_BYTES {
            return Err("I17c first-entry log exceeded the evidence budget".into());
        }
        Ok(log)
    }

    pub(super) async fn logout(mut self, client: &mut DevClientSession) -> TestResult {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let session = client.join_snapshot().game_session_id;
        let position = client.world_spatial().actor_position;
        let inventory = client.inventory().cloned();
        let vitals = client.actor_vitals().cloned();
        for attempt in 1..=4 {
            let send_offset = self.recent_log()?.len();
            let reply = tokio::time::timeout_at(deadline, client.session_mut().logout()).await??;
            if reply.result == Some(LogoutResult::Accepted) {
                return Ok(());
            }
            let typed_busy = reply.result == Some(LogoutResult::Busy);
            let retryable_reply =
                reply.status == CommandStatus::Rejected && (typed_busy || reply.result.is_none());
            if retryable_reply
                && let Some(line) = holder_line(
                    &self.recent_log()?,
                    send_offset,
                    reply.command_id,
                    typed_busy,
                )
                && attempt < 4
                && tokio::time::Instant::now() < deadline
            {
                let holder = line.to_owned();
                tokio::time::timeout_at(
                    deadline,
                    client.service_liveness(Duration::from_millis(250)),
                )
                .await??;
                if client.join_snapshot().game_session_id != session
                    || client.world_spatial().actor_position != position
                    || client.inventory() != inventory.as_ref()
                    || client.actor_vitals() != vitals.as_ref()
                {
                    return Err("I17c first-entry logout changed state after refusal".into());
                }
                evidence(&format!(
                    "row=I17c.full substep=Retry setup=first_entry_logout attempt={attempt} reply={reply:?} holder={holder}"
                ));
            } else {
                return Err(format!(
                    "first town entry logout refused: {reply:?}; attempts={attempt}"
                )
                .into());
            }
        }
        Err("I17c first-entry logout retry budget exhausted".into())
    }
}

#[cfg(test)]
mod tests {
    use super::holder_line;

    #[test]
    fn retry_evidence_is_bound_to_the_current_attempt_and_connection() {
        let entry = "event=join_progress trace=first phase=live_ready\n";
        let holder = "ts=42 event=command_guard_deferred trace=first guard=activity_transfer_input kind=holder_busy command_type=23 command_id=2";
        let log = format!("{entry}{holder}\n");
        assert_eq!(holder_line(&log, entry.len(), 2, false), Some(holder));
        assert_eq!(holder_line(&log, entry.len(), 1, false), None);
        assert_eq!(holder_line(&log, log.len(), 2, false), None);
        let other = log.replace("trace=first guard=", "trace=second guard=");
        assert_eq!(holder_line(&other, entry.len(), 2, false), None);
        let ambiguous = format!("{entry}{entry}{holder}\n");
        assert_eq!(holder_line(&ambiguous, entry.len() * 2, 2, false), None);
    }

    #[test]
    fn release_stages_require_a_typed_busy_reply() {
        let entry = "event=join_progress trace=first phase=live_ready\n";
        for stage in ["release_retry_lifted", "release_offline_training"] {
            let holder = format!("ts=43 event=logout_busy trace=first stage={stage}");
            let log = format!("{entry}{holder}\n");
            assert_eq!(
                holder_line(&log, entry.len(), 1, true),
                Some(holder.as_str())
            );
            assert_eq!(holder_line(&log, entry.len(), 1, false), None);
        }
        let log = format!("{entry}ts=43 event=logout_busy trace=first stage=release_fence\n");
        assert_eq!(holder_line(&log, entry.len(), 1, true), None);
    }
}
