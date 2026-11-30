//! S04c's reference timer model, driven by the owner's observed command timestamps.

use super::{Action, ChatDisposition, ChatRoom, TestResult, evidence, uuid_text};
use crate::foundation::GameSessionId;

const SECOND: u64 = 1_000_000;
const ADVERTISING_INTERVAL: u64 = 120 * SECOND;
const FIRST_MUTE: u64 = 5 * SECOND;
// CHAT0-RL-02, crates/gameplay/social-rules/src/spam.rs:15–16.
const REFILL: u64 = 2_500_000;
const BUCKET: u64 = 4;

#[derive(Default)]
pub(in crate::qualification::client_world) struct RateOracle {
    advertising_until: Option<u64>,
    muted_until: Option<u64>,
    refill_at: Option<u64>,
    remaining: Option<u64>,
    last_gate: Option<u64>,
}

impl RateOracle {
    pub(in crate::qualification::client_world) fn skip(&self, action: Action) -> bool {
        matches!(action, Action::Burst(_)) && self.muted_until.is_some()
    }

    pub(in crate::qualification::client_world) fn expects(
        &mut self,
        action: Action,
        now: Option<u64>,
    ) -> TestResult<(ChatDisposition, u32)> {
        use ChatDisposition::{Exhausted, Muted, Ok as Accepted, RoomNotOpen};
        let (room, closed) = match action {
            Action::Speak(room, _, RoomNotOpen, _) => (room, true),
            Action::Speak(room, ..) => (room, false),
            Action::Burst(_) => (ChatRoom::World, false),
            _ => return Ok((Accepted, 0)),
        };
        let now = now.ok_or("missing S04c rate-gate timestamp")?;
        if self
            .last_gate
            .replace(now)
            .is_some_and(|previous| previous > now)
        {
            return Err("S04c server timestamps went backwards".into());
        }
        if closed {
            return Ok((RoomNotOpen, 0));
        }
        if let Some(until) = self.muted_until {
            let elapsed = now - (until - FIRST_MUTE);
            evidence(&format!("S04C_MUTE_PROBE room={room:?} owner_elapsed_micros={elapsed}"));
            if let Some(wait) = wait_at(until, now) {
                return Ok((Muted, wait));
            }
            return Err(format!("S04c mute probe arrived after {elapsed} µs (limit {FIRST_MUTE} µs)").into());
        }
        if room == ChatRoom::Advertising
            && let Some(wait) = self.advertising_until.and_then(|until| wait_at(until, now))
        {
            return Ok((Exhausted, wait));
        }
        // CHAT0-RL-02 grants one slot per 2.5 s, capped at four. A full
        // bucket starts its next refill interval on the next speech.
        let anchor = self.refill_at.get_or_insert(now);
        let slots = self.remaining.get_or_insert(BUCKET);
        let since_refill = now
            .checked_sub(*anchor)
            .ok_or("rate-gate time went backwards")?;
        let intervals = since_refill / REFILL;
        if matches!(action, Action::Burst(_)) {
            evidence(&format!(
                "S04C_BURST owner_micros={now} refill_anchor_micros={anchor} elapsed_micros={since_refill} refill_micros={REFILL} recovered_slots={intervals}"
            ));
        }
        *slots = (*slots + intervals).min(BUCKET);
        *anchor = if *slots == BUCKET {
            now
        } else {
            *anchor + intervals * REFILL
        };
        if *slots == 0 {
            self.muted_until = Some(now + FIRST_MUTE);
            return Ok((Muted, 5));
        }
        *slots -= 1;
        if room == ChatRoom::Advertising {
            self.advertising_until = Some(now + ADVERTISING_INTERVAL);
        }
        Ok((Accepted, 0))
    }
}

fn wait_at(until: u64, now: u64) -> Option<u32> {
    (until > now).then(|| (until - now).div_ceil(SECOND) as u32)
}

#[derive(Default)]
pub(in crate::qualification::client_world) struct GateCapture(String);

impl GateCapture {
    pub(in crate::qualification::client_world) async fn observe(
        &mut self,
        session: GameSessionId,
        command: u64,
    ) -> TestResult<u64> {
        let path = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG")
            .ok_or("S04c requires the active node log for server timestamps")?;
        let text = tokio::fs::read_to_string(path).await?;
        let session = format!("session={}", uuid_text(session.as_bytes()));
        let command = format!("command_id={command}");
        let observed = |event: &str| -> TestResult<&str> {
            let mut matching = text.lines().filter(|line| {
                let mut fields = line.split(|c: char| c.is_ascii_whitespace() || c == '"');
                fields.clone().any(|field| field == event)
                    && fields.clone().any(|field| field == session)
                    && fields.any(|field| field == command)
            });
            match (matching.next(), matching.next()) {
                (Some(line), None) => Ok(line),
                _ => Err(format!("expected one {event} for {session} {command}").into()),
            }
        };
        let ingress = observed("event=qualification_chat_ingress")?;
        let line = observed("event=qualification_chat_rate")?;
        evidence(&format!("S04C_INGRESS {ingress}"));
        evidence(&format!("S04C_RATE {line}"));
        self.0.push_str(line);
        self.0.push('\n');
        timestamp(line)
    }

    pub(in crate::qualification::client_world) fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

pub(in crate::qualification::client_world) fn replay_timestamp(
    line: Option<&str>,
    session: GameSessionId,
    command: u64,
) -> TestResult<u64> {
    let line = line.ok_or("missing replay rate observation")?;
    let session = format!("session={}", uuid_text(session.as_bytes()));
    let command = format!("command_id={command}");
    let mut fields = line.split(|c: char| c.is_ascii_whitespace() || c == '"');
    if !fields
        .clone()
        .any(|field| field == "event=qualification_chat_rate")
        || !fields.clone().any(|field| field == session)
        || !fields.any(|field| field == command)
    {
        return Err("replay rate observation does not identify its captured chat command".into());
    }
    timestamp(line)
}

fn timestamp(line: &str) -> TestResult<u64> {
    Ok(line
        .split(|c: char| c.is_ascii_whitespace() || c == '"')
        .find_map(|field| field.strip_prefix("owner_micros="))
        .ok_or("missing owner_micros in rate observation")?
        .parse()?)
}

#[test]
fn advertising_remainder_comes_from_the_gate_clock() -> TestResult {
    let mut rates = RateOracle::default();
    let say = Action::Speak(ChatRoom::Advertising, "advertise", ChatDisposition::Ok, 0);
    assert_eq!(
        rates.expects(say, Some(1_000_000))?,
        (ChatDisposition::Ok, 0)
    );
    assert_eq!(
        rates.expects(say, Some(3_000_001))?,
        (ChatDisposition::Exhausted, 118)
    );
    assert_eq!(
        rates.expects(say, Some(120_999_999))?,
        (ChatDisposition::Exhausted, 1)
    );
    assert_eq!(
        rates.expects(say, Some(121_000_000))?,
        (ChatDisposition::Ok, 0)
    );
    Ok(())
}

#[test]
fn burst_refills_at_the_exact_server_gate_boundary() -> TestResult {
    for (at, expected) in [
        (3_499_999, (ChatDisposition::Muted, 5)),
        (3_500_000, (ChatDisposition::Ok, 0)),
    ] {
        let mut rates = RateOracle::default();
        for now in [1_000_000, 1_000_001, 1_000_002, 1_000_003] {
            assert_eq!(
                rates.expects(Action::Burst("line"), Some(now))?,
                (ChatDisposition::Ok, 0)
            );
        }
        assert_eq!(rates.expects(Action::Burst("boundary"), Some(at))?, expected);
    }
    Ok(())
}
