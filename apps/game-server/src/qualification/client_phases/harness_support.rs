//! Shared assertions for indexed qualification rows.

use super::TestResult;
// The merged fixture split removed this name while newer rows still import it.
// Preserve those callers and apply the first-attempt mechanic assertion.
pub(super) use super::logout_once as logout_retrying_busy;
use oteryn_dev_client::native_session::{SessionError, read_frame};
use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
};
use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
use oteryn_protocol_oteryn::npc_service::{
    STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW,
};
use oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::{EntityKind, EntityRef, WorldSpatialEntity};
use oteryn_protocol_oteryn::{
    CommandStatus, Direction, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::AsyncRead;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StepState {
    pub position: ActorPosition,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RefusedStepClock {
    pub last_step_ns: i128,
    pub duration_ns: i128,
    pub received_ns: i128,
    pub before_ns: i128,
    pub after_ns: i128,
}

impl RefusedStepClock {
    /// Read the last committed step and this refusal from the server's trace.
    /// A missing or ambiguous record never authorizes a retry.
    pub(super) fn read(
        log: &std::path::Path,
        session: &str,
        last_step: u64,
        refused: u64,
    ) -> TestResult<Self> {
        let log = std::fs::read_to_string(log)?;
        let record = |event: &str, id: u64| {
            let event = format!("event={event}");
            let session = format!("session={session}");
            let command = format!("command_id={id}");
            let mut lines = log.lines().filter(|line| {
                [&event, &session, &command]
                    .into_iter()
                    .all(|field| line.split_whitespace().any(|part| part == field.as_str()))
            });
            let line = lines
                .next()
                .ok_or_else(|| format!("missing {event} for {command}"))?;
            if lines.next().is_some() {
                return Err(format!("duplicate {event} for {command}"));
            }
            Ok(line)
        };
        let value = |line: &str, name: &str| -> TestResult<i128> {
            let prefix = format!("{name}=");
            Ok(line
                .split_whitespace()
                .find_map(|field| field.strip_prefix(&prefix))
                .ok_or_else(|| format!("missing server step clock field {name}"))?
                .parse()?)
        };
        let moved = record("qualification_step_moved", last_step)?;
        let refused = record("qualification_step_refused", refused)?;
        let last_step_ns = value(moved, "committed_ns")?;
        let duration_ns = value(moved, "duration_ns")?;
        if last_step_ns.checked_add(duration_ns) != Some(value(moved, "deadline_ns")?) {
            return Err("recorded movement deadline disagrees with commit and duration".into());
        }
        Ok(Self {
            last_step_ns,
            duration_ns,
            received_ns: value(refused, "received_ns")?,
            before_ns: value(refused, "before_ns")?,
            after_ns: value(refused, "after_ns")?,
        })
    }
}

pub(super) fn verify_too_early(
    before: StepState,
    after: StepState,
    result_sequence: u64,
    clock: RefusedStepClock,
) -> TestResult {
    if before.position != after.position {
        return Err("TooEarly changed actor position".into());
    }
    // Only the refused result may advance the sequence. Any intervening publication
    // changes the visible state and makes the retry unsafe.
    if before.sequence.checked_add(1) != Some(result_sequence) || after.sequence != result_sequence
    {
        return Err("TooEarly changed server-sequenced state".into());
    }
    if clock.before_ns != clock.after_ns {
        return Err("TooEarly changed the server step clock".into());
    }
    let deadline = clock
        .last_step_ns
        .checked_add(clock.duration_ns)
        .filter(|deadline| clock.duration_ns > 0 && *deadline == clock.before_ns)
        .ok_or("TooEarly has no matching committed server deadline")?;
    // Server receipt cannot precede the send. Requiring receipt to be early proves
    // the send was early on the same authoritative clock, without clock alignment.
    if clock.received_ns >= deadline {
        return Err("TooEarly refused a step already ready on the server clock".into());
    }
    Ok(())
}

/// A decoded reply and the row's observation of whether it changed state.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) struct RetryAttempt<T> {
    pub reply: T,
    pub state_unchanged: bool,
    pub server_ts: u64,
}

/// Runs at most five attempts, logging the server timestamp supplied with each reply.
/// The closure owns command-specific decoding and any wait required before the next attempt.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) async fn retry_busy<T>(
    step: &str,
    is_busy: impl Fn(&T) -> bool,
    attempt: impl AsyncFnMut() -> TestResult<RetryAttempt<T>>,
) -> TestResult<T> {
    retry_busy_observed(step, is_busy, attempt, |line| println!("{line}")).await
}

async fn retry_busy_observed<T>(
    step: &str,
    is_busy: impl Fn(&T) -> bool,
    mut attempt: impl AsyncFnMut() -> TestResult<RetryAttempt<T>>,
    mut log: impl FnMut(&str),
) -> TestResult<T> {
    const MAX_ATTEMPTS: usize = 5;
    let mut number = 1;
    loop {
        let RetryAttempt {
            reply,
            state_unchanged,
            server_ts,
        } = attempt().await?;
        log(&format!(
            "RETRY step={step} attempt={number} server_ts={server_ts}"
        ));
        if !is_busy(&reply) || !state_unchanged || number == MAX_ATTEMPTS {
            return Ok(reply);
        }
        number += 1;
    }
}

/// A publication the row explicitly permits once in the logout tail.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) struct AllowedDelta<'a> {
    pub domain: u32,
    pub delta_type: u32,
    pub payload: &'a [u8],
}

/// After the asserted reply and after sending LOGOUT, reads from the raw row
/// transport through the accepted reply for `logout_command_id`. The returned
/// frame bodies are in wire order, including unsequenced control frames.
/// Quest publications are carried by the quest-log domain. A late command
/// result, including an NPC or quest command's receipt, fails correlation.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) async fn drain_through_logout(
    stream: &mut (impl AsyncRead + Unpin),
    logout_command_id: u64,
    allow: &[AllowedDelta<'_>],
) -> TestResult<Vec<Vec<u8>>> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut frames = Vec::new();
        let mut used = vec![false; allow.len()];
        let mut generation = None;
        let mut last_sequence = None;
        loop {
            let frame = match read_frame(stream).await {
                Err(SessionError::Io(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Err("logout reply was not received before EOF".into());
                }
                result => result?,
            };
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            let current_generation = envelope.connection_generation();
            if *generation.get_or_insert(current_generation) != current_generation {
                return Err("connection generation changed before logout reply".into());
            }
            let sequence = envelope.server_sequence();
            if sequence != 0 {
                if last_sequence.is_some_and(|last| sequence - 1 != last) {
                    return Err(format!(
                        "nonconsecutive server sequence {sequence} while draining logout"
                    )
                    .into());
                }
                last_sequence = Some(sequence);
            }

            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload())?;
                    if result.command_id != logout_command_id {
                        return Err(format!("late command reply for {}", result.command_id).into());
                    }
                    if result.status != CommandStatus::Accepted
                        || decode_logout_result(result.payload) != Ok(LogoutResult::Accepted)
                    {
                        return Err("logout was not accepted".into());
                    }
                    frames.push(frame);
                    return Ok(frames);
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    match delta.domain_id {
                        STATE_DOMAIN_NPC_CONVERSATION | STATE_DOMAIN_NPC_TRADE_WINDOW => {
                            return Err(
                                format!("late NPC reply in domain {}", delta.domain_id).into()
                            );
                        }
                        STATE_DOMAIN_CHARACTER_INVENTORY
                        | STATE_DOMAIN_CONTAINER_VIEWS
                        | STATE_DOMAIN_OPEN_CONTAINER
                        | STATE_DOMAIN_QUEST_LOG => {
                            let Some(index) = allow.iter().position(|expected| {
                                expected.domain == delta.domain_id
                                    && expected.delta_type == delta.delta_type
                                    && expected.payload == delta.payload
                            }) else {
                                return Err(format!(
                                    "unexpected delta in domain {}",
                                    delta.domain_id
                                )
                                .into());
                            };
                            if std::mem::replace(&mut used[index], true) {
                                return Err(format!(
                                    "duplicate delta in domain {}",
                                    delta.domain_id
                                )
                                .into());
                            }
                        }
                        _ => {}
                    }
                }
                MessageType::LivenessProbe => {}
                other => return Err(format!("unexpected {other:?} before logout reply").into()),
            }
            frames.push(frame);
        }
    })
    .await
    .map_err(|_| "logout reply was not received before the drain deadline")?
}

/// Looks up an NPC or creature in the current visibility store or in the
/// entries from a specific snapshot or visibility delta.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) fn exact_visible_actor<'a>(
    entries: impl IntoIterator<Item = &'a WorldSpatialEntity>,
    id: EntityRef,
    name: &str,
) -> TestResult<&'a WorldSpatialEntity> {
    let mut matches = entries.into_iter().filter(|entry| {
        entry.entity == id
            && matches!(entry.kind, EntityKind::Npc | EntityKind::Creature)
            && entry
                .display_name
                .as_ref()
                .and_then(|display| display.as_str().ok())
                == Some(name)
    });
    let entry = matches
        .next()
        .ok_or_else(|| format!("actor {id:?} named {name:?} is absent"))?;
    if matches.next().is_some() {
        return Err(format!("actor {id:?} named {name:?} appears more than once").into());
    }
    Ok(entry)
}

#[cfg(test)]
mod tests;
